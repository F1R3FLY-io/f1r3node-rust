// See casper/src/main/scala/coop/rchain/casper/rholang/RuntimeSyntax.scala

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::future::Future;
use std::mem;
use std::sync::OnceLock;
use std::time::Instant;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use models::casper::HandoffRecordProto;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    BindPattern, GPrivate, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{
    Bond, DeployData, Event, HandoffRecord, ProcessedDeploy, ProcessedSystemDeploy,
    SystemDeployData,
};
use models::rust::deploy_parameters::DeployParameter;
use models::rust::normalizer_env::normalizer_env_from_deploy;
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use models::rust::sorted_par_hash_set::SortedParHashSet;
use models::rust::sorted_par_map::SortedParMap;
use models::rust::utils::new_freevar_par;
use models::rust::validator::Validator;
use num_bigint::BigInt;
use prost::Message;
use rholang::rust::interpreter::accounting::comm_ledger::Surface;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::has_cost::HasCost;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::merging::rholang_merging_logic::RholangMergingLogic;
use rholang::rust::interpreter::rho_runtime::{bootstrap_registry, RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::{bytes_to_bigint, RhoNumber};
use rholang::rust::interpreter::system_processes::{
    BlockData, DeployData as SystemProcessDeployData,
};
use rspace_plus_plus::rspace::checkpoint::SoftCheckpoint;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider;
use rspace_plus_plus::rspace::history::instances::radix_history::RadixHistory;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::merger::merging_logic::{MergeType, NumberChannelsEndVal};
use shared::rust::token_amount::TokenAmount;

use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{
    BLOCK_PLAY_DEPLOY_EVALUATE_TIME_METRIC, BLOCK_PLAY_DEPLOY_PRECHARGE_TIME_METRIC,
    BLOCK_PLAY_DEPLOY_REFUND_TIME_METRIC, BLOCK_REPLAY_SYSDEPLOY_EVAL_CONSUME_RESULT_TIME_METRIC,
    BLOCK_REPLAY_SYSDEPLOY_EVAL_EVALUATE_SOURCE_TIME_METRIC, CASPER_METRICS_SOURCE,
    EVALUATE_SOURCE_WRAPPER_CALLS_METRIC, EVALUATE_SOURCE_WRAPPER_TIME_NS_METRIC,
    EVAL_SYSTEM_DEPLOY_WRAPPER_CALLS_METRIC, EVAL_SYSTEM_DEPLOY_WRAPPER_TIME_NS_METRIC,
};
use crate::rust::rholang::types::eval_collector::EvalCollector;
use crate::rust::util::event_converter;
use crate::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
use crate::rust::util::rholang::costacc::pre_charge_deploy::PreChargeDeploy;
use crate::rust::util::rholang::costacc::refund_deploy::RefundDeploy;
use crate::rust::util::rholang::costacc::slash_deploy::SlashDeploy;
use crate::rust::util::rholang::system_deploy::SystemDeployTrait;
use crate::rust::util::rholang::system_deploy_result::SystemDeployResult;
use crate::rust::util::rholang::system_deploy_user_error::{
    SystemDeployPlatformFailure, SystemDeployUserError,
};
use crate::rust::util::rholang::tools::Tools;
use crate::rust::util::rholang::{interpreter_util, system_deploy_util};

/// Process-wide ephemeral identity to sign exploratory deploys.
/// The key pair is generated randomly once per node process, so values derived
/// from it — including the signature, and therefore `rho:rchain:deployId` — are
/// stable within a process but not across restarts or between nodes.
static EXPLORATORY_KEY_PAIR: OnceLock<(PrivateKey, PublicKey)> = OnceLock::new();

fn exploratory_key_pair() -> &'static (PrivateKey, PublicKey) {
    EXPLORATORY_KEY_PAIR.get_or_init(|| Secp256k1.new_key_pair())
}

/// What an exploratory deploy cost, and what it charged: a deploy's phlo limit
/// must cover its charges, which exceed its cost by the refunds settled after
/// evaluation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExploratoryCost {
    pub cost: u64,
    pub charges: u64,
}

/// The parameters validity rules fork on, as genesis baked them into PoS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsensusParameters {
    pub max_parent_depth: i32,
    pub deploy_lifespan: i64,
    pub min_phlo_price: TokenAmount,
    pub epoch_length: i32,
    pub quarantine_length: i32,
    pub max_phlo_limit: i64,
}

pub struct RuntimeOps {
    pub runtime: RhoRuntimeImpl,
    pub close_phlo: Option<std::sync::Arc<parking_lot::Mutex<Option<u64>>>>,
    pub trace_close_failure: bool,
    pub run_limit: Option<i64>,
}

pub const CLOSE_FAILED_PREFIX: &str = "close failed: ";

pub fn close_failure_message(failure: &SystemDeployPlatformFailure) -> String {
    format!("{CLOSE_FAILED_PREFIX}{failure}")
}

impl RuntimeOps {
    pub fn new(runtime: RhoRuntimeImpl) -> Self {
        Self {
            runtime,
            close_phlo: None,
            trace_close_failure: false,
            run_limit: None,
        }
    }
}

/// RAII guard that temporarily disables the reducer's fs-native URN
/// filter and restores it on every return path (success, `?`, panic
/// unwind).  Used by `play_deploys_for_genesis` + `replay_compute_state
/// (is_genesis = true)` to let FsGenesis bind the raw fs_* primitives
/// into its outer new-scope while keeping state-execution deploys
/// gated.
///
/// Memory ordering: Acquire-load the prior value + Release-store the
/// new value; Drop stores back with Release.  Pairs with the
/// filter-check Acquire in `reduce.rs::eval_new`.
///
/// Owns a cloned `Arc<AtomicBool>` so it doesn't hold a borrow across
/// the mutable `self.runtime` borrows used elsewhere in the enclosing
/// function (e.g., `create_checkpoint`).
pub struct FsNativeFilterGuard {
    flag: std::sync::Arc<std::sync::atomic::AtomicBool>,
    prev: bool,
}

impl FsNativeFilterGuard {
    /// Clone the reducer's filter Arc, read its current value under
    /// Acquire, then store `false` under Release.  Caller holds the
    /// returned guard; Drop restores the prior value.
    pub fn disable(reducer: &rholang::rust::interpreter::reduce::DebruijnInterpreter) -> Self {
        let flag = reducer.filter_fs_native_urns.clone();
        let prev = flag.load(std::sync::atomic::Ordering::Acquire);
        flag.store(false, std::sync::atomic::Ordering::Release);
        Self { flag, prev }
    }
}

impl Drop for FsNativeFilterGuard {
    fn drop(&mut self) {
        self.flag
            .store(self.prev, std::sync::atomic::Ordering::Release);
    }
}

#[allow(type_alias_bounds)]
pub type SysEvalResult<S: SystemDeployTrait> =
    (Either<SystemDeployUserError, S::Result>, EvaluateResult);

fn system_deploy_consume_all_pattern() -> BindPattern {
    BindPattern {
        patterns: vec![new_freevar_par(0, Vec::new())],
        remainder: None,
        free_count: 1,
    }
}

/// Diagnostic label for a system deploy (closeBlock / slash / precharge /
/// refund). Called lazily inside tracing field evaluation, so it costs nothing
/// unless the event is enabled.
pub(super) fn system_deploy_kind<S: SystemDeployTrait>(sd: &S) -> &'static str {
    let any = sd.as_any();
    if any.downcast_ref::<CloseBlockDeploy>().is_some() {
        "closeBlock"
    } else if any.downcast_ref::<SlashDeploy>().is_some() {
        "slash"
    } else if any.downcast_ref::<PreChargeDeploy>().is_some() {
        "precharge"
    } else if any.downcast_ref::<RefundDeploy>().is_some() {
        "refund"
    } else {
        "other"
    }
}

impl RuntimeOps {
    /**
     * Because of the history legacy, the emptyStateHash does not really represent an empty trie.
     * The `emptyStateHash` is used as genesis block pre state which the state only contains registry
     * fixed channels in the state.
     */
    pub async fn empty_state_hash(&mut self) -> Result<StateHash, CasperError> {
        self.runtime
            .reset(&RadixHistory::empty_root_node_hash())
            .await?;

        bootstrap_registry(&self.runtime).await;
        let checkpoint = self.runtime.create_checkpoint().await;
        Ok(checkpoint.root.bytes().into())
    }

    /* Compute state with deploys (genesis block) and System deploys (regular block) */

