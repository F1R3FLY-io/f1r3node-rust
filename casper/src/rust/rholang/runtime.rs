// See casper/src/main/scala/coop/rchain/casper/rholang/RuntimeSyntax.scala

use std::collections::{BTreeMap, HashMap};
use std::future::Future;
use std::sync::OnceLock;
use std::time::Instant;

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): an import of
// `compute_state_envelopes`, which retires. Restore:
// git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '8,8p'
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{
    BindPattern, GPrivate, GUnforgeable, ListParWithRandom, Par, TaggedContinuation,
};
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): the body
// entry type of `compute_state_envelopes`, which retires, leaves the list. It was:
// git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '24,27p'
use models::rust::casper::protocol::casper_message::{
    Bond, DeployData, Event, ProcessedDeploy, ProcessedSystemDeploy, SystemDeployData,
};
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeRef};
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): an import of
// `offered_candidate_rejection`, which retires. Restore:
// git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '29,29p'
// The dev merge of 2026-11-18 (DR-138): dev imports `DeployParameter` for the
// legacy exploratory deploy, which stays deleted (DR-134).
// use models::rust::deploy_parameters::DeployParameter;
use models::rust::normalizer_env::normalizer_env_from_deploy;
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use models::rust::sorted_par_hash_set::SortedParHashSet;
use models::rust::sorted_par_map::SortedParMap;
use models::rust::utils::new_freevar_par;
use models::rust::validator::Validator;
use num_bigint::BigInt;
// Retired by the ca-canary merge of 2026-11-28 (D.1; window gate 4.1): the import loses its last
// use, `encoded_len` in `get_number_channels_data_metered`, which the change retires. It was
// `use prost::Message;`.
// Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G1): the commented import of
// `comm_ledger::Surface`, Greg's comm ledger, which is not adopted. Restore:
// sed -n '50,53p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__rholang__runtime.rs
use rholang::rust::interpreter::accounting::costs::Cost;
// Changed by DR-134 (DR-66 item 3): used only by the deleted legacy evaluate.
// use rholang::rust::interpreter::accounting::economic_failure::EvaluationFailureSummary;
use rholang::rust::interpreter::accounting::has_cost::HasCost;
// Changed by DR-134 (DR-66 item 3): used only by the deleted legacy evaluate.
// use rholang::rust::interpreter::accounting::phlo_execution::PhloFailure;
use rholang::rust::interpreter::accounting::{self, NativeRuntimeConfig};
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
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): an import of
// `offered_candidate_rejection`, which retires. Restore:
// git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '60,60p'
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider;
use rspace_plus_plus::rspace::history::instances::radix_history::RadixHistory;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::merger::merging_logic::{MergeType, NumberChannelsEndVal};
use shared::rust::token_amount::TokenAmount;

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): the candidate
// rejection of the branch's offered batch retires. It was
// `use crate::rust::errors::{CasperError, OfferedCandidateRejection};`.
use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{
    BLOCK_REPLAY_SYSDEPLOY_EVAL_CONSUME_RESULT_TIME_METRIC,
    BLOCK_REPLAY_SYSDEPLOY_EVAL_EVALUATE_SOURCE_TIME_METRIC, CASPER_METRICS_SOURCE,
    EVALUATE_SOURCE_WRAPPER_CALLS_METRIC, EVALUATE_SOURCE_WRAPPER_TIME_NS_METRIC,
    EVAL_SYSTEM_DEPLOY_WRAPPER_CALLS_METRIC, EVAL_SYSTEM_DEPLOY_WRAPPER_TIME_NS_METRIC,
};
use crate::rust::util::event_converter;
use crate::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
// Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
// 3.1): the adopted policy of `compute_state_envelopes` and the live-data reader of
// `get_number_channels_data_metered`, which retire. Restore:
// git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '78,79p'
use crate::rust::util::rholang::costacc::slash_deploy::SlashDeploy;
use crate::rust::util::rholang::interpreter_util;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1): an import of
// `compute_state_envelopes`, which retires. Restore:
// git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '82,82p'
use crate::rust::util::rholang::system_deploy::SystemDeployTrait;
use crate::rust::util::rholang::system_deploy_result::SystemDeployResult;
use crate::rust::util::rholang::system_deploy_user_error::{
    SystemDeployPlatformFailure, SystemDeployUserError,
};
use crate::rust::util::rholang::tools::Tools;