    /**
     * Evaluates deploys and System deploys with checkpoint to get final state hash
     */
    pub async fn compute_state(
        &mut self,
        start_hash: &StateHash,
        terms: Vec<Signed<DeployData>>,
        system_deploys: Vec<crate::rust::util::rholang::system_deploy_enum::SystemDeployEnum>,
        block_data: BlockData,
        invalid_blocks: HashMap<BlockHash, Validator>,
        play_budget: Option<std::time::Duration>,
    ) -> Result<
        (
            StateHash,
            Vec<(ProcessedDeploy, NumberChannelsEndVal)>,
            Vec<(ProcessedSystemDeploy, NumberChannelsEndVal)>,
        ),
        CasperError,
    > {
        // Using tracing events instead of spans for async context
        // Span[F].traceI("compute-state") equivalent from Scala
        tracing::info!(target: "f1r3fly.casper.runtime", "compute-state-started");
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }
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
            tracing::debug!(target: "f1r3fly.casper.invalid_blocks", n = invalid_blocks.len(), seq = block_data.seq_num, "PLAY compute_state invalid_blocks: [{}]", entries.join(", "));
        }
        self.runtime.set_block_data(block_data).await;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_set_block_data", rss_kb);
        }
        self.runtime.set_invalid_blocks(invalid_blocks).await;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_set_invalid_blocks", rss_kb);
        }

        let (start_hash, processed_deploys) = self
            .play_deploys_for_state(start_hash, terms, play_budget)
            .await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_play_deploys_for_state", rss_kb);
        }

        let mut current_hash = start_hash;
        let mut processed_system_deploys = Vec::with_capacity(system_deploys.len());

        for system_deploy_enum in system_deploys {
            // Match on the enum and call appropriate generic method
            let result = match system_deploy_enum {
                crate::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Slash(
                    mut slash_deploy,
                ) => {
                    self.play_system_deploy(&current_hash, &mut slash_deploy)
                        .await?
                }
                crate::rust::util::rholang::system_deploy_enum::SystemDeployEnum::Close(
                    mut close_deploy,
                ) => {
                    self.play_system_deploy(&current_hash, &mut close_deploy)
                        .await?
                }
            };

            match result {
                SystemDeployResult::PlaySucceeded {
                    state_hash,
                    processed_system_deploy,
                    mergeable_channels,
                    result: _,
                } => {
                    processed_system_deploys.push((processed_system_deploy, mergeable_channels));
                    current_hash = state_hash;
                }
                SystemDeployResult::PlayFailed {
                    processed_system_deploy: failed @ ProcessedSystemDeploy::Failed { .. },
                } if self.trace_close_failure
                    && matches!(&failed, ProcessedSystemDeploy::Failed { error_msg, .. } if error_msg.starts_with(CLOSE_FAILED_PREFIX)) =>
                {
                    processed_system_deploys.push((failed, NumberChannelsEndVal::default()));
                    break;
                }
                SystemDeployResult::PlayFailed {
                    processed_system_deploy: ProcessedSystemDeploy::Failed { error_msg, .. },
                } => {
                    return Err(CasperError::RuntimeError(format!(
                        "Unexpected system error during play of system deploy: {}",
                        error_msg
                    )))
                }
                SystemDeployResult::PlayFailed {
                    processed_system_deploy: ProcessedSystemDeploy::Succeeded { .. },
                } => {
                    return Err(CasperError::RuntimeError(
                        "Unreachable code path. This is likely caused by a bug in the runtime."
                            .to_string(),
                    ))
                }
            }
        }

        let post_state_hash = current_hash;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "finish", rss_kb);
        }

        tracing::info!(target: "f1r3fly.casper.runtime", "compute-state-finished");
        Ok((post_state_hash, processed_deploys, processed_system_deploys))
    }

    /**
     * Evaluates genesis deploys with checkpoint to get final state hash
     */
    pub async fn compute_genesis(
        &mut self,
        terms: Vec<Signed<DeployData>>,
        block_time: i64,
        block_number: i64,
    ) -> Result<
        (
            StateHash,
            StateHash,
            Vec<(ProcessedDeploy, NumberChannelsEndVal)>,
        ),
        CasperError,
    > {
        // Using tracing events instead of spans for async context
        // Span[F].traceI("compute-genesis") equivalent from Scala
        tracing::info!(target: "f1r3fly.casper.runtime", "compute-genesis-started");
        self.runtime
            .set_block_data(BlockData {
                time_stamp: block_time,
                block_number,
                sender: PublicKey::from_bytes(&Vec::new()),
                seq_num: 0,
            })
            .await;

        let genesis_pre_state_hash = self.empty_state_hash().await?;
        let play_result = self
            .play_deploys_for_genesis(&genesis_pre_state_hash, terms)
            .await?;

        let (post_state_hash, processed_deploys) = play_result;
        tracing::info!(target: "f1r3fly.casper.runtime", "compute-genesis-finished");
        Ok((genesis_pre_state_hash, post_state_hash, processed_deploys))
    }

    /* Deploy evaluators */

    /**
     * Evaluates deploys on root hash with checkpoint to get final state hash
     */
    pub async fn play_deploys_for_state(
        &mut self,
        start_hash: &StateHash,
        terms: Vec<Signed<DeployData>>,
        play_budget: Option<std::time::Duration>,
    ) -> Result<(StateHash, Vec<(ProcessedDeploy, NumberChannelsEndVal)>), CasperError> {
        // Using tracing events for async - Span[F].withMarks("play-deploys") from Scala
        tracing::info!(target: "f1r3fly.casper.play_deploys", "play-deploys-started");
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }
        self.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(start_hash))
            .await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_reset", rss_kb);
        }

        // Checked after each deploy, so one always plays and a spent budget
        // defers the rest to the next proposal; the block carries exactly
        // the played prefix.
        let budget_started = std::time::Instant::now();
        let total_terms = terms.len();
        let mut res = Vec::with_capacity(total_terms);
        for deploy in terms {
            res.push(self.play_deploy_with_cost_accounting(deploy).await?);
            if let Some(budget) = play_budget {
                if budget_started.elapsed() >= budget && res.len() < total_terms {
                    tracing::info!(
                        target: "f1r3fly.casper.play_deploys",
                        executed = res.len(),
                        deferred = total_terms - res.len(),
                        budget_ms = budget.as_millis() as u64,
                        elapsed_ms = budget_started.elapsed().as_millis() as u64,
                        "play budget spent: remaining deploys deferred to a later proposal"
                    );
                    break;
                }
            }
        }

        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "before_final_checkpoint", rss_kb);
        }
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "before_final_checkpoint_create_checkpoint", rss_kb);
        }
        let final_checkpoint = self.runtime.create_checkpoint().await;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_final_checkpoint_create_checkpoint", rss_kb);
        }
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "before_final_checkpoint_root_to_bytes", rss_kb);
        }
        let final_root = final_checkpoint.root.to_bytes_prost();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_final_checkpoint_root_to_bytes", rss_kb);
        }
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_final_checkpoint", rss_kb);
        }
        Ok((final_root, res))
    }

    /**
     * Evaluates deploys on root hash with checkpoint to get final state hash
     */
    pub async fn play_deploys_for_genesis(
        &mut self,
        start_hash: &StateHash,
        terms: Vec<Signed<DeployData>>,
    ) -> Result<(StateHash, Vec<(ProcessedDeploy, NumberChannelsEndVal)>), CasperError> {
        // Using tracing events for async - Span[F].withMarks("play-deploys") from Scala
        tracing::info!(target: "f1r3fly.casper.play_deploys_genesis", "play-deploys-genesis-started");
        self.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(start_hash))
            .await?;

        // Slice 31: toggle the reducer's fs-native URN filter off
        // for the duration of the genesis-blessed batch so FsGenesis
        // can bind the raw fsRead/fsWrite/... primitives.  Guard is
        // Drop-based (see FsNativeFilterGuard) so the filter restores
        // on every return path including ? and panic unwind.
        let _guard = FsNativeFilterGuard::disable(&self.runtime.reducer);
        let _genesis = self.runtime.enter_genesis_phase();

        let mut res = Vec::with_capacity(terms.len());
        for deploy in terms {
            res.push(self.process_deploy_with_mergeable_data(deploy).await?);
        }

        let final_checkpoint = self.runtime.create_checkpoint().await;
        Ok((final_checkpoint.root.to_bytes_prost(), res))
    }

    /**
     * Evaluates deploy with cost accounting (PoS Pre-charge and Refund calls)
     */
    pub async fn play_deploy_with_cost_accounting(
        &mut self,
        deploy: Signed<DeployData>,
    ) -> Result<(ProcessedDeploy, NumberChannelsEndVal), CasperError> {
        // Using tracing events for async - Span[F].withMarks("play-deploy") from Scala
        tracing::debug!(target: "f1r3fly.casper.play_deploy", "play-deploy-started");
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }
        deploy
            .data
            .validate_amounts()
            .map_err(CasperError::RuntimeError)?;
        let mut eval_collector_state = EvalCollector::new();

        let deploy_pk = deploy.pk.bytes.clone();
        let deploy_pk_hex = hex::encode(&deploy_pk);
        let deploy_sig_hex = hex::encode(&deploy.sig);
        let refund_rand = system_deploy_util::generate_refund_deploy_random_seed(&deploy);
        let pre_charge_rand = system_deploy_util::generate_pre_charge_deploy_random_seed(&deploy);

        // Evaluates Pre-charge system deploy
        let pre_charge_result = {
            // Using tracing events for async - Span[F].traceI("precharge") from Scala
            tracing::debug!(target: "f1r3fly.casper.precharge", "precharge-started");
            tracing::debug!(
                "PreCharging {} for {}",
                deploy_pk_hex.as_str(),
                deploy.data.total_phlo_charge()
            );
            if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "before_precharge_internal", rss_kb);
            }
            let precharge_start = Instant::now();
            let (event_log, result, mergeable_channels) = self
                .play_system_deploy_internal(&mut PreChargeDeploy {
                    charge_amount: deploy.data.total_phlo_charge(),
                    pk: deploy.pk.clone(),
                    rand: pre_charge_rand,
                })
                .await
                .map_err(|error| match error {
                    CasperError::SystemRuntimeError(SystemDeployPlatformFailure::ConsumeFailed) => {
                        CasperError::SystemRuntimeError(
                            SystemDeployPlatformFailure::GasPaymentFailure(format!(
                                "PreCharge returned no reply, deploy_sig={deploy_sig_hex}"
                            )),
                        )
                    }
                    other => other,
                })?;
            metrics::histogram!(BLOCK_PLAY_DEPLOY_PRECHARGE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(precharge_start.elapsed().as_secs_f64());
            if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_precharge_internal", rss_kb);
            }
            eval_collector_state.add(event_log, mergeable_channels);
            if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_precharge_collect", rss_kb);
            }
            result
        };
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_precharge", rss_kb);
        }

        match pre_charge_result {
            Either::Right(_) => {
                // Evaluates user deploy
                let pd = {
                    // Using tracing events for async - Span[F].traceI("user-deploy") from Scala
                    tracing::debug!(target: "f1r3fly.casper.user_deploy", "user-deploy-started");
                    tracing::debug!("Processing user deploy {}", deploy_pk_hex.as_str());
                    // Evaluates user deploy and append event log to local state
                    {
                        let evaluate_start = Instant::now();
                        let (mut pd, mc) = self.process_deploy(deploy).await?;
                        metrics::histogram!(BLOCK_PLAY_DEPLOY_EVALUATE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                            .record(evaluate_start.elapsed().as_secs_f64());
                        let deploy_log = mem::take(&mut pd.deploy_log);
                        let user_log_start = eval_collector_state.event_log.len();
                        eval_collector_state.add(deploy_log, mc);
                        pd.user_log = user_log_start..eval_collector_state.event_log.len();
                        pd
                    }
                };
                if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                    tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_user_deploy", rss_kb);
                }

                // Evaluates Refund system deploy
                let refund_result = {
                    // Using tracing events for async - Span[F].traceI("refund") from Scala
                    tracing::debug!(target: "f1r3fly.casper.refund", "refund-started");
                    tracing::debug!(
                        "Refunding {} with {}",
                        deploy_pk_hex.as_str(),
                        pd.refund_amount()
                    );
                    let refund_start = Instant::now();
                    let (event_log, result, mergeable_channels) = self
                        .play_system_deploy_internal(&mut RefundDeploy {
                            refund_amount: pd.refund_amount(),
                            rand: refund_rand,
                        })
                        .await
                        .map_err(|error| match error {
                            CasperError::SystemRuntimeError(
                                SystemDeployPlatformFailure::ConsumeFailed,
                            ) => CasperError::SystemRuntimeError(
                                SystemDeployPlatformFailure::GasRefundFailure(format!(
                                    "Refund returned no reply, deploy_sig={deploy_sig_hex}"
                                )),
                            ),
                            other => other,
                        })?;
                    metrics::histogram!(BLOCK_PLAY_DEPLOY_REFUND_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                        .record(refund_start.elapsed().as_secs_f64());
                    eval_collector_state.add(event_log, mergeable_channels);
                    result
                };
                if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                    tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_refund", rss_kb);
                }

                match refund_result {
                    Either::Right(_) => {
                        // Get mergeable channels data
                        let mergeable_channels_data = self
                            .get_number_channels_data(&eval_collector_state.mergeable_channels)
                            .await?;

                        let deploy_log = mem::take(&mut eval_collector_state.event_log);
                        if let Some(rss_kb) =
                            crate::rust::util::rholang::mem_profiler::read_vm_rss_kb()
                        {
                            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_collect_result", rss_kb);
                        }

                        Ok((
                            ProcessedDeploy { deploy_log, ..pd },
                            mergeable_channels_data,
                        ))
                    }

                    Either::Left(error) => {
                        // If Pre-charge succeeds and Refund fails, it's a platform error.
                        // Include deploy identifiers so operators can quickly isolate toxic deploys.
                        let refund_amount = pd.refund_amount();
                        let failure_context = format!(
                            "{}, deploy_sig={}, deployer_pk={}, refund_amount={}",
                            error.error_message,
                            deploy_sig_hex,
                            deploy_pk_hex.as_str(),
                            refund_amount
                        );
                        metrics::counter!(
                            "casper_runtime_refund_failures_total",
                            "source" => CASPER_METRICS_SOURCE
                        )
                        .increment(1);
                        tracing::warn!("Refund failure '{}'", failure_context);
                        Err(CasperError::SystemRuntimeError(
                            SystemDeployPlatformFailure::GasRefundFailure(failure_context),
                        ))
                    }
                }
            }

            Either::Left(error) => {
                tracing::error!(error = %error.error_message, "pre-charge evaluation failed");

                // Handle evaluation errors from PreCharge
                // - assigning 0 cost - replay should reach the same state
                let mut empty_pd = ProcessedDeploy::empty(deploy);
                empty_pd.is_failed = true;
                empty_pd.system_deploy_error = Some(error.error_message);

                // Update result with accumulated event logs
                // Get mergeable channels data
                let mergeable_channels_data = self
                    .get_number_channels_data(&eval_collector_state.mergeable_channels)
                    .await?;

                let deploy_log = mem::take(&mut eval_collector_state.event_log);

                Ok((
                    ProcessedDeploy {
                        deploy_log,
                        ..empty_pd
                    },
                    mergeable_channels_data,
                ))
            }
        }
    }

    pub async fn process_deploy(
        &mut self,
        deploy: Signed<DeployData>,
    ) -> Result<(ProcessedDeploy, HashMap<Par, MergeType>), CasperError> {
        // Per-deploy filesystem RAII guard.  Brackets WAL + lock-
        // registry + handle-table state for this deploy; Drop sweeps
        // on either the happy path (after `commit()`) or any error-
        // return path (uncommitted → WAL truncates + locks/fds swept).
        // The constructor derives a per-execution unique scope from
        // the deploy sig + an internal 128-bit nonce, so concurrent
        // play+replay of the same signature against a manager-shared
        // `SharedLockRegistry` never share scopes.  Caller holds the
        // guard for the full `process_deploy` body.
        let mut wal_scope =
            crate::rust::rholang::wal_deploy_scope::WalDeployScope::new_with_lock_sweep(
                self.runtime.fs_handles.wal.clone(),
                self.runtime.fs_handles.lock_registry.clone(),
                &deploy.sig,
                deploy.sig.to_vec(),
                self.runtime.fs_handles.clone(),
            );

        // Keep a soft checkpoint before user deploy execution so failed deploy rollback
        // preserves pre-charge side effects required by refundDeploy.
        let fallback = self.runtime.create_soft_checkpoint().await;

        // Evaluate deploy
        let mut eval_result = self.evaluate(&deploy).await?;
        self.reject_bitmask_clears(&fallback, &mut eval_result)
            .await;

        let deploy_log = self.runtime.take_event_log().await;

        let eval_succeeded = eval_result.errors.is_empty();
        let deploy_sig = deploy.sig.clone();

        let deploy_result = ProcessedDeploy {
            deploy,
            cost: Cost::to_proto(eval_result.cost),
            user_log: 0..deploy_log.len(),
            deploy_log: deploy_log
                .into_iter()
                .map(|event| event_converter::to_casper_event(event))
                .collect(),
            is_failed: !eval_succeeded,
            system_deploy_error: None,
        };

        if eval_succeeded {
            // Preserve this deploy's WAL contributions for the block
            // snapshot.  Lock + handle sweeps still fire on Drop.
            wal_scope.commit();
        } else {
            self.runtime.revert_to_soft_checkpoint(fallback).await;
            interpreter_util::print_deploy_errors(&deploy_sig, &eval_result.errors);
            // Guard stays uncommitted — Drop at function return
            // truncates WAL, cancels + releases locks under this
            // scope, and spawns the fd/dir-stream sweep.
        }

        Ok((deploy_result, eval_result.mergeable))
    }

    pub async fn process_deploy_limited(
        &mut self,
        deploy: Signed<DeployData>,
        run_limit: i64,
    ) -> Result<(ProcessedDeploy, NumberChannelsEndVal), CasperError> {
        let previous = self.run_limit.replace(run_limit);
        let result = self.process_deploy_with_mergeable_data(deploy).await;
        self.run_limit = previous;
        result
    }

    pub async fn process_deploy_with_mergeable_data(
        &mut self,
        deploy: Signed<DeployData>,
    ) -> Result<(ProcessedDeploy, NumberChannelsEndVal), CasperError> {
        let (pd, merge_chs) = self.process_deploy(deploy).await?;
        let data = self.get_number_channels_data(&merge_chs).await?;
        Ok((pd, data))
    }

    pub async fn get_number_channels_data(
        &self,
        channels: &std::collections::HashMap<
            Par,
            rspace_plus_plus::rspace::merger::merging_logic::MergeType,
        >,
    ) -> Result<NumberChannelsEndVal, CasperError> {
        let mut result = BTreeMap::new();
        for (channel, merge_type) in channels {
            if let Some((hash, value, value_merge_type)) =
                self.get_number_channel(channel, *merge_type).await?
            {
                result.insert(hash, (value, value_merge_type));
            }
        }
        Ok(result)
    }

    /// Fails a user deploy that leaves any `BitmaskOr` channel without a bit it
    /// held when the deploy started (#534). The merge folds these channels as
    /// `base | (end & !prev)`, so a cleared bit would be silently restored.
    ///
    /// - The baseline is the soft checkpoint taken before the deploy, never a
    ///   read during evaluation, so play and replay reach the same verdict.
    /// - A channel with no numeric value at the end (consumed and not put back,
    ///   or replaced by non-numeric data) counts as `0`: it clears every bit.
    /// - Channels are checked in channel-hash order so the error is identical
    ///   in play and replay.
    /// - A deploy that already failed is rolled back anyway, so it is skipped.
    /// - On rejection `mergeable` is cleared: the rolled-back deploy must not
    ///   contribute number-channel data to the merge.
    pub(crate) async fn reject_bitmask_clears(
        &self,
        start: &SoftCheckpoint<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
        eval_result: &mut EvaluateResult,
    ) {
        if !eval_result.errors.is_empty() {
            return;
        }
        let mut channels: Vec<(Blake2b256Hash, &Par)> = eval_result
            .mergeable
            .iter()
            .filter(|(_, merge_type)| **merge_type == MergeType::BitmaskOr)
            .map(|(channel, _)| (stable_hash_provider::hash(channel), channel))
            .collect();
        channels.sort_by(|a, b| a.0.cmp(&b.0));

        let mut cleared_channels = Vec::new();
        for (hash, channel) in channels {
            let Some(before) = Self::bitmask_value(&self.runtime.get_data_at(start, channel).await)
            else {
                continue;
            };
            let after = Self::bitmask_value(&self.runtime.get_data(channel).await).unwrap_or(0);
            let cleared = (before as u64) & !(after as u64);
            if cleared != 0 {
                cleared_channels.push((hex::encode(hash.bytes()), cleared));
            }
        }

        if !cleared_channels.is_empty() {
            eval_result
                .errors
                .push(InterpreterError::BitmaskBitsCleared {
                    cleared: cleared_channels,
                });
            eval_result.mergeable.clear();
        }
    }

    fn bitmask_value(data: &[Datum<ListParWithRandom>]) -> Option<i64> {
        let nums: Vec<i64> = data
            .iter()
            .filter(|datum| datum.a.pars.len() == 1)
            .filter_map(|datum| RhoNumber::unapply(&datum.a.pars[0]))
            .collect();
        Self::fold_bitmask_or(&nums)
    }

    pub fn fold_bitmask_or(values: &[i64]) -> Option<i64> {
        if values.is_empty() {
            return None;
        }
        Some(
            values
                .iter()
                .fold(0i64, |acc, v| ((acc as u64) | (*v as u64)) as i64),
        )
    }

    /// Reads a mergeable number channel. The merge type is the tag's strategy
    /// for every value kind (see `RholangMergingLogic::number_merge_type`), so
    /// all branches agree on it.
    pub async fn get_number_channel(
        &self,
        channel: &Par,
        merge_type: MergeType,
    ) -> Result<Option<(Blake2b256Hash, BigInt, MergeType)>, CasperError> {
        let ch_values = self.runtime.get_data(channel).await;

        if ch_values.is_empty() {
            Ok(None)
        } else {
            let ch_hash = stable_hash_provider::hash(channel);
            if ch_values.len() != 1 {
                match merge_type {
                    MergeType::IntegerAdd => {
                        let nums: Vec<String> = ch_values
                            .iter()
                            .filter_map(|datum| {
                                RholangMergingLogic::try_get_number_with_rnd(&datum.a)
                                    .map(|(n, _)| n.to_string())
                            })
                            .collect();
                        return Err(CasperError::RuntimeError(format!(
                            "number channel {} holds {} values {:?}; {:?} single-value invariant violated",
                            hex::encode(ch_hash.bytes()),
                            ch_values.len(),
                            nums,
                            merge_type,
                        )));
                    }
                    MergeType::BitmaskOr => {
                        let nums: Vec<i64> = ch_values
                            .iter()
                            .filter(|datum| datum.a.pars.len() == 1)
                            .filter_map(|datum| RhoNumber::unapply(&datum.a.pars[0]))
                            .collect();
                        let num = match Self::fold_bitmask_or(&nums) {
                            Some(n) => n,
                            None => return Ok(None),
                        };
                        return Ok(Some((ch_hash, BigInt::from(num), MergeType::BitmaskOr)));
                    }
                }
            }

            // Single value: opportunistic numeric read. Non-numeric values
            // (e.g., TreeHashMap leaf Maps tagged with the bitmask tag) are
            // skipped here and fall through to the existing conflict path.
            let num_par = &ch_values[0].a;
            match (
                RholangMergingLogic::try_get_number_with_rnd(num_par),
                RholangMergingLogic::number_merge_type(num_par, merge_type),
            ) {
                (Some((num, _)), Some(value_merge_type)) => {
                    Ok(Some((ch_hash, num, value_merge_type)))
                }
                _ => Ok(None),
            }
        }
    }

    /* System deploy evaluators */

    /**
     * Evaluates System deploy with checkpoint to get final state hash
     */
    pub async fn play_system_deploy<S: SystemDeployTrait>(
        &mut self,
        state_hash: &StateHash,
        system_deploy: &mut S,
    ) -> Result<SystemDeployResult<S::Result>, CasperError> {
        self.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(state_hash))
            .await?;

        // Per-system-deploy filesystem RAII guard.  System deploys
        // (slash, closeBlock) have no primary-signer sig, so the
        // scope seed combines a system-deploy marker + the input
        // `state_hash`.  The constructor mixes in a 128-bit nonce so
        // concurrent executions still derive distinct scopes.
        // Guard is bound and never committed: system deploys don't
        // contribute to the block-level WAL (handlers are expected
        // not to touch fs-native URNs today), so Drop truncates any
        // leaked entries, cancels + releases any locks taken, and
        // spawns the fd/dir-stream sweep.
        let scope_seed = [b"system-deploy:" as &[u8], state_hash].concat();
        let _wal_scope =
            crate::rust::rholang::wal_deploy_scope::WalDeployScope::new_with_lock_sweep(
                self.runtime.fs_handles.wal.clone(),
                self.runtime.fs_handles.lock_registry.clone(),
                &scope_seed,
                // System deploys have no signer sig; empty vector
                // signals journal_write to skip its payload-source
                // record step while still letting payload_hash land
                // in the WAL.
                Vec::new(),
                self.runtime.fs_handles.clone(),
            );

        let played = self.play_system_deploy_internal(system_deploy).await;
        let traced = self.trace_close_failure
            && system_deploy
                .as_any()
                .downcast_ref::<CloseBlockDeploy>()
                .is_some();
        let (event_log, result, mergeable_channels) = match played {
            Err(CasperError::SystemRuntimeError(failure)) if traced => {
                let event_log = self
                    .runtime
                    .take_event_log()
                    .await
                    .into_iter()
                    .map(event_converter::to_casper_event)
                    .collect();
                return Ok(SystemDeployResult::play_failed(
                    event_log,
                    SystemDeployUserError::new(close_failure_message(&failure)),
                ));
            }
            played => played?,
        };

        let final_state_hash = {
            let checkpoint = self.runtime.create_checkpoint().await;
            checkpoint.root.to_bytes_prost()
        };

        match result {
            Either::Right(system_deploy_result) => {
                let mcl = self.get_number_channels_data(&mergeable_channels).await?;
                if let Some(SlashDeploy {
                    evidence,
                    pk,
                    initial_rand: _,
                }) = system_deploy.as_any().downcast_ref::<SlashDeploy>()
                {
                    Ok(SystemDeployResult::play_succeeded(
                        final_state_hash,
                        event_log,
                        SystemDeployData::create_slash(evidence.clone(), pk.clone()),
                        mcl,
                        system_deploy_result,
                    ))
                } else if let Some(close) =
                    system_deploy.as_any().downcast_ref::<CloseBlockDeploy>()
                {
                    Ok(SystemDeployResult::play_succeeded(
                        final_state_hash,
                        event_log,
                        SystemDeployData::create_close(close.handoff_record.clone()),
                        mcl,
                        system_deploy_result,
                    ))
                } else {
                    Ok(SystemDeployResult::play_succeeded(
                        final_state_hash,
                        event_log,
                        SystemDeployData::Empty,
                        mcl,
                        system_deploy_result,
                    ))
                }
            }

            Either::Left(usr_err) => Ok(SystemDeployResult::play_failed(event_log, usr_err)),
        }
    }

    pub async fn play_system_deploy_internal<S: SystemDeployTrait>(
        &mut self,
        system_deploy: &mut S,
    ) -> Result<
        (
            Vec<Event>,
            Either<SystemDeployUserError, S::Result>,
            HashMap<Par, MergeType>,
        ),
        CasperError,
    > {
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }

        // Get System deploy result / throw fatal errors for unexpected results
        let (result_or_system_deploy_error, eval_result) =
            self.eval_system_deploy(system_deploy).await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_eval_system_deploy", rss_kb);
        }

        let log = self.runtime.take_event_log().await;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_take_event_log", rss_kb);
        }
        let log = log
            .into_iter()
            .map(event_converter::to_casper_event)
            .collect();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_convert_event_log", rss_kb);
        }

        Ok((log, result_or_system_deploy_error, eval_result.mergeable))
    }

    /**
     * Evaluates System deploy (applicative errors are fatal)
     */
    pub async fn eval_system_deploy<S: SystemDeployTrait>(
        &mut self,
        system_deploy: &mut S,
    ) -> Result<SysEvalResult<S>, CasperError> {
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", kind = system_deploy_kind(system_deploy), "eval_system_deploy ENTER (eval system source, then consume its result)");
        let wrapper_pre_start = Instant::now();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }

        let wrapper_pre = wrapper_pre_start.elapsed();
        self.runtime.cost.comm_ledger().reset();
        let _free_searches = system_deploy
            .as_any()
            .downcast_ref::<CloseBlockDeploy>()
            .map(|_| self.runtime.cost.free_searches());
        let eval_result = self.evaluate_system_source(system_deploy).await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_evaluate_system_source", rss_kb);
        }

        let wrapper_mid_start = Instant::now();
        tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", n_eval_errors = eval_result.errors.len(), "eval_system_deploy: system source evaluated");
        if !eval_result.errors.is_empty() {
            tracing::debug!(target: "f1r3fly.casper.replay_rho_runtime", "eval_system_deploy: UnexpectedSystemErrors (system deploy eval ERRORED)");
            return Err(CasperError::SystemRuntimeError(
                SystemDeployPlatformFailure::UnexpectedSystemErrors(eval_result.errors),
            ));
        }
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_error_check", rss_kb);
        }

        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "before_consume_system_result", rss_kb);
        }
        let wrapper_mid = wrapper_mid_start.elapsed();
        let consumed = self.consume_system_result(system_deploy).await?;
        let wrapper_post_start = Instant::now();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_consume_system_result", rss_kb);
        }
        let r = match consumed {
            Some((_, vec_list)) => match vec_list.as_slice() {
                [ListParWithRandom { pars, .. }] if pars.len() == 1 => {
                    let extracted = system_deploy.extract_result(&pars[0]);
                    if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb()
                    {
                        tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_extract_result", rss_kb);
                    }
                    Ok(extracted)
                }
                _ => Err(CasperError::SystemRuntimeError(
                    SystemDeployPlatformFailure::UnexpectedResult(
                        vec_list.iter().flat_map(|lp| lp.pars.clone()).collect(),
                    ),
                )),
            },
            None => Err(CasperError::SystemRuntimeError(
                SystemDeployPlatformFailure::ConsumeFailed,
            )),
        }?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_match_result", rss_kb);
        }
        metrics::counter!(EVAL_SYSTEM_DEPLOY_WRAPPER_CALLS_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(1);
        metrics::counter!(EVAL_SYSTEM_DEPLOY_WRAPPER_TIME_NS_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(
                (wrapper_pre + wrapper_mid + wrapper_post_start.elapsed()).as_nanos() as u64,
            );

        let work = self.runtime.cost.comm_ledger().take_work();
        let cells = self.runtime.cost.comm_ledger().take_surfaces();
        self.record_close_phlo(system_deploy, &cells, &work);
        let mut recorded = work;
        for (surface, n) in cells.iter().filter(|(s, _)| s.is_some()) {
            let w = recorded.entry(surface.clone()).or_insert(0);
            *w = w.saturating_add(*n);
        }
        self.charge_recorded_work(recorded)?;
        Ok((r, eval_result))
    }

    fn record_close_phlo<S: SystemDeployTrait>(
        &self,
        system_deploy: &S,
        cells: &std::collections::BTreeMap<Option<Surface>, u64>,
        work: &std::collections::BTreeMap<Option<Surface>, u64>,
    ) {
        let Some(sink) = &self.close_phlo else {
            return;
        };
        if system_deploy
            .as_any()
            .downcast_ref::<CloseBlockDeploy>()
            .is_none()
        {
            return;
        }
        let phlo = cells
            .get(&None)
            .copied()
            .unwrap_or(0)
            .saturating_add(work.get(&None).copied().unwrap_or(0));
        *sink.lock() = Some(phlo);
    }

    fn charge_recorded_work(
        &mut self,
        work: std::collections::BTreeMap<Option<Surface>, u64>,
    ) -> Result<(), CasperError> {
        if !work.keys().any(Option::is_some) {
            return Ok(());
        }
        let Some(store) = self.runtime.reducer.space.hot_store() else {
            return Ok(());
        };
        rholang::rust::interpreter::accounting::rev_stack::compute::charge_recorded_work(
            std::sync::Arc::new(
                rholang::rust::interpreter::accounting::rev_stack::HotStoreCells(store),
            ),
            &work,
        )
        .map(|_| ())
        .map_err(|e| CasperError::RuntimeError(format!("system deploy work charge: {e}")))
    }

    /**
     * Evaluates exploratory (read-only) deploy.
     *
     * `phlo_limit` is always supplied by the caller: `RuntimeManager` passes the
     * operator-configured ceiling, and test callers state their own. There is no
     * compiled-in default, so no call site can diverge from the operator's
     * configuration without saying so.
     */
    pub async fn play_exploratory_deploy_with_phlo_limit(
        &mut self,
        term: String,
        hash: &StateHash,
        deployer: Option<PublicKey>,
        phlo_limit: i64,
        parameters: Vec<DeployParameter>,
    ) -> Result<(Vec<Par>, ExploratoryCost), CasperError> {
        let deploy_result = async {
            let data = DeployData {
                term,
                time_stamp: 0,
                phlo_price: (1).into(),
                phlo_limit,
                valid_after_block_number: 0,
                shard_id: String::new(),
                expiration_timestamp: None,
                parameters,
                cosignatures: Vec::new(),
                required_cosigners: Vec::new(),
            };

            let (ephemeral_sk, ephemeral_pk) = exploratory_key_pair().clone();
            let deploy = Signed::create_unbound(
                data,
                deployer.unwrap_or(ephemeral_pk),
                ephemeral_sk,
                Box::new(Secp256k1),
            )?;

            // Create return channel as first private name created in deploy term
            let mut rand = Tools::deploy_name_rng(&deploy);
            let return_name = Par::default().with_unforgeables(vec![GUnforgeable {
                unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                    id: rand.next().into_iter().map(|b| b as u8).collect(),
                })),
            }]);

            // Execute deploy on top of specified block hash
            self.capture_results_with_name(hash, &deploy, &return_name)
                .await
        };

        deploy_result.await
    }

    /// Lenient exploratory query: a runtime execution failure degrades to an
    /// empty result (logged, not propagated). Appropriate for display/API
    /// reads (bonds, active validators) — NEVER for consensus-level reads,
    /// where "failed" and "absent" must stay distinguishable
    /// (see [`Self::play_exploratory_par_strict`]).
    pub async fn play_exploratory_par(
        &mut self,
        par: Par,
        hash: &StateHash,
    ) -> Result<Vec<Par>, CasperError> {
        self.play_exploratory_par_with_mode(par, hash, false).await
    }

    /// Strict variant: a runtime injection failure PROPAGATES as an error
    /// instead of degrading to an empty result. Required for consensus-level
    /// reads (the protocol fault-tolerance threshold) where "query failed"
    /// must never be conflated with "value genuinely absent" — the lenient
    /// empty-result degradation would silently route a transient execution
    /// failure into the local-config fallback and re-open node-local
    /// divergence.
    pub async fn play_exploratory_par_strict(
        &mut self,
        par: Par,
        hash: &StateHash,
    ) -> Result<Vec<Par>, CasperError> {
        self.play_exploratory_par_with_mode(par, hash, true).await
    }

    async fn play_exploratory_par_with_mode(
        &mut self,
        par: Par,
        hash: &StateHash,
        strict: bool,
    ) -> Result<Vec<Par>, CasperError> {
        use crate::rust::metrics_constants::{
            BONDS_CACHE_GET_DATA_TIME_METRIC, BONDS_CACHE_INJ_TIME_METRIC,
            BONDS_CACHE_RESET_TIME_METRIC, CASPER_METRICS_SOURCE,
        };
        let __reset_start = std::time::Instant::now();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }

        self.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(hash))
            .await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_reset", rss_kb);
        }
        self.runtime.cost().set(Cost::unsafe_max());
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_set_cost", rss_kb);
        }
        metrics::histogram!(BONDS_CACHE_RESET_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(__reset_start.elapsed().as_secs_f64());

        let rand = Blake2b512Random::create_from_bytes(&[0u8; 128]);
        let mut return_rand = rand.clone();
        let return_name = Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                id: return_rand.next().into_iter().map(|b| b as u8).collect(),
            })),
        }]);
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_build_return_name", rss_kb);
        }

        let __inj_start = std::time::Instant::now();
        let result = match self.runtime.inj(par, Env::new(), rand).await {
            Ok(()) => {
                if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                    tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_inj_ok", rss_kb);
                }
                metrics::histogram!(BONDS_CACHE_INJ_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .record(__inj_start.elapsed().as_secs_f64());
                let __get_data_start = std::time::Instant::now();
                let data = self.get_data_par(&return_name).await;
                metrics::histogram!(BONDS_CACHE_GET_DATA_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .record(__get_data_start.elapsed().as_secs_f64());
                if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                    tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_get_data_par", rss_kb);
                }
                Ok(data)
            }
            Err(err) => {
                metrics::histogram!(BONDS_CACHE_INJ_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .record(__inj_start.elapsed().as_secs_f64());
                if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
                    tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_inj_err", rss_kb);
                }
                tracing::error!(error = ?err, strict, "play_exploratory_par failed");
                if strict {
                    Err(CasperError::RuntimeError(format!(
                        "exploratory query execution failed (strict mode): {:?}",
                        err
                    )))
                } else {
                    Ok(Vec::new())
                }
            }
        };

        let _ = self.runtime.take_event_log().await;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_take_event_log", rss_kb);
        }
        self.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(hash))
            .await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_post_query_reset", rss_kb);
        }

        result
    }

    /* Checkpoints */

    /**
     * Creates soft checkpoint with rollback if result is false.
     */
    pub async fn with_soft_transaction<A, F, Fut>(&mut self, action: F) -> Result<A, CasperError>
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<(A, bool), CasperError>>,
    {
        let fallback = self.runtime.create_soft_checkpoint().await;

        // Execute action
        let (a, success) = action().await?;

        // Revert the state if failed
        if !success {
            self.runtime.revert_to_soft_checkpoint(fallback).await;
        }

        Ok(a)
    }

    /* Evaluates and captures results */

    // Return channel on which result is captured is the first name
    // in the deploy term `new return in { return!(42) }`
    pub async fn capture_results(
        &mut self,
        start: &StateHash,
        deploy: &Signed<DeployData>,
    ) -> Result<Vec<Par>, CasperError> {
        // Create return channel as first unforgeable name created in deploy term
        let mut rand = Tools::deploy_name_rng(deploy);
        let return_name = Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                id: rand.next().into_iter().map(|b| b as u8).collect(),
            })),
        }]);

        let (data, _cost) = self
            .capture_results_with_name(start, deploy, &return_name)
            .await?;
        Ok(data)
    }

    pub async fn capture_results_with_name(
        &mut self,
        start: &StateHash,
        deploy: &Signed<DeployData>,
        name: &Par,
    ) -> Result<(Vec<Par>, ExploratoryCost), CasperError> {
        self.capture_results_with_errors(start, deploy, name).await
    }

    pub async fn capture_results_with_errors(
        &mut self,
        start: &StateHash,
        deploy: &Signed<DeployData>,
        name: &Par,
    ) -> Result<(Vec<Par>, ExploratoryCost), CasperError> {
        self.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(start))
            .await?;

        let eval_res = self.evaluate(deploy).await?;
        if !eval_res.errors.is_empty() {
            return Err(CasperError::InterpreterError(eval_res.errors[0].clone()));
        }

        let cost = eval_res.cost.value.max(0) as u64;
        let credits = u64::try_from(self.runtime.cost().credits())
            .expect("a cost manager's refund credits are never negative");
        let charges = cost.saturating_add(credits);
        Ok((self.get_data_par(name).await, ExploratoryCost {
            cost,
            charges,
        }))
    }

    /* Evaluates Rholang source code */

    pub async fn evaluate(
        &mut self,
        deploy: &Signed<DeployData>,
    ) -> Result<EvaluateResult, CasperError> {
        let deploy_data = SystemProcessDeployData::from_deploy(deploy);
        self.runtime.set_deploy_data(deploy_data).await;

        let result = self
            .runtime
            .evaluate(
                &deploy.data.term,
                Cost::create(
                    self.run_limit.map_or(deploy.data.phlo_limit, |limit| {
                        limit.min(deploy.data.phlo_limit)
                    }),
                    "Evaluate deploy".to_string(),
                ),
                normalizer_env_from_deploy(deploy)
                    .map_err(|error| CasperError::RuntimeError(error.to_string()))?,
                Tools::deploy_name_rng(deploy),
            )
            .await;

        match result {
            Ok(eval_result) => Ok(eval_result),
            Err(e) => Err(CasperError::InterpreterError(e)),
        }
    }

    pub async fn evaluate_system_source<S: SystemDeployTrait>(
        &mut self,
        system_deploy: &mut S,
    ) -> Result<EvaluateResult, CasperError> {
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }

        // Using tracing events for async - Span[F].traceI("evaluate-system-source") from Scala
        tracing::debug!(target: "f1r3fly.casper.evaluate_system_source", "evaluate-system-source-started");
        let eval_start = Instant::now();
        let wrapper_pre_start = eval_start;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "before_build_env", rss_kb);
        }
        let env = system_deploy.env();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_build_env", rss_kb);
        }
        let rand = system_deploy.rand().clone();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_clone_rand", rss_kb);
        }
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "before_runtime_evaluate", rss_kb);
        }
        let wrapper_pre = wrapper_pre_start.elapsed();
        let result = self
            .runtime
            .evaluate(
                S::source(),
                Cost::unsafe_max(),
                env,
                // TODO: Review this clone and whether to pass mut ref down into evaluate
                rand,
            )
            .await?;
        let wrapper_post_start = Instant::now();
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_runtime_evaluate", rss_kb);
        }
        metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_EVAL_EVALUATE_SOURCE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(eval_start.elapsed().as_secs_f64());
        metrics::counter!(EVALUATE_SOURCE_WRAPPER_CALLS_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(1);
        metrics::counter!(EVALUATE_SOURCE_WRAPPER_TIME_NS_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment((wrapper_pre + wrapper_post_start.elapsed()).as_nanos() as u64);
        Ok(result)
    }

    pub async fn get_data_par(&self, channel: &Par) -> Vec<Par> {
        self.runtime
            .get_data(channel)
            .await
            .into_iter()
            .flat_map(|datum| datum.a.pars)
            .collect()
    }

    pub async fn get_continuation_par(&self, channels: Vec<Par>) -> Vec<(Vec<BindPattern>, Par)> {
        self.runtime
            .get_continuations(channels)
            .await
            .into_iter()
            .filter_map(|wk| {
                if let Some(TaggedCont::ParBody(par_body)) = wk.continuation.tagged_cont {
                    Some((wk.patterns, par_body.body.unwrap()))
                } else {
                    None
                }
            })
            .collect()
    }

    pub async fn consume_result(
        &mut self,
        channel: Par,
        pattern: BindPattern,
    ) -> Result<Option<(TaggedContinuation, Vec<ListParWithRandom>)>, CasperError> {
        Ok(self
            .runtime
            .consume_result(vec![channel], vec![pattern])
            .await?)
    }

    pub async fn consume_system_result<S: SystemDeployTrait>(
        &mut self,
        system_deploy: &mut S,
    ) -> Result<Option<(TaggedContinuation, Vec<ListParWithRandom>)>, CasperError> {
        let consume_start = Instant::now();
        let return_channel = system_deploy.return_channel()?;
        let result = self
            .consume_result(return_channel, system_deploy_consume_all_pattern())
            .await;
        metrics::histogram!(BLOCK_REPLAY_SYSDEPLOY_EVAL_CONSUME_RESULT_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(consume_start.elapsed().as_secs_f64());
        result
    }

    /* Read only Rholang evaluator helpers */

    pub async fn get_active_validators(
        &mut self,
        start_hash: &StateHash,
    ) -> Result<Vec<Validator>, CasperError> {
        let validators_pars = self
            .play_exploratory_par(Self::activate_validator_query_par().clone(), start_hash)
            .await?;

        if validators_pars.is_empty() {
            tracing::warn!(
                "No result from getActiveValidators query for state {}; treating as no active validators",
                PrettyPrinter::build_string_bytes(start_hash)
            );
            return Ok(Vec::new());
        }

        if validators_pars.len() != 1 {
            return Err(CasperError::RuntimeError(format!(
                "Incorrect number of results from query of current bonds in state {}: {}",
                PrettyPrinter::build_string_bytes(start_hash),
                validators_pars.len()
            )));
        }

        let validators = Self::to_validator_vec(validators_pars[0].to_owned())?;
        let vlds: Vec<String> = validators.iter().map(|v| hex::encode(v)).collect();
        tracing::info!(
            "*** ACTIVE VALIDATORS FOR StateHash {}: {}",
            hex::encode(start_hash),
            vlds.join("\n")
        );

        Ok(validators)
    }

    pub async fn compute_bonds(&mut self, hash: &StateHash) -> Result<Vec<Bond>, CasperError> {
        let mut bonds_pars = self
            .play_exploratory_par(Self::bonds_query_par().clone(), hash)
            .await?;
        if bonds_pars.is_empty() {
            bonds_pars = self
                .play_exploratory_par(Self::self_bonds_query_par().clone(), hash)
                .await?;
        }

        if bonds_pars.is_empty() {
            tracing::warn!(
                "No result from getBonds query for state {}; treating as empty bonds",
                PrettyPrinter::build_string_bytes(hash)
            );
            return Ok(Vec::new());
        }

        if bonds_pars.len() != 1 {
            return Err(CasperError::RuntimeError(format!(
                "Incorrect number of results from query of current bonds in state {}: {}",
                PrettyPrinter::build_string_bytes(hash),
                bonds_pars.len()
            )));
        }

        Self::to_bond_vec(bonds_pars[0].to_owned())
    }

    /// The committee PoS picked for the epoch of `hash`, with the stakes it
    /// was picked with.
    pub async fn current_committee(&mut self, hash: &StateHash) -> Result<Vec<Bond>, CasperError> {
        Self::to_bond_vec(
            self.single_result(Self::pos_query_par("getCurrentCommittee"), hash)
                .await?,
        )
    }

    /// The committees PoS holds at `hash` by the epoch each starts serving:
    /// the latest recorded handoff's (epoch 0's before any), and each later
    /// changed one whose handoff is not recorded yet.
    pub async fn committees(
        &mut self,
        hash: &StateHash,
    ) -> Result<BTreeMap<i64, Vec<Bond>>, CasperError> {
        let committees = self
            .single_result(Self::pos_query_par("getCommittees"), hash)
            .await?;
        Self::epoch_map(committees, "committees")?
            .into_iter()
            .map(|(epoch, committee)| Ok((epoch, Self::to_bond_vec(committee)?)))
            .collect()
    }

    fn epoch_map(map: Par, what: &str) -> Result<Vec<(i64, Par)>, CasperError> {
        let entries = match map.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
            Some(ExprInstance::EMapBody(map)) => ParMapTypeMapper::emap_to_par_map(map.clone()).ps,
            _ => {
                return Err(CasperError::RuntimeError(format!(
                    "PoS {what} are not a map"
                )))
            }
        };
        entries
            .map_iter(|(epoch, value)| {
                match epoch.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
                    Some(ExprInstance::GInt(epoch)) => Ok((*epoch, value.clone())),
                    _ => Err(CasperError::RuntimeError(format!(
                        "an epoch of the PoS {what} is not an integer"
                    ))),
                }
            })
            .collect()
    }

    /// The epochs whose committee handoff PoS has recorded at `hash`.
    pub async fn recorded_epochs(
        &mut self,
        hash: &StateHash,
    ) -> Result<BTreeSet<i64>, CasperError> {
        let recorded = self
            .single_result(Self::pos_query_par("getRecordedEpochs"), hash)
            .await?;
        let malformed = || {
            CasperError::RuntimeError("PoS recorded epochs are not a set of integers".to_string())
        };
        let Some(ExprInstance::ESetBody(set)) = recorded
            .exprs
            .first()
            .and_then(|e| e.expr_instance.as_ref())
        else {
            return Err(malformed());
        };
        ParSetTypeMapper::eset_to_par_set(set.clone())
            .ps
            .map_iter(
                |epoch| match epoch.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
                    Some(ExprInstance::GInt(epoch)) => Ok(*epoch),
                    _ => Err(malformed()),
                },
            )
            .collect()
    }

    /// The committee handoff records PoS holds at `hash` for those of `epochs`
    /// it has recorded, by epoch.
    pub async fn handoff_records(
        &mut self,
        hash: &StateHash,
        epochs: &[i64],
    ) -> Result<BTreeMap<i64, HandoffRecord>, CasperError> {
        let listed = epochs
            .iter()
            .map(i64::to_string)
            .collect::<Vec<_>>()
            .join(", ");
        let query = Compiler::source_to_adt(&format!(
            r#"
        new return, rl(`rho:registry:lookup`), poSCh in {{
          rl!(`rho:system:pos`, *poSCh) |
          for(@(_, PoS) <- poSCh) {{
            @PoS!("getHandoffRecords", [{listed}], *return)
          }}
        }}
      "#
        ))
        .map_err(|e| CasperError::RuntimeError(format!("handoff records query: {e}")))?;
        let sent = self.play_exploratory_par(query, hash).await?;
        let mut records = BTreeMap::new();
        for pair in sent {
            let malformed =
                || CasperError::RuntimeError("PoS sent a handoff record malformed".to_string());
            let Some(ExprInstance::ETupleBody(tuple)) =
                pair.exprs.first().and_then(|e| e.expr_instance.as_ref())
            else {
                return Err(malformed());
            };
            let field = |index: usize| {
                tuple
                    .ps
                    .get(index)
                    .and_then(|par| par.exprs.first())
                    .and_then(|e| e.expr_instance.as_ref())
            };
            let (Some(ExprInstance::GInt(epoch)), Some(ExprInstance::GByteArray(bytes))) =
                (field(0), field(1))
            else {
                return Err(malformed());
            };
            let record = HandoffRecordProto::decode(bytes.as_slice())
                .map_err(|e| CasperError::RuntimeError(e.to_string()))
                .and_then(|proto| {
                    HandoffRecord::from_proto(proto).map_err(CasperError::RuntimeError)
                })?;
            if records.insert(*epoch, record).is_some() {
                return Err(CasperError::RuntimeError(format!(
                    "PoS sent two handoff records of epoch {epoch}"
                )));
            }
        }
        Ok(records)
    }

    async fn single_result(&mut self, query: &Par, hash: &StateHash) -> Result<Par, CasperError> {
        let mut pars = self.play_exploratory_par(query.clone(), hash).await?;
        if pars.len() != 1 {
            return Err(CasperError::RuntimeError(format!(
                "Expected one result from a PoS query in state {}, got {}",
                PrettyPrinter::build_string_bytes(hash),
                pars.len()
            )));
        }
        Ok(pars.remove(0))
    }

    fn pos_query_source(method: &str) -> String {
        format!(
            r#"
        new return, rl(`rho:registry:lookup`), poSCh in {{
          rl!(`rho:system:pos`, *poSCh) |
          for(@(_, PoS) <- poSCh) {{
            @PoS!("{method}", *return)
          }}
        }}
      "#
        )
    }

    fn pos_query_par(method: &'static str) -> &'static Par {
        static QUERIES: OnceLock<HashMap<&'static str, Par>> = OnceLock::new();
        QUERIES
            .get_or_init(|| {
                ["getCommittees", "getCurrentCommittee", "getRecordedEpochs"]
                    .into_iter()
                    .map(|method| {
                        let query = Compiler::source_to_adt(&Self::pos_query_source(method))
                            .expect("a PoS query source compiles");
                        (method, query)
                    })
                    .collect()
            })
            .get(method)
            .expect("every PoS query is compiled above")
    }

    /// The stake each withdrawn validator still holds in quarantine at
    /// `hash`, until it is paid out.
    pub async fn compute_quarantined(
        &mut self,
        hash: &StateHash,
    ) -> Result<Vec<Bond>, CasperError> {
        let pars = self
            .play_exploratory_par(Self::withdrawers_query_par().clone(), hash)
            .await?;
        match pars.as_slice() {
            [withdrawers] => Self::to_quarantined_vec(withdrawers.clone()),
            _ => Err(CasperError::RuntimeError(format!(
                "Incorrect number of results from query of withdrawers in state {}: {}",
                PrettyPrinter::build_string_bytes(hash),
                pars.len()
            ))),
        }
    }

    fn activate_validator_query_source() -> String {
        r#"
          new return, rl(`rho:registry:lookup`), poSCh in {
          rl!(`rho:system:pos`, *poSCh) |
          for(@(_, PoS) <- poSCh) {
            @PoS!("getActiveValidators", *return)
          }
        }
      "#
        .to_string()
    }

    /// Reads the protocol fault-tolerance threshold (parts-per-million) from
    /// the PoS contract at `start_hash`. Returns `None` when the contract does
    /// not expose the getter (a chain whose genesis predates the parameter) —
    /// the caller falls back to its local configuration in that case.
    pub async fn get_fault_tolerance_threshold_ppm(
        &mut self,
        start_hash: &StateHash,
    ) -> Result<Option<i64>, CasperError> {
        // STRICT query: a runtime execution failure must PROPAGATE (failing
        // node startup) rather than degrade to an empty result — the lenient
        // path's `Ok(vec![])`-on-error would be indistinguishable from "the
        // getter does not exist" and silently route a transient failure into
        // the local-config fallback, re-opening node-local floor divergence.
        // `None` is returned only after a SUCCESSFUL query with no result.
        let ppm_pars = self
            .play_exploratory_par_strict(Self::fault_tolerance_ppm_query_par().clone(), start_hash)
            .await?;

        if ppm_pars.is_empty() {
            tracing::warn!(
                "No result from getFaultToleranceThresholdPpm query for state {}; \
                 genesis predates the on-chain protocol FTT — falling back to local config",
                PrettyPrinter::build_string_bytes(start_hash)
            );
            return Ok(None);
        }
        if ppm_pars.len() != 1 {
            return Err(CasperError::RuntimeError(format!(
                "Incorrect number of results from getFaultToleranceThresholdPpm query in state {}: {}",
                PrettyPrinter::build_string_bytes(start_hash),
                ppm_pars.len()
            )));
        }

        let par = &ppm_pars[0];
        match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
            Some(ExprInstance::GInt(ppm)) => {
                // RANGE GATE (θ = ppm/1e6 ∈ [-1, 1]). This is the guard that
                // discharges the `-den <= num <= den` hypothesis of the Rocq
                // `FtExact.ft_exact_no_overflow` / `ft_decides_exact` decision
                // `2q·den ⋛ S·(den+num)`. It is NOT decorative:
                //   * ppm < -1e6 ⇒ den+num < 0 ⇒ rhs < 0 <= lhs ⇒ the oracle
                //     returns true for ANY q, bypassing the fault-tolerance
                //     threshold shard-wide;
                //   * ppm > 1e6 ⇒ rhs > 2·S·den >= lhs ⇒ nothing ever
                //     finalizes (liveness halt).
                // `ft_decides_exact`'s `debug_assert!` cannot be relied on: it
                // compiles out in release, which is how CI runs. Reject at the
                // single read choke point so no caller can observe an
                // out-of-range protocol threshold.
                if !(-1_000_000..=1_000_000).contains(ppm) {
                    return Err(CasperError::RuntimeError(format!(
                        "on-chain fault-tolerance-threshold ppm out of range [-1000000, 1000000] \
                         in state {}: {}",
                        PrettyPrinter::build_string_bytes(start_hash),
                        ppm
                    )));
                }
                Ok(Some(*ppm))
            }
            other => Err(CasperError::RuntimeError(format!(
                "getFaultToleranceThresholdPpm returned a non-integer value in state {}: {:?}",
                PrettyPrinter::build_string_bytes(start_hash),
                other
            ))),
        }
    }

    fn fault_tolerance_ppm_query_source() -> String {
        r#"
          new return, rl(`rho:registry:lookup`), poSCh in {
          rl!(`rho:system:pos`, *poSCh) |
          for(@(_, PoS) <- poSCh) {
            @PoS!("getFaultToleranceThresholdPpm", *return)
          }
        }
      "#
        .to_string()
    }

    fn fault_tolerance_ppm_query_par() -> &'static Par {
        static QUERY: OnceLock<Par> = OnceLock::new();
        QUERY.get_or_init(|| {
            Compiler::source_to_adt(&Self::fault_tolerance_ppm_query_source())
                .expect("Failed to compile fault tolerance ppm query source")
        })
    }

    /// The on-chain consensus parameters baked into the PoS contract at
    /// `start_hash`. Returns `None` when the contract does not expose the
    /// getter (a chain whose genesis predates the parameters).
    pub async fn get_consensus_parameters(
        &mut self,
        start_hash: &StateHash,
    ) -> Result<Option<ConsensusParameters>, CasperError> {
        // STRICT query — same rationale as the protocol-FTT read: a runtime
        // failure must fail startup, never degrade into the local-config arm.
        let pars = self
            .play_exploratory_par_strict(Self::consensus_parameters_query_par().clone(), start_hash)
            .await?;

        Self::parse_consensus_parameters(&pars, start_hash)
    }

    fn parse_consensus_parameters(
        pars: &[Par],
        start_hash: &StateHash,
    ) -> Result<Option<ConsensusParameters>, CasperError> {
        if pars.is_empty() {
            tracing::warn!(
                "No result from getConsensusParameters query for state {}; \
                 genesis predates the on-chain consensus parameters",
                PrettyPrinter::build_string_bytes(start_hash)
            );
            return Ok(None);
        }
        if pars.len() != 1 {
            return Err(CasperError::RuntimeError(format!(
                "Incorrect number of results from getConsensusParameters query in state {}: {}",
                PrettyPrinter::build_string_bytes(start_hash),
                pars.len()
            )));
        }

        let bad = |detail: &str| {
            CasperError::RuntimeError(format!(
                "getConsensusParameters returned an invalid value in state {}: {}",
                PrettyPrinter::build_string_bytes(start_hash),
                detail
            ))
        };
        fn single_expr(par: &Par) -> Option<&ExprInstance> {
            if par.exprs.len() != 1
                || !par.sends.is_empty()
                || !par.receives.is_empty()
                || !par.news.is_empty()
                || !par.matches.is_empty()
                || !par.unforgeables.is_empty()
                || !par.bundles.is_empty()
                || !par.connectives.is_empty()
                || !par.conditionals.is_empty()
            {
                return None;
            }
            par.exprs[0].expr_instance.as_ref()
        }
        let int_at = |tuple: &models::rhoapi::ETuple, i: usize| -> Option<i64> {
            match single_expr(tuple.ps.get(i)?)? {
                ExprInstance::GInt(v) => Some(*v),
                _ => None,
            }
        };

        match single_expr(&pars[0]) {
            Some(ExprInstance::ETupleBody(tuple)) if tuple.ps.len() == 6 => {
                let mpd = int_at(tuple, 0).ok_or_else(|| bad("non-integer maxParentDepth"))?;
                let lifespan = int_at(tuple, 1).ok_or_else(|| bad("non-integer deployLifespan"))?;
                let min_phlo = match single_expr(&tuple.ps[2]) {
                    Some(ExprInstance::GBigInt(bytes)) => TokenAmount::new(bytes_to_bigint(bytes))
                        .map_err(|error| bad(&format!("minPhloPrice: {error}")))?,
                    _ => return Err(bad("non-BigInt minPhloPrice")),
                };
                let epoch_length =
                    int_at(tuple, 3).ok_or_else(|| bad("non-integer epochLength"))?;
                let max_phlo_limit =
                    int_at(tuple, 4).ok_or_else(|| bad("non-integer maxPhloLimit"))?;
                // RANGE GATES at the single read choke point. The parent-spread
                // rule takes mpd as i32 (i32::MAX = depth check disabled); a
                // window of zero or less inverts the expiry and repeat rules;
                // a negative floor price rejects every deploy.
                if !(1..=i32::MAX as i64).contains(&mpd) {
                    return Err(bad(&format!(
                        "maxParentDepth out of range [1, i32::MAX]: {mpd}"
                    )));
                }
                // Capped at i32::MAX because the narrowest consumer (the
                // expiry rule's expiration_threshold) is i32.
                if !(1..=i32::MAX as i64).contains(&lifespan) {
                    return Err(bad(&format!(
                        "deployLifespan out of range [1, i32::MAX]: {lifespan}"
                    )));
                }
                // Epochs divide block numbers; zero or less has no epoch.
                if !(1..=i32::MAX as i64).contains(&epoch_length) {
                    return Err(bad(&format!(
                        "epochLength out of range [1, i32::MAX]: {epoch_length}"
                    )));
                }
                // A cap of zero or less admits no deploy at all.
                if max_phlo_limit < 1 {
                    return Err(bad(&format!(
                        "maxPhloLimit out of range [1, i64::MAX]: {max_phlo_limit}"
                    )));
                }
                let quarantine =
                    int_at(tuple, 5).ok_or_else(|| bad("non-integer quarantineLength"))?;
                let quarantine_length = i32::try_from(quarantine).map_err(|_| {
                    bad(&format!(
                        "quarantineLength out of range [i32::MIN, i32::MAX]: {quarantine}"
                    ))
                })?;
                Ok(Some(ConsensusParameters {
                    max_parent_depth: mpd as i32,
                    deploy_lifespan: lifespan,
                    min_phlo_price: min_phlo,
                    epoch_length: epoch_length as i32,
                    quarantine_length,
                    max_phlo_limit,
                }))
            }
            other => Err(bad(&format!("expected a 6-tuple, got {other:?}"))),
        }
    }

    fn consensus_parameters_query_source() -> String {
        r#"
          new return, rl(`rho:registry:lookup`), poSCh in {
          rl!(`rho:system:pos`, *poSCh) |
          for(@(_, PoS) <- poSCh) {
            @PoS!("getConsensusParameters", *return)
          }
        }
      "#
        .to_string()
    }

    fn consensus_parameters_query_par() -> &'static Par {
        static QUERY: OnceLock<Par> = OnceLock::new();
        QUERY.get_or_init(|| {
            Compiler::source_to_adt(&Self::consensus_parameters_query_source())
                .expect("Failed to compile consensus parameters query source")
        })
    }

    fn activate_validator_query_par() -> &'static Par {
        static QUERY: OnceLock<Par> = OnceLock::new();
        QUERY.get_or_init(|| {
            Compiler::source_to_adt(&Self::activate_validator_query_source())
                .expect("Failed to compile active validator query source")
        })
    }

    fn bonds_query_source() -> String {
        r#"
        new return, rl(`rho:registry:lookup`), poSCh in {
          rl!(`rho:system:pos`, *poSCh) |
          for(@(_, PoS) <- poSCh) {
            @PoS!("getEffectiveBonds", *return)
          }
        }
      "#
        .to_string()
    }

    fn bonds_query_par() -> &'static Par {
        static QUERY: OnceLock<Par> = OnceLock::new();
        QUERY.get_or_init(|| {
            Compiler::source_to_adt(&Self::bonds_query_source())
                .expect("Failed to compile bonds query source")
        })
    }

    fn self_bonds_query_par() -> &'static Par {
        static QUERY: OnceLock<Par> = OnceLock::new();
        QUERY.get_or_init(|| {
            Compiler::source_to_adt(
                r#"
                new return, rl(`rho:registry:lookup`), poSCh in {
                  rl!(`rho:system:pos`, *poSCh) |
                  for(@(_, PoS) <- poSCh) {
                    @PoS!("getBonds", *return)
                  }
                }
                "#,
            )
            .expect("Failed to compile self bonds query source")
        })
    }

    fn withdrawers_query_par() -> &'static Par {
        static QUERY: OnceLock<Par> = OnceLock::new();
        QUERY.get_or_init(|| {
            Compiler::source_to_adt(
                r#"
                new return, rl(`rho:registry:lookup`), poSCh in {
                  rl!(`rho:system:pos`, *poSCh) |
                  for(@(_, PoS) <- poSCh) {
                    @PoS!("getWithdrawers", *return)
                  }
                }
                "#,
            )
            .expect("Failed to compile withdrawers query source")
        })
    }

    /// Reads PoS `withdrawers`, `Map[Validator, (stake, quarantine end)]`.
    fn to_quarantined_vec(withdrawers: Par) -> Result<Vec<Bond>, CasperError> {
        let malformed =
            |what: &str| CasperError::RuntimeError(format!("malformed withdrawers map: {what}"));
        let map = match withdrawers.exprs.as_slice() {
            [] => return Ok(Vec::new()),
            [expr] => match expr.expr_instance.as_ref() {
                Some(ExprInstance::EMapBody(map)) => {
                    ParMapTypeMapper::emap_to_par_map(map.clone()).ps
                }
                _ => return Err(malformed("not a map")),
            },
            _ => return Err(malformed("more than one expression")),
        };
        map.map_iter(|(validator, entry)| {
            let validator = match validator.exprs.as_slice() {
                [expr] => match expr.expr_instance.as_ref() {
                    Some(ExprInstance::GByteArray(bytes)) => bytes.clone().into(),
                    _ => return Err(malformed("a validator is not a byte array")),
                },
                _ => return Err(malformed("a validator is not a single expression")),
            };
            let stake = match entry.exprs.as_slice() {
                [expr] => match expr.expr_instance.as_ref() {
                    Some(ExprInstance::ETupleBody(tuple)) => {
                        match tuple.ps.first().map(|p| p.exprs.as_slice()) {
                            Some([stake]) => match stake.expr_instance.as_ref() {
                                Some(ExprInstance::GBigInt(bytes)) => {
                                    TokenAmount::new(bytes_to_bigint(bytes))
                                        .map_err(|error| malformed(&error))?
                                }
                                _ => return Err(malformed("a stake is not a BigInt")),
                            },
                            _ => return Err(malformed("an entry has no stake")),
                        }
                    }
                    _ => return Err(malformed("an entry is not a tuple")),
                },
                _ => return Err(malformed("an entry is not a single expression")),
            };
            Ok(Bond { validator, stake })
        })
        .collect()
    }

    fn to_validator_vec(validators_par: Par) -> Result<Vec<Validator>, CasperError> {
        if validators_par.exprs.is_empty() {
            return Ok(Vec::new());
        }

        let ps = match validators_par.exprs[0].expr_instance.as_ref().unwrap() {
            ExprInstance::ESetBody(set) => ParSetTypeMapper::eset_to_par_set(set.clone()).ps,
            _ => SortedParHashSet::create_from_empty(),
        };

        ps.map_iter(|v| {
            if v.exprs.len() != 1 {
                Err(CasperError::RuntimeError(
                    "Validator in bonds map wasn't a single string.".to_string(),
                ))
            } else {
                match v.exprs[0].expr_instance.as_ref().unwrap() {
                    ExprInstance::GByteArray(g_byte_array) => Ok(g_byte_array.clone().into()),
                    _ => Err(CasperError::RuntimeError(
                        "Expected GByteArray in validator data".to_string(),
                    )),
                }
            }
        })
        .collect::<Result<Vec<_>, _>>()
    }

    fn to_bond_vec(bonds_map: Par) -> Result<Vec<Bond>, CasperError> {
        if bonds_map.exprs.is_empty() {
            return Ok(Vec::new());
        }

        let ps = match bonds_map.exprs[0].expr_instance.as_ref().unwrap() {
            ExprInstance::EMapBody(map) => ParMapTypeMapper::emap_to_par_map(map.clone()).ps,
            _ => SortedParMap::create_from_empty(),
        };

        ps.map_iter(|(validator, bond)| {
            if validator.exprs.len() != 1 {
                Err(CasperError::RuntimeError(
                    "Validator in bonds map wasn't a single string.".to_string(),
                ))
            } else if bond.exprs.len() != 1 {
                Err(CasperError::RuntimeError(
                    "Stake in bonds map wasn't a single string.".to_string(),
                ))
            } else {
                let validator_name = match validator.exprs[0].expr_instance.as_ref().unwrap() {
                    ExprInstance::GByteArray(g_byte_array) => Ok(g_byte_array.clone().into()),
                    _ => Err(CasperError::RuntimeError(
                        "Expected GByteArray in validator data".to_string(),
                    )),
                }?;

                let stake_amount = match bond.exprs[0].expr_instance.as_ref().unwrap() {
                    ExprInstance::GBigInt(bytes) => TokenAmount::new(bytes_to_bigint(bytes))
                        .map_err(|error| CasperError::RuntimeError(format!("stake: {error}"))),
                    _ => Err(CasperError::RuntimeError(
                        "Expected BigInt in stake data".to_string(),
                    )),
                }?;

                Ok(Bond {
                    validator: validator_name,
                    stake: stake_amount,
                })
            }
        })
        .collect::<Result<Vec<_>, _>>()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with_quarantine(quarantine: Par) -> Par {
        let mut par = Compiler::source_to_adt("(21, 70, 3n, 9, 7000000, 23)").unwrap();
        let Some(ExprInstance::ETupleBody(tuple)) = par.exprs[0].expr_instance.as_mut() else {
            panic!("expected tuple");
        };
        tuple.ps[5] = quarantine;
        par
    }

    #[test]
    fn consensus_parameters_rejects_malformed_tuple_and_preserves_legacy_absence() {
        let hash = StateHash::from(vec![0; 32]);
        assert!(RuntimeOps::parse_consensus_parameters(&[], &hash)
            .unwrap()
            .is_none());
        let valid = with_quarantine(models::rust::utils::new_gint_par(23, Vec::new(), false));
        let mut compound = valid.clone();
        compound.exprs.extend(valid.exprs.clone());
        for pars in [
            vec![valid.clone(), valid.clone()],
            vec![Compiler::source_to_adt("(21, 70, 3n, 9, 7000000)").unwrap()],
            vec![Compiler::source_to_adt("(21, 70, 3n, 9, 7000000, 23, 1)").unwrap()],
            vec![Par::default()],
            vec![compound],
            vec![Par {
                sends: vec![Default::default()],
                ..valid
            }],
        ] {
            assert!(RuntimeOps::parse_consensus_parameters(&pars, &hash).is_err());
        }
    }

    #[test]
    fn quarantine_length_preserves_the_existing_integer_domain() {
        let hash = StateHash::from(vec![0; 32]);
        for value in [i32::MIN, -1, 0, 23, i32::MAX] {
            let par = models::rust::utils::new_gint_par(i64::from(value), Vec::new(), false);
            assert_eq!(
                RuntimeOps::parse_consensus_parameters(&[with_quarantine(par)], &hash)
                    .unwrap()
                    .unwrap()
                    .quarantine_length,
                value
            );
        }
    }

    #[test]
    fn quarantine_length_rejects_integer_overflow() {
        let hash = StateHash::from(vec![0; 32]);
        for value in [
            i64::MIN,
            i64::from(i32::MIN) - 1,
            i64::from(i32::MAX) + 1,
            i64::MAX,
        ] {
            let par = models::rust::utils::new_gint_par(value, Vec::new(), false);
            assert!(
                RuntimeOps::parse_consensus_parameters(&[with_quarantine(par)], &hash).is_err()
            );
        }
    }

    #[test]
    fn quarantine_length_rejects_malformed_fields() {
        let hash = StateHash::from(vec![0; 32]);
        let integer = models::rust::utils::new_gint_par(23, Vec::new(), false);
        let mut compound = integer.clone();
        compound.exprs.extend(integer.exprs.clone());
        for pars in [
            vec![Par::default()],
            vec![models::rust::utils::new_gstring_par(
                "23".into(),
                Vec::new(),
                false,
            )],
            vec![compound],
        ] {
            assert!(RuntimeOps::parse_consensus_parameters(
                &[with_quarantine(pars[0].clone())],
                &hash
            )
            .is_err());
        }
    }

    #[test]
    fn quarantine_length_rejects_integer_with_parallel_terms() {
        let hash = StateHash::from(vec![0; 32]);
        let integer = models::rust::utils::new_gint_par(23, Vec::new(), false);
        for par in [
            Par {
                sends: vec![Default::default()],
                ..integer.clone()
            },
            Par {
                receives: vec![Default::default()],
                ..integer.clone()
            },
            Par {
                news: vec![Default::default()],
                ..integer.clone()
            },
            Par {
                matches: vec![Default::default()],
                ..integer.clone()
            },
            Par {
                unforgeables: vec![Default::default()],
                ..integer.clone()
            },
            Par {
                bundles: vec![Default::default()],
                ..integer.clone()
            },
            Par {
                connectives: vec![Default::default()],
                ..integer.clone()
            },
            Par {
                conditionals: vec![Default::default()],
                ..integer
            },
        ] {
            assert!(
                RuntimeOps::parse_consensus_parameters(&[with_quarantine(par)], &hash).is_err()
            );
        }
    }

    #[test]
    fn fold_bitmask_or_empty_returns_none() {
        assert_eq!(RuntimeOps::fold_bitmask_or(&[]), None);
    }

    #[test]
    fn fold_bitmask_or_single_returns_value() {
        assert_eq!(RuntimeOps::fold_bitmask_or(&[42]), Some(42));
    }

    #[test]
    fn fold_bitmask_or_returns_or_fold_not_max() {
        let a = 0b00010001i64;
        let b = 0b00100010i64;
        assert_eq!(RuntimeOps::fold_bitmask_or(&[a, b]), Some(0b00110011));
        let c = 0b01000000i64;
        assert_eq!(RuntimeOps::fold_bitmask_or(&[a, b, c]), Some(0b01110011));
    }

    #[test]
    fn fold_bitmask_or_commutes() {
        let xs = [0b0001_0001i64, 0b0010_0010, 0b0100_0100, 0b1000_1000];
        let mut ys = xs;
        ys.reverse();
        assert_eq!(
            RuntimeOps::fold_bitmask_or(&xs),
            RuntimeOps::fold_bitmask_or(&ys),
        );
    }

    #[test]
    fn fold_bitmask_or_negative_high_bits_preserved() {
        let neg = i64::MIN;
        let pos = 0b1010i64;
        let folded = RuntimeOps::fold_bitmask_or(&[neg, pos]).unwrap();
        assert_eq!(folded as u64, (neg as u64) | (pos as u64));
        assert_ne!(folded & i64::MIN, 0, "sign bit must remain set");
    }
}