/// Process-wide ephemeral identity to sign exploratory deploys.
/// The key pair is generated randomly once per node process, so values derived
/// from it — including the signature, and therefore `rho:rchain:deployId` — are
/// stable within a process but not across restarts or between nodes.
static EXPLORATORY_KEY_PAIR: OnceLock<(PrivateKey, PublicKey)> = OnceLock::new();

// Changed by DR-134 (DR-71): the exploratory dry run signs with this key when
// the request names no deployer.
// fn exploratory_key_pair() -> &'static (PrivateKey, PublicKey) {
pub(crate) fn exploratory_key_pair() -> &'static (PrivateKey, PublicKey) {
    EXPLORATORY_KEY_PAIR.get_or_init(|| Secp256k1.new_key_pair())
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; ruling 1):
// `offered_candidate_rejection`, the candidate rejection of the branch's offered batch
// (offered_batch.rs). The v6 gate decides each envelope. Restore:
// git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '103,133p'

/// The parameters validity rules fork on, as genesis baked them into PoS.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsensusParameters {
    pub max_parent_depth: i32,
    pub deploy_lifespan: i64,
    pub min_phlo_price: TokenAmount,
    pub epoch_length: i32,
    pub max_phlo_limit: i64,
}

pub struct RuntimeOps {
    native_fs_scope: Option<super::wal_deploy_scope::WalDeployScope>,
    pub runtime: RhoRuntimeImpl,
    pub close_phlo: Option<std::sync::Arc<parking_lot::Mutex<Option<u64>>>>,
    pub trace_close_failure: bool,
    pub run_limit: Option<i64>,
    // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 17; step 5): the close
    // meter of a protocol-6 block, which runs the close in the owner-only mode of the branch meter
    // (S7, S7b).
    pub close_meter: Option<crate::rust::v6::meter::CloseMeter>,
}

pub const CLOSE_FAILED_PREFIX: &str = "close failed: ";

pub fn close_failure_message(failure: &SystemDeployPlatformFailure) -> String {
    format!("{CLOSE_FAILED_PREFIX}{failure}")
}

impl RuntimeOps {
    pub fn new(runtime: RhoRuntimeImpl) -> Self {
        Self {
            native_fs_scope: None,
            runtime,
            close_phlo: None,
            trace_close_failure: false,
            run_limit: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 17; step 5).
            close_meter: None,
        }
    }

    pub(crate) fn begin_native_fs_scope(&mut self, identity: &[u8; 32]) {
        self.finish_native_fs_scope(false);
        let handles = self.runtime.fs_handles.clone();
        self.native_fs_scope = Some(
            super::wal_deploy_scope::WalDeployScope::new_with_lock_sweep(
                handles.wal.clone(),
                handles.lock_registry.clone(),
                identity,
                identity.to_vec(),
                handles,
            ),
        );
    }

    pub(crate) fn finish_native_fs_scope(&mut self, committed: bool) {
        if let Some(mut scope) = self.native_fs_scope.take() {
            if committed {
                scope.commit();
            }
        }
    }

    pub(crate) async fn evaluate_native_envelope(
        &mut self,
        envelope: &DeployEnvelope,
        config: NativeRuntimeConfig,
    ) -> Result<EvaluateResult, CasperError> {
        let DeployEnvelopeRef::OfferedFunded(signed) = envelope.view() else {
            return Err(CasperError::RuntimeError(
                "native funded execution requires an offered envelope".to_string(),
            ));
        };
        let identity: [u8; 32] = envelope.identity().as_bytes().try_into().map_err(|_| {
            CasperError::RuntimeError("offered envelope identity is not Blake2b-256".to_string())
        })?;
        self.runtime
            .set_deploy_data(SystemProcessDeployData::from_envelope(envelope))
            .await;
        self.runtime.cost.set_unmetered(false);
        self.runtime
            .cost
            .set_deploy_id_funded(identity, accounting::funding_sig(signed))
            .map_err(|error| CasperError::RuntimeError(error.to_string()))?;
        self.begin_native_fs_scope(&identity);
        self.runtime
            .evaluate_with_native_phlo(
                &envelope.body().term,
                models::rust::normalizer_env::normalizer_env_from_envelope(envelope)
                    .map_err(|error| CasperError::RuntimeError(error.to_string()))?,
                Tools::user_envelope_rng(envelope),
                None,
                config,
            )
            .await
            .map_err(CasperError::InterpreterError)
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
    pub fn disable(reducer: &rholang::rust::interpreter::reduce::ReducerCore) -> Self {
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

/// Diagnostic label for a system deploy (closeBlock / slash). Called lazily
/// inside tracing field evaluation, so it costs nothing unless the event is
/// enabled. Changed by DR-134 (DR-66 item 5): the precharge and refund deploys
/// of the legacy meter are deleted.
fn system_deploy_kind<S: SystemDeployTrait>(sd: &S) -> &'static str {
    let any = sd.as_any();
    if any.downcast_ref::<CloseBlockDeploy>().is_some() {
        "closeBlock"
    } else if any.downcast_ref::<SlashDeploy>().is_some() {
        "slash"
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
        // Changed by DR-134 (DR-66 item 5): the play budget bounded only the
        // body-only play loop, which no longer exists.
        // play_budget: Option<std::time::Duration>,
        _play_budget: Option<std::time::Duration>,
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
        // Added by DR-134 (DR-66 item 5): a body-only user deploy is historical
        // execution and returns the compatibility error before any state reset.
        if !terms.is_empty() {
            return Err(
                crate::rust::util::rholang::costacc::offered_only::body_only_deploys_unsupported(),
            );
        }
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

        // Changed by DR-134 (DR-66 item 5).
        // let (start_hash, processed_deploys) = self
        //     .play_deploys_for_state(start_hash, terms, play_budget)
        //     .await?;
        let (start_hash, processed_deploys) =
            self.play_deploys_for_state(start_hash, terms).await?;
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

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; keystone
    // ruling): `compute_state_envelopes`, whose one caller was the offered play of
    // `RuntimeManager::compute_state_with_bonds_envelopes`. Offered envelopes execute in the v6
    // executor. Restore:
    // git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '423,505p'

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
    // Changed by DR-134 (DR-66 item 5): no body-only user deploy plays, so the
    // play budget and the escrow play of the legacy meter are gone.
    // pub async fn play_deploys_for_state(
    //     &mut self,
    //     start_hash: &StateHash,
    //     terms: Vec<Signed<DeployData>>,
    //     play_budget: Option<std::time::Duration>,
    // ) -> Result<(StateHash, Vec<(ProcessedDeploy, NumberChannelsEndVal)>), CasperError> {
    pub async fn play_deploys_for_state(
        &mut self,
        start_hash: &StateHash,
        terms: Vec<Signed<DeployData>>,
    ) -> Result<(StateHash, Vec<(ProcessedDeploy, NumberChannelsEndVal)>), CasperError> {
        // Using tracing events for async - Span[F].withMarks("play-deploys") from Scala
        tracing::info!(target: "f1r3fly.casper.play_deploys", "play-deploys-started");
        if !terms.is_empty() {
            return Err(
                crate::rust::util::rholang::costacc::offered_only::body_only_deploys_unsupported(),
            );
        }
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "start", rss_kb);
        }
        self.runtime
            .reset(&Blake2b256Hash::from_bytes_prost(start_hash))
            .await?;
        if let Some(rss_kb) = crate::rust::util::rholang::mem_profiler::read_vm_rss_kb() {
            tracing::debug!(target: "f1r3fly.casper.mem_profile", step = "after_reset", rss_kb);
        }

        let res = Vec::new();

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

    // The dev merge of 2026-11-18 (DR-138) keeps the legacy deploy evaluation
    // deleted (DR-134, class d). dev added `validate_amounts` to it; the offered
    // decode refuses a REV ceiling above 2^256-1 (DR-138 item 22, D8), which
    // covers that check. It cited the retired `offered_phlo_price` bound.
    pub async fn process_deploy(
        &mut self,
        deploy: Signed<DeployData>,
    ) -> Result<(ProcessedDeploy, HashMap<Par, MergeType>), CasperError> {
        let mut wal_scope =
            crate::rust::rholang::wal_deploy_scope::WalDeployScope::new_with_lock_sweep(
                self.runtime.fs_handles.wal.clone(),
                self.runtime.fs_handles.lock_registry.clone(),
                &deploy.sig,
                deploy.sig.to_vec(),
                self.runtime.fs_handles.clone(),
            );

        let fallback = self.runtime.create_soft_checkpoint().await;

        // Evaluate deploy
        let mut eval_result = self.evaluate_trusted_install(&deploy).await?;
        self.reject_bitmask_clears(&fallback, &mut eval_result)
            .await;

        let deploy_log = self.runtime.take_event_log().await;

        let eval_succeeded = eval_result.errors.is_empty();
        let deploy_sig = deploy.sig.clone();

        let deploy_result = ProcessedDeploy {
            deploy,
            cost: Cost::to_proto(eval_result.cost),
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

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1):
    // `get_number_channels_data_metered`, whose one caller was offered_block.rs. Restore:
    // git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '717,785p'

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

    pub(crate) async fn reject_replayed_bitmask_clears(
        history: &rholang::rust::interpreter::rho_runtime::RhoHistoryRepository,
        replay: &rholang::rust::interpreter::rho_runtime::NativeReplayEnvironment,
        eval_result: &mut EvaluateResult,
    ) -> Result<(), CasperError> {
        if !eval_result.errors.is_empty() {
            return Ok(());
        }
        let mut channels: Vec<_> = eval_result
            .mergeable
            .iter()
            .filter(|(_, merge_type)| **merge_type == MergeType::BitmaskOr)
            .map(|(channel, _)| (stable_hash_provider::hash(channel), channel))
            .collect();
        channels.sort_by(|a, b| a.0.cmp(&b.0));
        let mut cleared_channels = Vec::new();
        for (hash, channel) in channels {
            let data = history
                .get_current_history_reader_native()
                .get_data(&hash)
                .map_err(|error| CasperError::RuntimeError(error.to_string()))?;
            let Some(before) = Self::bitmask_value(&data) else {
                continue;
            };
            let after = Self::bitmask_value(
                &replay
                    .get_data(channel)
                    .await
                    .map_err(InterpreterError::from)?,
            )
            .unwrap_or(0);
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
        Ok(())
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
                } else if let Some(CloseBlockDeploy { .. }) =
                    system_deploy.as_any().downcast_ref::<CloseBlockDeploy>()
                {
                    Ok(SystemDeployResult::play_succeeded(
                        final_state_hash,
                        event_log,
                        SystemDeployData::create_close(),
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
        // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G1): the commented
        // reset of Greg's comm ledger, which is not adopted. Restore:
        // sed -n '1016,1018p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__rholang__runtime.rs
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
            None => {
                // INSTRUMENT (temporary): dump the leftover replay COMMs — names
                // the consume the closeBlock stalled on at replay.
                if self.runtime.is_replay().await {
                    if let Err(e) = self.runtime.check_replay_data().await {
                        tracing::error!(target: "f1r3fly.casper.replay_block", kind = system_deploy_kind(system_deploy), "system-deploy ConsumeFailed replay stall (THIS is the deploy that returned None): {}", e);
                    }
                }
                Err(CasperError::SystemRuntimeError(
                    SystemDeployPlatformFailure::ConsumeFailed,
                ))
            }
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

        // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G1): the commented
        // reads of Greg's comm ledger and his recorded work charge in the close, which are not
        // adopted; the close observation window (S7) and the owner-only run (S7b) take their place.
        // Restore:
        // sed -n '1084,1096p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__rholang__runtime.rs
        Ok((r, eval_result))
    }

    // The dev merge of 2026-11-18 (DR-138) keeps the legacy exploratory deploy
    // deleted (DR-134, class d). dev added a `parameters` argument and the
    // valid-after-block name seed to it; the offered dry run
    // (`RuntimeManager::play_exploratory_dry_run`) takes the parameters instead.

    // Retired by the ca-canary merge of 2026-11-28 (D.4, approval A4 row G1): the commented
    // `record_close_phlo` and `charge_recorded_work`, Greg's measure and charge of the work of the
    // close, which are not adopted. Restore:
    // sed -n '1105,1151p' ~/.claude/plans/ca-merge-d4-pre-apply/casper__src__rust__rholang__runtime.rs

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

    // The dev merge of 2026-11-18 (DR-138) keeps the legacy `capture_results`
    // family deleted (DR-134, class d). dev changed only its name RNG, to
    // `Tools::deploy_name_rng`; the offered names derive from `name_seed`.
    /// Added by DR-134 (DR-66 item 4, scope map): genesis play and replay run in
    /// the trusted install scope. It is unmetered, carries the Unit signature,
    /// and records cost 0. P1 fixes the free signature s0 for system-level
    /// contracts (`cost-accounted-rho.tex:1636-1663`) and calls the bootstrap
    /// free infrastructure (`:3366-3373`); P2 installs apparatus at zero charge
    /// (`continued-gslt-cost-v2.tex:1098-1106`). The scope keeps the COMM
    /// accounting scope of the interpreter, so stored seals do not change.
    pub async fn evaluate_trusted_install(
        &mut self,
        deploy: &Signed<DeployData>,
    ) -> Result<EvaluateResult, CasperError> {
        let deploy_data = SystemProcessDeployData::from_deploy(deploy);
        self.runtime.set_deploy_data(deploy_data).await;
        self.runtime.cost.set_system_payer();
        let _trusted_install_scope = self.runtime.cost.enter_unmetered_scope();
        self.runtime
            .evaluate(
                &deploy.data.term,
                Cost::unsafe_max(),
                normalizer_env_from_deploy(deploy)
                    .map_err(|error| CasperError::RuntimeError(error.to_string()))?,
                Tools::deploy_name_rng(deploy),
            )
            .await
            .map_err(CasperError::InterpreterError)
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
        // I3/DR-101: a system deploy pays as system authority, never as the
        // payer of a deployment that this runtime evaluated earlier.
        self.runtime.cost.set_system_payer();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 16; step 5): with a
        // close meter, the close of a protocol-6 block runs metered in the owner-only mode of the
        // branch meter, for the Unit signature that `set_system_payer` sets, with a binding that
        // has no client lane, so that only the work that no owner pays counts (S7, S7b; S5-R
        // contract of rows 3 and 14). The phlo of its observation window is the close's phlo.
        // The close binding reads the funded bit of an unlisted compound vault at the block's
        // pre-state, and a failed read is checked first after the evaluation (S3-U).
        // Every other system deploy evaluates as before. The replaced lines were
        // `let result = self` and `.runtime`, followed by the evaluation below.
        let close = match system_deploy.as_any().downcast_ref::<CloseBlockDeploy>() {
            Some(_) => self.close_meter.clone(),
            None => None,
        };
        let result = match close {
            Some(meter) => {
                let (config, binding) = meter.config()?;
                self.runtime.cost.set_unmetered(false);
                let evaluated = self
                    .runtime
                    .evaluate_with_native_phlo(S::source(), env, rand, None, config)
                    .await;
                // Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5, part 3c;
                // request R-10): the firings that finished in the close, also when it fails, for
                // block tag 22.
                meter.keep_firings(
                    self.runtime
                        .cost
                        .take_close_firings()
                        .into_iter()
                        .map(|firing| crate::rust::v6::meter::FiringUsage {
                            firing_id: firing.firing_id,
                            payer: firing.payer,
                            bound: firing.bound,
                            charged: firing.charged,
                            exhausted: firing.exhausted,
                        })
                        .collect(),
                )?;
                crate::rust::v6::meter::check_pre_state_funding(&binding)?;
                let result = evaluated?;
                let observation = self
                    .runtime
                    .cost
                    .end_close_observation()
                    .map_err(CasperError::InterpreterError)?;
                let phlo = meter.phlo(observation)?;
                if let Some(sink) = &self.close_phlo {
                    *sink.lock() = Some(phlo);
                }
                result
            }
            None => {
                self.runtime
                    .evaluate(
                        S::source(),
                        Cost::unsafe_max(),
                        env,
                        // TODO: Review this clone and whether to pass mut ref down into evaluate
                        rand,
                    )
                    .await?
            }
        };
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

    pub async fn get_data_datums(
        &self,
        channel: &Par,
    ) -> Vec<rspace_plus_plus::rspace::internal::Datum<ListParWithRandom>> {
        self.runtime.get_data(channel).await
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

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the protocol
    // chooses the query, never an empty answer (lane J design section 4.4, round 1 F2). On
    // protocol 6 the node reads PoSV6 `getEffectiveBonds` with the strict query and no fallback;
    // otherwise it reads `getBonds` with the lenient query, as dev does. It was:
    // pub async fn compute_bonds(&mut self, hash: &StateHash) -> Result<Vec<Bond>, CasperError> {
    //     let mut bonds_pars = self
    //         .play_exploratory_par(Self::bonds_query_par().clone(), hash)
    //         .await?;
    //     if bonds_pars.is_empty() {
    //         bonds_pars = self
    //             .play_exploratory_par(Self::self_bonds_query_par().clone(), hash)
    //             .await?;
    //     }
    pub async fn compute_bonds(
        &mut self,
        hash: &StateHash,
        protocol_v6: bool,
    ) -> Result<Vec<Bond>, CasperError> {
        let bonds_pars = match protocol_v6 {
            true => {
                self.play_exploratory_par_strict(Self::bonds_query_par().clone(), hash)
                    .await?
            }
            false => {
                self.play_exploratory_par(Self::self_bonds_query_par().clone(), hash)
                    .await?
            }
        };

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

    pub async fn get_genesis_resource_policy(
        &mut self,
        start_hash: &StateHash,
    ) -> Result<crate::rust::v6::resource_policy::ShardGenesisPolicy, CasperError> {
        self.find_genesis_resource_policy(start_hash)
            .await?
            .ok_or_else(|| {
                CasperError::RuntimeError(
                    "genesis must return exactly one resource policy".to_string(),
                )
            })
    }

    pub async fn find_genesis_resource_policy(
        &mut self,
        start_hash: &StateHash,
    ) -> Result<Option<crate::rust::v6::resource_policy::ShardGenesisPolicy>, CasperError> {
        static QUERY: OnceLock<Par> = OnceLock::new();
        let query = QUERY.get_or_init(|| {
            Compiler::source_to_adt(
                r#"new ret, lookup(`rho:registry:lookup`), channel in {
                    lookup!(`rho:system:tokenMetadata`, *channel) |
                    for (@(_, metadata) <- channel) { @metadata!("resourcePolicy", *ret) }
                }"#,
            )
            .expect("genesis resource policy query must compile")
        });
        let pars = self
            .play_exploratory_par_strict(query.clone(), start_hash)
            .await?;
        if pars.is_empty() {
            return Ok(None);
        }
        let [par] = pars.as_slice() else {
            return Err(CasperError::RuntimeError(
                "genesis must return exactly one resource policy".to_string(),
            ));
        };
        if par.exprs.len() != 1
            || *par
                != (Par {
                    exprs: par.exprs.clone(),
                    ..Par::default()
                })
        {
            return Err(CasperError::RuntimeError(
                "genesis resource policy must be a byte array".to_string(),
            ));
        }
        match par.exprs[0].expr_instance.as_ref() {
            // Changed by the ca-canary merge of 2026-11-25 (row F2(a)): the slot holds
            // the composite shard policy, Greg's caps and the branch's schedule. It was:
            // Some(ExprInstance::GByteArray(bytes)) => {
            //     models::rust::phlo_schedule::PhloGenesisPolicy::decode(bytes)
            //         .map(Some)
            //         .map_err(|error| CasperError::RuntimeError(error.to_string()))
            // }
            Some(ExprInstance::GByteArray(bytes)) => {
                crate::rust::v6::resource_policy::ShardGenesisPolicy::decode(bytes)
                    .map(Some)
                    .map_err(CasperError::RuntimeError)
            }
            _ => Err(CasperError::RuntimeError(
                "genesis resource policy must be a byte array".to_string(),
            )),
        }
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
        let int_at = |tuple: &models::rhoapi::ETuple, i: usize| -> Option<i64> {
            match tuple.ps.get(i)?.exprs.first()?.expr_instance.as_ref()? {
                ExprInstance::GInt(v) => Some(*v),
                _ => None,
            }
        };

        match pars[0].exprs.first().and_then(|e| e.expr_instance.as_ref()) {
            Some(ExprInstance::ETupleBody(tuple)) if tuple.ps.len() == 5 => {
                let mpd = int_at(tuple, 0).ok_or_else(|| bad("non-integer maxParentDepth"))?;
                let lifespan = int_at(tuple, 1).ok_or_else(|| bad("non-integer deployLifespan"))?;
                let min_phlo = match tuple.ps[2]
                    .exprs
                    .first()
                    .and_then(|expr| expr.expr_instance.as_ref())
                {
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
                Ok(Some(ConsensusParameters {
                    max_parent_depth: mpd as i32,
                    deploy_lifespan: lifespan,
                    min_phlo_price: min_phlo,
                    epoch_length: epoch_length as i32,
                    max_phlo_limit,
                }))
            }
            other => Err(bad(&format!("expected a 5-tuple, got {other:?}"))),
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

    async fn native_execution_fixture() -> (RuntimeOps, DeployEnvelope, NativeRuntimeConfig) {
        use std::sync::Arc;

        use models::rust::cost_protocol_limits::offered_funded_v6_limits;
        use models::rust::phlo_schedule::PhloGenesisPolicy;
        use rholang::rust::interpreter::accounting::native_phlo_rules::{
            NativeBoundSource, NativePhloExecutionContract,
        };
        use rholang::rust::interpreter::accounting::phlo_controls::{
            check_phlo_controls, PhloScheduleBinding, SignedPhloControls,
        };
        use rholang::rust::interpreter::external_services::ExternalServices;
        use rholang::rust::interpreter::matcher::r#match::Matcher;
        use rholang::rust::interpreter::rho_runtime::create_runtime_from_kv_store;
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
        use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
        use shared::rust::u256::U256;

        // Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
        // fixture offer is the exact offer of the node CLI, because the owner-direct offer retires.
        // It was:
        // git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '1991,1993p'
        use crate::rust::util::comm::deploy_runtime::DeployRuntime;
        use crate::rust::util::rholang::costacc::owner_offer::default_resource_schedule;
        use crate::rust::util::rholang::costacc::production_limits::offered_funded_v6_trace_limits;

        let limit = 100_000;
        let mut descriptor = default_resource_schedule("root");
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 token
        // amount. It was:
        // descriptor.actual_price = 1;
        descriptor.actual_price = U256::ONE;
        // Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
        // exact offer of the node CLI. The line was `let proto = owner_direct_offer(`.
        let proto = DeployRuntime::offer(
            &PrivateKey::from_bytes(&[2; 32]),
            rejection_envelope().body().clone(),
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offer signs the U256
            // price 1. It was:
            // limit,
            // 1,
            // &descriptor,
            limit,
            U256::ONE,
            &descriptor,
        )
        .unwrap();
        let envelope =
            DeployEnvelope::from_proto(proto, offered_funded_v6_limits().envelope).unwrap();
        let binding = PhloScheduleBinding::new(&descriptor, PhloGenesisPolicy::LIMITS).unwrap();
        let selected = binding.schedule();
        let schedules = [selected];
        let controls = check_phlo_controls(
            selected.environment,
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minimum, the machine
            // maximum and the ceilings are U256 token amounts. It was:
            // 1,
            // u64::MAX,
            // SignedPhloControls {
            //     limit,
            //     price_ceiling: 1,
            //     required_owner_ceilings: &[1],
            U256::ONE,
            U256::MAX,
            SignedPhloControls {
                limit,
                price_ceiling: U256::ONE,
                required_owner_ceilings: &[U256::ONE],
                permitted_schedules: &schedules,
            },
            selected,
            limit,
        )
        .unwrap();
        let contract =
            NativePhloExecutionContract::new(controls, &binding, NativeBoundSource::SignedLimit)
                .unwrap();
        let config = NativeRuntimeConfig::new(contract, offered_funded_v6_trace_limits());
        let stores = InMemoryStoreManager::new().r_space_stores().await.unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, P2-03): the fixture is a
        // protocol-6 runtime, which registers `rho:rev:wallet`. The line was `&mut Vec::new(),`.
        let runtime = RuntimeOps::new(
            create_runtime_from_kv_store(
                stores,
                Arc::new(HashMap::new()),
                false,
                &mut vec![
                    rholang::rust::interpreter::accounting::rev_stack::native::rev_wallet_definition(
                    ),
                ],
                Arc::new(Box::new(Matcher)),
                ExternalServices::noop(),
            )
            .await
            .unwrap(),
        );
        (runtime, envelope, config)
    }

    #[tokio::test]
    async fn native_execution_enters_fs_scope_until_settlement() {
        let (mut runtime, envelope, config) = native_execution_fixture().await;
        let handles = runtime.runtime.fs_handles.clone();
        let result = runtime
            .evaluate_native_envelope(&envelope, config)
            .await
            .unwrap();
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert_ne!(handles.current_deploy_scope(), [0; 32]);
        assert_eq!(handles.current_deploy_sig(), envelope.identity().as_bytes(),);
        drop(runtime);
        assert_eq!(handles.current_deploy_scope(), [0; 32]);
        assert!(handles.current_deploy_sig().is_empty());
    }

    #[tokio::test]
    async fn native_fs_scope_retains_only_committed_attempt_entries() {
        use rholang::rust::interpreter::io::wal::{WalEntry, WalOp, WalOutcome};

        let entry = WalEntry {
            op: WalOp::Exists,
            path: "/tmp/native-scope".into(),
            extra_path: None,
            offset: None,
            length: None,
            payload_ref: None,
            mode_bits: None,
            owner: None,
            group: None,
            outcome: WalOutcome::Success,
        };
        for outcome in 0..4 {
            let (mut runtime, envelope, config) = native_execution_fixture().await;
            let handles = runtime.runtime.fs_handles.clone();
            handles.wal.append(entry.clone()).unwrap();
            let result = runtime
                .evaluate_native_envelope(&envelope, config)
                .await
                .unwrap();
            assert!(result.errors.is_empty(), "{:?}", result.errors);
            let scope = handles.current_deploy_scope();
            handles.wal.append(entry.clone()).unwrap();
            assert_eq!(handles.wal.len(), 2);
            match outcome {
                0 => runtime.finish_native_fs_scope(true),
                1 => runtime.finish_native_fs_scope(false),
                2 => {
                    runtime
                        .begin_native_fs_scope(&envelope.identity().as_bytes().try_into().unwrap());
                    assert_ne!(handles.current_deploy_scope(), scope);
                    assert_eq!(handles.wal.len(), 1);
                    handles.wal.append(entry.clone()).unwrap();
                }
                _ => {}
            }
            drop(runtime);
            assert_eq!(handles.wal.len(), if outcome == 0 { 2 } else { 1 });
            assert_eq!(handles.current_deploy_scope(), [0; 32]);
            assert!(handles.current_deploy_sig().is_empty());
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

    fn rejection_envelope() -> DeployEnvelope {
        use crypto::rust::signatures::signed::Cosigned;
        use models::rust::cost_deploy_data::DeployData as CostDeployData;

        DeployEnvelope::from_body_envelope(
            Cosigned::create_single_envelope(
                CostDeployData {
                    parameters: Vec::new(),
                    term: "Nil".to_string(),
                    language: "rholang".to_string(),
                    time_stamp: 1,
                    valid_after_block_number: 0,
                    shard_id: "root".to_string(),
                    expiration_timestamp: None,
                    authority_presentations: Vec::new(),
                },
                Box::new(Secp256k1),
                PrivateKey::from_bytes(&[2; 32]),
            )
            .expect("body envelope signs"),
        )
        .expect("body envelope builds")
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
    // decision F5): the test
    // `candidate_failures_become_typed_rejections_and_infrastructure_passes_through` of
    // `offered_candidate_rejection`, which retires with the branch's offered batch, and its helper
    // `classified_error`. Restore:
    // git show 14b867d52:casper/src/rust/rholang/runtime.rs | sed -n '2188,2289p'
}
