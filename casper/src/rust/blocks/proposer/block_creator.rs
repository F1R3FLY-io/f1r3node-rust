// References below to `formal/{rocq,tlaplus,sage}/slashing/`,
// `FINDINGS.md`, `slashing-search-horizon.{md,sh}`, `slashing-traceability.md`,
// `docs/casper/theory/slashing/methodology/`, and `.mutants.toml` point at
// audit-corpus artifacts preserved on the `analysis/slashing` branch.
//
// See casper/src/main/scala/coop/rchain/casper/blocks/proposer/BlockCreator.scala

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

use block_storage::rust::deploy::key_value_deploy_storage::{
    EnvelopeRejection, KeyValueDeployStorage, KeyValueRejectedDeployBuffer, PendingDeployCandidate,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer;
#[cfg(test)]
use models::rust::casper::protocol::casper_message::ProcessedDeploy;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, Bond, DeployData, F1r3flyState, Header, Justification,
    ProcessedSystemDeploy, ProcessedUserDeploy, RejectedDeploy,
};
use models::rust::cost_protocol_limits::OfferedFundedProtocolLimits;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeFormat};
use models::rust::deploy_seed::deploy_name_seed;
use models::rust::validator::Validator;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use prost::Message;
use rholang::rust::interpreter::system_processes::BlockData;
use shared::rust::blocking::in_blocking;
use shared::rust::shared::f1r3fly_event::DeployAdmission;
use tracing;

use crate::rust::blocks::proposer::propose_result::BlockCreatorResult;
use crate::rust::casper::CasperSnapshot;
use crate::rust::errors::CasperError;
use crate::rust::finality::block_facts::{held_block_facts, BlockFacts};
use crate::rust::finality::floor_context::{FloorContext, RetryGateBasis};
use crate::rust::slashing_authorization::{authorized_slash_candidates, checked_next_seq};
use crate::rust::util::rholang::costacc::close_block_deploy::CloseBlockDeploy;
use crate::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
use crate::rust::util::rholang::costacc::slash_deploy::SlashDeploy;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
use crate::rust::util::rholang::system_deploy_user_error::SystemDeployPlatformFailure;
use crate::rust::util::rholang::{interpreter_util, system_deploy_util};
use crate::rust::util::{construct_deploy, proto_util};
use crate::rust::validator_identity::ValidatorIdentity;

/*
 * Overview of createBlock
 *
 *  1. Rank each of the block cs's latest messages (blocks) via the LMD GHOST estimator.
 *  2. Let each latest message have a score of 2^(-i) where i is the index of that latest message in the ranking.
 *     Take a subset S of the latest messages such that the sum of scores is the greatest and
 *     none of the blocks in S conflicts with each other. S will become the parents of the
 *     about-to-be-created block.
 *  3. Extract all valid deploys that aren't already in all ancestors of S (the parents).
 *  4. Create a new block that contains the deploys from the previous step.
 */
pub struct PreparedUserDeploys {
    pub deploys: HashSet<Signed<DeployData>>,
    pub selected_candidates: Vec<PendingDeployCandidate>,
    // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). An offered
    // proposal no longer falls back to legacy body-only deploys.
    // pub offered_legacy_fallback: Vec<PendingDeployCandidate>,
    pub offered_alternates: Vec<DeployEnvelope>,
    pub effective_cap: usize,
    pub cap_hit: bool,
    pub selected_retry_count: usize,
    pub selected_ordinary_count: usize,
    pub selected_in_scope_recovery_count: usize,
    pub selected_in_scope_recovery_sigs: HashSet<Bytes>,
    pub already_in_scope_count: usize,
    pub selected_user_deploy_bytes: usize,
    pub deferred_user_deploy_bytes: usize,
    pub byte_cap_hit: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DeployAdmissionPolicy {
    allow_ordinary: bool,
    ordinary_cap: usize,
    allow_in_scope_recovery: bool,
    in_scope_recovery_cap: usize,
    reserve_tail: bool,
    fallback: bool,
    backpressure: bool,
    ordinary_cap_source: OrdinaryCapSource,
    in_scope_recovery_cap_source: OrdinaryCapSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct BranchDeployInfo {
    block_hash: BlockHash,
    sender: Validator,
    block_number: i64,
    timestamp: i64,
    deploy_sig_count: usize,
    new_sig_count: usize,
    recycled_sig_count: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct DeployInclusionProgress {
    leader: Option<Validator>,
    latest_deploy: Option<BranchDeployInfo>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FreshLocalDeployStats {
    count: usize,
    oldest_age_millis: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct InScopeLocalDeployStats {
    count: usize,
    oldest_age_millis: i64,
    stranded_count: usize,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct DeployInclusionStaleness {
    stale: bool,
    block_or_time_stale: bool,
    signature_stale: bool,
    missing_deploy_metadata: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum OrdinaryCapSource {
    Normal,
    #[default]
    Base,
    Backlog,
    SoftBacklog,
    SoftStalled,
    Stale,
    Hard,
}

impl OrdinaryCapSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Base => "base",
            Self::Backlog => "backlog",
            Self::SoftBacklog => "soft-backlog",
            Self::SoftStalled => "soft-stalled",
            Self::Stale => "stale",
            Self::Hard => "hard",
        }
    }

    fn code(self) -> f64 {
        match self {
            Self::Normal => 0.0,
            Self::Base => 1.0,
            Self::Backlog => 2.0,
            Self::SoftBacklog => 3.0,
            Self::SoftStalled => 4.0,
            Self::Stale => 5.0,
            Self::Hard => 6.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FreshAdmissionFallback {
    allowed: bool,
    cap: usize,
    backpressure: bool,
    source: OrdinaryCapSource,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct DeploySelection {
    deploys: HashSet<Signed<DeployData>>,
    strategy: &'static str,
    selected_bytes: usize,
    deferred_bytes: usize,
    count_capped: bool,
    byte_capped: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct FinalityLagStats {
    dag_tip: i64,
    last_finalized_block: i64,
    lag: i64,
    stalled: bool,
}

/// C15 / Smell-2: was previously a zero-arg `fn -> bool` returning a
/// hard-coded `true`. Promoted to a `const` so its always-on nature
/// is explicit and the value is folded at compile time. Kept as a
/// named constant (rather than inlined `true`) because it is a
/// feature-flag posture that may yet be moved into `CasperShardConf`
/// for per-shard control — when that happens the rename target is
/// already in place.
const DEPLOY_SELECTION_RESERVE_TAIL_ENABLED: bool = true;
const USER_DEPLOY_BYTE_PROPOSAL_BUDGET: usize = 2 * 1024 * 1024;
const USER_DEPLOY_BACKPRESSURE_BYTE_PROPOSAL_BUDGET: usize = 512 * 1024;
const RETRY_DEPLOY_REPROPOSAL_CAP: usize = 32;
const RETRY_FRONTIER_DEFERRAL_LEASE_BLOCKS: i64 = 3;
const NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP: usize = 8;
const NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP: usize = 4;
const NON_LEADER_FALLBACK_MEDIUM_ORDINARY_DEPLOY_CAP: usize = 16;
const NON_LEADER_FALLBACK_MAX_ORDINARY_DEPLOY_CAP: usize = 32;
const SOFT_BACKPRESSURE_MAX_ORDINARY_DEPLOY_CAP: usize = 16;
const DEPLOY_INCLUSION_LEASE_BLOCKS: i64 = 3;
const DEPLOY_INCLUSION_LEASE_MILLIS: i64 = 30_000;
const FRESH_DEPLOY_MAX_ADMISSION_DELAY_MILLIS: i64 = 60_000;
const FRESH_DEPLOY_ESCALATED_ADMISSION_DELAY_MILLIS: i64 = 120_000;
const FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS: i64 = 300_000;
/// Public so startup validation can order the width cap against the hard tier.
pub const FINALITY_LAG_SOFT_BACKPRESSURE_BLOCKS: i64 = 4;
pub const FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS: i64 = 8;
const _: () =
    assert!(FINALITY_LAG_SOFT_BACKPRESSURE_BLOCKS < FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS);
const FINALITY_STALL_PROPOSALS: u32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FinalityProgress {
    last_finalized_block: Option<i64>,
    unadvanced_proposals: u32,
}

impl FinalityProgress {
    pub fn observe(&mut self, last_finalized_block: i64) -> bool {
        match self.last_finalized_block {
            Some(previous) if last_finalized_block <= previous => {
                self.unadvanced_proposals = self.unadvanced_proposals.saturating_add(1);
            }
            _ => {
                self.last_finalized_block = Some(last_finalized_block);
                self.unadvanced_proposals = 0;
            }
        }
        self.unadvanced_proposals >= FINALITY_STALL_PROPOSALS
    }
}

/// C15 / Smell-4: extract the deploy-signature pretty-print prefix
/// used in operator-facing log messages. Previously inlined as
/// `deploy_sig_prefix(&d.sig)` at four
/// sites in `log_deploy_pool_filtering`.
fn deploy_sig_prefix(sig: &Bytes) -> String { hex::encode(&sig[..std::cmp::min(8, sig.len())]) }

fn retry_frontier_deferral_lease_expired(next_block: i64, rejection_height: i64) -> bool {
    next_block.saturating_sub(rejection_height) > RETRY_FRONTIER_DEFERRAL_LEASE_BLOCKS
}

/// The disposition-walk start validation uses for a block carrying these
/// retries. A retry older than the tip window has its records below it.
fn retry_walk_start(
    tip_start: i64,
    ctx: &FloorContext,
    deploy_lifespan: i64,
    valid_afters: impl Iterator<Item = i64>,
) -> Result<i64, CasperError> {
    match valid_afters.min() {
        Some(oldest) => Ok(models::rust::deploy_window::repeat_scan_start(
            tip_start,
            ctx.floor.block_number,
            deploy_lifespan,
            oldest,
        )?),
        None => Ok(tip_start),
    }
}

/// One line per deferred retry with the gate's basis — a recurring deferral
/// for one sig is the starvation tripwire, and the basis says which of the
/// gate's closed conditions is holding it.
fn trace_retry_gate_deferral(sig: &Bytes, basis: &RetryGateBasis, ctx: &FloorContext) {
    let (basis_name, record_block) = match basis {
        RetryGateBasis::Open => return,
        RetryGateBasis::NoDisposition => ("no-disposition", String::new()),
        RetryGateBasis::NoKeptRejection => ("no-kept-rejection", String::new()),
        RetryGateBasis::RecordAboveFloor(block) => (
            "record-above-floor",
            hex::encode(&block[..std::cmp::min(8, block.len())]),
        ),
    };
    tracing::debug!(
        target: "f1r3fly.casper.recovery",
        sig = %deploy_sig_prefix(sig),
        basis = basis_name,
        record_block = %record_block,
        floor_number = ctx.floor.block_number,
        "retry deferred by the gate"
    );
}

fn ordered_user_deploys(deploys: &HashSet<Signed<DeployData>>) -> Vec<Signed<DeployData>> {
    let mut ordered: Vec<Signed<DeployData>> = deploys.iter().cloned().collect();
    ordered.sort_by(|a, b| {
        a.data
            .valid_after_block_number
            .cmp(&b.data.valid_after_block_number)
            .then_with(|| a.data.time_stamp.cmp(&b.data.time_stamp))
            .then_with(|| a.sig.cmp(&b.sig))
    });
    ordered
}

fn candidate_identity(candidate: &PendingDeployCandidate) -> Bytes {
    match candidate {
        PendingDeployCandidate::Legacy(deploy) => deploy.sig.clone(),
        PendingDeployCandidate::Envelope(envelope) => {
            envelope.identity().as_bytes().to_vec().into()
        }
    }
}

fn candidate_valid_after(candidate: &PendingDeployCandidate) -> i64 {
    match candidate {
        PendingDeployCandidate::Legacy(deploy) => deploy.data.valid_after_block_number,
        PendingDeployCandidate::Envelope(envelope) => envelope.body().valid_after_block_number,
    }
}

fn candidate_timestamp(candidate: &PendingDeployCandidate) -> i64 {
    match candidate {
        PendingDeployCandidate::Legacy(deploy) => deploy.data.time_stamp,
        PendingDeployCandidate::Envelope(envelope) => envelope.body().time_stamp,
    }
}

#[derive(Debug, PartialEq, Eq)]
enum OfferedAttempt<T> {
    Candidate(T),
    NoUserDeploys,
    NoNewDeploys,
}

fn next_offered_attempt<T>(
    alternates: &mut impl Iterator<Item = T>,
    other_work: bool,
) -> OfferedAttempt<T> {
    match alternates.next() {
        Some(candidate) => OfferedAttempt::Candidate(candidate),
        None if other_work => OfferedAttempt::NoUserDeploys,
        None => OfferedAttempt::NoNewDeploys,
    }
}

fn ordered_user_candidates(
    mut candidates: Vec<PendingDeployCandidate>,
) -> Vec<PendingDeployCandidate> {
    candidates.sort_by(|left, right| {
        candidate_valid_after(left)
            .cmp(&candidate_valid_after(right))
            .then_with(|| candidate_timestamp(left).cmp(&candidate_timestamp(right)))
            .then_with(|| candidate_identity(left).cmp(&candidate_identity(right)))
    });
    candidates
}

/// Ordinary admission accounting for one deploy preparation: a disabled
/// lane, and the ordinary candidates the selection left out.
pub(crate) fn record_ordinary_admission(
    lane_enabled: bool,
    ordinary_candidates: usize,
    selected_ordinary: usize,
) {
    use crate::rust::metrics_constants::{
        BLOCK_CREATOR_ORDINARY_DEPLOYS_DEFERRED_METRIC,
        BLOCK_CREATOR_ORDINARY_LANE_DISABLED_METRIC, CASPER_METRICS_SOURCE,
    };
    if !lane_enabled {
        metrics::counter!(BLOCK_CREATOR_ORDINARY_LANE_DISABLED_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(1);
    }
    let deferred = ordinary_candidates.saturating_sub(selected_ordinary);
    if deferred > 0 {
        metrics::counter!(BLOCK_CREATOR_ORDINARY_DEPLOYS_DEFERRED_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(deferred as u64);
    }
}

/// The age of each selected user deploy, from its own timestamp to the
/// creation time of the block. A timestamp in the future records zero.
pub(crate) fn record_selected_deploy_ages(
    time_stamps: impl IntoIterator<Item = i64>,
    current_time_millis: i64,
) {
    use crate::rust::metrics_constants::{CASPER_METRICS_SOURCE, DEPLOY_SELECTION_AGE_TIME_METRIC};
    let histogram =
        metrics::histogram!(DEPLOY_SELECTION_AGE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE);
    for time_stamp in time_stamps {
        let age_millis = current_time_millis.saturating_sub(time_stamp).max(0);
        histogram.record(age_millis as f64 / 1000.0);
    }
}

/// A block build that goes ahead with no user deploys.
pub(crate) fn record_empty_block_build() {
    metrics::counter!(
        crate::rust::metrics_constants::BLOCK_CREATOR_EMPTY_BLOCK_BUILT_METRIC,
        "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
    )
    .increment(1);
}

/// A proposal that stopped because the block would be empty.
pub(crate) fn record_empty_block_skip() {
    metrics::counter!(
        crate::rust::metrics_constants::BLOCK_CREATOR_EMPTY_BLOCK_SKIPPED_METRIC,
        "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
    )
    .increment(1);
}

#[cfg(test)]
fn select_recovered_deploys_for_block(
    deploys: &HashSet<Signed<DeployData>>,
    _block_number: i64,
    cap: usize,
) -> DeploySelection {
    select_deploys_for_block(deploys, cap, false, USER_DEPLOY_BYTE_PROPOSAL_BUDGET)
}

fn deploy_encoded_len(deploy: &Signed<DeployData>) -> usize {
    DeployData::to_proto_ref(deploy).encoded_len()
}

fn select_deploys_for_block(
    deploys: &HashSet<Signed<DeployData>>,
    cap: usize,
    reserve_tail: bool,
    byte_budget: usize,
) -> DeploySelection {
    // One proto encoding per deploy per selection call: sizes are computed
    // here and reused for both the total and the budget loop below.
    let sizes: HashMap<Bytes, usize> = deploys
        .iter()
        .map(|d| (d.sig.clone(), deploy_encoded_len(d)))
        .collect();
    let total_bytes: usize = sizes.values().sum();
    let ordered = ordered_user_deploys(deploys);
    if ordered.is_empty() || cap == 0 || byte_budget == 0 {
        return DeploySelection {
            deploys: HashSet::new(),
            strategy: "none",
            selected_bytes: 0,
            deferred_bytes: total_bytes,
            count_capped: cap == 0 && !ordered.is_empty(),
            byte_capped: byte_budget == 0 && !ordered.is_empty(),
        };
    }
    let count_capped = ordered.len() > cap;
    let (candidates, strategy): (Vec<Signed<DeployData>>, &'static str) = if ordered.len() <= cap {
        (ordered, "uncapped")
    } else if reserve_tail && DEPLOY_SELECTION_RESERVE_TAIL_ENABLED && cap > 1 {
        let oldest_take = cap.saturating_sub(1);
        let mut candidates: Vec<Signed<DeployData>> =
            ordered.iter().take(oldest_take).cloned().collect();
        candidates.extend(ordered.iter().last().cloned());
        (candidates, "oldest-plus-newest")
    } else {
        (ordered.into_iter().take(cap).collect(), "oldest-only")
    };
    let mut selected = HashSet::new();
    let mut selected_bytes = 0usize;
    let mut byte_capped = false;
    // Skip-and-continue is starvation-free, not just best-effort packing: a
    // budget-skipped deploy keeps its position in the (valid_after, timestamp,
    // sig) order while everything ahead of it gets selected, included, and
    // removed from storage — new deploys always sort behind it — so it
    // strictly advances to the front, where the `selected.is_empty()`
    // carve-out admits it alone even when it alone exceeds the budget.
    for deploy in candidates {
        let deploy_bytes = sizes.get(&deploy.sig).copied().unwrap_or_default();
        let next_bytes = selected_bytes.saturating_add(deploy_bytes);
        if next_bytes <= byte_budget || selected.is_empty() {
            selected_bytes = next_bytes;
            selected.insert(deploy);
        } else {
            byte_capped = true;
        }
    }
    if selected_bytes > byte_budget {
        byte_capped = true;
    }
    DeploySelection {
        deploys: selected,
        strategy,
        selected_bytes,
        deferred_bytes: total_bytes.saturating_sub(selected_bytes),
        count_capped,
        byte_capped,
    }
}

fn user_deploy_byte_budget(admission_policy: DeployAdmissionPolicy) -> usize {
    if admission_policy.backpressure {
        USER_DEPLOY_BACKPRESSURE_BYTE_PROPOSAL_BUDGET
    } else {
        USER_DEPLOY_BYTE_PROPOSAL_BUDGET
    }
}

fn normal_ordinary_deploy_cap(casper_snapshot: &CasperSnapshot) -> usize {
    casper_snapshot
        .on_chain_state
        .shard_conf
        .max_user_deploys_per_block as usize
}

fn is_retryable_single_value_batch_error(err: &CasperError) -> bool {
    match err {
        CasperError::RuntimeError(msg) => {
            (msg.contains("number channel")
                && msg.contains("holds")
                && msg.contains("IntegerAdd single-value invariant violated"))
                || msg.contains("Expected at most one value for number channel")
        }
        _ => false,
    }
}

fn next_single_value_retry_limit(current: usize) -> Option<usize> {
    if current > 1 {
        Some(std::cmp::max(1, current / 2))
    } else {
        None
    }
}

fn next_checkpoint_retry_limit(err: &CasperError, current: usize) -> Option<usize> {
    if is_retryable_single_value_batch_error(err)
        || matches!(
            err,
            CasperError::SystemRuntimeError(
                SystemDeployPlatformFailure::GasPaymentFailure(_)
                    | SystemDeployPlatformFailure::GasRefundFailure(_)
            )
        )
    {
        next_single_value_retry_limit(current)
    } else {
        None
    }
}

pub async fn prepare_user_deploys(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    block_store: &KeyValueBlockStore,
    allow_recovered_deploys: bool,
    allow_ordinary_deploys: bool,
) -> Result<PreparedUserDeploys, CasperError> {
    let floor_ctx = derive_floor_context(casper_snapshot, block_store).await?;
    let stored_unfinalized =
        if allow_ordinary_deploys && normal_ordinary_deploy_cap(casper_snapshot) > 0 {
            deploy_storage.read_all()?
        } else {
            HashSet::new()
        };
    prepare_user_deploys_with_policy(
        casper_snapshot,
        block_number,
        current_time_millis,
        stored_unfinalized,
        deploy_storage,
        rejected_deploy_buffer,
        block_store,
        allow_recovered_deploys,
        DeployAdmissionPolicy {
            allow_ordinary: allow_ordinary_deploys,
            ordinary_cap: normal_ordinary_deploy_cap(casper_snapshot),
            allow_in_scope_recovery: false,
            in_scope_recovery_cap: 0,
            reserve_tail: true,
            fallback: false,
            backpressure: false,
            ordinary_cap_source: OrdinaryCapSource::Normal,
            in_scope_recovery_cap_source: OrdinaryCapSource::Base,
        },
        floor_ctx.as_ref(),
    )
    .await
}

/// One [`FloorContext`] per block operation, from the snapshot's frozen
/// (parents, justifications) pair. `create` derives it once and threads it;
/// entry points callable outside `create` derive their own. `None` iff the
/// snapshot has no parents (parentless fixtures and the pre-genesis shape) —
/// there is no floor to derive, and every consumer's walk over zero parents
/// is empty anyway.
async fn derive_floor_context(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
) -> Result<Option<FloorContext>, CasperError> {
    if casper_snapshot.parents.is_empty() {
        return Ok(None);
    }
    let parent_hashes: Vec<BlockHash> = casper_snapshot
        .parents
        .iter()
        .map(|p| p.block_hash.clone())
        .collect();
    let latest_messages: BTreeMap<Validator, BlockHash> = casper_snapshot
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    FloorContext::derive(
        &casper_snapshot.dag,
        block_store,
        &parent_hashes,
        &latest_messages,
        crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
            casper_snapshot
                .on_chain_state
                .shard_conf
                .fault_tolerance_threshold_ppm,
        ),
    )
    .await
    .map(Some)
}

enum ProposalShape {
    AsSnapshot(Option<FloorContext>),
    Witness {
        snapshot: CasperSnapshot,
        floor_ctx: FloorContext,
    },
}

/// Over the floor-distance cap no multi-parent merge can be built, so the
/// proposer declares only fork choice's main parent and still cites every
/// latest message. Fork choice weighs main parents only and the oracle reads
/// main chains and justifications only, so the block carries the same
/// testimony a full merge would; the other tips stay tips and are merged once
/// the floor is back within the cap. The block carries no user deploys, and
/// it is built only when its parent's state holds the block's own floor, so
/// it takes the single-parent fast path and never re-bases into the refusal.
async fn shape_proposal(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    floor_ctx: Option<FloorContext>,
    selection: super::proposer::DeploySelection,
) -> Result<ProposalShape, CasperError> {
    let Some(floor_ctx) = floor_ctx else {
        return Ok(ProposalShape::AsSnapshot(None));
    };
    let distance = casper_snapshot.max_block_num - floor_ctx.floor.block_number;
    if casper_snapshot.parents.len() < 2
        || !interpreter_util::merge_scope_backstop_exceeded(distance)
    {
        return Ok(ProposalShape::AsSnapshot(Some(floor_ctx)));
    }
    let refusal = CasperError::FloorDistanceExceeded {
        distance,
        cap: interpreter_util::MAX_FLOOR_DISTANCE_BLOCKS,
        floor_block: floor_ctx.floor.block_number,
        parents: casper_snapshot.parents.len(),
    };
    if !selection.allows_empty() {
        return Err(refusal);
    }

    let main_parent = casper_snapshot.parents[0].clone();
    let mut witness = casper_snapshot.clone();
    witness.max_block_num = main_parent.body.state.block_number;
    witness.parents = vec![main_parent];
    let witness_floor_ctx = derive_floor_context(&witness, block_store)
        .await?
        .expect("a snapshot with one parent always derives a floor");
    let parent = crate::rust::finality::floor::Floor {
        hash: witness.parents[0].block_hash.clone(),
        block_number: witness.parents[0].body.state.block_number,
    };
    let parent_holds_floor = in_blocking(|| {
        crate::rust::finality::floor::state_contains(
            &witness.dag,
            block_store,
            &parent,
            &witness_floor_ctx.floor,
            &mut crate::rust::finality::floor::IntroducedSigsMemo::new(),
        )
    })?;
    if !parent_holds_floor {
        return Err(refusal);
    }
    tracing::info!(
        target: "f1r3fly.casper.witness",
        distance,
        cap = interpreter_util::MAX_FLOOR_DISTANCE_BLOCKS,
        floor_block = floor_ctx.floor.block_number,
        witness_floor_block = witness_floor_ctx.floor.block_number,
        parents_left_as_tips = casper_snapshot.parents.len() - 1,
        "floor distance exceeds the merge cap: proposing a single-parent witness block"
    );
    Ok(ProposalShape::Witness {
        snapshot: witness,
        floor_ctx: witness_floor_ctx,
    })
}

/// The parents-rooted canonical-won walk, through the operation context's
/// memo when one exists (context-less entry points walk directly — over an
/// empty parent set the walk is empty either way).
fn canonical_won_over_parents(
    floor_ctx: Option<&FloorContext>,
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    earliest_block_number: i64,
) -> Result<HashSet<Bytes>, CasperError> {
    match floor_ctx {
        Some(ctx) => ctx.won_sigs(block_store, earliest_block_number),
        None => {
            let parent_hashes: Vec<BlockHash> = casper_snapshot
                .parents
                .iter()
                .map(|p| p.block_hash.clone())
                .collect();
            interpreter_util::canonical_won_sigs(block_store, &parent_hashes, earliest_block_number)
        }
    }
}

/// Added by DR-116 (gap G6): whether one selected parent DAG-covers every valid
/// latest message. The legacy buffered-retry stage tests the same predicate
/// inline.
fn parents_cover_valid_latest_messages(
    casper_snapshot: &CasperSnapshot,
) -> Result<bool, CasperError> {
    'parents: for parent in &casper_snapshot.parents {
        for justification in &casper_snapshot.justifications {
            if !casper_snapshot
                .invalid_blocks
                .contains_key(&justification.latest_block_hash)
                && !casper_snapshot
                    .dag
                    .is_dag_ancestor(&justification.latest_block_hash, &parent.block_hash)?
            {
                continue 'parents;
            }
        }
        return Ok(true);
    }
    Ok(false)
}

/// Added by DR-116 (gap G6): why a retry that the frontier would defer escapes
/// now, if it does. The legacy buffered-retry stage applies the same rule inline.
fn retry_frontier_escape(block_number: i64, rejection_height: Option<i64>) -> Option<&'static str> {
    match rejection_height {
        None => Some("rejection_height_unknown"),
        Some(height) if retry_frontier_deferral_lease_expired(block_number, height) => {
            Some("deferral_lease_expired")
        }
        Some(_) => None,
    }
}

/// Added by DR-116 (gap G6): the offered half of the buffered-retry stage. It
/// makes the decisions of the legacy stage, in the same order, on the envelope
/// table of the rejected-deploy buffer:
/// 1. it removes time-expired and floor-window-closed entries from the buffer
///    and the pending store;
/// 2. it purges entries whose effect is settled in the floor;
/// 3. it keeps entries that are not canonical wins and that are out of scope or
///    rejected in scope, when the retry gate is open;
/// 4. it keeps entries that are valid on the floor clock;
/// 5. it defers entries that no parent frontier covers, until their lease ends.
/// It returns the recovered envelopes in canonical order and the identities
/// that stay buffered after the purges.
#[allow(clippy::too_many_arguments)]
fn recovered_offered_envelopes(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    deploy_storage_guard: &KeyValueDeployStorage,
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    block_store: &KeyValueBlockStore,
    floor_ctx: Option<&FloorContext>,
    earliest_block_number: i64,
    floor_expiry_bound: Option<i64>,
    envelope_limits: models::rust::deploy_envelope::DeployEnvelopeLimits,
) -> Result<(Vec<DeployEnvelope>, HashSet<Bytes>), CasperError> {
    use models::rust::deploy_id::DeployLookupId;
    let identity_of =
        |envelope: &DeployEnvelope| -> Bytes { envelope.identity().as_bytes().to_vec().into() };
    let buffered = rejected_deploy_buffer
        .lock()?
        .read_all_envelopes(envelope_limits)?;

    // 1. Both expiry kinds are terminal for buffered work.
    let mut live = Vec::with_capacity(buffered.len());
    for envelope in buffered {
        let body = envelope.body();
        let expired = body.is_expired_at(current_time_millis)
            || floor_expiry_bound.is_some_and(|bound| body.valid_after_block_number <= bound);
        if !expired {
            live.push(envelope);
            continue;
        }
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "buffer_removed",
            deploy_sig = %hex::encode(envelope.identity().as_bytes()),
            reason = "expired",
            valid_after_block = body.valid_after_block_number,
            floor_expiry_bound = ?floor_expiry_bound,
            current_time_millis,
            "deploy lifecycle"
        );
        if let DeployLookupId::V6(deploy_id) = envelope.identity() {
            rejected_deploy_buffer
                .lock()?
                .remove_envelope_by_id(deploy_id)?;
            deploy_storage_guard.remove_envelope_by_id(deploy_id)?;
        }
    }

    // 2. Terminal purge: the effect is in the floor block's committed state.
    if let Some(ctx) = floor_ctx {
        let mut unsettled = Vec::with_capacity(live.len());
        for envelope in live {
            let identity = identity_of(&envelope);
            if !ctx.effect_settled_in_floor(
                block_store,
                envelope.body().valid_after_block_number,
                &identity,
            )? {
                unsettled.push(envelope);
                continue;
            }
            tracing::info!(
                target: "f1r3fly.casper.recovery",
                deploy_sig = %hex::encode(&identity),
                next_block = block_number,
                "Purged a rejected-envelope buffer entry with a floor-settled effect"
            );
            if let DeployLookupId::V6(deploy_id) = envelope.identity() {
                rejected_deploy_buffer
                    .lock()?
                    .remove_envelope_by_id(deploy_id)?;
            }
        }
        live = unsettled;
    }
    let buffered_ids: HashSet<Bytes> = live.iter().map(identity_of).collect();
    if live.is_empty() {
        return Ok((Vec::new(), buffered_ids));
    }

    // 3. Canonical wins, scope and the retry gate.
    let scan_floor = live
        .iter()
        .map(|envelope| envelope.body().valid_after_block_number)
        .min()
        .map(|height| height.min(earliest_block_number))
        .unwrap_or(earliest_block_number);
    let won = canonical_won_over_parents(floor_ctx, casper_snapshot, block_store, scan_floor)?;
    // Added by the dev merge of 2026-11-18 (DR-138, 57e733fe8): the retry gate
    // and the lease heights of step 5 start the disposition walk where
    // validation does (`Validate::repeat_deploy`), as the legacy retry stage of
    // dev does. A retry older than the tip window has its records below it.
    let walk_start = match floor_ctx {
        Some(ctx) => retry_walk_start(
            earliest_block_number,
            ctx,
            casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
            live.iter()
                .map(|envelope| envelope.body().valid_after_block_number),
        )?,
        None => earliest_block_number,
    };
    let mut candidates = Vec::with_capacity(live.len());
    for envelope in live {
        let identity = identity_of(&envelope);
        let in_scope = casper_snapshot.deploys_in_scope.contains(&identity);
        let rejected_in_scope = casper_snapshot.rejected_in_scope.contains(&identity);
        if won.contains(&identity) || (in_scope && !rejected_in_scope) {
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = "recovery_suppressed",
                deploy_sig = %hex::encode(&identity),
                canonical_won = won.contains(&identity),
                in_scope,
                rejected_in_scope,
                next_block = block_number,
                "deploy lifecycle"
            );
            continue;
        }
        if let Some(ctx) = floor_ctx {
            match ctx.retry_gate_basis(
                &casper_snapshot.dag,
                block_store,
                // Changed by the dev merge of 2026-11-18 (DR-138, 57e733fe8).
                // earliest_block_number,
                walk_start,
                &identity,
            )? {
                RetryGateBasis::Open => candidates.push(envelope),
                basis => trace_retry_gate_deferral(&identity, &basis, ctx),
            }
        }
    }

    // 4. Retry work reads the floor clock for block expiry.
    let expiry_bound = floor_expiry_bound.unwrap_or(earliest_block_number);
    candidates.retain(|envelope| {
        let body = envelope.body();
        body.valid_after_block_number < block_number
            && body.valid_after_block_number > expiry_bound
            && !body.is_expired_at(current_time_millis)
    });

    // 5. Frontier deferral, bounded by the lease.
    if !candidates.is_empty() && !parents_cover_valid_latest_messages(casper_snapshot)? {
        let candidate_ids: Vec<Bytes> = candidates.iter().map(identity_of).collect();
        let rejection_heights = match floor_ctx {
            Some(ctx) => ctx.latest_kept_rejection_heights(
                block_store,
                // Changed by the dev merge of 2026-11-18 (DR-138, 57e733fe8).
                // earliest_block_number,
                walk_start,
                candidate_ids.iter(),
            )?,
            None => HashMap::new(),
        };
        candidates.retain(|envelope| {
            let identity = identity_of(envelope);
            let rejection_height = rejection_heights.get(&identity).copied().flatten();
            let escape = retry_frontier_escape(block_number, rejection_height);
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = if escape.is_some() {
                    "retry_frontier_escape"
                } else {
                    "retry_frontier_deferred"
                },
                deploy_sig = %hex::encode(&identity),
                reason = escape.unwrap_or("no_covering_parent"),
                next_block = block_number,
                rejection_height,
                deferral_lease_blocks = RETRY_FRONTIER_DEFERRAL_LEASE_BLOCKS,
                "deploy lifecycle"
            );
            escape.is_some()
        });
    }

    candidates.sort_by(|left, right| {
        left.body()
            .valid_after_block_number
            .cmp(&right.body().valid_after_block_number)
            .then_with(|| left.body().time_stamp.cmp(&right.body().time_stamp))
            .then_with(|| left.identity().as_bytes().cmp(right.identity().as_bytes()))
    });
    for envelope in &candidates {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "recovery_candidate",
            deploy_sig = %hex::encode(envelope.identity().as_bytes()),
            valid_after_block = envelope.body().valid_after_block_number,
            next_block = block_number,
            "deploy lifecycle"
        );
    }
    Ok((candidates, buffered_ids))
}

/// Added by DR-116 (gap G6): quarantines a rejected offered candidate in the
/// pending store and the status log, and ends its recovery custody in the
/// rejected-deploy buffer, as the legacy toxic-deploy quarantine does.
fn quarantine_offered_candidate(
    deploy_storage: &Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    rejection: EnvelopeRejection,
) -> Result<(bool, bool), CasperError> {
    let deploy_id = rejection.deploy_id;
    let removed_from_deploy_storage = deploy_storage.quarantine_envelope(rejection)?;
    let removed_from_rejected_buffer = rejected_deploy_buffer
        .lock()?
        .remove_envelope_by_id(&deploy_id)?;
    Ok((removed_from_deploy_storage, removed_from_rejected_buffer))
}

async fn prepare_user_deploys_with_policy(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    stored_unfinalized: HashSet<Signed<DeployData>>,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    block_store: &KeyValueBlockStore,
    allow_recovered_deploys: bool,
    admission_policy: DeployAdmissionPolicy,
    floor_ctx: Option<&FloorContext>,
) -> Result<PreparedUserDeploys, CasperError> {
    prepare_user_deploys_with_policy_and_limits(
        casper_snapshot,
        block_number,
        current_time_millis,
        stored_unfinalized,
        Vec::new(),
        deploy_storage,
        rejected_deploy_buffer,
        block_store,
        allow_recovered_deploys,
        admission_policy,
        floor_ctx,
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). Offered
        // limits come from the adopted genesis policy through `create_inner`.
        // crate::rust::util::rholang::costacc::genesis_resource_policy::OFFERED_PRODUCTION_READY
        //     .then(models::rust::cost_protocol_limits::offered_funded_v6_limits),
        None,
    )
    .await
}

async fn prepare_user_deploys_with_policy_and_limits(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    stored_unfinalized: HashSet<Signed<DeployData>>,
    stored_candidates: Vec<PendingDeployCandidate>,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    block_store: &KeyValueBlockStore,
    allow_recovered_deploys: bool,
    admission_policy: DeployAdmissionPolicy,
    floor_ctx: Option<&FloorContext>,
    offered_limits: Option<OfferedFundedProtocolLimits>,
) -> Result<PreparedUserDeploys, CasperError> {
    let deploy_storage_guard = deploy_storage.as_ref();
    let max_user_deploys = normal_ordinary_deploy_cap(casper_snapshot);
    let ordinary_cap = admission_policy.ordinary_cap.min(max_user_deploys);
    let in_scope_recovery_cap = admission_policy.in_scope_recovery_cap.min(max_user_deploys);
    let allow_ordinary_deploys = admission_policy.allow_ordinary && ordinary_cap > 0;
    let allow_in_scope_recovery =
        admission_policy.allow_in_scope_recovery && in_scope_recovery_cap > 0;

    let mut stored_offered = Vec::new();
    let stored_unfinalized: HashSet<Signed<DeployData>> = if allow_ordinary_deploys
        || allow_in_scope_recovery
    {
        match offered_limits {
            None => stored_unfinalized,
            Some(_) => {
                // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). Legacy
                // pending deploys are no longer collected under offered activation.
                // let mut legacy = HashSet::new();
                let legacy = HashSet::new();
                for candidate in stored_candidates {
                    match candidate {
                        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3).
                        // PendingDeployCandidate::Legacy(deploy) => {
                        //     legacy.insert(deploy);
                        // }
                        PendingDeployCandidate::Legacy(_) => {}
                        PendingDeployCandidate::Envelope(envelope)
                            if envelope.format() == DeployEnvelopeFormat::OfferedFunded =>
                        {
                            stored_offered.push(envelope);
                        }
                        // Disabled: one inactive pending envelope stopped all offered block
                        // production. It is now quarantined instead (epic 8946, I4).
                        // PendingDeployCandidate::Envelope(_) => {
                        //     return Err(CasperError::RuntimeError(
                        //         "pending envelope has an inactive authorization format".to_string(),
                        //     ));
                        // }
                        PendingDeployCandidate::Envelope(envelope) => {
                            if let models::rust::deploy_id::DeployLookupId::V6(deploy_id) =
                                envelope.identity()
                            {
                                deploy_storage_guard.quarantine_envelope(EnvelopeRejection {
                                    deploy_id: *deploy_id,
                                    pre_state_root: None,
                                    block_number,
                                    reason: "pending envelope has an inactive authorization format"
                                        .to_string(),
                                })?;
                                tracing::warn!(
                                    target: "f1r3fly.casper.deploy_lifecycle",
                                    event = "rejected",
                                    reason = "inactive_envelope_format",
                                    deploy_id = %hex::encode(deploy_id.as_array()),
                                    next_block = block_number,
                                    "deploy lifecycle"
                                );
                            }
                        }
                    }
                }
                legacy
            }
        }
    } else {
        HashSet::new()
    };

    // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). The rejected-deploy
    // buffer holds legacy deploys only, so an offered proposal does not read it.
    // let mut buffered_deploys: HashSet<Signed<DeployData>> =
    //     if allow_ordinary_deploys || allow_in_scope_recovery || allow_recovered_deploys {
    //         let buffer_guard = rejected_deploy_buffer.lock()?;
    //         buffer_guard.read_all()?
    //     } else {
    //         HashSet::new()
    //     };
    let mut buffered_deploys: HashSet<Signed<DeployData>> = if offered_limits.is_none()
        && (allow_ordinary_deploys || allow_in_scope_recovery || allow_recovered_deploys)
    {
        let buffer_guard = rejected_deploy_buffer.lock()?;
        buffer_guard.read_all()?
    } else {
        HashSet::new()
    };
    // Changed by the dev merge of 2026-11-18 (DR-138): dev moved the deploy window
    // to `models` (4241bab3c).
    // let earliest_block_number = crate::rust::util::deploy_window::earliest_valid_after(
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        block_number,
        casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
    )?;
    // The FLOOR-clock window bound for retry work. The floor is the only
    // clock that closes a validity window irreversibly (the merge window
    // rule and the buffer retain read the same bound); the tip clock runs
    // ahead of it, so tip-expired floor-live retries must stay admissible
    // and must never be deleted. `None` (no derivable floor) defers every
    // irreversible removal of retry work — delay, never loss.
    let floor_expiry_bound = floor_ctx
        .map(|ctx| {
            models::rust::deploy_window::earliest_valid_after(
                ctx.floor.block_number,
                casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
            )
        })
        .transpose()?;
    // Added by DR-116 (gap G6): the offered buffered-retry stage. It is gated
    // only on recovery and offered activation, not on ordinary admission, as
    // the legacy retry stage is.
    let (recovered_offered, buffered_offered_ids) = match offered_limits {
        Some(limits) if allow_recovered_deploys => recovered_offered_envelopes(
            casper_snapshot,
            block_number,
            current_time_millis,
            deploy_storage_guard,
            &rejected_deploy_buffer,
            block_store,
            floor_ctx,
            earliest_block_number,
            floor_expiry_bound,
            limits.envelope,
        )?,
        _ => (Vec::new(), HashSet::new()),
    };
    // Both expiry kinds are terminal for buffered work: a floor-window-closed
    // deploy can never again pass the merge window rule, so holding it
    // "recoverable" only re-offers it to a proposer that must reject it.
    let expired_buffered: Vec<Signed<DeployData>> = buffered_deploys
        .iter()
        .filter(|deploy| {
            deploy.data.is_expired_at(current_time_millis)
                || floor_expiry_bound.is_some_and(|bound| !not_expired_deploy(bound, &deploy.data))
        })
        .cloned()
        .collect();
    if !expired_buffered.is_empty() {
        for deploy in &expired_buffered {
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = "buffer_removed",
                deploy_sig = %hex::encode(&deploy.sig),
                reason = "expired",
                valid_after_block = deploy.data.valid_after_block_number,
                floor_expiry_bound = ?floor_expiry_bound,
                current_time_millis,
                "deploy lifecycle"
            );
        }
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Removing {} expired rejected-buffer deploy(s) from storage and rejected-deploy buffer",
            expired_buffered.len()
        );
        deploy_storage.remove(expired_buffered.clone())?;
        rejected_deploy_buffer
            .lock()?
            .remove(expired_buffered.clone())?;
        let expired_sigs: HashSet<Bytes> = expired_buffered
            .into_iter()
            .map(|deploy| deploy.sig)
            .collect();
        buffered_deploys.retain(|deploy| !expired_sigs.contains(&deploy.sig));
    }
    let mut buffered_sigs: HashSet<Bytes> =
        buffered_deploys.iter().map(|d| d.sig.clone()).collect();

    let skipped_buffered_ordinary = if allow_ordinary_deploys && !allow_recovered_deploys {
        stored_unfinalized
            .iter()
            .filter(|deploy| buffered_sigs.contains(&deploy.sig))
            .count()
    } else {
        0
    };
    if skipped_buffered_ordinary > 0 {
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Prepare user deploys: skipped {} ordinary deploy(s) already parked in rejected-deploy buffer",
            skipped_buffered_ordinary
        );
    }

    let buffer_scan_floor = buffered_deploys
        .iter()
        .map(|d| d.data.valid_after_block_number)
        .min()
        .map(|h| h.min(earliest_block_number))
        .unwrap_or(earliest_block_number);

    // Terminal purge: eviction is irreversible, so it keys on the one
    // irreversible fact — the deploy's effect present in the FLOOR block's
    // committed post-state, read from the recorded construction facts.
    // Floor coverage is monotone (floor-covered effects are in every
    // future merge base), so a purged entry can never be needed again. No
    // node-local finality marker may evict: a win the finalizer marked
    // final can still sit above the justification-derived floor, where a
    // later merge can reject it, and the buffer holds the only
    // re-proposable copy. Without floor facts (parentless shapes) the
    // purge defers — delay, never loss.
    let settled_buffered: Vec<Signed<DeployData>> = match floor_ctx {
        Some(ctx) if !buffered_deploys.is_empty() => {
            let mut settled = Vec::new();
            for deploy in &buffered_deploys {
                if ctx.effect_settled_in_floor(
                    block_store,
                    deploy.data.valid_after_block_number,
                    &deploy.sig,
                )? {
                    settled.push(deploy.clone());
                }
            }
            settled
        }
        _ => Vec::new(),
    };
    if !settled_buffered.is_empty() {
        rejected_deploy_buffer
            .lock()?
            .remove(settled_buffered.clone())?;
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Purged {} rejected-buffer entr(y/ies) with floor-settled effects before block #{}",
            settled_buffered.len(),
            block_number
        );
        for deploy in &settled_buffered {
            buffered_deploys.remove(deploy);
            buffered_sigs.remove(&deploy.sig);
        }
    }

    let canonical_won_buffer_sigs = if allow_recovered_deploys && !buffered_deploys.is_empty() {
        canonical_won_over_parents(floor_ctx, casper_snapshot, block_store, buffer_scan_floor)?
    } else {
        HashSet::new()
    };

    // The retry gate, proposer side — the SAME predicate validation runs
    // (`FloorContext::retry_gate_open`) over the same walk start, so a
    // proposal the gate admits is a proposal every validator accepts. A
    // buffered retry stays parked until its latest kept rejection settles
    // into the floor closure; re-proposal against a live contest regenerated
    // same-sig sibling copies faster than merges could adjudicate them. No
    // derivable floor (`None`) defers every retry — delay, never loss: the
    // buffer's floor-window retain keeps custody.
    let recovered: HashSet<Signed<DeployData>> = if allow_recovered_deploys {
        let mut kept: HashSet<Signed<DeployData>> = HashSet::new();
        let mut gated_count = 0usize;
        let buffered_walk_start = match floor_ctx {
            Some(ctx) => retry_walk_start(
                earliest_block_number,
                ctx,
                casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
                buffered_deploys
                    .iter()
                    .map(|deploy| deploy.data.valid_after_block_number),
            )?,
            None => earliest_block_number,
        };
        for deploy in buffered_deploys {
            let candidate = !canonical_won_buffer_sigs.contains(&deploy.sig)
                && (!casper_snapshot.deploys_in_scope.contains(&deploy.sig)
                    || casper_snapshot.rejected_in_scope.contains(&deploy.sig));
            if !candidate {
                continue;
            }
            match floor_ctx {
                Some(ctx) => {
                    match ctx.retry_gate_basis(
                        &casper_snapshot.dag,
                        block_store,
                        buffered_walk_start,
                        &deploy.sig,
                    )? {
                        RetryGateBasis::Open => {
                            kept.insert(deploy);
                        }
                        basis => {
                            trace_retry_gate_deferral(&deploy.sig, &basis, ctx);
                            gated_count += 1;
                        }
                    }
                }
                None => gated_count += 1,
            }
        }
        if gated_count > 0 {
            tracing::info!(
                target: "f1r3fly.casper.recovery",
                "Prepare user deploys: {} buffered retr(y/ies) deferred by the retry gate",
                gated_count
            );
        }
        kept
    } else {
        HashSet::new()
    };
    let recovered_sigs: HashSet<Bytes> = recovered.iter().map(|d| d.sig.clone()).collect();
    let recovery_backlog = allow_recovered_deploys && !recovered.is_empty();
    let storage_scan_allowed_now = allow_ordinary_deploys || allow_in_scope_recovery;

    let ordinary_kept_with_recovery = if recovery_backlog && allow_ordinary_deploys {
        stored_unfinalized
            .iter()
            .filter(|deploy| !buffered_sigs.contains(&deploy.sig))
            .count()
    } else {
        0
    };
    if ordinary_kept_with_recovery > 0 {
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Prepare user deploys: kept {} ordinary deploy(s) eligible while rejected deploy recovery backlog drains",
            ordinary_kept_with_recovery
        );
    }

    let unfinalized: HashSet<Signed<DeployData>> = if storage_scan_allowed_now {
        stored_unfinalized
            .into_iter()
            .filter(|deploy| !buffered_sigs.contains(&deploy.sig))
            .collect()
    } else {
        HashSet::new()
    };

    let suppressed_recovered_in_scope = if allow_recovered_deploys {
        buffered_sigs
            .iter()
            .filter(|sig| {
                canonical_won_buffer_sigs.contains(*sig)
                    || (casper_snapshot.deploys_in_scope.contains(*sig)
                        && !casper_snapshot.rejected_in_scope.contains(*sig))
            })
            .count()
    } else {
        0
    };
    if suppressed_recovered_in_scope > 0 {
        for sig in buffered_sigs.iter().filter(|sig| {
            canonical_won_buffer_sigs.contains(*sig)
                || (casper_snapshot.deploys_in_scope.contains(*sig)
                    && !casper_snapshot.rejected_in_scope.contains(*sig))
        }) {
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = "recovery_suppressed",
                deploy_sig = %hex::encode(sig),
                canonical_won = canonical_won_buffer_sigs.contains(sig),
                in_scope = casper_snapshot.deploys_in_scope.contains(sig),
                rejected_in_scope = casper_snapshot.rejected_in_scope.contains(sig),
                next_block = block_number,
                "deploy lifecycle"
            );
        }
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Prepare user deploys: suppressed {} recovered deploy(s) still visible in unresolved scope",
            suppressed_recovered_in_scope
        );
    }

    let recovered_count = recovered.len();
    if recovered_count > 0 {
        for deploy in &recovered {
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = "recovery_candidate",
                deploy_sig = %hex::encode(&deploy.sig),
                valid_after_block = deploy.data.valid_after_block_number,
                in_scope = casper_snapshot.deploys_in_scope.contains(&deploy.sig),
                rejected_in_scope = casper_snapshot.rejected_in_scope.contains(&deploy.sig),
                next_block = block_number,
                "deploy lifecycle"
            );
        }
        let recovered_sigs: Vec<String> = recovered
            .iter()
            .map(|d| hex::encode(&d.sig[..d.sig.len().min(8)]))
            .collect();
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Prepare user deploys: {} recovered from rejected-deploy buffer; sigs={:?}",
            recovered_count,
            recovered_sigs
        );
    }
    let unfinalized: HashSet<Signed<DeployData>> = unfinalized
        .into_iter()
        .chain(recovered.into_iter())
        .collect();

    tracing::debug!(
        target: "f1r3fly.merge.cpps",
        step = "prepare_user_deploys.POOL",
        block_number,
        unfinalized_pool = unfinalized.len(),
        recovered = recovered_count,
        "merge.cpps: deploy pool assembled (unfinalized + recovered re-admits)"
    );

    let canonical_scan_floor = unfinalized
        .iter()
        .filter(|d| {
            recovered_sigs.contains(&d.sig) || casper_snapshot.rejected_in_scope.contains(&d.sig)
        })
        .map(|d| d.data.valid_after_block_number)
        .min()
        .map(|h| h.min(earliest_block_number))
        .unwrap_or(earliest_block_number);

    // Retry work (buffered or rejected-in-scope) reads the FLOOR-clock
    // window for block expiry; ordinary deploys keep the tip clock, which
    // is never looser than the floor's, so nothing leaks back. Absent a
    // derivable floor, retry work also falls back to the tip clock for
    // ADMISSION only (removal below defers instead — deletion is
    // irreversible, admission is retried next round).
    let is_retry_sig = |sig: &Bytes| {
        buffered_sigs.contains(sig) || casper_snapshot.rejected_in_scope.contains(sig)
    };
    let block_expiry_bound = |deploy: &Signed<DeployData>| {
        if is_retry_sig(&deploy.sig) {
            floor_expiry_bound.unwrap_or(earliest_block_number)
        } else {
            earliest_block_number
        }
    };

    // Categorize deploys for logging
    let future_deploys: Vec<_> = unfinalized
        .iter()
        .filter(|d| !not_future_deploy(block_number, &d.data))
        .collect();
    let block_expired_deploys: Vec<_> = unfinalized
        .iter()
        .filter(|d| !not_expired_deploy(block_expiry_bound(d), &d.data))
        .collect();
    let time_expired_deploys: Vec<_> = unfinalized
        .iter()
        .filter(|d| d.data.is_expired_at(current_time_millis))
        .collect();

    // Filter valid deploys (not expired by block, not expired by time, and
    // not future). Block expiry applies to recovered and rejected-retry
    // deploys too — on the floor clock: the merge window rule and expiry
    // validity read the same bound, so a floor-window-closed deploy
    // admitted here could only yield a block that fails its own
    // validation, rebuilt every propose (the permanent finalization
    // wedge). Expiry is a chain-level invariant; recovery cannot outlive
    // it — but the clock that closes it is the floor's, never the tip's.
    let valid: HashSet<Signed<DeployData>> = unfinalized
        .iter()
        .filter(|deploy| {
            not_future_deploy(block_number, &deploy.data)
                && not_expired_deploy(block_expiry_bound(deploy), &deploy.data)
                && !deploy.data.is_expired_at(current_time_millis)
        })
        .cloned()
        .collect();

    let valid_count = valid.len();

    let canonical_won = canonical_won_over_parents(
        floor_ctx,
        casper_snapshot,
        block_store,
        canonical_scan_floor,
    )?;

    let recovered_canonical_wins: Vec<Signed<DeployData>> = valid
        .iter()
        .filter(|deploy| {
            recovered_sigs.contains(&deploy.sig) && canonical_won.contains(&deploy.sig)
        })
        .cloned()
        .collect();
    let retry_scope_exempt = |deploy: &Signed<DeployData>| {
        recovered_sigs.contains(&deploy.sig)
            && casper_snapshot.rejected_in_scope.contains(&deploy.sig)
    };
    let blocked_by_scope = |deploy: &Signed<DeployData>| {
        casper_snapshot.deploys_in_scope.contains(&deploy.sig) && !retry_scope_exempt(deploy)
    };
    let already_in_scope: Vec<Signed<DeployData>> = valid
        .iter()
        .filter(|deploy| canonical_won.contains(&deploy.sig) || blocked_by_scope(deploy))
        .map(|deploy| (*deploy).clone())
        .collect();
    // A carrier rejected by a merge in the parents' scope holds no seed; the
    // same block-determined set validation reads.
    let released_by_rejection = match floor_ctx {
        Some(ctx) => ctx.rejected_sigs(block_store, canonical_scan_floor)?,
        None => HashSet::new(),
    };
    let mut seed_reused_in_scope: Vec<Signed<DeployData>> = Vec::new();
    let mut by_seed: HashMap<Vec<u8>, Signed<DeployData>> = HashMap::new();
    for deploy in valid
        .into_iter()
        .filter(|deploy| !canonical_won.contains(&deploy.sig) && !blocked_by_scope(deploy))
    {
        let seed = deploy_name_seed(&deploy);
        let seed_used_by_another =
            casper_snapshot
                .seeds_in_scope
                .get(&seed)
                .is_some_and(|holders| {
                    holders
                        .iter()
                        .any(|sig| *sig != deploy.sig && !released_by_rejection.contains(sig))
                });
        if seed_used_by_another {
            seed_reused_in_scope.push(deploy);
            continue;
        }
        match by_seed.entry(seed) {
            std::collections::hash_map::Entry::Vacant(entry) => {
                entry.insert(deploy);
            }
            std::collections::hash_map::Entry::Occupied(mut entry) => {
                if deploy.sig < entry.get().sig {
                    entry.insert(deploy);
                }
            }
        }
    }
    let valid_unique: HashSet<Signed<DeployData>> = by_seed.into_values().collect();
    for deploy in &seed_reused_in_scope {
        quarantine_deploy(&deploy_storage, &rejected_deploy_buffer, &deploy.sig)?;
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "storage_removed",
            deploy_sig = %hex::encode(&deploy.sig),
            reason = "name_seed_in_scope",
            next_block = block_number,
            "deploy lifecycle"
        );
    }

    let already_in_scope_count = already_in_scope.len();
    for deploy in &recovered_canonical_wins {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "storage_removed",
            deploy_sig = %hex::encode(&deploy.sig),
            reason = "canonical_parent_win",
            next_block = block_number,
            "deploy lifecycle"
        );
    }
    let purged_recovered_already_in_scope = purge_recovered_already_in_scope(
        &deploy_storage,
        &recovered_canonical_wins,
        &recovered_sigs,
    )?;
    if purged_recovered_already_in_scope > 0 {
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Purged {} recovered deploy(s) with canonical wins before proposing block #{}",
            purged_recovered_already_in_scope,
            block_number
        );
    }
    let is_retry_candidate = |deploy: &Signed<DeployData>| {
        recovered_sigs.contains(&deploy.sig)
            || casper_snapshot.rejected_in_scope.contains(&deploy.sig)
    };
    // The gate covers EVERY retry route. `recovered_sigs` already passed it
    // above; the pool route (rejected-in-scope, not buffered — reachable
    // under deep floor lag, where the record is in the walk window but its
    // carrier is below it) must pass the same predicate, or the proposer
    // mints a block every validator rejects as `PrematureDeployRetry`.
    let mut retry_candidates: HashSet<Signed<DeployData>> = HashSet::new();
    let mut gated_pool_retries = 0usize;
    let pool_walk_start = match floor_ctx {
        Some(ctx) => retry_walk_start(
            earliest_block_number,
            ctx,
            casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
            valid_unique
                .iter()
                .filter(|d| is_retry_candidate(d))
                .map(|deploy| deploy.data.valid_after_block_number),
        )?,
        None => earliest_block_number,
    };
    for deploy in valid_unique.iter().filter(|d| is_retry_candidate(d)) {
        if recovered_sigs.contains(&deploy.sig) {
            retry_candidates.insert(deploy.clone());
            continue;
        }
        match floor_ctx {
            Some(ctx) => {
                match ctx.retry_gate_basis(
                    &casper_snapshot.dag,
                    block_store,
                    pool_walk_start,
                    &deploy.sig,
                )? {
                    RetryGateBasis::Open => {
                        retry_candidates.insert(deploy.clone());
                    }
                    basis => {
                        trace_retry_gate_deferral(&deploy.sig, &basis, ctx);
                        gated_pool_retries += 1;
                    }
                }
            }
            None => gated_pool_retries += 1,
        }
    }
    if gated_pool_retries > 0 {
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Prepare user deploys: {} pool retr(y/ies) deferred by the retry gate",
            gated_pool_retries
        );
    }
    if !retry_candidates.is_empty() {
        let mut retry_frontier_merged = false;
        'parents: for parent in &casper_snapshot.parents {
            for justification in &casper_snapshot.justifications {
                if !casper_snapshot
                    .invalid_blocks
                    .contains_key(&justification.latest_block_hash)
                    && !casper_snapshot
                        .dag
                        .is_dag_ancestor(&justification.latest_block_hash, &parent.block_hash)?
                {
                    continue 'parents;
                }
            }
            retry_frontier_merged = true;
            break;
        }
        if !retry_frontier_merged {
            let latest_message_count = casper_snapshot
                .justifications
                .iter()
                .filter(|justification| {
                    !casper_snapshot
                        .invalid_blocks
                        .contains_key(&justification.latest_block_hash)
                })
                .count();
            let rejection_heights = match floor_ctx {
                Some(ctx) => ctx.latest_kept_rejection_heights(
                    block_store,
                    pool_walk_start,
                    retry_candidates.iter().map(|deploy| &deploy.sig),
                )?,
                None => HashMap::new(),
            };
            let mut deferred_sigs = HashSet::new();
            for deploy in &retry_candidates {
                let rejection_height = rejection_heights.get(&deploy.sig).copied().flatten();
                // Deferral is bounded ONLY by the lease. A candidate whose
                // rejection height cannot be resolved has no lease clock, so
                // it escapes now: the gate (proposer and validators alike)
                // still bounds validity, and an unbounded packaging deferral
                // is the starvation the lease exists to stop.
                let escape_reason = match rejection_height {
                    None => Some("rejection_height_unknown"),
                    Some(height) if retry_frontier_deferral_lease_expired(block_number, height) => {
                        Some("deferral_lease_expired")
                    }
                    Some(_) => None,
                };
                if let Some(reason) = escape_reason {
                    tracing::info!(
                        target: "f1r3fly.casper.deploy_lifecycle",
                        event = "retry_frontier_escape",
                        deploy_sig = %hex::encode(&deploy.sig),
                        reason,
                        next_block = block_number,
                        rejection_height,
                        deferral_lease_blocks = RETRY_FRONTIER_DEFERRAL_LEASE_BLOCKS,
                        selected_parent_count = casper_snapshot.parents.len(),
                        latest_message_count,
                        "deploy lifecycle"
                    );
                } else {
                    tracing::info!(
                        target: "f1r3fly.casper.deploy_lifecycle",
                        event = "retry_frontier_deferred",
                        deploy_sig = %hex::encode(&deploy.sig),
                        reason = "no_covering_parent",
                        next_block = block_number,
                        rejection_height,
                        deferral_lease_blocks = RETRY_FRONTIER_DEFERRAL_LEASE_BLOCKS,
                        selected_parent_count = casper_snapshot.parents.len(),
                        latest_message_count,
                        "deploy lifecycle"
                    );
                    deferred_sigs.insert(deploy.sig.clone());
                }
            }
            retry_candidates.retain(|deploy| !deferred_sigs.contains(&deploy.sig));
        }
    }
    let ordinary_candidates: HashSet<Signed<DeployData>> = valid_unique
        .iter()
        .filter(|deploy| !is_retry_candidate(deploy))
        .cloned()
        .collect();
    // #194: deliberately does NOT exclude `rejected_in_scope` deploys here.
    // `retry_scope_exempt` (above) only exempts a rejected-in-scope deploy from
    // `blocked_by_scope` when THIS validator also holds it in its own local
    // `recovered_sigs` buffer. A validator that only learned of the deploy via
    // gossip/another block's inclusion never populates that buffer, so without
    // this candidate route such a deploy is excluded from both recovery paths
    // and gets filtered "already in scope" forever.
    let in_scope_recovery_candidates: HashSet<Signed<DeployData>> = if allow_in_scope_recovery {
        already_in_scope
            .iter()
            .filter(|deploy| {
                !canonical_won.contains(&deploy.sig)
                    && casper_snapshot.deploys_in_scope.contains(&deploy.sig)
            })
            .cloned()
            .collect()
    } else {
        HashSet::new()
    };
    let retry_candidate_count = retry_candidates.len();
    let total_byte_budget = user_deploy_byte_budget(admission_policy);
    let mut remaining_byte_budget = total_byte_budget;
    let retry_selection = select_deploys_for_block(
        &retry_candidates,
        RETRY_DEPLOY_REPROPOSAL_CAP,
        false,
        remaining_byte_budget,
    );
    remaining_byte_budget = remaining_byte_budget.saturating_sub(retry_selection.selected_bytes);
    let retry_capped = retry_selection.count_capped || retry_selection.byte_capped;
    if retry_capped {
        let deferred_retries = retry_candidate_count.saturating_sub(retry_selection.deploys.len());
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Retry deploy selection capped for block #{}: selected={}, deferred={}, cap={}, selected_bytes={}, deferred_bytes={}, byte_budget={}",
            block_number,
            retry_selection.deploys.len(),
            deferred_retries,
            RETRY_DEPLOY_REPROPOSAL_CAP,
            retry_selection.selected_bytes,
            retry_selection.deferred_bytes,
            total_byte_budget
        );
    }
    let ordinary_selection = select_deploys_for_block(
        &ordinary_candidates,
        ordinary_cap,
        admission_policy.reserve_tail,
        remaining_byte_budget,
    );
    remaining_byte_budget = remaining_byte_budget.saturating_sub(ordinary_selection.selected_bytes);
    let ordinary_capped = ordinary_selection.count_capped || ordinary_selection.byte_capped;
    let in_scope_recovery_selection = select_deploys_for_block(
        &in_scope_recovery_candidates,
        in_scope_recovery_cap,
        false,
        remaining_byte_budget,
    );
    let in_scope_recovery_capped =
        in_scope_recovery_selection.count_capped || in_scope_recovery_selection.byte_capped;
    let selected_in_scope_recovery = in_scope_recovery_selection.deploys;
    let mut selected_in_scope_recovery_sigs: HashSet<Bytes> = selected_in_scope_recovery
        .iter()
        .map(|deploy| deploy.sig.clone())
        .collect();
    let eligible_offered = offered_limits.is_some()
        && allow_ordinary_deploys
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). Offered
        // deploys no longer alternate block turns with legacy deploys.
        // && block_number.rem_euclid(2) == 0
        && stored_offered.iter().any(|envelope| {
            let body = envelope.body();
            let identity: Bytes = envelope.identity().as_bytes().to_vec().into();
            !body.is_expired_at(current_time_millis)
                && body.valid_after_block_number > earliest_block_number
                && body.valid_after_block_number < block_number
                && !canonical_won.contains(&identity)
                && !casper_snapshot.deploys_in_scope.contains(&identity)
        });
    // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). An offered
    // proposal no longer keeps the selected legacy deploys as a fallback.
    // let offered_fallback_count = retry_selection
    //     .deploys
    //     .len()
    //     .checked_add(ordinary_selection.deploys.len())
    //     .and_then(|count| count.checked_add(selected_in_scope_recovery.len()))
    //     .ok_or_else(|| CasperError::RuntimeError("offered fallback size overflows".to_string()))?;
    // let mut offered_legacy_fallback = Vec::new();
    // if offered_turn {
    //     let mut unique_fallback = HashSet::new();
    //     unique_fallback
    //         .try_reserve(offered_fallback_count)
    //         .map_err(|_| {
    //             CasperError::RuntimeError("offered fallback allocation failed".to_string())
    //         })?;
    //     unique_fallback.extend(
    //         retry_selection
    //             .deploys
    //             .iter()
    //             .chain(ordinary_selection.deploys.iter())
    //             .chain(selected_in_scope_recovery.iter())
    //             .cloned(),
    //     );
    //     offered_legacy_fallback
    //         .try_reserve_exact(unique_fallback.len())
    //         .map_err(|_| {
    //             CasperError::RuntimeError("offered fallback allocation failed".to_string())
    //         })?;
    //     offered_legacy_fallback.extend(
    //         unique_fallback
    //             .into_iter()
    //             .map(PendingDeployCandidate::Legacy),
    //     );
    // }
    let selected: HashSet<Signed<DeployData>> = if offered_limits.is_some() {
        selected_in_scope_recovery_sigs.clear();
        HashSet::new()
    } else {
        retry_selection
            .deploys
            .into_iter()
            .chain(ordinary_selection.deploys.into_iter())
            .chain(selected_in_scope_recovery.into_iter())
            .collect()
    };
    for deploy in &selected {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "selected",
            deploy_sig = %hex::encode(&deploy.sig),
            next_block = block_number,
            retry = is_retry_candidate(deploy),
            in_scope_recovery = selected_in_scope_recovery_sigs.contains(&deploy.sig),
            valid_after_block = deploy.data.valid_after_block_number,
            "deploy lifecycle"
        );
    }
    let would_select_legacy_bytes = retry_selection
        .selected_bytes
        .saturating_add(ordinary_selection.selected_bytes)
        .saturating_add(in_scope_recovery_selection.selected_bytes);
    let selected_user_deploy_bytes = if eligible_offered {
        0
    } else {
        would_select_legacy_bytes
    };
    let deferred_user_deploy_bytes = retry_selection
        .deferred_bytes
        .saturating_add(ordinary_selection.deferred_bytes)
        .saturating_add(in_scope_recovery_selection.deferred_bytes)
        .saturating_add(if eligible_offered {
            would_select_legacy_bytes
        } else {
            0
        });
    let byte_cap_hit = retry_selection.byte_capped
        || ordinary_selection.byte_capped
        || in_scope_recovery_selection.byte_capped;
    let selected_retry_count = selected
        .iter()
        .filter(|deploy| is_retry_candidate(deploy))
        .count();
    let selected_in_scope_recovery_count = selected
        .iter()
        .filter(|deploy| selected_in_scope_recovery_sigs.contains(&deploy.sig))
        .count();
    let selected_ordinary_count = selected
        .iter()
        .filter(|deploy| {
            !is_retry_candidate(deploy) && !selected_in_scope_recovery_sigs.contains(&deploy.sig)
        })
        .count();
    let deferred = retry_candidate_count.saturating_sub(selected_retry_count)
        + ordinary_candidates
            .len()
            .saturating_sub(selected_ordinary_count)
        + in_scope_recovery_candidates
            .len()
            .saturating_sub(selected_in_scope_recovery_count);
    let cap_hit = eligible_offered || retry_capped || ordinary_capped || in_scope_recovery_capped;
    record_ordinary_admission(
        allow_ordinary_deploys,
        ordinary_candidates.len(),
        selected_ordinary_count,
    );
    record_selected_deploy_ages(
        selected.iter().map(|deploy| deploy.data.time_stamp),
        current_time_millis,
    );
    if ordinary_capped {
        tracing::info!(
            "Ordinary deploy selection capped for block #{}: selected={}, deferred={}, cap={}, strategy={}, selected_bytes={}, deferred_bytes={}, remaining_byte_budget={}",
            block_number,
            selected_ordinary_count,
            ordinary_candidates.len().saturating_sub(selected_ordinary_count),
            ordinary_cap,
            ordinary_selection.strategy,
            ordinary_selection.selected_bytes,
            ordinary_selection.deferred_bytes,
            total_byte_budget.saturating_sub(retry_selection.selected_bytes)
        );
    }
    if !selected_in_scope_recovery_sigs.is_empty() || in_scope_recovery_capped {
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "In-scope deploy recovery selection for block #{}: selected={}, deferred={}, cap={}, strategy={}, selected_bytes={}, deferred_bytes={}, remaining_byte_budget={}",
            block_number,
            selected_in_scope_recovery_count,
            in_scope_recovery_candidates.len().saturating_sub(selected_in_scope_recovery_count),
            in_scope_recovery_cap,
            in_scope_recovery_selection.strategy,
            in_scope_recovery_selection.selected_bytes,
            in_scope_recovery_selection.deferred_bytes,
            total_byte_budget
                .saturating_sub(retry_selection.selected_bytes)
                .saturating_sub(ordinary_selection.selected_bytes)
        );
    }
    if byte_cap_hit {
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Deploy selection byte budget capped block #{}: selected_bytes={}, deferred_bytes={}, byte_budget={}, selected={}, deferred={}",
            block_number,
            selected_user_deploy_bytes,
            deferred_user_deploy_bytes,
            total_byte_budget,
            selected.len(),
            deferred
        );
    }

    if tracing::enabled!(target: "f1r3fly.merge.cpps", tracing::Level::DEBUG) {
        for d in &future_deploys {
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "prepare_user_deploys.FILTER",
                deploy = %hex::encode(&d.sig[..8.min(d.sig.len())]),
                decision = "filtered",
                reason = "future",
                "merge.cpps: deploy filter decision"
            );
        }
        for d in &block_expired_deploys {
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "prepare_user_deploys.FILTER",
                deploy = %hex::encode(&d.sig[..8.min(d.sig.len())]),
                decision = "filtered",
                reason = "block-expired",
                "merge.cpps: deploy filter decision"
            );
        }
        for d in &time_expired_deploys {
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "prepare_user_deploys.FILTER",
                deploy = %hex::encode(&d.sig[..8.min(d.sig.len())]),
                decision = "filtered",
                reason = "time-expired",
                "merge.cpps: deploy filter decision"
            );
        }
        for d in already_in_scope
            .iter()
            .filter(|d| !selected_in_scope_recovery_sigs.contains(&d.sig))
        {
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "prepare_user_deploys.FILTER",
                deploy = %hex::encode(&d.sig[..8.min(d.sig.len())]),
                decision = "filtered",
                reason = "already-in-scope (repeat_deploy / deploys_in_scope, non-stale)",
                "merge.cpps: deploy filter decision"
            );
        }
        for d in &valid_unique {
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "prepare_user_deploys.FILTER",
                deploy = %hex::encode(&d.sig[..8.min(d.sig.len())]),
                decision = "selected-candidate",
                reason = "passed expiry + scope filters",
                "merge.cpps: deploy filter decision"
            );
        }
    }

    // Log deploy selection details when there are any deploys in the pool
    if !unfinalized.is_empty() || !casper_snapshot.deploys_in_scope.is_empty() {
        tracing::info!(
            "Deploy selection for block #{}: pool={}, future={} (validAfterBlockNumber >= {}), \
             blockExpired={} (validAfterBlockNumber <= {}), timeExpired={} (expirationTimestamp <= {}), \
             valid={}, alreadyInScope={}, selected={}",
            block_number,
            unfinalized.len(),
            future_deploys.len(),
            block_number,
            block_expired_deploys.len(),
            earliest_block_number,
            time_expired_deploys.len(),
            current_time_millis,
            valid_count,
            already_in_scope_count,
            selected.len()
        );
    }

    // Log details for filtered-out deploys (to help debug why deploys aren't included)
    for d in &future_deploys {
        tracing::warn!(
            "Deploy {}... FILTERED (future): validAfterBlockNumber={} >= currentBlock={}",
            deploy_sig_prefix(&d.sig),
            d.data.valid_after_block_number,
            block_number
        );
    }
    for d in &block_expired_deploys {
        tracing::warn!(
            "Deploy {}... FILTERED (block-expired): validAfterBlockNumber={} <= earliestBlock={}",
            deploy_sig_prefix(&d.sig),
            d.data.valid_after_block_number,
            earliest_block_number
        );
    }
    for d in &time_expired_deploys {
        tracing::warn!(
            "Deploy {}... FILTERED (time-expired): expirationTimestamp={:?} <= currentTime={}",
            deploy_sig_prefix(&d.sig),
            d.data.expiration_timestamp,
            current_time_millis
        );
    }
    for d in already_in_scope
        .iter()
        .filter(|d| !selected_in_scope_recovery_sigs.contains(&d.sig))
    {
        tracing::warn!(
            "Deploy {}... FILTERED (already in scope): deploy already exists in DAG within lifespan window",
            deploy_sig_prefix(&d.sig)
        );
    }

    // Remove all expired deploys from storage to prevent them from triggering
    // future proposals. Combine block-expired and time-expired, avoiding
    // duplicates. Removal is irreversible, so block-expiry removal of RETRY
    // work requires the floor bound — with no derivable floor, retry work is
    // excluded here and re-judged next round (delay, never loss); its
    // admission-side filter above already deferred on the same fact.
    let all_expired: HashSet<&Signed<DeployData>> = block_expired_deploys
        .iter()
        .filter(|d| floor_expiry_bound.is_some() || !is_retry_sig(&d.sig))
        .chain(time_expired_deploys.iter())
        .cloned()
        .collect();
    if !all_expired.is_empty() {
        for deploy in &all_expired {
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = "storage_and_buffer_removed",
                deploy_sig = %hex::encode(&deploy.sig),
                reason = "expired",
                block_expired = block_expired_deploys.iter().any(|item| item.sig == deploy.sig),
                time_expired = time_expired_deploys.iter().any(|item| item.sig == deploy.sig),
                valid_after_block = deploy.data.valid_after_block_number,
                floor_expiry_bound = ?floor_expiry_bound,
                next_block = block_number,
                "deploy lifecycle"
            );
        }
        tracing::info!(
            "Removing {} expired deploy(s) from storage and rejected-deploy buffer",
            all_expired.len()
        );
        let expired_list: Vec<Signed<DeployData>> = all_expired.into_iter().cloned().collect();
        deploy_storage.remove(expired_list.clone())?;

        // Also purge expired sigs from the rejected-deploy buffer.
        // Reads above already filter expired sigs out of `valid_unique`, so
        // they don't get re-proposed, but on-disk LMDB entries persist
        // unless explicitly removed. Without this, a sustained-load
        // adversary that keeps generating conflicts can grow the buffer
        // unbounded.
        let buffer_guard = rejected_deploy_buffer.lock()?;
        buffer_guard.remove(expired_list)?;
    }

    if tracing::enabled!(target: "f1r3fly.merge.cpps", tracing::Level::DEBUG) {
        let chosen: Vec<String> = selected
            .iter()
            .map(|d| hex::encode(&d.sig[..8.min(d.sig.len())]))
            .collect();
        tracing::debug!(
            target: "f1r3fly.merge.cpps",
            step = "prepare_user_deploys.CHOSEN",
            block_number,
            count = selected.len(),
            cap_hit,
            ordinary_cap,
            in_scope_recovery_cap,
            ordinary_strategy = ordinary_selection.strategy,
            in_scope_recovery_strategy = in_scope_recovery_selection.strategy,
            deferred,
            selected_user_deploy_bytes,
            deferred_user_deploy_bytes,
            byte_cap_hit,
            chosen = ?chosen,
            "merge.cpps: final deploy set chosen for block"
        );
    }

    let mut selected_candidates: Vec<PendingDeployCandidate> = selected
        .iter()
        .cloned()
        .map(PendingDeployCandidate::Legacy)
        .collect();
    let mut selected_ordinary_count = selected_ordinary_count;
    let mut selected_user_deploy_bytes = selected_user_deploy_bytes;
    let mut deferred_user_deploy_bytes = deferred_user_deploy_bytes;
    let mut cap_hit = cap_hit;
    let mut byte_cap_hit = byte_cap_hit;
    // Changed by DR-134 (DR-65, O-4): a batch has no alternates. A failing
    // member is quarantined and the rest of the batch runs again (DR-63).
    // let mut offered_alternates = Vec::new();
    let offered_alternates = Vec::new();
    // Added by DR-116 (gap G6): the recovered offered pass, retry before ordinary
    // as in the legacy stage. At most one recovered envelope per block, as the
    // selected candidate: the pre-state guard in create_inner covers only the
    // selected candidates, so a recovered envelope never becomes an alternate.
    // Further recovered envelopes wait for later proposals.
    // Changed by DR-134 (DR-65, O-4): up to dev's retry cap of recovered
    // envelopes join the batch, under dev's skip-and-continue byte rule: an
    // envelope is admitted when it fits or when nothing is selected yet.
    // if let Some(envelope) = recovered_offered.into_iter().next() {
    //     let encoded_bytes = envelope
    //         .to_proto()
    //         .map_err(CasperError::RuntimeError)?
    //         .encoded_len();
    //     if selected_user_deploy_bytes.saturating_add(encoded_bytes) > total_byte_budget {
    //         byte_cap_hit = true;
    //         cap_hit = true;
    //     }
    //     selected_user_deploy_bytes = selected_user_deploy_bytes.saturating_add(encoded_bytes);
    for envelope in recovered_offered
        .into_iter()
        .take(RETRY_DEPLOY_REPROPOSAL_CAP)
    {
        let encoded_bytes = envelope
            .to_proto()
            .map_err(CasperError::RuntimeError)?
            .encoded_len();
        let next_bytes = selected_user_deploy_bytes.saturating_add(encoded_bytes);
        if next_bytes > total_byte_budget && !selected_candidates.is_empty() {
            byte_cap_hit = true;
            cap_hit = true;
            deferred_user_deploy_bytes = deferred_user_deploy_bytes.saturating_add(encoded_bytes);
            continue;
        }
        if next_bytes > total_byte_budget {
            byte_cap_hit = true;
            cap_hit = true;
        }
        selected_user_deploy_bytes = next_bytes;
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "selected",
            deploy_sig = %hex::encode(envelope.identity().as_bytes()),
            next_block = block_number,
            retry = true,
            in_scope_recovery = false,
            valid_after_block = envelope.body().valid_after_block_number,
            "deploy lifecycle"
        );
        selected_candidates.push(PendingDeployCandidate::Envelope(envelope));
    }
    if !eligible_offered {
        stored_offered.clear();
    }
    stored_offered.sort_by(|left, right| {
        left.body()
            .valid_after_block_number
            .cmp(&right.body().valid_after_block_number)
            .then_with(|| left.body().time_stamp.cmp(&right.body().time_stamp))
            .then_with(|| left.identity().as_bytes().cmp(right.identity().as_bytes()))
    });
    for envelope in stored_offered {
        let identity: Bytes = envelope.identity().as_bytes().to_vec().into();
        let body = envelope.body();
        if body.is_expired_at(current_time_millis)
            || body.valid_after_block_number <= earliest_block_number
        {
            if let models::rust::deploy_id::DeployLookupId::V6(deploy_id) = envelope.identity() {
                deploy_storage_guard.remove_envelope_by_id(deploy_id)?;
            }
            continue;
        }
        // Changed by DR-116 (gap G6): a buffered identity stays out of the
        // ordinary lane, as legacy buffered deploys do.
        if !allow_ordinary_deploys
            || body.valid_after_block_number >= block_number
            || canonical_won.contains(&identity)
            || casper_snapshot.deploys_in_scope.contains(&identity)
            || buffered_offered_ids.contains(&identity)
        {
            continue;
        }
        let encoded_bytes = envelope
            .to_proto()
            .map_err(CasperError::RuntimeError)?
            .encoded_len();
        // Changed by DR-134 (DR-65, O-4): the stored offers join the batch up
        // to the block caps below, so no offer becomes an alternate.
        // if !selected_candidates.is_empty() {
        //     deferred_user_deploy_bytes = deferred_user_deploy_bytes.saturating_add(encoded_bytes);
        //     if offered_alternates.len() < ordinary_cap.saturating_sub(1) {
        //         offered_alternates.push(envelope);
        //     }
        //     continue;
        // }
        if selected_ordinary_count >= ordinary_cap || selected_candidates.len() >= max_user_deploys
        {
            cap_hit = true;
            deferred_user_deploy_bytes = deferred_user_deploy_bytes.saturating_add(encoded_bytes);
            continue;
        }
        let exceeds_byte_budget =
            selected_user_deploy_bytes.saturating_add(encoded_bytes) > total_byte_budget;
        if exceeds_byte_budget && !selected_candidates.is_empty() {
            byte_cap_hit = true;
            cap_hit = true;
            deferred_user_deploy_bytes = deferred_user_deploy_bytes.saturating_add(encoded_bytes);
            continue;
        }
        if exceeds_byte_budget {
            byte_cap_hit = true;
            cap_hit = true;
        }
        selected_user_deploy_bytes = selected_user_deploy_bytes.saturating_add(encoded_bytes);
        selected_ordinary_count += 1;
        selected_candidates.push(PendingDeployCandidate::Envelope(envelope));
    }
    Ok(PreparedUserDeploys {
        deploys: selected,
        selected_candidates,
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3).
        // offered_legacy_fallback,
        offered_alternates,
        effective_cap: ordinary_cap,
        cap_hit,
        selected_retry_count,
        selected_ordinary_count,
        selected_in_scope_recovery_count,
        selected_in_scope_recovery_sigs,
        already_in_scope_count,
        selected_user_deploy_bytes,
        deferred_user_deploy_bytes,
        byte_cap_hit,
    })
}

/// The height bounds every unfinalized-cone walk prunes at: the LFB's height (when
/// this node holds the LFB) and the first height a deploy could still be live at.
struct UnfinalizedConeBounds {
    last_finalized_block_number: Option<i64>,
    earliest_block_number: i64,
}

fn unfinalized_cone_bounds(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
) -> Result<UnfinalizedConeBounds, CasperError> {
    let last_finalized_block_number =
        held_block_facts(block_store, &casper_snapshot.last_finalized_block)?
            .map(|facts| facts.block_number);
    let current_block_number = casper_snapshot
        .max_block_num
        .checked_add(1)
        .ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "max_block_num overflow: {} + 1 wraps i64",
                casper_snapshot.max_block_num
            ))
        })?;
    Ok(UnfinalizedConeBounds {
        last_finalized_block_number,
        earliest_block_number: current_block_number
            .saturating_sub(casper_snapshot.on_chain_state.shard_conf.deploy_lifespan),
    })
}

/// Depth-first walk of the unfinalized cone below `roots`, reading cached block
/// facts. A block is skipped, and not descended through, when it is the LFB, is
/// finalized, is not held, or is at or below either bound. `visit` returns
/// `false` to stop the walk.
fn walk_unfinalized_cone(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    roots: &[BlockHash],
    bounds: &UnfinalizedConeBounds,
    mut visit: impl FnMut(&BlockHash, &BlockFacts) -> bool,
) -> Result<(), CasperError> {
    in_blocking(|| {
        let mut stack: Vec<BlockHash> = roots.to_vec();
        let mut seen: HashSet<BlockHash> = HashSet::new();
        while let Some(block_hash) = stack.pop() {
            if !seen.insert(block_hash.clone())
                || block_hash == casper_snapshot.last_finalized_block
                || casper_snapshot.dag.is_finalized(&block_hash)?
            {
                continue;
            }
            let Some(facts) = held_block_facts(block_store, &block_hash)? else {
                continue;
            };
            if bounds
                .last_finalized_block_number
                .is_some_and(|lfb_number| facts.block_number <= lfb_number)
                || facts.block_number <= bounds.earliest_block_number
            {
                continue;
            }
            if !visit(&block_hash, &facts) {
                return Ok(());
            }
            stack.extend(facts.parents.iter().cloned());
        }
        Ok(())
    })
}

fn parent_hashes(casper_snapshot: &CasperSnapshot) -> Vec<BlockHash> {
    casper_snapshot
        .parents
        .iter()
        .map(|parent| parent.block_hash.clone())
        .collect()
}

fn scope_has_unfinalized_user_deploys(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
) -> Result<bool, CasperError> {
    let bounds = unfinalized_cone_bounds(casper_snapshot, block_store)?;
    let mut found = false;
    walk_unfinalized_cone(
        casper_snapshot,
        block_store,
        &parent_hashes(casper_snapshot),
        &bounds,
        |_, facts| {
            found = !facts.deploy_sigs.is_empty();
            !found
        },
    )?;
    Ok(found)
}

fn newer_branch_deploy_info(
    current: Option<BranchDeployInfo>,
    candidate: BranchDeployInfo,
) -> Option<BranchDeployInfo> {
    match current {
        Some(existing)
            if existing.block_number > candidate.block_number
                || (existing.block_number == candidate.block_number
                    && (existing.timestamp > candidate.timestamp
                        || (existing.timestamp == candidate.timestamp
                            && existing.sender.as_ref() >= candidate.sender.as_ref()))) =>
        {
            Some(existing)
        }
        _ => Some(candidate),
    }
}

/// The newest deploy-carrying block in the unfinalized cone below `root_hash`,
/// unclassified.
fn branch_unfinalized_user_deploy_info(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    root_hash: &BlockHash,
    bounds: &UnfinalizedConeBounds,
) -> Result<Option<BranchDeployInfo>, CasperError> {
    let mut latest = None;
    walk_unfinalized_cone(
        casper_snapshot,
        block_store,
        std::slice::from_ref(root_hash),
        bounds,
        |block_hash, facts| {
            if !facts.deploy_sigs.is_empty() {
                latest = newer_branch_deploy_info(latest.take(), BranchDeployInfo {
                    block_hash: block_hash.clone(),
                    sender: facts.sender.clone(),
                    block_number: facts.block_number,
                    timestamp: facts.timestamp,
                    deploy_sig_count: facts.deploy_sigs.len(),
                    new_sig_count: 0,
                    recycled_sig_count: 0,
                });
            }
            true
        },
    )?;
    Ok(latest)
}

/// Counts which of `info`'s deploy sigs appear nowhere else in the unfinalized
/// cone below every snapshot parent.
fn classify_branch_deploy_info(
    mut info: BranchDeployInfo,
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    bounds: &UnfinalizedConeBounds,
) -> Result<BranchDeployInfo, CasperError> {
    let Some(facts) = held_block_facts(block_store, &info.block_hash)? else {
        return Ok(info);
    };
    let deploy_sigs: HashSet<&Bytes> = facts.deploy_sigs.iter().collect();
    let mut visible_sigs: HashSet<Bytes> = HashSet::new();
    walk_unfinalized_cone(
        casper_snapshot,
        block_store,
        &parent_hashes(casper_snapshot),
        bounds,
        |block_hash, facts| {
            if block_hash != &info.block_hash {
                visible_sigs.extend(facts.deploy_sigs.iter().cloned());
            }
            true
        },
    )?;
    let new_sig_count = deploy_sigs
        .iter()
        .filter(|sig| !visible_sigs.contains(**sig))
        .count();
    info.deploy_sig_count = deploy_sigs.len();
    info.new_sig_count = new_sig_count;
    info.recycled_sig_count = deploy_sigs.len().saturating_sub(new_sig_count);
    Ok(info)
}

fn storage_has_unresolved_in_scope_deploys(
    casper_snapshot: &CasperSnapshot,
    stored_deploys: &HashSet<Signed<DeployData>>,
) -> bool {
    stored_deploys
        .iter()
        .any(|deploy| casper_snapshot.deploys_in_scope.contains(&deploy.sig))
}

/// The slashes a bonded proposer's block issues: one for each offender whose
/// equivocation this node holds and that still has stake at the block's
/// floor, bonded or in quarantine.
async fn prepare_slashing_deploys(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    runtime_manager: &RuntimeManager,
    floor_ctx: Option<&FloorContext>,
    validator_identity: &ValidatorIdentity,
    seq_num: i32,
) -> Result<Vec<SlashDeploy>, CasperError> {
    let self_id = Bytes::copy_from_slice(&validator_identity.public_key.bytes);

    // An unbonded proposer's block is rejected at admission
    // (`block_sender_has_weight`), so it issues no slashes.
    let proposer_bond = casper_snapshot
        .on_chain_state
        .bonds_map
        .get(&self_id)
        .cloned()
        .unwrap_or_default();
    if proposer_bond <= BigInt::from(0) {
        return Ok(Vec::new());
    }
    let Some(floor_ctx) = floor_ctx else {
        return Ok(Vec::new());
    };
    let slashable = runtime_manager
        .slashable_stakes(&floor_ctx.floor_state)
        .await?;

    let slash_candidates = authorized_slash_candidates(casper_snapshot, block_store, &slashable)?;

    // `authorized_slash_candidates` documents an at-most-one-per-offender
    // invariant via its `BTreeMap<Validator, …>` accumulator. Enforce the
    // contract at the boundary — a duplicate would ship an invalid block, so
    // it must fail this propose in every build, not only under debug.
    {
        let mut offenders: Vec<&prost::bytes::Bytes> =
            slash_candidates.iter().map(|c| &c.offender).collect();
        offenders.sort();
        let original_len = offenders.len();
        offenders.dedup();
        if offenders.len() != original_len {
            return Err(CasperError::RuntimeError(
                "authorized slash candidates contain a duplicate offender".to_string(),
            ));
        }
    }

    // Slash deploys are not persisted: each is rebuilt from the equivocation
    // pairs the DAG metadata holds.
    Ok(slash_candidates
        .into_iter()
        .map(|candidate| {
            tracing::info!(
                target: "f1r3fly.slashing",
                offender = %pretty_printer::PrettyPrinter::build_string_bytes(&candidate.offender),
                "Issuing slashing deploy"
            );
            SlashDeploy::new(
                candidate.evidence,
                validator_identity.public_key.clone(),
                seq_num,
            )
        })
        .collect())
}

fn prepare_dummy_deploy(
    block_number: i64,
    shard_id: String,
    dummy_deploy_opt: Option<(PrivateKey, String)>,
) -> Result<Vec<Signed<DeployData>>, CasperError> {
    match dummy_deploy_opt {
        Some((private_key, term)) => {
            let deploy = construct_deploy::source_deploy_now(
                term,
                Some(private_key),
                Some(block_number - 1),
                Some(shard_id),
            )
            .map_err(|e| {
                CasperError::RuntimeError(format!("Failed to create dummy deploy: {}", e))
            })?;
            Ok(vec![deploy])
        }
        None => Ok(Vec::new()),
    }
}

fn extract_deploy_sig_from_refund_failure(msg: &str) -> Option<Vec<u8>> {
    let marker = "deploy_sig=";
    let start = msg.find(marker)? + marker.len();
    let tail = &msg[start..];
    let end = tail.find(',').unwrap_or(tail.len());
    let sig_hex = tail[..end].trim();
    hex::decode(sig_hex).ok()
}

fn quarantine_refund_failure_deploy(
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    failure_msg: &str,
) -> Result<(bool, bool), CasperError> {
    let Some(sig) = extract_deploy_sig_from_refund_failure(failure_msg) else {
        return Ok((false, false));
    };
    quarantine_deploy(&deploy_storage, &rejected_deploy_buffer, &sig)
}

fn quarantine_deploy(
    deploy_storage: &KeyValueDeployStorage,
    rejected_deploy_buffer: &Mutex<KeyValueRejectedDeployBuffer>,
    sig: &[u8],
) -> Result<(bool, bool), CasperError> {
    let removed_from_deploy_storage = deploy_storage
        .remove_by_sig(sig)
        .map_err(CasperError::from)?;
    let removed_from_rejected_buffer = rejected_deploy_buffer
        .lock()?
        .remove_by_sig(sig)
        .map_err(CasperError::from)?;

    Ok((removed_from_deploy_storage, removed_from_rejected_buffer))
}

#[cfg(test)]
fn drain_selected_deploys_from_rejected_buffer(
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    deploys: &[Signed<DeployData>],
) -> Result<usize, CasperError> {
    let guard = rejected_deploy_buffer.lock()?;
    let mut removed = 0usize;
    for deploy in deploys {
        if guard
            .remove_by_sig(&deploy.sig)
            .map_err(CasperError::from)?
        {
            removed += 1;
        }
    }
    Ok(removed)
}

/// Packaging a recovered deploy removes its ORDINARY deploy-storage copy
/// (the buffer is the tracking home for merge-rejected work) but deliberately
/// leaves the rejected-buffer entry in place. The packaged block is not yet
/// canonical — if fork choice leaves it behind, the buffer entry is the only
/// re-proposable copy. Buffer entries are purged only when their sig is
/// finalized-won (see the terminal purge in `prepare_user_deploys_with_policy`)
/// or expired.
fn drain_selected_recovered_deploys_from_deploy_storage(
    deploy_storage: &Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    deploys: &[Signed<DeployData>],
) -> Result<usize, CasperError> {
    let selected_recovered: Vec<Signed<DeployData>> = {
        let guard = rejected_deploy_buffer.lock()?;
        let mut out = Vec::new();
        for deploy in deploys {
            if guard.contains_sig(&deploy.sig).map_err(CasperError::from)? {
                out.push(deploy.clone());
            }
        }
        out
    };
    if selected_recovered.is_empty() {
        return Ok(0);
    }

    let mut removed_from_storage = 0usize;
    {
        let storage = deploy_storage;
        for deploy in &selected_recovered {
            if storage
                .remove_by_sig(&deploy.sig)
                .map_err(CasperError::from)?
            {
                tracing::info!(
                    target: "f1r3fly.casper.deploy_lifecycle",
                    event = "storage_removed",
                    deploy_sig = %hex::encode(&deploy.sig),
                    reason = "recovery_carrier_packaged",
                    buffer_retained = true,
                    "deploy lifecycle"
                );
                removed_from_storage += 1;
            }
        }
    }

    Ok(removed_from_storage)
}

/// Removes the ordinary deploy-storage copies of recovered deploys whose sig
/// already shows a canonical win in the parent scope. The rejected-buffer
/// entry is NOT touched here: a canonical-but-unfinalized win can still be
/// orphaned, and the buffer entry must remain re-proposable until the win is
/// finalized (terminal purge in `prepare_user_deploys_with_policy`).
fn purge_recovered_already_in_scope(
    deploy_storage: &KeyValueDeployStorage,
    deploys: &[Signed<DeployData>],
    recovered_sigs: &HashSet<Bytes>,
) -> Result<usize, CasperError> {
    let recovered_done: Vec<Signed<DeployData>> = deploys
        .iter()
        .filter(|deploy| recovered_sigs.contains(&deploy.sig))
        .cloned()
        .collect();
    if recovered_done.is_empty() {
        return Ok(0);
    }

    deploy_storage
        .remove(recovered_done.clone())
        .map_err(CasperError::from)?;
    Ok(recovered_done.len())
}

fn current_proposal_validators(casper_snapshot: &CasperSnapshot) -> Vec<Validator> {
    let mut validators: Vec<Validator> =
        if !casper_snapshot.on_chain_state.active_validators.is_empty() {
            casper_snapshot.on_chain_state.active_validators.clone()
        } else {
            casper_snapshot
                .on_chain_state
                .bonds_map
                .iter()
                .filter(|(_, stake)| **stake > BigInt::from(0))
                .map(|(validator, _)| validator.clone())
                .collect()
        };
    validators.sort();
    validators
}

fn deploy_inclusion_progress(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
) -> Result<DeployInclusionProgress, CasperError> {
    let validators = current_proposal_validators(casper_snapshot);
    let bounds = unfinalized_cone_bounds(casper_snapshot, block_store)?;
    let mut latest = None;
    for parent in &casper_snapshot.parents {
        if parent.sender.is_empty()
            || (!validators.is_empty() && !validators.iter().any(|v| v == &parent.sender))
        {
            continue;
        }

        if let Some(info) = branch_unfinalized_user_deploy_info(
            casper_snapshot,
            block_store,
            &parent.block_hash,
            &bounds,
        )? {
            latest = newer_branch_deploy_info(latest, info);
        }
    }
    // The choice above reads only height, timestamp and sender, so only the
    // winner needs classifying.
    let latest = latest
        .map(|info| classify_branch_deploy_info(info, casper_snapshot, block_store, &bounds))
        .transpose()?;

    if let Some(info) = latest {
        let leader = if !info.sender.is_empty()
            && (validators.is_empty() || validators.iter().any(|v| v == &info.sender))
        {
            Some(info.sender.clone())
        } else {
            current_proposal_validators(casper_snapshot)
                .first()
                .cloned()
        };
        return Ok(DeployInclusionProgress {
            leader,
            latest_deploy: Some(info),
        });
    }

    if scope_has_unfinalized_user_deploys(casper_snapshot, block_store)? {
        return Ok(DeployInclusionProgress {
            leader: current_proposal_validators(casper_snapshot)
                .first()
                .cloned(),
            latest_deploy: None,
        });
    }

    Ok(DeployInclusionProgress::default())
}

#[cfg(test)]
fn deploy_inclusion_progress_is_stale(
    progress: &DeployInclusionProgress,
    next_block_num: i64,
    now_millis: i64,
) -> bool {
    deploy_inclusion_progress_staleness(progress, next_block_num, now_millis).stale
}

fn deploy_inclusion_progress_staleness(
    progress: &DeployInclusionProgress,
    next_block_num: i64,
    now_millis: i64,
) -> DeployInclusionStaleness {
    match &progress.latest_deploy {
        Some(info) => {
            let block_or_time_stale = next_block_num.saturating_sub(info.block_number)
                >= DEPLOY_INCLUSION_LEASE_BLOCKS
                || now_millis.saturating_sub(info.timestamp) >= DEPLOY_INCLUSION_LEASE_MILLIS;
            let signature_stale = info.deploy_sig_count > 0 && info.new_sig_count == 0;
            DeployInclusionStaleness {
                stale: block_or_time_stale || signature_stale,
                block_or_time_stale,
                signature_stale,
                missing_deploy_metadata: false,
            }
        }
        None => DeployInclusionStaleness {
            stale: progress.leader.is_some(),
            block_or_time_stale: false,
            signature_stale: false,
            missing_deploy_metadata: progress.leader.is_some(),
        },
    }
}

/// Added by DR-116 (gap G6): `fresh_local_deploy_stats` for offered
/// envelopes, with the same filters in the same order. A validator that is not
/// the deploy-inclusion leader reads it to admit its own fresh work.
#[allow(clippy::too_many_arguments)]
fn fresh_local_envelope_stats(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    stored: &[&DeployEnvelope],
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    block_store: &KeyValueBlockStore,
    floor_ctx: Option<&FloorContext>,
    limits: OfferedFundedProtocolLimits,
) -> Result<FreshLocalDeployStats, CasperError> {
    if stored.is_empty() {
        return Ok(FreshLocalDeployStats::default());
    }
    let buffered_ids: HashSet<Bytes> = rejected_deploy_buffer
        .lock()?
        .read_all_envelopes(limits.envelope)?
        .iter()
        .map(|envelope| envelope.identity().as_bytes().to_vec().into())
        .collect();
    // Changed by the dev merge of 2026-11-18 (DR-138): dev moved the deploy window
    // to `models` (4241bab3c).
    // let earliest_block_number = crate::rust::util::deploy_window::earliest_valid_after(
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        block_number,
        casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
    )?;
    let candidates: Vec<&DeployEnvelope> = stored
        .iter()
        .copied()
        .filter(|envelope| {
            let identity = envelope.identity().as_bytes();
            let body = envelope.body();
            !buffered_ids.contains(identity)
                && !casper_snapshot.deploys_in_scope.contains(identity)
                && body.valid_after_block_number < block_number
                && body.valid_after_block_number > earliest_block_number
                && !body.is_expired_at(current_time_millis)
        })
        .collect();
    if candidates.is_empty() {
        return Ok(FreshLocalDeployStats::default());
    }
    let canonical_scan_floor = candidates
        .iter()
        .map(|envelope| envelope.body().valid_after_block_number)
        .min()
        .map(|h| h.min(earliest_block_number))
        .unwrap_or(earliest_block_number);
    let canonical_won = canonical_won_over_parents(
        floor_ctx,
        casper_snapshot,
        block_store,
        canonical_scan_floor,
    )?;
    let mut count = 0usize;
    let mut oldest_time = None;
    for envelope in candidates {
        if canonical_won.contains(envelope.identity().as_bytes()) {
            continue;
        }
        let time_stamp = envelope.body().time_stamp;
        count += 1;
        oldest_time = Some(
            oldest_time
                .map(|current: i64| current.min(time_stamp))
                .unwrap_or(time_stamp),
        );
    }
    Ok(FreshLocalDeployStats {
        count,
        oldest_age_millis: oldest_time
            .map(|time_stamp| current_time_millis.saturating_sub(time_stamp))
            .unwrap_or(0),
    })
}

#[allow(clippy::too_many_arguments)]
fn fresh_local_deploy_stats(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    stored_deploys: &HashSet<Signed<DeployData>>,
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    block_store: &KeyValueBlockStore,
    floor_ctx: Option<&FloorContext>,
    _offered_limits: Option<OfferedFundedProtocolLimits>,
) -> Result<FreshLocalDeployStats, CasperError> {
    if stored_deploys.is_empty() {
        return Ok(FreshLocalDeployStats::default());
    }
    let buffered_sigs: HashSet<Bytes> = rejected_deploy_buffer
        .lock()?
        .read_all()?
        .into_iter()
        .map(|deploy| deploy.sig)
        .collect();
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        block_number,
        casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
    )?;
    let candidates: HashSet<&Signed<DeployData>> = stored_deploys
        .iter()
        .filter(|deploy| {
            !buffered_sigs.contains(&deploy.sig)
                && !casper_snapshot.deploys_in_scope.contains(&deploy.sig)
                && not_future_deploy(block_number, &deploy.data)
                && not_expired_deploy(earliest_block_number, &deploy.data)
                && !deploy.data.is_expired_at(current_time_millis)
        })
        .collect();
    if candidates.is_empty() {
        return Ok(FreshLocalDeployStats::default());
    }
    let canonical_scan_floor = candidates
        .iter()
        .map(|d| d.data.valid_after_block_number)
        .min()
        .map(|h| h.min(earliest_block_number))
        .unwrap_or(earliest_block_number);
    let canonical_won = canonical_won_over_parents(
        floor_ctx,
        casper_snapshot,
        block_store,
        canonical_scan_floor,
    )?;
    let mut count = 0usize;
    let mut oldest_time = None;
    for deploy in candidates {
        if canonical_won.contains(&deploy.sig) {
            continue;
        }
        count += 1;
        oldest_time = Some(
            oldest_time
                .map(|current: i64| current.min(deploy.data.time_stamp))
                .unwrap_or(deploy.data.time_stamp),
        );
    }
    Ok(FreshLocalDeployStats {
        count,
        oldest_age_millis: oldest_time
            .map(|time_stamp| current_time_millis.saturating_sub(time_stamp))
            .unwrap_or(0),
    })
}

fn in_scope_local_deploy_stats(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    stored_deploys: &HashSet<Signed<DeployData>>,
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    block_store: &KeyValueBlockStore,
    floor_ctx: Option<&FloorContext>,
) -> Result<InScopeLocalDeployStats, CasperError> {
    if stored_deploys.is_empty() {
        return Ok(InScopeLocalDeployStats::default());
    }
    let buffered_sigs: HashSet<Bytes> = rejected_deploy_buffer
        .lock()?
        .read_all()?
        .into_iter()
        .map(|deploy| deploy.sig)
        .collect();
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        block_number,
        casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
    )?;
    let candidates: HashSet<&Signed<DeployData>> = stored_deploys
        .iter()
        .filter(|deploy| {
            !buffered_sigs.contains(&deploy.sig)
                && casper_snapshot.deploys_in_scope.contains(&deploy.sig)
                && !casper_snapshot.rejected_in_scope.contains(&deploy.sig)
                && not_future_deploy(block_number, &deploy.data)
                && not_expired_deploy(earliest_block_number, &deploy.data)
                && !deploy.data.is_expired_at(current_time_millis)
        })
        .collect();
    if candidates.is_empty() {
        return Ok(InScopeLocalDeployStats::default());
    }
    let canonical_scan_floor = candidates
        .iter()
        .map(|d| d.data.valid_after_block_number)
        .min()
        .map(|h| h.min(earliest_block_number))
        .unwrap_or(earliest_block_number);
    let canonical_won = canonical_won_over_parents(
        floor_ctx,
        casper_snapshot,
        block_store,
        canonical_scan_floor,
    )?;
    let mut count = 0usize;
    let mut stranded_count = 0usize;
    let mut oldest_time = None;
    for deploy in candidates {
        if canonical_won.contains(&deploy.sig) {
            continue;
        }
        count += 1;
        stranded_count += 1;
        oldest_time = Some(
            oldest_time
                .map(|current: i64| current.min(deploy.data.time_stamp))
                .unwrap_or(deploy.data.time_stamp),
        );
    }
    Ok(InScopeLocalDeployStats {
        count,
        oldest_age_millis: oldest_time
            .map(|time_stamp| current_time_millis.saturating_sub(time_stamp))
            .unwrap_or(0),
        stranded_count,
    })
}

/// Admission-time recoverability check: does the rejected-deploy buffer hold
/// at least one deploy worth re-proposing from THIS proposer's perspective?
/// Runs after snapshot completion, so it refines the block-number window with
/// the scope sets (clean-in-scope deploys excluded; rejected-in-scope deploys
/// keep recovery eligibility past the window).
///
/// Cost: O(1) when the buffer is empty (the common steady state); otherwise
/// one canonical-won scan bounded below by `scan_floor` (never deeper than
/// the deploy-lifespan window).
fn rejected_buffer_has_recoverable_deploys(
    casper_snapshot: &CasperSnapshot,
    block_number: i64,
    current_time_millis: i64,
    rejected_deploy_buffer: &Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    block_store: &KeyValueBlockStore,
    floor_ctx: Option<&FloorContext>,
) -> Result<bool, CasperError> {
    let buffered_deploys = {
        let buffer_guard = rejected_deploy_buffer.lock()?;
        if !buffer_guard.non_empty()? {
            return Ok(false);
        }
        buffer_guard.read_all()?
    };
    if buffered_deploys.is_empty() {
        return Ok(false);
    }
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        block_number,
        casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
    )?;
    // Buffered work is retry work: its window reads the FLOOR clock, so a
    // floor-window-closed entry no longer counts as a recovery backlog and
    // cannot hold admission in recovery mode.
    let window_bound = floor_ctx
        .map(|ctx| {
            models::rust::deploy_window::earliest_valid_after(
                ctx.floor.block_number,
                casper_snapshot.on_chain_state.shard_conf.deploy_lifespan,
            )
        })
        .transpose()?
        .unwrap_or(earliest_block_number);
    let candidates: Vec<_> = buffered_deploys
        .iter()
        .filter(|deploy| {
            let rejected_in_scope = casper_snapshot.rejected_in_scope.contains(&deploy.sig);
            let clean_in_scope =
                casper_snapshot.deploys_in_scope.contains(&deploy.sig) && !rejected_in_scope;
            !clean_in_scope
                && not_future_deploy(block_number, &deploy.data)
                && !deploy.data.is_expired_at(current_time_millis)
                && not_expired_deploy(window_bound, &deploy.data)
        })
        .collect();
    if candidates.is_empty() {
        return Ok(false);
    }
    let scan_floor = candidates
        .iter()
        .map(|d| d.data.valid_after_block_number)
        .min()
        .map(|h| h.min(earliest_block_number))
        .unwrap_or(earliest_block_number);
    let canonical_won =
        canonical_won_over_parents(floor_ctx, casper_snapshot, block_store, scan_floor)?;

    Ok(candidates
        .iter()
        .any(|deploy| !canonical_won.contains(&deploy.sig)))
}

fn with_finality_progress(
    finality_lag_stats: FinalityLagStats,
    finality_progress: &mut FinalityProgress,
) -> FinalityLagStats {
    FinalityLagStats {
        stalled: finality_progress.observe(finality_lag_stats.last_finalized_block),
        ..finality_lag_stats
    }
}

fn finality_lag_stats(
    casper_snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
) -> Result<FinalityLagStats, CasperError> {
    let last_finalized_block =
        held_block_facts(block_store, &casper_snapshot.last_finalized_block)?
            .map(|facts| facts.block_number)
            .unwrap_or(-1);
    let dag_tip = casper_snapshot.max_block_num;
    Ok(FinalityLagStats {
        dag_tip,
        last_finalized_block,
        lag: dag_tip.saturating_sub(last_finalized_block).max(0),
        stalled: false,
    })
}

fn adaptive_fallback_ordinary_deploy_cap(
    casper_snapshot: &CasperSnapshot,
    fresh_local_stats: FreshLocalDeployStats,
    finality_lag_stats: FinalityLagStats,
) -> (usize, bool) {
    let normal_cap = normal_ordinary_deploy_cap(casper_snapshot);
    if normal_cap == 0 {
        return (0, false);
    }
    let backpressure = finality_lag_stats.lag >= FINALITY_LAG_SOFT_BACKPRESSURE_BLOCKS;
    let cap = if finality_lag_stats.lag >= FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS {
        NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP
    } else if backpressure {
        NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP
    } else if fresh_local_stats.oldest_age_millis
        >= FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS
    {
        NON_LEADER_FALLBACK_MAX_ORDINARY_DEPLOY_CAP
    } else if fresh_local_stats.oldest_age_millis >= FRESH_DEPLOY_ESCALATED_ADMISSION_DELAY_MILLIS {
        NON_LEADER_FALLBACK_MEDIUM_ORDINARY_DEPLOY_CAP
    } else {
        NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP
    };
    (normal_cap.min(cap), backpressure)
}

fn adaptive_normal_ordinary_deploy_cap(
    casper_snapshot: &CasperSnapshot,
    stale_in_scope_work: bool,
    deploy_inclusion_staleness: DeployInclusionStaleness,
    finality_lag_stats: FinalityLagStats,
) -> (usize, bool) {
    let normal_cap = normal_ordinary_deploy_cap(casper_snapshot);
    if normal_cap == 0 {
        return (0, false);
    }
    let (cap, _) = normal_cap_clamp(
        stale_in_scope_work,
        deploy_inclusion_staleness,
        finality_lag_stats,
    );
    let effective = normal_cap.min(cap);
    (effective, effective < normal_cap)
}

fn normal_cap_clamp(
    stale_in_scope_work: bool,
    deploy_inclusion_staleness: DeployInclusionStaleness,
    finality_lag_stats: FinalityLagStats,
) -> (usize, OrdinaryCapSource) {
    let soft = finality_lag_stats.lag >= FINALITY_LAG_SOFT_BACKPRESSURE_BLOCKS;
    if finality_lag_stats.lag >= FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS {
        (
            NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP,
            OrdinaryCapSource::Hard,
        )
    } else if stale_in_scope_work && deploy_inclusion_staleness.signature_stale {
        (
            NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP,
            OrdinaryCapSource::Stale,
        )
    } else if stale_in_scope_work && deploy_inclusion_staleness.stale {
        (
            NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP,
            OrdinaryCapSource::Stale,
        )
    } else if soft && finality_lag_stats.stalled {
        (
            NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP,
            OrdinaryCapSource::SoftStalled,
        )
    } else if soft {
        (
            SOFT_BACKPRESSURE_MAX_ORDINARY_DEPLOY_CAP,
            OrdinaryCapSource::SoftBacklog,
        )
    } else {
        (usize::MAX, OrdinaryCapSource::Normal)
    }
}

fn fresh_admission_fallback(
    casper_snapshot: &CasperSnapshot,
    _stale_in_scope_work: bool,
    _deploy_inclusion_staleness: DeployInclusionStaleness,
    fresh_local_stats: FreshLocalDeployStats,
    finality_lag_stats: FinalityLagStats,
) -> FreshAdmissionFallback {
    if fresh_local_stats.count == 0 {
        return FreshAdmissionFallback::default();
    }
    let (mut cap, backpressure) = adaptive_fallback_ordinary_deploy_cap(
        casper_snapshot,
        fresh_local_stats,
        finality_lag_stats,
    );
    let base_cap = cap;
    let backlog_bound = if !backpressure {
        Some(NON_LEADER_FALLBACK_MAX_ORDINARY_DEPLOY_CAP)
    } else if finality_lag_stats.lag < FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS
        && !finality_lag_stats.stalled
    {
        Some(SOFT_BACKPRESSURE_MAX_ORDINARY_DEPLOY_CAP)
    } else {
        None
    };
    if let Some(bound) = backlog_bound {
        let backlog_cap = fresh_local_stats
            .count
            .min(bound)
            .min(normal_ordinary_deploy_cap(casper_snapshot));
        cap = cap.max(backlog_cap);
    }
    FreshAdmissionFallback {
        allowed: cap > 0,
        cap,
        backpressure,
        source: if finality_lag_stats.lag >= FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS {
            OrdinaryCapSource::Hard
        } else if backpressure && finality_lag_stats.stalled {
            OrdinaryCapSource::SoftStalled
        } else if cap > base_cap && backpressure {
            OrdinaryCapSource::SoftBacklog
        } else if cap > base_cap {
            OrdinaryCapSource::Backlog
        } else {
            OrdinaryCapSource::Base
        },
    }
}

fn in_scope_recovery_fallback(
    casper_snapshot: &CasperSnapshot,
    stale_in_scope_work: bool,
    deploy_inclusion_staleness: DeployInclusionStaleness,
    in_scope_local_stats: InScopeLocalDeployStats,
    finality_lag_stats: FinalityLagStats,
) -> FreshAdmissionFallback {
    let has_stranded_work = in_scope_local_stats.stranded_count > 0;
    if !stale_in_scope_work
        || in_scope_local_stats.count == 0
        || (!has_stranded_work
            && in_scope_local_stats.oldest_age_millis < FRESH_DEPLOY_MAX_ADMISSION_DELAY_MILLIS)
        || (!has_stranded_work
            && !deploy_inclusion_staleness.stale
            && finality_lag_stats.lag < FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS)
    {
        return FreshAdmissionFallback::default();
    }
    let (cap, backpressure) = adaptive_fallback_ordinary_deploy_cap(
        casper_snapshot,
        FreshLocalDeployStats {
            count: in_scope_local_stats.count,
            oldest_age_millis: in_scope_local_stats.oldest_age_millis,
        },
        finality_lag_stats,
    );
    FreshAdmissionFallback {
        allowed: cap > 0,
        cap,
        backpressure,
        source: if finality_lag_stats.lag >= FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS {
            OrdinaryCapSource::Hard
        } else if backpressure && finality_lag_stats.stalled {
            OrdinaryCapSource::SoftStalled
        } else {
            OrdinaryCapSource::Base
        },
    }
}

fn ordinary_admission_policy(
    casper_snapshot: &CasperSnapshot,
    rejected_buffer_non_empty: bool,
    allow_recovered_deploys: bool,
    stale_in_scope_work: bool,
    allow_deploy_inclusion: bool,
    fallback: FreshAdmissionFallback,
    in_scope_recovery: FreshAdmissionFallback,
    deploy_inclusion_staleness: DeployInclusionStaleness,
    finality_lag_stats: FinalityLagStats,
) -> DeployAdmissionPolicy {
    let (normal_cap, normal_backpressure) = adaptive_normal_ordinary_deploy_cap(
        casper_snapshot,
        stale_in_scope_work,
        deploy_inclusion_staleness,
        finality_lag_stats,
    );
    let requires_fallback = (rejected_buffer_non_empty && !allow_recovered_deploys)
        || (stale_in_scope_work && !allow_deploy_inclusion);
    if requires_fallback {
        return DeployAdmissionPolicy {
            allow_ordinary: fallback.allowed,
            ordinary_cap: fallback.cap,
            allow_in_scope_recovery: in_scope_recovery.allowed,
            in_scope_recovery_cap: in_scope_recovery.cap,
            reserve_tail: false,
            fallback: fallback.allowed || in_scope_recovery.allowed,
            backpressure: fallback.backpressure || in_scope_recovery.backpressure,
            ordinary_cap_source: fallback.source,
            in_scope_recovery_cap_source: in_scope_recovery.source,
        };
    }

    DeployAdmissionPolicy {
        allow_ordinary: true,
        ordinary_cap: normal_cap,
        allow_in_scope_recovery: in_scope_recovery.allowed,
        in_scope_recovery_cap: in_scope_recovery.cap,
        reserve_tail: !normal_backpressure,
        fallback: in_scope_recovery.allowed,
        backpressure: normal_backpressure || in_scope_recovery.backpressure,
        ordinary_cap_source: normal_cap_clamp(
            stale_in_scope_work,
            deploy_inclusion_staleness,
            finality_lag_stats,
        )
        .1,
        in_scope_recovery_cap_source: in_scope_recovery.source,
    }
}

fn metric_bool(value: bool) -> f64 {
    if value {
        1.0
    } else {
        0.0
    }
}

fn record_cap_source(source: OrdinaryCapSource) {
    use crate::rust::metrics_constants::{
        BLOCK_CREATOR_CAP_SOURCE_BACKLOG_METRIC, BLOCK_CREATOR_CAP_SOURCE_BASE_METRIC,
        BLOCK_CREATOR_CAP_SOURCE_HARD_METRIC, BLOCK_CREATOR_CAP_SOURCE_NORMAL_METRIC,
        BLOCK_CREATOR_CAP_SOURCE_SOFT_BACKLOG_METRIC, BLOCK_CREATOR_CAP_SOURCE_SOFT_STALLED_METRIC,
        BLOCK_CREATOR_CAP_SOURCE_STALE_METRIC, CASPER_METRICS_SOURCE,
    };
    let name = match source {
        OrdinaryCapSource::Normal => BLOCK_CREATOR_CAP_SOURCE_NORMAL_METRIC,
        OrdinaryCapSource::Base => BLOCK_CREATOR_CAP_SOURCE_BASE_METRIC,
        OrdinaryCapSource::Backlog => BLOCK_CREATOR_CAP_SOURCE_BACKLOG_METRIC,
        OrdinaryCapSource::SoftBacklog => BLOCK_CREATOR_CAP_SOURCE_SOFT_BACKLOG_METRIC,
        OrdinaryCapSource::SoftStalled => BLOCK_CREATOR_CAP_SOURCE_SOFT_STALLED_METRIC,
        OrdinaryCapSource::Stale => BLOCK_CREATOR_CAP_SOURCE_STALE_METRIC,
        OrdinaryCapSource::Hard => BLOCK_CREATOR_CAP_SOURCE_HARD_METRIC,
    };
    metrics::counter!(name, "source" => CASPER_METRICS_SOURCE).increment(1);
}

fn record_deploy_admission_metrics(
    fresh_local_stats: FreshLocalDeployStats,
    in_scope_local_stats: InScopeLocalDeployStats,
    finality_lag_stats: FinalityLagStats,
    inclusion_progress: &DeployInclusionProgress,
    inclusion_staleness: DeployInclusionStaleness,
    admission_policy: DeployAdmissionPolicy,
    prepared: &PreparedUserDeploys,
) {
    use crate::rust::metrics_constants::{
        BLOCK_CREATOR_DEPLOY_ADMISSION_ALREADY_IN_SCOPE_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_BACKPRESSURE_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_BLOCK_TIME_STALE_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_BYTE_CAP_HIT_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_CAP_SOURCE_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_DAG_TIP_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_DEFERRED_USER_BYTES_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_FALLBACK_CAP_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_FALLBACK_ENABLED_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_FRESH_LOCAL_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_IN_SCOPE_LOCAL_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_IN_SCOPE_RECOVERY_CAP_SOURCE_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_LFB_LAG_METRIC, BLOCK_CREATOR_DEPLOY_ADMISSION_LFB_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_MISSING_PROGRESS_METADATA_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_OLDEST_FRESH_AGE_MS_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_OLDEST_IN_SCOPE_AGE_MS_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_PROGRESS_NEW_SIGS_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_PROGRESS_RECYCLED_SIGS_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_IN_SCOPE_RECOVERY_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_ORDINARY_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_RETRY_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_USER_BYTES_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_SIGNATURE_STALE_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_STRANDED_IN_SCOPE_METRIC,
        BLOCK_CREATOR_DEPLOY_ADMISSION_USER_BYTE_BUDGET_METRIC, CASPER_METRICS_SOURCE,
    };
    let (progress_new_sigs, progress_recycled_sigs) = inclusion_progress
        .latest_deploy
        .as_ref()
        .map(|info| (info.new_sig_count, info.recycled_sig_count))
        .unwrap_or((0, 0));
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_FRESH_LOCAL_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(fresh_local_stats.count as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_OLDEST_FRESH_AGE_MS_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(fresh_local_stats.oldest_age_millis as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_IN_SCOPE_LOCAL_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(in_scope_local_stats.count as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_STRANDED_IN_SCOPE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(in_scope_local_stats.stranded_count as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_OLDEST_IN_SCOPE_AGE_MS_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(in_scope_local_stats.oldest_age_millis as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_ALREADY_IN_SCOPE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(prepared.already_in_scope_count as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_ORDINARY_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(prepared.selected_ordinary_count as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_RETRY_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(prepared.selected_retry_count as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_IN_SCOPE_RECOVERY_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(prepared.selected_in_scope_recovery_count as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_SELECTED_USER_BYTES_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(prepared.selected_user_deploy_bytes as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_DEFERRED_USER_BYTES_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(prepared.deferred_user_deploy_bytes as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_USER_BYTE_BUDGET_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(user_deploy_byte_budget(admission_policy) as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_BYTE_CAP_HIT_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(metric_bool(prepared.byte_cap_hit));
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_FALLBACK_ENABLED_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(metric_bool(admission_policy.fallback));
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_FALLBACK_CAP_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(if admission_policy.fallback {
        admission_policy
            .ordinary_cap
            .max(admission_policy.in_scope_recovery_cap) as f64
    } else {
        0.0
    });
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_BACKPRESSURE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(metric_bool(admission_policy.backpressure));
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_CAP_SOURCE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(admission_policy.ordinary_cap_source.code());
    record_cap_source(admission_policy.ordinary_cap_source);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_IN_SCOPE_RECOVERY_CAP_SOURCE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(admission_policy.in_scope_recovery_cap_source.code());
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_DAG_TIP_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(finality_lag_stats.dag_tip as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_LFB_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(finality_lag_stats.last_finalized_block as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_LFB_LAG_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(finality_lag_stats.lag as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_PROGRESS_NEW_SIGS_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(progress_new_sigs as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_PROGRESS_RECYCLED_SIGS_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(progress_recycled_sigs as f64);
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_SIGNATURE_STALE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(metric_bool(inclusion_staleness.signature_stale));
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_BLOCK_TIME_STALE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(metric_bool(inclusion_staleness.block_or_time_stale));
    metrics::gauge!(
        BLOCK_CREATOR_DEPLOY_ADMISSION_MISSING_PROGRESS_METADATA_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(metric_bool(inclusion_staleness.missing_deploy_metadata));
}

/// Creates a block without cross-proposal finality progress: the stall
/// signal is always false. Production proposes through
/// `create_with_progress` with a persistent `FinalityProgress`.
pub async fn create(
    casper_snapshot: &CasperSnapshot,
    validator_identity: &ValidatorIdentity,
    dummy_deploy_opt: Option<(PrivateKey, String)>,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    runtime_manager: &RuntimeManager,
    block_store: &mut KeyValueBlockStore,
    selection: super::proposer::DeploySelection,
) -> Result<BlockCreatorResult, CasperError> {
    create_inner(
        None,
        false,
        casper_snapshot,
        validator_identity,
        dummy_deploy_opt,
        deploy_storage,
        rejected_deploy_buffer,
        runtime_manager,
        block_store,
        selection,
        &mut FinalityProgress::default(),
    )
    .await
}

// Replaced by DR-99 (joined-node policy adoption): a proposal takes the
// policy that the Casper instance adopted at start, because an LFS-joined
// node's approved block is its restore anchor, not genesis.
// pub async fn create_with_approved_genesis(
//     approved_genesis: &BlockMessage,
//     offered_funded_active: bool,
//     casper_snapshot: &CasperSnapshot,
//     validator_identity: &ValidatorIdentity,
//     dummy_deploy_opt: Option<(PrivateKey, String)>,
//     deploy_storage: Arc<KeyValueDeployStorage>,
//     rejected_deploy_buffer: Arc<Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>>,
//     runtime_manager: &RuntimeManager,
//     block_store: &mut KeyValueBlockStore,
//     selection: super::proposer::DeploySelection,
// ) -> Result<BlockCreatorResult, CasperError> {
//     create_inner(
//         Some(approved_genesis),
//         offered_funded_active,
//         casper_snapshot,
//         validator_identity,
//         dummy_deploy_opt,
//         deploy_storage,
//         rejected_deploy_buffer,
//         runtime_manager,
//         block_store,
//         selection,
//     )
//     .await
// }

/// A proposal on a chain whose genesis resource policy the Casper instance
/// adopted at start (DR-99).
pub async fn create_with_adopted_policy(
    adopted_policy: Option<&AdoptedResourcePolicy>,
    offered_funded_active: bool,
    casper_snapshot: &CasperSnapshot,
    validator_identity: &ValidatorIdentity,
    dummy_deploy_opt: Option<(PrivateKey, String)>,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    runtime_manager: &RuntimeManager,
    block_store: &mut KeyValueBlockStore,
    selection: super::proposer::DeploySelection,
) -> Result<BlockCreatorResult, CasperError> {
    create_inner(
        adopted_policy,
        offered_funded_active,
        casper_snapshot,
        validator_identity,
        dummy_deploy_opt,
        deploy_storage,
        rejected_deploy_buffer,
        runtime_manager,
        block_store,
        selection,
        &mut FinalityProgress::default(),
    )
    .await
}

pub async fn create_with_adopted_policy_and_progress(
    adopted_policy: Option<&AdoptedResourcePolicy>,
    offered_funded_active: bool,
    casper_snapshot: &CasperSnapshot,
    validator_identity: &ValidatorIdentity,
    dummy_deploy_opt: Option<(PrivateKey, String)>,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    runtime_manager: &RuntimeManager,
    block_store: &mut KeyValueBlockStore,
    selection: super::proposer::DeploySelection,
    finality_progress: &mut FinalityProgress,
) -> Result<BlockCreatorResult, CasperError> {
    create_inner(
        adopted_policy,
        offered_funded_active,
        casper_snapshot,
        validator_identity,
        dummy_deploy_opt,
        deploy_storage,
        rejected_deploy_buffer,
        runtime_manager,
        block_store,
        selection,
        finality_progress,
    )
    .await
}

pub async fn create_with_progress(
    casper_snapshot: &CasperSnapshot,
    validator_identity: &ValidatorIdentity,
    dummy_deploy_opt: Option<(PrivateKey, String)>,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    runtime_manager: &RuntimeManager,
    block_store: &mut KeyValueBlockStore,
    selection: super::proposer::DeploySelection,
    finality_progress: &mut FinalityProgress,
) -> Result<BlockCreatorResult, CasperError> {
    create_inner(
        None,
        false,
        casper_snapshot,
        validator_identity,
        dummy_deploy_opt,
        deploy_storage,
        rejected_deploy_buffer,
        runtime_manager,
        block_store,
        selection,
        finality_progress,
    )
    .await
}

async fn create_inner(
    // Changed by DR-99: the adopted policy replaces the approved genesis.
    // approved_genesis: Option<&BlockMessage>,
    adopted_policy: Option<&AdoptedResourcePolicy>,
    offered_funded_active: bool,
    casper_snapshot: &CasperSnapshot,
    validator_identity: &ValidatorIdentity,
    dummy_deploy_opt: Option<(PrivateKey, String)>,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<
        Mutex<block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer>,
    >,
    runtime_manager: &RuntimeManager,
    block_store: &mut KeyValueBlockStore,
    selection: super::proposer::DeploySelection,
    finality_progress: &mut FinalityProgress,
) -> Result<BlockCreatorResult, CasperError> {
    // The one derivation of the floor (and its post-state) for this whole
    // propose; every walk and probe below reads it. `None` only for
    // parentless fixture shapes, where the floor requirement surfaces at
    // bonds packaging exactly as before.
    let derived_floor_ctx = derive_floor_context(casper_snapshot, block_store).await?;
    let witness_snapshot: CasperSnapshot;
    let (casper_snapshot, floor_ctx, selection) =
        match shape_proposal(casper_snapshot, block_store, derived_floor_ctx, selection).await? {
            ProposalShape::AsSnapshot(floor_ctx) => (casper_snapshot, floor_ctx, selection),
            ProposalShape::Witness {
                snapshot,
                floor_ctx,
            } => {
                witness_snapshot = snapshot;
                (
                    &witness_snapshot,
                    Some(floor_ctx),
                    super::proposer::DeploySelection::RecoveryEmpty,
                )
            }
        };
    let allow_empty_blocks = selection.allows_empty();
    use crate::rust::metrics_constants::{
        BLOCK_CREATOR_COMPUTE_DEPLOYS_CHECKPOINT_TIME_METRIC,
        BLOCK_CREATOR_COMPUTE_PARENTS_POST_STATE_TIME_METRIC,
        BLOCK_CREATOR_PACKAGE_BLOCK_TIME_METRIC, BLOCK_CREATOR_PACKED_BLOCK_BYTES_METRIC,
        BLOCK_CREATOR_PREPARE_USER_DEPLOYS_TIME_METRIC, BLOCK_CREATOR_TOTAL_TIME_METRIC,
        CASPER_METRICS_SOURCE,
    };
    let create_started = std::time::Instant::now();
    // Capture current time once to ensure consistency between deploy filtering and block timestamp.
    // This prevents race condition where a deploy could pass filtering but expire before block creation.
    let now_u128 = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_err(|e| CasperError::RuntimeError(format!("Failed to get current time: {}", e)))?
        .as_millis();
    let mut now_millis = i64::try_from(now_u128).map_err(|_| {
        CasperError::RuntimeError(format!(
            "Current timestamp millis {} exceeds i64::MAX",
            now_u128
        ))
    })?;

    // Sequence numbers are wire-protocol i32. Use a checked successor here
    // rather than `+ 1` so a hostile snapshot can't roll the local validator
    // past i32::MAX silently — overflow surfaces as a `CasperError` and the
    // proposer refuses to mint the block. Mirrors the receiver-side
    // `checked_base_seq` check.
    let next_seq_num = casper_snapshot
        .max_seq_nums
        .get(&validator_identity.public_key.bytes)
        .map(|seq| {
            checked_next_seq(*seq).ok_or_else(|| {
                CasperError::RuntimeError(format!("next sequence number overflows i32: {}", *seq))
            })
        })
        .transpose()?
        .unwrap_or(1);
    // P2-9: align with T-9.14's checked-arithmetic discipline; surface
    // overflow as an error instead of silently wrapping around.
    let next_block_num = casper_snapshot
        .max_block_num
        .checked_add(1)
        .ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "max_block_num overflow: {} + 1 wraps i64",
                casper_snapshot.max_block_num
            ))
        })?;
    let parents = &casper_snapshot.parents;
    let justifications = &casper_snapshot.justifications;
    if let Some(max_parent_ts) = parents.iter().map(|p| p.header.timestamp).max() {
        if now_millis < max_parent_ts {
            tracing::debug!(
                "Adjusting block timestamp from {} to parent timestamp {} to avoid clock-skew regressions",
                now_millis,
                max_parent_ts
            );
            now_millis = max_parent_ts;
        }
    }

    tracing::info!(
        "Creating block #{} (seqNum {})",
        next_block_num,
        next_seq_num
    );

    let shard_id = casper_snapshot.on_chain_state.shard_conf.shard_name.clone();

    // Prepare deploys
    // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). The prepared
    // deploys no longer carry an offered legacy fallback.
    // let (user_deploys, offered_legacy_fallback, _, _) = if selection
    //     == super::proposer::DeploySelection::RecoveryEmpty
    // {
    //     (
    //         Vec::<PendingDeployCandidate>::new(),
    //         Vec::<PendingDeployCandidate>::new(),
    //         0usize,
    //         false,
    //     )
    // Changed by the dev merge of 2026-11-18 (DR-138): dev reports the cap and
    // the cap hit in the admission of the block-created event.
    // let (user_deploys, offered_alternates, _, _) = if selection
    //     == super::proposer::DeploySelection::RecoveryEmpty
    // {
    //     (
    //         Vec::<PendingDeployCandidate>::new(),
    //         Vec::<DeployEnvelope>::new(),
    //         0usize,
    //         false,
    //     )
    let (user_deploys, offered_alternates, deploy_admission) = if selection
        == super::proposer::DeploySelection::RecoveryEmpty
    {
        (
            Vec::<PendingDeployCandidate>::new(),
            Vec::<DeployEnvelope>::new(),
            None,
        )
    } else {
        let t = std::time::Instant::now();
        let user_deploys_in_scope =
            scope_has_unfinalized_user_deploys(casper_snapshot, block_store)?;
        let offered_limits = offered_funded_active
            .then(models::rust::cost_protocol_limits::offered_funded_v6_limits);
        let (stored_deploys, stored_candidates) = match offered_limits {
            Some(limits) => (
                HashSet::new(),
                deploy_storage.read_all_envelopes(limits.envelope)?,
            ),
            None => (deploy_storage.read_all()?, Vec::new()),
        };
        let stored_offered: Vec<&DeployEnvelope> = stored_candidates
            .iter()
            .filter_map(|candidate| match candidate {
                PendingDeployCandidate::Envelope(envelope)
                    if envelope.format() == DeployEnvelopeFormat::OfferedFunded =>
                {
                    Some(envelope)
                }
                _ => None,
            })
            .collect();
        let storage_deploys_in_scope =
            storage_has_unresolved_in_scope_deploys(casper_snapshot, &stored_deploys)
                || stored_offered.iter().any(|envelope| {
                    casper_snapshot
                        .deploys_in_scope
                        .contains(envelope.identity().as_bytes())
                });
        let stale_in_scope_work = user_deploys_in_scope || storage_deploys_in_scope;
        let user_work_in_flight = stale_in_scope_work;
        // Recovery admission is unconditional: the buffer is OWNER-SCOPED
        // (only the sender of a rejected copy's carrier holds its retry) and
        // the retry gate paces every re-proposal on the floor, so there is
        // nothing left for a validator-set leader election to serialize.
        let allow_recovered_deploys = true;
        let inclusion_progress = deploy_inclusion_progress(casper_snapshot, block_store)?;
        let allow_deploy_inclusion = inclusion_progress
            .leader
            .as_ref()
            .map(|leader| leader == &validator_identity.public_key.bytes)
            .unwrap_or(true);
        let inclusion_staleness =
            deploy_inclusion_progress_staleness(&inclusion_progress, next_block_num, now_millis);
        let finality_lag_stats = with_finality_progress(
            finality_lag_stats(casper_snapshot, block_store)?,
            finality_progress,
        );
        let fresh_local_stats = if let Some(limits) = offered_limits {
            fresh_local_envelope_stats(
                casper_snapshot,
                next_block_num,
                now_millis,
                &stored_offered,
                &rejected_deploy_buffer,
                block_store,
                floor_ctx.as_ref(),
                limits,
            )?
        } else {
            fresh_local_deploy_stats(
                casper_snapshot,
                next_block_num,
                now_millis,
                &stored_deploys,
                &rejected_deploy_buffer,
                block_store,
                floor_ctx.as_ref(),
                offered_limits,
            )?
        };
        let in_scope_local_stats = in_scope_local_deploy_stats(
            casper_snapshot,
            next_block_num,
            now_millis,
            &stored_deploys,
            &rejected_deploy_buffer,
            block_store,
            floor_ctx.as_ref(),
        )?;
        let fallback = fresh_admission_fallback(
            casper_snapshot,
            stale_in_scope_work,
            inclusion_staleness,
            fresh_local_stats,
            finality_lag_stats,
        );
        let in_scope_recovery = in_scope_recovery_fallback(
            casper_snapshot,
            stale_in_scope_work,
            inclusion_staleness,
            in_scope_local_stats,
            finality_lag_stats,
        );
        let rejected_buffer_non_empty = rejected_buffer_has_recoverable_deploys(
            casper_snapshot,
            next_block_num,
            now_millis,
            &rejected_deploy_buffer,
            block_store,
            floor_ctx.as_ref(),
        )?;
        if rejected_buffer_non_empty {
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = "recovery_leadership",
                proposer = %hex::encode(&validator_identity.public_key.bytes),
                selected = allow_recovered_deploys,
                next_block = next_block_num,
                "deploy lifecycle"
            );
        }
        let admission_policy = ordinary_admission_policy(
            casper_snapshot,
            rejected_buffer_non_empty,
            allow_recovered_deploys,
            stale_in_scope_work,
            allow_deploy_inclusion,
            fallback,
            in_scope_recovery,
            inclusion_staleness,
            finality_lag_stats,
        );
        if user_work_in_flight && !allow_deploy_inclusion && !admission_policy.allow_ordinary {
            tracing::info!(
                target: "f1r3fly.casper.recovery",
                "Ordinary user deploy selection deferred to deploy-inclusion leader for block #{}; proposing finality support only: scope={}, storage_scope={}",
                next_block_num,
                user_deploys_in_scope,
                storage_deploys_in_scope
            );
        }
        if (stale_in_scope_work || rejected_buffer_non_empty)
            && admission_policy.allow_ordinary
            && !admission_policy.reserve_tail
        {
            tracing::info!(
                target: "f1r3fly.casper.recovery",
                "Ordinary user deploy fallback enabled for block #{}: cap={}, fresh_local={}, oldest_fresh_age_ms={}, in_scope_local={}, stranded_in_scope={}, oldest_in_scope_age_ms={}, inclusion_progress_stale={}, signature_stale={}, lfb_lag={}, backpressure={}, cap_source={}",
                next_block_num,
                admission_policy.ordinary_cap,
                fresh_local_stats.count,
                fresh_local_stats.oldest_age_millis,
                in_scope_local_stats.count,
                in_scope_local_stats.stranded_count,
                in_scope_local_stats.oldest_age_millis,
                inclusion_staleness.stale,
                inclusion_staleness.signature_stale,
                finality_lag_stats.lag,
                admission_policy.backpressure,
                admission_policy.ordinary_cap_source.as_str()
            );
        }
        if admission_policy.allow_in_scope_recovery {
            tracing::info!(
                target: "f1r3fly.casper.recovery",
                "In-scope deploy recovery enabled for block #{}: cap={}, in_scope_local={}, stranded_in_scope={}, oldest_in_scope_age_ms={}, inclusion_progress_stale={}, signature_stale={}, lfb_lag={}, backpressure={}, cap_source={}",
                next_block_num,
                admission_policy.in_scope_recovery_cap,
                in_scope_local_stats.count,
                in_scope_local_stats.stranded_count,
                in_scope_local_stats.oldest_age_millis,
                inclusion_staleness.stale,
                inclusion_staleness.signature_stale,
                finality_lag_stats.lag,
                admission_policy.backpressure,
                admission_policy.in_scope_recovery_cap_source.as_str()
            );
        }
        if user_work_in_flight && admission_policy.allow_ordinary && allow_deploy_inclusion {
            tracing::info!(
                target: "f1r3fly.casper.recovery",
                "Ordinary user deploy selection remains enabled for block #{} while user deploy work is in flight; per-deploy scope filters will suppress duplicates: scope={}, storage_scope={}",
                next_block_num,
                user_deploys_in_scope,
                storage_deploys_in_scope
            );
        }
        let prepared = prepare_user_deploys_with_policy_and_limits(
            casper_snapshot,
            next_block_num,
            now_millis,
            stored_deploys,
            stored_candidates,
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            block_store,
            allow_recovered_deploys,
            admission_policy,
            floor_ctx.as_ref(),
            offered_funded_active
                .then(models::rust::cost_protocol_limits::offered_funded_v6_limits),
        )
        .await?;
        record_deploy_admission_metrics(
            fresh_local_stats,
            in_scope_local_stats,
            finality_lag_stats,
            &inclusion_progress,
            inclusion_staleness,
            admission_policy,
            &prepared,
        );
        // The create-side self-chain retain is deliberately GONE: suppressing
        // re-inclusion by own-chain topology stranded deploys whose only
        // copies lived in own unmerged blocks. The record gates govern
        // re-inclusion now — the in-scope filter suppresses genuine
        // duplicates, and the merge's keep-one dedup reconciles the
        // transient two-copy window on-record.
        let v = prepared.selected_candidates;
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3).
        // let fallback = prepared.offered_legacy_fallback;
        let alternates = prepared.offered_alternates;
        tracing::debug!(
            target: "f1r3fly.block_creator.timing",
            "prepare_user_deploys_ms={}, user_deploys_count={}, user_deploy_cap={}, user_deploy_cap_hit={}",
            t.elapsed().as_millis(),
            v.len(),
            prepared.effective_cap,
            prepared.cap_hit
        );
        metrics::histogram!(BLOCK_CREATOR_PREPARE_USER_DEPLOYS_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
            .record(t.elapsed().as_secs_f64());
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3).
        // (v, fallback, prepared.effective_cap, prepared.cap_hit)
        // Changed by the dev merge of 2026-11-18 (DR-138): dev reports the cap and
        // the cap hit in the admission of the block-created event.
        // (v, alternates, prepared.effective_cap, prepared.cap_hit)
        let admission = DeployAdmission {
            cap: prepared.effective_cap,
            cap_hit: prepared.cap_hit,
            byte_cap_hit: prepared.byte_cap_hit,
            cap_source: admission_policy.ordinary_cap_source.as_str().to_string(),
            backpressure: admission_policy.backpressure,
            finality_lag: finality_lag_stats.lag,
        };
        (v, alternates, Some(admission))
    };
    let dummy_deploys = if offered_funded_active {
        Vec::new()
    } else {
        let t = std::time::Instant::now();
        let v = prepare_dummy_deploy(next_block_num, shard_id.clone(), dummy_deploy_opt)?;
        tracing::debug!(
            target: "f1r3fly.block_creator.timing",
            "prepare_dummy_deploys_ms={}, dummy_deploys_count={}",
            t.elapsed().as_millis(),
            v.len()
        );
        v
    };
    let slashing_deploys = {
        let t = std::time::Instant::now();
        let v = prepare_slashing_deploys(
            casper_snapshot,
            block_store,
            runtime_manager,
            floor_ctx.as_ref(),
            validator_identity,
            next_seq_num,
        )
        .await?;
        tracing::debug!(
            target: "f1r3fly.block_creator.timing",
            "prepare_slashing_deploys_ms={}, slashing_deploys_count={}",
            t.elapsed().as_millis(),
            v.len()
        );
        v
    };

    // Merge the parents once up front: slash targets and selected deploys are
    // both judged against the pre-state this block executes on, and what
    // survives decides whether there is work at all. The merge result is
    // cached so the downstream compute_deploys_checkpoint call hits the cache.
    let __merge_pre_t = std::time::Instant::now();
    let latest_messages: BTreeMap<Validator, BlockHash> = casper_snapshot
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let local_validator: Validator =
        prost::bytes::Bytes::copy_from_slice(&validator_identity.public_key.bytes);
    let merge_pre_info = interpreter_util::compute_parents_post_state(
        block_store,
        parents.clone(),
        casper_snapshot,
        runtime_manager,
        &latest_messages,
        Some(&rejected_deploy_buffer),
        floor_ctx.as_ref(),
        Some(&local_validator),
        // Added by DR-134 (DR-66): the adopted policy for the recompute.
        adopted_policy,
    )
    .await?;
    metrics::histogram!(
        BLOCK_CREATOR_COMPUTE_PARENTS_POST_STATE_TIME_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .record(__merge_pre_t.elapsed().as_secs_f64());

    // Targets were picked at the floor, before the merge; an offender with
    // nothing left to take in the merged pre-state was already slashed by a
    // parent.
    let slashing_deploys = {
        let slashable = runtime_manager
            .slashable_stakes(&merge_pre_info.state)
            .await?;
        slashing_deploys
            .into_iter()
            .filter(|slash_deploy| slashable.contains_key(&slash_deploy.evidence.first.sender))
            .collect::<Vec<_>>()
    };

    // NEVER EXECUTE A DEPLOY WHOSE EFFECT IS ALREADY IN THE PRE-STATE.
    //
    // Selection ran BEFORE the parents were merged, so it cannot know what
    // the block will actually be built on. Two independent mechanisms return
    // a rejected deploy's work: recovery re-selects the deploy for fresh
    // re-proposal, and a merge reinstates the original copy from scope.
    // Neither can see the other, so both can deliver — and the second
    // execution is not a harmless duplicate. The deploy's cells are keyed by
    // a sig-derived rnd, so both executions write the SAME channel and
    // neither consumes the other's datum: the cell ends up holding two
    // values, the vault read trips the IntegerAdd single-value invariant,
    // and the toxic-deploy quarantine then deletes the deploy from BOTH the
    // pool and the buffer. A double-apply destroys the work rather than
    // duplicating it.
    //
    // The test is the INVARIANT, not a route. `applied_from_scope` alone
    // misses paths: it is empty on the short-circuit shapes
    // (`single_parent`, `descendant_fast_path`, cache hit) where the effect
    // arrives via a parent's post-state instead. The membership walk over
    // the pre-state's recorded lineage — the merge base where one is
    // recorded, the sole parent otherwise — is provenance-independent and
    // therefore complete. `applied_from_scope` is still consulted first:
    // it is exact and needs no I/O, so the walk only runs for what it
    // does not cover.
    //
    // Only the FRESH copy is dropped, never the merge's, so reinstatement
    // stays intact. A false positive costs a round — the deploy stays in
    // storage and in the buffer — so this is delay, never loss.
    // Changed by the dev merge of 2026-11-18 (DR-138): dev names a missing
    // parent instead of indexing `parents[0]` (class a).
    // let user_deploys: Vec<PendingDeployCandidate> = {
    //     let base_lineage_root: BlockHash = merge_pre_info
    //         .merge_base
    //         .clone()
    //         .unwrap_or_else(|| parents[0].block_hash.clone());
    let user_deploys: Vec<PendingDeployCandidate> = {
        let base_lineage_root: BlockHash = match merge_pre_info.merge_base.clone() {
            Some(merge_base) => merge_base,
            None => parents
                .first()
                .ok_or_else(|| {
                    CasperError::RuntimeError(
                        "a block is built on at least one parent; the snapshot has none"
                            .to_string(),
                    )
                })?
                .block_hash
                .clone(),
        };
        let mut kept = Vec::with_capacity(user_deploys.len());
        let mut dropped: Vec<String> = Vec::new();
        for deploy in user_deploys {
            let identity = candidate_identity(&deploy);
            let already_applied = merge_pre_info.applied_from_scope.contains(&identity)
                || crate::rust::finality::deploy_lifecycle::effect_in_state_of(
                    block_store,
                    &base_lineage_root,
                    &identity,
                    candidate_valid_after(&deploy),
                )?;
            if already_applied {
                dropped.push(hex::encode(&identity[..identity.len().min(8)]));
            } else {
                kept.push(deploy);
            }
        }
        if !dropped.is_empty() {
            tracing::info!(
                target: "f1r3fly.casper.recovery",
                "Dropped {} selected deploy(s) from block #{}: their effects are already in the \
                 pre-state this block executes against, so re-executing would double-apply; \
                 sigs={:?}",
                dropped.len(),
                next_block_num,
                dropped,
            );
        }
        kept
    };
    let has_user_or_dummy_deploys = !user_deploys.is_empty() || !dummy_deploys.is_empty();

    // Check if we have any new work to process.
    // If empty blocks are disabled, skip closeBlock-only proposals to avoid no-op checkpoint cost.
    // If empty blocks are enabled (heartbeat/liveness mode), continue and emit closeBlock.
    let has_slashing_deploys = !slashing_deploys.is_empty();
    if !has_user_or_dummy_deploys && !has_slashing_deploys && !allow_empty_blocks {
        tracing::info!("Skipping empty block creation: no new user deploys, no slashing deploys");
        record_empty_block_skip();
        return Ok(BlockCreatorResult::NoNewDeploys);
    }
    if !has_user_or_dummy_deploys {
        record_empty_block_build();
    }

    // Make sure closeBlock is the last system Deploy
    let mut system_deploys_converted: Vec<SystemDeployEnum> = Vec::new();

    for slash_deploy in slashing_deploys {
        system_deploys_converted.push(SystemDeployEnum::Slash(slash_deploy));
    }

    // Add the actual close block deploy
    system_deploys_converted.push(SystemDeployEnum::Close(CloseBlockDeploy {
        initial_rand: system_deploy_util::generate_close_deploy_random_seed_from_pk(
            validator_identity.public_key.clone(),
            next_seq_num,
        ),
    }));

    // Use the adjusted `now_millis` captured at the start of create for block timestamp.
    // The value is clamped to the max parent timestamp to avoid InvalidTimestamp from clock skew.
    // This ensures the same time is used for deploy filtering and block creation.
    let invalid_blocks = crate::rust::util::proto_util::slash_evidence_senders(
        system_deploys_converted
            .iter()
            .filter_map(|sd| sd.as_slash().map(|s| &s.evidence)),
    );
    let block_data = BlockData {
        time_stamp: now_millis,
        block_number: next_block_num,
        sender: validator_identity.public_key.clone(),
        seq_num: next_seq_num,
    };

    // Compute checkpoint data
    let checkpoint_started = std::time::Instant::now();
    let mut ordered_user_deploys = ordered_user_candidates(user_deploys);
    let mut original_user_deploys = ordered_user_deploys.len();
    let mut user_deploy_limit = original_user_deploys;
    let mut retry_count = 0usize;
    // Disabled: legacy accounting forbidden under v6 (epic 8946, D3).
    // let mut offered_fallback = Some(offered_legacy_fallback);
    let mut offered_alternates = offered_alternates.into_iter();
    let checkpoint_data = loop {
        let mut deploys: Vec<PendingDeployCandidate> = ordered_user_deploys
            .iter()
            .take(user_deploy_limit)
            .cloned()
            .collect();
        // Changed by DR-134 (DR-65): no dummy deploy joins an offered batch of
        // any size.
        // if !matches!(deploys.as_slice(), [PendingDeployCandidate::Envelope(_)]) {
        if !deploys
            .iter()
            .any(|candidate| matches!(candidate, PendingDeployCandidate::Envelope(_)))
        {
            deploys.extend(
                dummy_deploys
                    .iter()
                    .cloned()
                    .map(PendingDeployCandidate::Legacy),
            );
        }
        let attempted_user_deploys = user_deploy_limit;
        let attempted_total_deploys = deploys.len();
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3).
        // let attempted_offered = matches!(deploys.as_slice(), [PendingDeployCandidate::Envelope(_)]);
        // Changed by DR-134 (DR-65): the identities of every member of the
        // attempted batch.
        // let attempted_offered_id = match deploys.as_slice() {
        //     [PendingDeployCandidate::Envelope(envelope)] => match envelope.identity() {
        //         models::rust::deploy_id::DeployLookupId::V6(deploy_id) => Some(*deploy_id),
        //         _ => None,
        //     },
        //     _ => None,
        // };
        let attempted_offered_ids: Vec<models::rust::deploy_id::DeployIdV6> = deploys
            .iter()
            .filter_map(|candidate| match candidate {
                PendingDeployCandidate::Envelope(envelope) => match envelope.identity() {
                    models::rust::deploy_id::DeployLookupId::V6(deploy_id) => Some(*deploy_id),
                    _ => None,
                },
                PendingDeployCandidate::Legacy(_) => None,
            })
            .collect();

        match interpreter_util::compute_deploys_checkpoint_envelopes(
            block_store,
            parents.clone(),
            deploys,
            system_deploys_converted.clone(),
            casper_snapshot,
            runtime_manager,
            adopted_policy,
            block_data.clone(),
            invalid_blocks.clone(),
            Some(&rejected_deploy_buffer),
            floor_ctx.as_ref(),
            Some(&local_validator),
        )
        .await
        {
            Ok(data) => {
                if attempted_user_deploys < original_user_deploys {
                    tracing::warn!(
                        "Checkpoint merge recovered by reducing selected user deploys for block #{}: original_user_deploys={}, included_user_deploys={}, dummy_deploys={}, retries={}",
                        next_block_num,
                        original_user_deploys,
                        attempted_user_deploys,
                        dummy_deploys.len(),
                        retry_count
                    );
                }
                break data;
            }
            // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). A failed offered
            // candidate is quarantined and the next offered candidate is tried instead.
            // Err(error) if attempted_offered && offered_fallback.is_some() => {
            //     retry_count += 1;
            //     tracing::warn!(
            //         "Offered checkpoint candidate failed; retrying selected legacy fallback for block #{}: error={}",
            //         next_block_num,
            //         error
            //     );
            //     ordered_user_deploys = ordered_user_candidates(
            //         offered_fallback.take().expect("fallback checked above"),
            //     );
            //     for candidate in &ordered_user_deploys {
            //         if let PendingDeployCandidate::Legacy(deploy) = candidate {
            //             tracing::info!(
            //                 target: "f1r3fly.casper.deploy_lifecycle",
            //                 event = "selected",
            //                 reason = "offered_checkpoint_fallback",
            //                 deploy_sig = %hex::encode(&deploy.sig),
            //                 next_block = next_block_num,
            //                 valid_after_block = deploy.data.valid_after_block_number,
            //                 "deploy lifecycle"
            //             );
            //         }
            //     }
            //     original_user_deploys = ordered_user_deploys.len();
            //     user_deploy_limit = original_user_deploys;
            //     continue;
            // }
            // Changed by DR-134 (DR-65 items 4 and 6, O-5, O-6): a rejection
            // names a member of the attempted batch, and a group rejection
            // names the other members of the rejected groups. Each named member
            // is quarantined, and the rest of the batch runs again from R0 as a
            // fresh attempt (DR-63).
            // Err(CasperError::OfferedCandidateRejected(rejection))
            //     if attempted_offered_id == Some(rejection.deploy_id) =>
            // {
            Err(CasperError::OfferedCandidateRejected(rejection))
                if attempted_offered_ids.contains(&rejection.deploy_id)
                    && rejection
                        .group
                        .iter()
                        .all(|member| attempted_offered_ids.contains(member)) =>
            {
                // Changed by DR-116 (gap G6): the quarantine also ends the
                // envelope's recovery custody, as the legacy toxic quarantine does.
                // let removed = deploy_storage
                //     .lock()
                //     .quarantine_envelope(EnvelopeRejection {
                //         deploy_id: rejection.deploy_id,
                //         pre_state_root: Some(rejection.pre_state_root.to_vec()),
                //         block_number: next_block_num,
                //         reason: rejection.reason.clone(),
                //     })?;
                // Changed by DR-134 (DR-65 items 4 and 6, O-5): every named
                // member is quarantined.
                // let (removed, removed_from_rejected_buffer) = quarantine_offered_candidate(
                //     &deploy_storage,
                //     &rejected_deploy_buffer,
                //     EnvelopeRejection {
                //         deploy_id: rejection.deploy_id,
                //         pre_state_root: Some(rejection.pre_state_root.to_vec()),
                //         block_number: next_block_num,
                //         reason: rejection.reason.clone(),
                //     },
                // )?;
                // tracing::warn!(
                //     target: "f1r3fly.casper.deploy_lifecycle",
                //     event = "rejected",
                //     reason = "offered_candidate_rejected",
                //     deploy_id = %hex::encode(rejection.deploy_id.as_array()),
                //     pre_state_root = %hex::encode(&rejection.pre_state_root),
                //     removed_from_deploy_storage = removed,
                //     removed_from_rejected_buffer,
                //     next_block = next_block_num,
                //     error = %rejection.reason,
                //     "deploy lifecycle"
                // );
                let mut rejected_members = Vec::with_capacity(rejection.group.len() + 1);
                rejected_members.push(rejection.deploy_id);
                rejected_members.extend(rejection.group.iter().copied());
                for member in &rejected_members {
                    let (removed, removed_from_rejected_buffer) = quarantine_offered_candidate(
                        &deploy_storage,
                        &rejected_deploy_buffer,
                        EnvelopeRejection {
                            deploy_id: *member,
                            pre_state_root: Some(rejection.pre_state_root.to_vec()),
                            block_number: next_block_num,
                            reason: rejection.reason.clone(),
                        },
                    )?;
                    tracing::warn!(
                        target: "f1r3fly.casper.deploy_lifecycle",
                        event = "rejected",
                        reason = "offered_candidate_rejected",
                        deploy_id = %hex::encode(member.as_array()),
                        pre_state_root = %hex::encode(&rejection.pre_state_root),
                        removed_from_deploy_storage = removed,
                        removed_from_rejected_buffer,
                        next_block = next_block_num,
                        error = %rejection.reason,
                        "deploy lifecycle"
                    );
                }
                retry_count += 1;
                // Changed by DR-134 (DR-65, DR-63): the rest of the batch is the
                // next attempt. An empty batch falls back as before.
                // ordered_user_deploys = match next_offered_attempt(
                //     &mut offered_alternates,
                //     has_slashing_deploys || has_recovered_rejected_slashes || allow_empty_blocks,
                // ) {
                //     OfferedAttempt::Candidate(envelope) => {
                //         vec![PendingDeployCandidate::Envelope(envelope)]
                //     }
                //     OfferedAttempt::NoUserDeploys => Vec::new(),
                //     OfferedAttempt::NoNewDeploys => return Ok(BlockCreatorResult::NoNewDeploys),
                // };
                let remaining: Vec<PendingDeployCandidate> = ordered_user_deploys
                    .iter()
                    .take(user_deploy_limit)
                    .filter(|candidate| match candidate {
                        PendingDeployCandidate::Envelope(envelope) => match envelope.identity() {
                            models::rust::deploy_id::DeployLookupId::V6(deploy_id) => {
                                !rejected_members.contains(deploy_id)
                            }
                            _ => true,
                        },
                        PendingDeployCandidate::Legacy(_) => true,
                    })
                    .cloned()
                    .collect();
                ordered_user_deploys = match remaining.is_empty() {
                    false => remaining,
                    // Changed by the dev merge of 2026-11-18 (DR-138): dev removed
                    // the re-issue of merge-rejected slashes (fd344a87c), so no
                    // recovered slash keeps a block alive.
                    // true => match next_offered_attempt(
                    //     &mut offered_alternates,
                    //     has_slashing_deploys
                    //         || has_recovered_rejected_slashes
                    //         || allow_empty_blocks,
                    // ) {
                    true => match next_offered_attempt(
                        &mut offered_alternates,
                        has_slashing_deploys || allow_empty_blocks,
                    ) {
                        OfferedAttempt::Candidate(envelope) => {
                            vec![PendingDeployCandidate::Envelope(envelope)]
                        }
                        OfferedAttempt::NoUserDeploys => Vec::new(),
                        OfferedAttempt::NoNewDeploys => {
                            return Ok(BlockCreatorResult::NoNewDeploys)
                        }
                    },
                };
                original_user_deploys = ordered_user_deploys.len();
                user_deploy_limit = original_user_deploys;
                continue;
            }
            Err(CasperError::SystemRuntimeError(
                SystemDeployPlatformFailure::GasPaymentFailure(msg)
                | SystemDeployPlatformFailure::GasRefundFailure(msg),
            )) => {
                let retry_err = CasperError::SystemRuntimeError(
                    SystemDeployPlatformFailure::GasRefundFailure(msg.clone()),
                );
                if let Some(next_limit) = next_checkpoint_retry_limit(&retry_err, user_deploy_limit)
                {
                    retry_count += 1;
                    tracing::warn!(
                        "Checkpoint payment accounting failed for selected deploy batch in block #{}; retrying with fewer user deploys: attempted_user_deploys={}, attempted_total_deploys={}, next_user_deploys={}, error={}",
                        next_block_num,
                        attempted_user_deploys,
                        attempted_total_deploys,
                        next_limit,
                        msg
                    );
                    user_deploy_limit = next_limit;
                    continue;
                }
                let (removed_from_deploy_storage, removed_from_rejected_buffer) =
                    quarantine_refund_failure_deploy(
                        deploy_storage.clone(),
                        rejected_deploy_buffer.clone(),
                        &msg,
                    )?;
                tracing::warn!(
                    "Gas payment accounting failure during checkpoint; quarantined_toxic_deploy_storage={} quarantined_toxic_rejected_buffer={} error={}",
                    removed_from_deploy_storage,
                    removed_from_rejected_buffer,
                    msg
                );
                return Ok(BlockCreatorResult::NoNewDeploys);
            }
            Err(err) if is_retryable_single_value_batch_error(&err) => {
                retry_count += 1;
                if let Some(next_limit) = next_checkpoint_retry_limit(&err, user_deploy_limit) {
                    tracing::warn!(
                        "Checkpoint merge rejected selected deploy batch for block #{}; retrying with fewer user deploys: attempted_user_deploys={}, attempted_total_deploys={}, next_user_deploys={}, error={}",
                        next_block_num,
                        attempted_user_deploys,
                        attempted_total_deploys,
                        next_limit,
                        err
                    );
                    user_deploy_limit = next_limit;
                    continue;
                }
                if user_deploy_limit != 1 {
                    return Err(err);
                }
                // The oldest selected deploy fails on this pre-state by itself,
                // so no block built on it can include that deploy.
                let unexecutable = ordered_user_deploys.remove(0);
                // Changed by the dev merge of 2026-11-18 (DR-138): a selected
                // candidate is a legacy deploy or an offered envelope. An envelope
                // takes the offered quarantine, which also ends its recovery
                // custody (DR-116 gap G6).
                // let (removed_from_deploy_storage, removed_from_rejected_buffer) =
                //     quarantine_deploy(&deploy_storage, &rejected_deploy_buffer, &unexecutable.sig)?;
                let (unexecutable_id, (removed_from_deploy_storage, removed_from_rejected_buffer)) =
                    match &unexecutable {
                        PendingDeployCandidate::Legacy(deploy) => (
                            deploy.sig.to_vec(),
                            quarantine_deploy(
                                &deploy_storage,
                                &rejected_deploy_buffer,
                                &deploy.sig,
                            )?,
                        ),
                        PendingDeployCandidate::Envelope(envelope) => {
                            let identity = envelope.identity().as_bytes().to_vec();
                            let removed = match envelope.identity() {
                                models::rust::deploy_id::DeployLookupId::V6(deploy_id) => {
                                    quarantine_offered_candidate(
                                        &deploy_storage,
                                        &rejected_deploy_buffer,
                                        EnvelopeRejection {
                                            deploy_id: *deploy_id,
                                            pre_state_root: None,
                                            block_number: next_block_num,
                                            reason: err.to_string(),
                                        },
                                    )?
                                }
                                _ => quarantine_deploy(
                                    &deploy_storage,
                                    &rejected_deploy_buffer,
                                    &identity,
                                )?,
                            };
                            (identity, removed)
                        }
                    };
                tracing::error!(
                    target: "f1r3fly.casper.recovery",
                    // Changed by the dev merge of 2026-11-18 (DR-138): the identity of
                    // either candidate form.
                    // deploy_sig = %hex::encode(&unexecutable.sig),
                    deploy_sig = %hex::encode(&unexecutable_id),
                    block_number = next_block_num,
                    removed_from_deploy_storage,
                    removed_from_rejected_buffer,
                    error = %err,
                    "Quarantined a deploy that fails the checkpoint on its own; building the block without it"
                );
                user_deploy_limit = ordered_user_deploys.len();
                if user_deploy_limit == 0
                    && dummy_deploys.is_empty()
                    && !has_slashing_deploys
                    && !allow_empty_blocks
                {
                    record_empty_block_skip();
                    return Ok(BlockCreatorResult::NoNewDeploys);
                }
            }
            Err(err) => return Err(err),
        }
    };
    tracing::debug!(
        target: "f1r3fly.block_creator.timing",
        "compute_deploys_checkpoint_ms={}",
        checkpoint_started.elapsed().as_millis()
    );
    metrics::histogram!(
        BLOCK_CREATOR_COMPUTE_DEPLOYS_CHECKPOINT_TIME_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .record(checkpoint_started.elapsed().as_secs_f64());

    let interpreter_util::DeploysEnvelopeCheckpoint {
        pre_state_hash,
        post_state_hash,
        deploys: processed_deploys,
        rejected_deploys,
        system_deploys: processed_system_deploys,
        bonds: new_bonds,
        applied_from_scope,
        merge_base,
        block_hash_leaves,
    } = checkpoint_data;

    let block_bonds = {
        // The floor requirement is real here even for parentless fixture
        // shapes: a block's bonds are the floor committee, so a snapshot
        // with no derivable floor cannot package bonds.
        let ctx = floor_ctx.as_ref().ok_or_else(|| {
            CasperError::Other(
                "finalized_floor requires a non-empty parent set; genesis pre-state comes from \
                 config"
                    .to_string(),
            )
        })?;
        let committee: Vec<Bond> =
            crate::rust::finality::floor::floor_committee(runtime_manager, &ctx.floor_state)
                .await?;
        if committee.len() != new_bonds.len() {
            tracing::info!(
                target: "f1r3fly.casper.bonds_validation",
                floor_number = ctx.floor.block_number,
                committee = committee.len(),
                post_state_bonds = new_bonds.len(),
                "block bonds field differs from post-state bonds"
            );
        }
        committee
    };

    let casper_version = casper_snapshot.on_chain_state.shard_conf.casper_version;

    // Span[F].trace(ProcessDeploysAndCreateBlockMetricsSource) from Scala
    let _span =
        tracing::info_span!(target: "f1r3fly.casper.create_block", "process-deploys-and-create-block")
            .entered();

    tracing::event!(tracing::Level::DEBUG, mark = "before-packing-block");
    // Create unsigned block
    let package_started = std::time::Instant::now();
    let pre_state_hash_for_result = pre_state_hash.clone();
    let post_state_hash_for_result = post_state_hash.clone();
    let unsigned_block = package_block_envelopes(
        &block_data,
        parents.iter().map(|p| p.block_hash.clone()).collect(),
        justifications.iter().cloned().collect(),
        pre_state_hash,
        post_state_hash,
        processed_deploys,
        rejected_deploys,
        processed_system_deploys,
        block_bonds,
        applied_from_scope,
        merge_base,
        shard_id,
        casper_snapshot.chain_id.clone(),
        casper_version,
        &block_hash_leaves,
    );
    let package_ms = package_started.elapsed().as_millis();
    metrics::histogram!(
        BLOCK_CREATOR_PACKAGE_BLOCK_TIME_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .record(package_started.elapsed().as_secs_f64());

    tracing::event!(tracing::Level::DEBUG, mark = "block-created");
    // Sign the block.  Reuse the leaves computed during replay — a
    // 32-deploy block skips ~200 µs of leaf re-hashing on the propose
    // critical path.
    let sign_started = std::time::Instant::now();
    let signed_block =
        validator_identity.sign_block_with_leaves(&unsigned_block, &block_hash_leaves);
    let sign_ms = sign_started.elapsed().as_millis();
    let signed_block_bytes = signed_block.to_proto().encoded_len();
    metrics::gauge!(BLOCK_CREATOR_PACKED_BLOCK_BYTES_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(signed_block_bytes as f64);

    for processed in &signed_block.body.deploys {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "carrier_created",
            deploy_sig = %hex::encode(processed.identity_bytes()),
            block_hash = %hex::encode(&signed_block.block_hash),
            block_number = signed_block.body.state.block_number,
            sender = %hex::encode(&signed_block.sender),
            failed = processed.is_failed(),
            parents = ?signed_block.header.parents_hash_list.iter().map(hex::encode).collect::<Vec<_>>(),
            "deploy lifecycle"
        );
    }
    for rejected in &signed_block.body.rejected_deploys {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "rejection_recorded",
            deploy_sig = %hex::encode(&rejected.sig),
            block_hash = %hex::encode(&signed_block.block_hash),
            block_number = signed_block.body.state.block_number,
            carrier = %hex::encode(&rejected.carrier),
            duplicate = rejected.duplicate,
            "deploy lifecycle"
        );
    }

    let selected_user_deploys_for_buffer_drain: Vec<Signed<DeployData>> = ordered_user_deploys
        .iter()
        .take(user_deploy_limit)
        .filter_map(|candidate| match candidate {
            PendingDeployCandidate::Legacy(deploy) => Some(deploy.clone()),
            PendingDeployCandidate::Envelope(_) => None,
        })
        .collect();
    let removed_recovered_from_storage = drain_selected_recovered_deploys_from_deploy_storage(
        &deploy_storage,
        &rejected_deploy_buffer,
        &selected_user_deploys_for_buffer_drain,
    )?;
    if removed_recovered_from_storage > 0 {
        tracing::info!(
            target: "f1r3fly.casper.recovery",
            "Removed {} selected recovered deploy(s) from ordinary deploy storage after packaging block #{}; rejected-buffer entries retained until finalized-won",
            removed_recovered_from_storage,
            next_block_num
        );
    }
    tracing::event!(tracing::Level::DEBUG, mark = "block-signed");

    let block_info = pretty_printer::PrettyPrinter::build_string_block_message(&signed_block, true);
    let deploy_count = signed_block.body.deploys.len();
    tracing::debug!("Block created: {} ({}d)", block_info, deploy_count);
    let total_create_block_ms = create_started.elapsed().as_millis();

    tracing::debug!(
        target: "f1r3fly.block_creator.timing",
        "Block creator timing: package_ms={}, sign_ms={}, packed_block_bytes={}, total_create_block_ms={}",
        package_ms,
        sign_ms,
        signed_block_bytes,
        total_create_block_ms
    );
    metrics::histogram!(
        BLOCK_CREATOR_TOTAL_TIME_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .record(create_started.elapsed().as_secs_f64());

    RuntimeManager::trim_allocator();

    Ok(BlockCreatorResult::Created(
        signed_block,
        pre_state_hash_for_result,
        post_state_hash_for_result,
        deploy_admission,
    ))
}

#[cfg(test)]
fn package_block(
    block_data: &BlockData,
    parents: Vec<Bytes>,
    justifications: Vec<Justification>,
    pre_state_hash: Bytes,
    post_state_hash: Bytes,
    deploys: Vec<ProcessedDeploy>,
    rejected_deploys: Vec<RejectedDeploy>,
    system_deploys: Vec<ProcessedSystemDeploy>,
    bonds_map: Vec<Bond>,
    applied_from_scope: Vec<Bytes>,
    merge_base: Option<BlockHash>,
    shard_id: String,
    chain_id: BlockHash,
    version: i64,
    block_hash_leaves: &[[u8; 32]],
) -> BlockMessage {
    package_block_envelopes(
        block_data,
        parents,
        justifications,
        pre_state_hash,
        post_state_hash,
        deploys.into_iter().map(Into::into).collect(),
        rejected_deploys,
        system_deploys,
        bonds_map,
        applied_from_scope,
        merge_base,
        shard_id,
        // Added by the dev merge of 2026-11-18 (DR-138): dev's chain identity.
        chain_id,
        version,
        block_hash_leaves,
    )
}

fn package_block_envelopes(
    block_data: &BlockData,
    parents: Vec<Bytes>,
    justifications: Vec<Justification>,
    pre_state_hash: Bytes,
    post_state_hash: Bytes,
    deploys: Vec<ProcessedUserDeploy>,
    rejected_deploys: Vec<RejectedDeploy>,
    system_deploys: Vec<ProcessedSystemDeploy>,
    bonds_map: Vec<Bond>,
    applied_from_scope: Vec<Bytes>,
    merge_base: Option<BlockHash>,
    shard_id: String,
    // Added by the dev merge of 2026-11-18 (DR-138): dev's header carries the
    // chain identity, as dev's `package_block` does.
    chain_id: BlockHash,
    version: i64,
    block_hash_leaves: &[[u8; 32]],
) -> BlockMessage {
    let state = F1r3flyState {
        pre_state_hash,
        post_state_hash,
        bonds: bonds_map,
        block_number: block_data.block_number,
    };

    let body = Body {
        state,
        deploys,
        rejected_deploys,
        system_deploys,
        extra_bytes: Bytes::new(),
        applied_from_scope,
        // None = header-derivable (single-parent, genesis): recorded as
        // empty bytes per the field contract.
        merge_base: merge_base.unwrap_or_default(),
    };

    let header = Header {
        parents_hash_list: parents,
        timestamp: block_data.time_stamp,
        version,
        extra_bytes: Bytes::new(),
        chain_id,
    };

    proto_util::unsigned_block_proto_with_leaves(
        body,
        header,
        justifications,
        shard_id,
        Some(block_data.seq_num),
        block_hash_leaves,
    )
}

fn not_expired_deploy(earliest_block_number: i64, deploy_data: &DeployData) -> bool {
    deploy_data.valid_after_block_number > earliest_block_number
}

fn not_future_deploy(current_block_number: i64, deploy_data: &DeployData) -> bool {
    deploy_data.valid_after_block_number < current_block_number
}

#[cfg(test)]
mod tests {
    use crypto::rust::public_key::PublicKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use proptest::strategy::Strategy as _;
    use rspace_plus_plus::rspace::errors::HistoryError;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    use super::*;

    fn offered_pending_envelope() -> DeployEnvelope { offered_pending_envelope_at(1) }

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered path decodes only the V3
    // intent (decision 2), so the fixture wraps its V1 record in a V3 intent with no grant use and
    // no conversion; the schedule price, the ceilings, the exposure, the source caps and the signed
    // price are the U256 of the same literals.
    fn offered_pending_envelope_at(time_stamp: i64) -> DeployEnvelope {
        use crypto::rust::signatures::secp256k1::Secp256k1;
        use crypto::rust::signatures::signed::Cosigned;
        use models::rust::cost_deploy_data::DeployData as CostDeployData;
        use models::rust::phlo_controls::PhloControlsV1;
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the V3 intent and the U256
        // amounts. It was:
        // use models::rust::phlo_intent::PhloFundingIntentV1;
        use models::rust::phlo_intent::{
            PhloConversionCompositionV3, PhloFundingIntentV1, PhloFundingIntentV3,
            PhloFundingIntentV3Limits,
        };
        use models::rust::phlo_schedule::{PhloResourceClassV1, PhloScheduleV1};
        use models::rust::phlo_source::{PhloSourceLimits, PhloSourcePolicyV1};
        use models::rust::signed_phlo_deploy::OfferedFundedDeploy;
        use shared::rust::u256::U256;

        let limits = models::rust::cost_protocol_limits::offered_funded_v6_limits();
        let schedule = PhloScheduleV1 {
            protocol_version: 6,
            network: b"test",
            shard: b"test",
            settlement_asset: b"REV",
            settlement_unit: b"atomic-REV",
            decimal_scale: 8,
            classes: vec![PhloResourceClassV1 {
                identity: b"compute",
                measurement_unit: b"phlo",
                measurement_rule: [1; 32],
                valuation_rule: [2; 32],
                weight: 1,
            }],
            actual_price: U256::from_u64(2),
            compatibility_rule: [3; 32],
        };
        let digest = schedule
            .digest(limits.envelope.payload.funding.controls().schedule(1))
            .unwrap();
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the V1 record goes inside a V3
        // intent, with U256 amounts. It was:
        // let intent = PhloFundingIntentV1 {
        //     controls: PhloControlsV1 {
        //         limit: 10,
        //         price_ceiling: 3,
        //         required_owner_ceilings: vec![3],
        //         permitted_schedules: vec![schedule],
        //     },
        //     schedule_commitment: digest,
        //     total_exposure: 30,
        //     sources: vec![PhloSourcePolicyV1::new(
        //         b"custody",
        //         100,
        //         100,
        //         true,
        //         Vec::new(),
        //         PhloSourceLimits {
        //             wire: limits.envelope.payload.funding.wire,
        //             resource_permissions: 0,
        //             authority_nodes: 0,
        //         },
        //     )
        //     .unwrap()],
        // }
        // .encode(limits.envelope.payload.funding)
        // .unwrap();
        let funding_limits = limits.envelope.payload.funding;
        let intent = PhloFundingIntentV3 {
            base: PhloFundingIntentV1 {
                controls: PhloControlsV1 {
                    limit: 10,
                    price_ceiling: U256::from_u64(3),
                    required_owner_ceilings: vec![U256::from_u64(3)],
                    permitted_schedules: vec![schedule],
                },
                schedule_commitment: digest,
                total_exposure: U256::from_u64(30),
                sources: vec![PhloSourcePolicyV1::new(
                    b"custody",
                    U256::from_u64(100),
                    U256::from_u64(100),
                    true,
                    Vec::new(),
                    PhloSourceLimits {
                        wire: funding_limits.wire,
                        resource_permissions: 0,
                        authority_nodes: 0,
                    },
                )
                .expect("the source policy is valid")],
            },
            grant_uses: Vec::new(),
            conversion: PhloConversionCompositionV3::NoConversion,
        }
        .encode(PhloFundingIntentV3Limits {
            wire: funding_limits.wire,
            base: funding_limits,
            grant_uses: funding_limits.wire.total_bytes / 8,
            grant_id_bytes: funding_limits.wire.field_bytes,
            quote_evidence_bytes: funding_limits.wire.field_bytes,
        })
        .expect("the V3 funding intent encodes");
        let body = CostDeployData {
            parameters: Vec::new(),
            term: "Nil".to_owned(),
            language: "rholang".to_owned(),
            time_stamp,
            valid_after_block_number: 0,
            shard_id: "test".to_owned(),
            expiration_timestamp: None,
            authority_presentations: Vec::new(),
        };
        let offer =
            OfferedFundedDeploy::new(body, intent, 10, U256::from_u64(2), limits.envelope.payload)
                .unwrap();
        let signed = Cosigned::create_single_envelope(
            offer,
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[9; 32]),
        )
        .unwrap();
        DeployEnvelope::from_proto(
            OfferedFundedDeploy::to_proto(&signed).unwrap(),
            limits.envelope,
        )
        .unwrap()
    }

    #[tokio::test]
    async fn offered_pending_candidate_retains_full_signed_format_under_typed_selection() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(KeyValueDeployStorage::new(&mut kvm).await.unwrap());
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap(),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();
        let offered = offered_pending_envelope();
        deploy_storage.add_envelope_if_absent(&offered).unwrap();
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 8;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let prepared = prepare_user_deploys_with_policy_and_limits(
            &snapshot,
            20,
            100,
            deploy_storage.read_all().unwrap(),
            deploy_storage
                .read_all_envelopes(
                    models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope,
                )
                .unwrap(),
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                ordinary_cap_source: OrdinaryCapSource::Base,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
                allow_ordinary: true,
                ordinary_cap: 8,
                allow_in_scope_recovery: false,
                in_scope_recovery_cap: 0,
                reserve_tail: false,
                fallback: false,
                backpressure: false,
            },
            None,
            Some(models::rust::cost_protocol_limits::offered_funded_v6_limits()),
        )
        .await
        .unwrap();
        assert!(prepared.deploys.is_empty());
        assert_eq!(prepared.selected_candidates.len(), 1);
        assert!(matches!(
            prepared.selected_candidates.as_slice(),
            [PendingDeployCandidate::Envelope(candidate)] if candidate == &offered
        ));
        assert_eq!(prepared.selected_ordinary_count, 1);
    }

    #[tokio::test]
    async fn active_funding_selects_offered_on_every_block_and_ignores_legacy_pending() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(KeyValueDeployStorage::new(&mut kvm).await.unwrap());
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap(),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();
        let offered = offered_pending_envelope();
        let legacy =
            construct_deploy::basic_deploy_data(73, None, Some("test".to_string())).unwrap();
        deploy_storage.add(vec![legacy.clone()]).unwrap();
        deploy_storage.add_envelope_if_absent(&offered).unwrap();
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 8;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let policy = DeployAdmissionPolicy {
            ordinary_cap_source: OrdinaryCapSource::Base,
            in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            allow_ordinary: true,
            ordinary_cap: 8,
            allow_in_scope_recovery: false,
            in_scope_recovery_cap: 0,
            reserve_tail: false,
            fallback: false,
            backpressure: false,
        };
        let limits = Some(models::rust::cost_protocol_limits::offered_funded_v6_limits());
        let current_time = legacy.data.time_stamp + 1;
        let even = prepare_user_deploys_with_policy_and_limits(
            &snapshot,
            20,
            current_time,
            deploy_storage.read_all().unwrap(),
            deploy_storage
                .read_all_envelopes(
                    models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope,
                )
                .unwrap(),
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &block_store,
            false,
            policy,
            None,
            limits,
        )
        .await
        .unwrap();
        assert!(even.deploys.is_empty());
        assert!(matches!(
            even.selected_candidates.as_slice(),
            [PendingDeployCandidate::Envelope(candidate)] if candidate == &offered
        ));
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3).
        // assert!(matches!(
        //     even.offered_legacy_fallback.as_slice(),
        //     [PendingDeployCandidate::Legacy(candidate)] if candidate == &legacy
        // ));
        let odd = prepare_user_deploys_with_policy_and_limits(
            &snapshot,
            21,
            current_time,
            deploy_storage.read_all().unwrap(),
            deploy_storage
                .read_all_envelopes(
                    models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope,
                )
                .unwrap(),
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            policy,
            None,
            limits,
        )
        .await
        .unwrap();
        // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). Odd blocks no
        // longer select legacy deploys.
        // assert!(odd.deploys.contains(&legacy));
        // assert!(odd.offered_legacy_fallback.is_empty());
        // assert!(odd
        //     .selected_candidates
        //     .iter()
        //     .all(|candidate| matches!(candidate, PendingDeployCandidate::Legacy(_))));
        assert!(odd.deploys.is_empty());
        assert!(matches!(
            odd.selected_candidates.as_slice(),
            [PendingDeployCandidate::Envelope(candidate)] if candidate == &offered
        ));
    }

    fn offered_selection_policy(ordinary_cap: usize) -> DeployAdmissionPolicy {
        DeployAdmissionPolicy {
            ordinary_cap_source: OrdinaryCapSource::Base,
            in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            allow_ordinary: true,
            ordinary_cap,
            allow_in_scope_recovery: false,
            in_scope_recovery_cap: 0,
            reserve_tail: false,
            fallback: false,
            backpressure: false,
        }
    }

    async fn prepare_offered_selection(
        envelopes: &[DeployEnvelope],
        ordinary_cap: usize,
    ) -> (Arc<KeyValueDeployStorage>, PreparedUserDeploys) {
        prepare_offered_selection_at(envelopes, ordinary_cap, 20).await
    }

    async fn prepare_offered_selection_at(
        envelopes: &[DeployEnvelope],
        ordinary_cap: usize,
        block_number: i64,
    ) -> (Arc<KeyValueDeployStorage>, PreparedUserDeploys) {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("in-memory deploy storage opens"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("in-memory rejected buffer opens"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("in-memory block store opens");
        for envelope in envelopes {
            assert!(deploy_storage
                .add_envelope_if_absent(envelope)
                .expect("pending envelope insert succeeds"));
        }
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 8;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let prepared = prepare_user_deploys_with_policy_and_limits(
            &snapshot,
            block_number,
            100,
            deploy_storage.read_all().unwrap(),
            deploy_storage
                .read_all_envelopes(
                    models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope,
                )
                .unwrap(),
            deploy_storage.clone(),
            rejected_deploy_buffer,
            &block_store,
            false,
            offered_selection_policy(ordinary_cap),
            None,
            Some(models::rust::cost_protocol_limits::offered_funded_v6_limits()),
        )
        .await
        .expect("offered selection succeeds");
        (deploy_storage, prepared)
    }

    // Disabled by DR-134 (DR-65, O-4): with G2 the stored offers join the
    // batch up to the ordinary cap, and no offer becomes an alternate. The
    // batch example below replaces this one.
    // #[tokio::test]
    // async fn deferred_offered_envelopes_become_bounded_canonical_alternates() {
    //     let envelopes = [
    //         offered_pending_envelope_at(3),
    //         offered_pending_envelope_at(1),
    //         offered_pending_envelope_at(2),
    //     ];
    //     let (_, wide) = prepare_offered_selection(&envelopes, 8).await;
    //     assert!(matches!(
    //         wide.selected_candidates.as_slice(),
    //         [PendingDeployCandidate::Envelope(candidate)] if candidate == &envelopes[1]
    //     ));
    //     assert_eq!(wide.offered_alternates, vec![
    //         envelopes[2].clone(),
    //         envelopes[0].clone()
    //     ]);
    //
    //     let (_, narrow) = prepare_offered_selection(&envelopes, 2).await;
    //     assert!(matches!(
    //         narrow.selected_candidates.as_slice(),
    //         [PendingDeployCandidate::Envelope(candidate)] if candidate == &envelopes[1]
    //     ));
    //     assert_eq!(narrow.offered_alternates, vec![envelopes[2].clone()]);
    // }

    /// Added by DR-134 (DR-65, O-4): the stored offers join one batch, in
    /// canonical order, up to the ordinary cap, and none becomes an alternate.
    #[tokio::test]
    async fn stored_offers_join_one_canonical_batch_up_to_the_ordinary_cap() {
        let envelopes = [
            offered_pending_envelope_at(3),
            offered_pending_envelope_at(1),
            offered_pending_envelope_at(2),
        ];
        let selected = |prepared: &PreparedUserDeploys| -> Vec<DeployEnvelope> {
            ordered_user_candidates(prepared.selected_candidates.clone())
                .into_iter()
                .map(|candidate| match candidate {
                    PendingDeployCandidate::Envelope(envelope) => envelope,
                    PendingDeployCandidate::Legacy(_) => panic!("an offered shard selects offers"),
                })
                .collect()
        };
        let (_, wide) = prepare_offered_selection(&envelopes, 8).await;
        assert_eq!(selected(&wide), vec![
            envelopes[1].clone(),
            envelopes[2].clone(),
            envelopes[0].clone()
        ]);
        assert!(wide.offered_alternates.is_empty());

        let (_, narrow) = prepare_offered_selection(&envelopes, 2).await;
        assert_eq!(selected(&narrow), vec![
            envelopes[1].clone(),
            envelopes[2].clone()
        ]);
        assert!(narrow.offered_alternates.is_empty());
    }

    fn inactive_pending_envelope(seed: u8) -> DeployEnvelope {
        use crypto::rust::signatures::secp256k1::Secp256k1;
        use crypto::rust::signatures::signed::Cosigned;
        use models::rust::cost_deploy_data::DeployData as CostDeployData;

        DeployEnvelope::from_body_envelope(
            Cosigned::create_single_envelope(
                CostDeployData {
                    parameters: Vec::new(),
                    term: "Nil".to_owned(),
                    language: "rholang".to_owned(),
                    time_stamp: i64::from(seed) + 1,
                    valid_after_block_number: 0,
                    shard_id: "test".to_owned(),
                    expiration_timestamp: None,
                    authority_presentations: Vec::new(),
                },
                Box::new(Secp256k1),
                PrivateKey::from_bytes(&[seed.wrapping_add(4); 32]),
            )
            .expect("body envelope signs"),
        )
        .expect("body envelope builds")
    }

    fn v6_identity(envelope: &DeployEnvelope) -> models::rust::deploy_id::DeployIdV6 {
        let models::rust::deploy_id::DeployLookupId::V6(deploy_id) = envelope.identity() else {
            panic!("expected a v6 identity")
        };
        *deploy_id
    }

    #[tokio::test]
    async fn inactive_pending_envelope_is_quarantined_without_stopping_selection() {
        let inactive = inactive_pending_envelope(0);
        assert_ne!(inactive.format(), DeployEnvelopeFormat::OfferedFunded);
        let models::rust::deploy_id::DeployLookupId::V6(inactive_id) = inactive.identity() else {
            panic!("expected a v6 identity")
        };
        let inactive_id = *inactive_id;
        let offered = offered_pending_envelope();
        let (deploy_storage, prepared) =
            prepare_offered_selection(&[inactive, offered.clone()], 8).await;
        assert!(matches!(
            prepared.selected_candidates.as_slice(),
            [PendingDeployCandidate::Envelope(candidate)] if candidate == &offered
        ));
        let storage = deploy_storage;
        assert!(!storage
            .contains_envelope_id(&inactive_id)
            .expect("envelope lookup succeeds"));
        assert_eq!(
            storage.envelope_rejection(&inactive_id),
            Some(EnvelopeRejection {
                deploy_id: inactive_id,
                pre_state_root: None,
                block_number: 20,
                reason: "pending envelope has an inactive authorization format".to_string(),
            })
        );
    }

    #[derive(Debug, PartialEq, Eq)]
    enum ModelOutcome {
        Created,
        NoNewDeploys,
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(512))]

        /// Extracted from `OfferedCandidateQuarantine.tla`: one proposal driven through
        /// `next_offered_attempt` exactly as `create_inner` drives it satisfies
        /// `NoCandidateErrorEscapes`, `FundableWindowIncluded` (which replaces
        /// `FirstFundableIncluded` since DR-134),
        /// `RemovedOnlyByInclusionOrQuarantine`, `QuarantinedNeverIncluded`, and
        /// `AttemptsBounded`.
        // Changed by DR-134 (DR-65, O-6): `create_inner` drives a batch. A
        // rejected member is quarantined and the rest of the batch runs again;
        // `next_offered_attempt` runs only when the batch is empty. The model
        // follows that loop: the included members are the fundable members of
        // the window (FundableWindowIncluded), each unfundable member is
        // quarantined, and the attempts stay at most cap + 1.
        #[test]
        fn offered_attempt_loop_matches_quarantine_model(
            fundable in proptest::collection::vec(proptest::prelude::any::<bool>(), 0..8),
            cap in 1usize..6,
            other_work in proptest::prelude::any::<bool>(),
        ) {
            let window: Vec<usize> = (0..fundable.len().min(cap)).collect();
            // Changed by DR-134 (DR-65, O-6): the batch loop of `create_inner`.
            // The decision pass stops at the first member that fails alone, so
            // each attempt quarantines that member and retries the rest.
            let mut batch = window.clone();
            let mut no_alternates = Vec::<usize>::new().into_iter();
            let mut attempts = 0usize;
            let mut quarantined = Vec::with_capacity(window.len());
            let mut included = Vec::new();
            let outcome = loop {
                if batch.is_empty() {
                    match next_offered_attempt(&mut no_alternates, other_work) {
                        OfferedAttempt::NoNewDeploys => break ModelOutcome::NoNewDeploys,
                        OfferedAttempt::NoUserDeploys => {
                            attempts += 1;
                            break ModelOutcome::Created;
                        }
                        OfferedAttempt::Candidate(_) => {
                            panic!("a batch proposal has no alternates")
                        }
                    }
                }
                attempts += 1;
                match batch.iter().position(|member| !fundable[*member]) {
                    None => {
                        included = batch.clone();
                        break ModelOutcome::Created;
                    }
                    Some(position) => {
                        quarantined.push(batch.remove(position));
                    }
                }
            };
            let fundable_window: Vec<usize> = window
                .iter()
                .copied()
                .filter(|member| fundable[*member])
                .collect();
            proptest::prop_assert_eq!(&included, &fundable_window);
            let unfundable_window: Vec<usize> = window
                .iter()
                .copied()
                .filter(|member| !fundable[*member])
                .collect();
            proptest::prop_assert_eq!(&quarantined, &unfundable_window);
            match fundable_window.is_empty() {
                false => proptest::prop_assert_eq!(outcome, ModelOutcome::Created),
                true => proptest::prop_assert_eq!(outcome == ModelOutcome::Created, other_work),
            }
            proptest::prop_assert!(quarantined.iter().all(|candidate| !fundable[*candidate]));
            proptest::prop_assert!(attempts <= cap + 1);
        }
    }

    proptest::proptest! {
        #![proptest_config(proptest::prelude::ProptestConfig::with_cases(32))]

        /// Extracted from `OfferedCandidateQuarantine.tla` (`AttemptsBounded`: at most
        /// `ordinary_cap - 1` alternates in canonical order) and from
        /// `OfferedOnlyActivation.v` (`selection_is_height_independent`,
        /// `selection_contains_only_offered`, and quarantine of inactive formats).
        #[test]
        fn offered_selection_window_is_canonical_bounded_and_height_independent(
            stamps in proptest::collection::btree_set(1i64..1_000, 1..6)
                .prop_flat_map(|stamps| {
                    let ordered: Vec<i64> = stamps.into_iter().collect();
                    proptest::strategy::Just(ordered).prop_shuffle()
                }),
            inactive in 0u8..3,
            cap in 1usize..6,
            first_height in 20i64..40,
            second_height in 20i64..40,
        ) {
            let runtime = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("test runtime builds");
            let offered: Vec<DeployEnvelope> =
                stamps.iter().map(|stamp| offered_pending_envelope_at(*stamp)).collect();
            let inactive: Vec<DeployEnvelope> = (0..inactive).map(inactive_pending_envelope).collect();
            let mut pending = Vec::with_capacity(offered.len() + inactive.len());
            pending.extend(offered.iter().cloned());
            pending.extend(inactive.iter().cloned());
            let mut canonical = offered.clone();
            canonical.sort_by(|left, right| {
                left.body()
                    .time_stamp
                    .cmp(&right.body().time_stamp)
                    .then_with(|| left.identity().as_bytes().cmp(right.identity().as_bytes()))
            });
            let mut selections = Vec::with_capacity(2);
            for height in [first_height, second_height] {
                let (storage, prepared) =
                    runtime.block_on(prepare_offered_selection_at(&pending, cap, height));
                proptest::prop_assert!(prepared.deploys.is_empty());
                // Changed by DR-134 (DR-65, O-4): a batch has no alternates.
                // proptest::prop_assert!(prepared.offered_alternates.len() < cap);
                proptest::prop_assert!(prepared.offered_alternates.is_empty());
                let selected: Vec<DeployEnvelope> = prepared
                    .selected_candidates
                    .iter()
                    .map(|candidate| match candidate {
                        PendingDeployCandidate::Envelope(envelope) => envelope.clone(),
                        PendingDeployCandidate::Legacy(_) => {
                            panic!("active selection admitted a body-only deploy")
                        }
                    })
                    .collect();
                // Changed by DR-134 (DR-65, O-4): the batch is the canonical
                // prefix of the offers, up to the ordinary cap.
                // proptest::prop_assert_eq!(&selected, &canonical[..1].to_vec());
                // let expected_alternates = canonical.len().min(cap) - 1;
                // proptest::prop_assert_eq!(
                //     &prepared.offered_alternates,
                //     &canonical[1..=expected_alternates].to_vec()
                // );
                let selected: Vec<DeployEnvelope> = ordered_user_candidates(
                    selected
                        .into_iter()
                        .map(PendingDeployCandidate::Envelope)
                        .collect(),
                )
                .into_iter()
                .map(|candidate| match candidate {
                    PendingDeployCandidate::Envelope(envelope) => envelope,
                    PendingDeployCandidate::Legacy(_) => panic!("an offered shard selects offers"),
                })
                .collect();
                proptest::prop_assert_eq!(&selected, &canonical[..canonical.len().min(cap)].to_vec());
                for envelope in &inactive {
                    let deploy_id = v6_identity(envelope);
                    proptest::prop_assert!(!storage
                        .contains_envelope_id(&deploy_id)
                        .expect("envelope lookup succeeds"));
                    proptest::prop_assert_eq!(
                        storage.envelope_rejection(&deploy_id).map(|rejection| rejection.pre_state_root),
                        Some(None)
                    );
                }
                selections.push((selected, prepared.offered_alternates));
            }
            proptest::prop_assert_eq!(&selections[0], &selections[1]);
        }
    }

    fn validator(byte: u8) -> Validator { Bytes::from(vec![byte; models::rust::validator::LENGTH]) }

    fn invalid_block_hash(byte: u8) -> BlockHash { Bytes::from(vec![byte; 32]) }

    fn validator_identity(byte: u8) -> ValidatorIdentity {
        ValidatorIdentity {
            public_key: PublicKey::new(validator(byte)),
            private_key: PrivateKey::from_bytes(&[byte; 32]),
            signature_algorithm: "test".to_string(),
        }
    }

    fn test_block(
        hash: BlockHash,
        sender: Validator,
        parents: Vec<BlockHash>,
        block_number: i64,
        deploys: Vec<ProcessedDeploy>,
    ) -> BlockMessage {
        let mut block = package_block(
            &BlockData {
                time_stamp: block_number,
                block_number,
                sender: PublicKey::new(sender.clone()),
                seq_num: block_number as i32,
            },
            parents,
            Vec::new(),
            Bytes::new(),
            Bytes::new(),
            deploys,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            Vec::new(),
            None,
            "test".to_string(),
            BlockHash::new(),
            1,
            &[],
        );
        block.sender = sender;
        block.block_hash = hash;
        block
    }

    fn fallback(allowed: bool, cap: usize) -> FreshAdmissionFallback {
        FreshAdmissionFallback {
            allowed,
            cap,
            backpressure: false,
            source: OrdinaryCapSource::Base,
        }
    }

    fn lag(dag_tip: i64, last_finalized_block: i64) -> FinalityLagStats {
        FinalityLagStats {
            dag_tip,
            last_finalized_block,
            lag: dag_tip.saturating_sub(last_finalized_block).max(0),
            stalled: false,
        }
    }

    fn stalled_lag(dag_tip: i64, last_finalized_block: i64) -> FinalityLagStats {
        FinalityLagStats {
            stalled: true,
            ..lag(dag_tip, last_finalized_block)
        }
    }

    fn branch_info(byte: u8, sender: Validator, block_number: i64) -> BranchDeployInfo {
        BranchDeployInfo {
            block_hash: invalid_block_hash(byte),
            sender,
            block_number,
            timestamp: block_number,
            deploy_sig_count: 1,
            new_sig_count: 1,
            recycled_sig_count: 0,
        }
    }

    #[tokio::test]
    async fn scope_user_deploy_gate_tracks_unfinalized_non_rejected_parent_deploys() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        let validator_id = validator(1);
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 10;

        let lfb_hash = invalid_block_hash(0x51);
        let user_hash = invalid_block_hash(0x52);
        let empty_hash = invalid_block_hash(0x53);
        let lfb = test_block(
            lfb_hash.clone(),
            validator_id.clone(),
            Vec::new(),
            1,
            Vec::new(),
        );
        let deploy = crate::rust::util::construct_deploy::basic_deploy_data(
            1,
            None,
            Some("test".to_string()),
        )
        .expect("deploy");
        let user_sig = deploy.sig.clone();
        let user = test_block(
            user_hash.clone(),
            validator_id.clone(),
            vec![lfb_hash.clone()],
            2,
            vec![ProcessedDeploy::empty(deploy)],
        );
        let empty = test_block(
            empty_hash.clone(),
            validator_id,
            vec![user_hash.clone()],
            3,
            Vec::new(),
        );

        block_store.put_block_message(&lfb).expect("put lfb");
        block_store.put_block_message(&user).expect("put user");
        block_store.put_block_message(&empty).expect("put empty");
        snapshot.last_finalized_block = lfb_hash.clone();
        snapshot.max_block_num = 3;
        snapshot.parents = vec![empty.clone()];

        assert!(scope_has_unfinalized_user_deploys(&snapshot, &block_store)
            .expect("detect parent-scope user deploy"));

        snapshot.rejected_in_scope.insert(user_sig.clone());
        assert!(scope_has_unfinalized_user_deploys(&snapshot, &block_store)
            .expect("treat rejected parent-scope user deploy as unresolved"));
        snapshot.rejected_in_scope.remove(&user_sig);

        snapshot
            .dag
            .fixture_mut()
            .finalized_blocks_set
            .insert(user_hash.clone());
        assert!(!scope_has_unfinalized_user_deploys(&snapshot, &block_store)
            .expect("ignore finalized parent-scope user deploy"));
        snapshot
            .dag
            .fixture_mut()
            .finalized_blocks_set
            .remove(&user_hash);

        snapshot.last_finalized_block = user_hash;
        assert!(!scope_has_unfinalized_user_deploys(&snapshot, &block_store)
            .expect("ignore deploy at last finalized boundary"));
    }

    #[tokio::test]
    async fn storage_user_deploy_gate_tracks_unresolved_in_scope_storage_deploys() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        let deploy = crate::rust::util::construct_deploy::basic_deploy_data(
            1,
            None,
            Some("test".to_string()),
        )
        .expect("deploy");

        let empty_capture = deploy_storage.read_all().expect("capture empty pool");
        assert!(!storage_has_unresolved_in_scope_deploys(
            &snapshot,
            &empty_capture,
        ));

        deploy_storage
            .add(vec![deploy.clone()])
            .expect("seed storage deploy");
        assert!(!storage_has_unresolved_in_scope_deploys(
            &snapshot,
            &deploy_storage.read_all().expect("capture deploy pool"),
        ));

        snapshot.deploys_in_scope.insert(deploy.sig.clone());
        assert!(!storage_has_unresolved_in_scope_deploys(
            &snapshot,
            &empty_capture,
        ));
        assert!(storage_has_unresolved_in_scope_deploys(
            &snapshot,
            &deploy_storage.read_all().expect("capture deploy pool"),
        ));

        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![deploy.clone()])
            .expect("park deploy in rejected buffer");
        assert!(storage_has_unresolved_in_scope_deploys(
            &snapshot,
            &deploy_storage.read_all().expect("capture deploy pool"),
        ));
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .remove(vec![deploy.clone()])
            .expect("remove parked deploy");

        snapshot.rejected_in_scope.insert(deploy.sig.clone());
        assert!(storage_has_unresolved_in_scope_deploys(
            &snapshot,
            &deploy_storage.read_all().expect("capture deploy pool"),
        ));
    }

    #[tokio::test]
    async fn pool_capture_quarantines_damaged_records_before_scope_check() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(KeyValueDeployStorage::new(&mut kvm).await.unwrap());
        let snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        let deploys: Vec<_> = (1..=2)
            .map(|id| {
                construct_deploy::basic_deploy_data(id, None, Some("test".to_string())).unwrap()
            })
            .collect();
        deploy_storage.add(deploys.clone()).unwrap();
        let damaged_sig = deploys[1].sig.to_vec();
        let damaged_key = deploy_storage.store.encode_key(&damaged_sig).unwrap();
        deploy_storage
            .store
            .raw_store()
            .put_one(damaged_key.clone(), vec![0xff])
            .unwrap();
        snapshot.deploys_in_scope.insert(deploys[0].sig.clone());

        let captured = deploy_storage.read_all().unwrap();
        assert_eq!(captured, HashSet::from([deploys[0].clone()]));
        assert!(storage_has_unresolved_in_scope_deploys(
            &snapshot, &captured,
        ));
        assert!(deploy_storage
            .store
            .raw_store()
            .get_one(&damaged_key)
            .unwrap()
            .is_none());

        snapshot.deploys_in_scope.clear();
        assert!(!storage_has_unresolved_in_scope_deploys(
            &snapshot, &captured,
        ));
    }

    #[tokio::test]
    async fn statistics_and_selection_share_the_pool_capture_before_a_later_insert() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(KeyValueDeployStorage::new(&mut kvm).await.unwrap());
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm).await.unwrap(),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let deploy = |time_stamp, valid_after_block_number, expiration_timestamp| {
            Signed::create(
                DeployData {
                    term: format!("@{}!(Nil)", time_stamp),
                    time_stamp,
                    phlo_price: (1).into(),
                    phlo_limit: 100_000,
                    valid_after_block_number,
                    shard_id: "test".to_string(),
                    expiration_timestamp,
                    parameters: Vec::new(),
                },
                Box::new(Secp256k1),
                PrivateKey::from_bytes(&[1; 32]),
            )
            .unwrap()
        };
        let fresh = deploy(1_000, 60, None);
        let in_scope = deploy(2_000, 60, None);
        let buffered = deploy(3_000, 60, None);
        let future = deploy(4_000, 100, None);
        let block_expired = deploy(5_000, 50, None);
        let time_expired = deploy(6_000, 60, Some(9_999));
        let later = deploy(7_000, 60, None);
        snapshot.deploys_in_scope.insert(in_scope.sig.clone());
        rejected_deploy_buffer
            .lock()
            .unwrap()
            .add(vec![buffered.clone()])
            .unwrap();
        deploy_storage
            .add(vec![
                fresh.clone(),
                in_scope.clone(),
                buffered.clone(),
                future,
                block_expired.clone(),
                time_expired.clone(),
            ])
            .unwrap();

        let captured = deploy_storage.read_all().unwrap();
        deploy_storage.add(vec![later.clone()]).unwrap();
        let fresh_stats = fresh_local_deploy_stats(
            &snapshot,
            100,
            10_000,
            &captured,
            &rejected_deploy_buffer,
            &block_store,
            None,
            None,
        )
        .unwrap();
        let in_scope_stats = in_scope_local_deploy_stats(
            &snapshot,
            100,
            10_000,
            &captured,
            &rejected_deploy_buffer,
            &block_store,
            None,
        )
        .unwrap();
        assert_eq!(fresh_stats, FreshLocalDeployStats {
            count: 1,
            oldest_age_millis: 9_000
        });
        assert_eq!(in_scope_stats, InScopeLocalDeployStats {
            count: 1,
            stranded_count: 1,
            oldest_age_millis: 8_000,
        });
        let policy = DeployAdmissionPolicy {
            allow_ordinary: true,
            ordinary_cap: normal_ordinary_deploy_cap(&snapshot),
            allow_in_scope_recovery: true,
            in_scope_recovery_cap: 8,
            reserve_tail: false,
            fallback: false,
            backpressure: false,
            ordinary_cap_source: OrdinaryCapSource::Normal,
            in_scope_recovery_cap_source: OrdinaryCapSource::Base,
        };
        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            100,
            10_000,
            captured,
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            policy,
            None,
        )
        .await
        .unwrap();
        assert_eq!(prepared.deploys, HashSet::from([fresh.clone(), in_scope]));
        assert_eq!(prepared.selected_ordinary_count, 1);
        assert_eq!(prepared.selected_in_scope_recovery_count, 1);
        assert!(deploy_storage.contains_sig(&later.sig).unwrap());
        assert!(!deploy_storage.contains_sig(&block_expired.sig).unwrap());
        assert!(!deploy_storage.contains_sig(&time_expired.sig).unwrap());
        assert!(rejected_deploy_buffer
            .lock()
            .unwrap()
            .contains_sig(&buffered.sig)
            .unwrap());

        let next_capture = deploy_storage.read_all().unwrap();
        let next_fresh_stats = fresh_local_deploy_stats(
            &snapshot,
            100,
            10_000,
            &next_capture,
            &rejected_deploy_buffer,
            &block_store,
            None,
            None,
        )
        .unwrap();
        assert_eq!(next_fresh_stats.count, 2);
        deploy_storage.remove(vec![fresh.clone()]).unwrap();
        let next_prepared = prepare_user_deploys_with_policy(
            &snapshot,
            100,
            10_000,
            next_capture,
            deploy_storage.clone(),
            rejected_deploy_buffer,
            &block_store,
            true,
            policy,
            None,
        )
        .await
        .unwrap();
        assert!(next_prepared.deploys.contains(&later));
        assert!(!deploy_storage.contains_sig(&fresh.sig).unwrap());
    }

    #[tokio::test]
    async fn deploy_inclusion_leader_tracks_user_deploy_sender_below_support_block() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot.on_chain_state.active_validators = vec![validator(1), validator(2), validator(3)];
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 10;

        let lfb_hash = invalid_block_hash(0x71);
        let user_hash = invalid_block_hash(0x72);
        let support_hash = invalid_block_hash(0x73);
        let lfb = test_block(lfb_hash.clone(), validator(1), Vec::new(), 1, Vec::new());
        let deploy = crate::rust::util::construct_deploy::basic_deploy_data(
            1,
            None,
            Some("test".to_string()),
        )
        .expect("deploy");
        let user = test_block(
            user_hash.clone(),
            validator(2),
            vec![lfb_hash.clone()],
            2,
            vec![ProcessedDeploy::empty(deploy)],
        );
        let support = test_block(
            support_hash.clone(),
            validator(3),
            vec![user_hash.clone()],
            3,
            Vec::new(),
        );

        block_store.put_block_message(&lfb).expect("put lfb");
        block_store.put_block_message(&user).expect("put user");
        block_store
            .put_block_message(&support)
            .expect("put support");
        snapshot.last_finalized_block = lfb_hash;
        snapshot.max_block_num = 3;
        snapshot.parents = vec![support];

        let progress = deploy_inclusion_progress(&snapshot, &block_store).expect("progress");

        assert_eq!(progress.leader, Some(validator(2)));
        assert_eq!(
            progress.latest_deploy,
            Some(BranchDeployInfo {
                block_hash: user_hash,
                sender: validator(2),
                block_number: 2,
                timestamp: 2,
                deploy_sig_count: 1,
                new_sig_count: 1,
                recycled_sig_count: 0,
            })
        );
        assert_ne!(
            progress.leader,
            Some(validator_identity(3).public_key.bytes)
        );
    }

    #[test]
    fn non_leader_recovery_backlog_disables_ordinary_deploy_selection() {
        let snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        assert!(
            !ordinary_admission_policy(
                &snapshot,
                true,
                false,
                false,
                true,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
        assert!(
            ordinary_admission_policy(
                &snapshot,
                true,
                true,
                false,
                true,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
        assert!(
            ordinary_admission_policy(
                &snapshot,
                false,
                false,
                false,
                false,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
    }

    #[test]
    fn deploy_inclusion_leadership_gates_ordinary_selection() {
        let snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        assert!(
            ordinary_admission_policy(
                &snapshot,
                false,
                false,
                false,
                false,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
        assert!(
            ordinary_admission_policy(
                &snapshot,
                false,
                false,
                true,
                true,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
        assert!(
            !ordinary_admission_policy(
                &snapshot,
                false,
                false,
                true,
                false,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
        assert!(
            !ordinary_admission_policy(
                &snapshot,
                true,
                false,
                true,
                true,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
        assert!(
            ordinary_admission_policy(
                &snapshot,
                true,
                true,
                true,
                true,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                lag(1, 1)
            )
            .allow_ordinary
        );
    }

    #[test]
    fn bounded_fresh_fallback_uses_small_oldest_first_policy() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 32;
        let policy = ordinary_admission_policy(
            &snapshot,
            false,
            false,
            true,
            false,
            fallback(true, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP),
            FreshAdmissionFallback::default(),
            DeployInclusionStaleness::default(),
            lag(1, 1),
        );

        assert!(policy.allow_ordinary);
        assert_eq!(policy.ordinary_cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
        assert!(!policy.reserve_tail);
        assert!(policy.fallback);
    }

    #[test]
    fn stale_progress_backpressures_normal_leader_cap() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let stale = DeployInclusionStaleness {
            stale: true,
            block_or_time_stale: true,
            signature_stale: false,
            missing_deploy_metadata: false,
        };
        let recycled = DeployInclusionStaleness {
            signature_stale: true,
            ..stale
        };

        let policy = ordinary_admission_policy(
            &snapshot,
            false,
            false,
            false,
            true,
            FreshAdmissionFallback::default(),
            FreshAdmissionFallback::default(),
            stale,
            lag(3, 2),
        );
        assert_eq!(policy.ordinary_cap, 128);
        assert!(policy.reserve_tail);
        assert!(!policy.backpressure);

        let policy = ordinary_admission_policy(
            &snapshot,
            false,
            false,
            true,
            true,
            FreshAdmissionFallback::default(),
            FreshAdmissionFallback::default(),
            stale,
            lag(3, 2),
        );
        assert!(policy.allow_ordinary);
        assert_eq!(policy.ordinary_cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
        assert!(!policy.reserve_tail);
        assert!(policy.backpressure);

        let policy = ordinary_admission_policy(
            &snapshot,
            false,
            false,
            true,
            true,
            FreshAdmissionFallback::default(),
            FreshAdmissionFallback::default(),
            recycled,
            lag(3, 2),
        );
        assert_eq!(
            policy.ordinary_cap,
            NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP
        );
    }

    #[test]
    fn in_scope_recovery_fallback_waits_for_age_and_stale_progress() {
        let snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        let old = InScopeLocalDeployStats {
            count: 150,
            oldest_age_millis: FRESH_DEPLOY_MAX_ADMISSION_DELAY_MILLIS,
            stranded_count: 0,
        };
        let young = InScopeLocalDeployStats {
            count: 150,
            oldest_age_millis: FRESH_DEPLOY_MAX_ADMISSION_DELAY_MILLIS - 1,
            stranded_count: 0,
        };
        let young_stranded = InScopeLocalDeployStats {
            count: 1,
            oldest_age_millis: 0,
            stranded_count: 1,
        };
        let stale = DeployInclusionStaleness {
            stale: true,
            block_or_time_stale: true,
            signature_stale: false,
            missing_deploy_metadata: false,
        };

        assert!(!in_scope_recovery_fallback(&snapshot, false, stale, old, lag(3, 2)).allowed);
        assert!(
            !in_scope_recovery_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                old,
                lag(3, 2)
            )
            .allowed
        );
        assert!(!in_scope_recovery_fallback(&snapshot, true, stale, young, lag(3, 2)).allowed);
        let fallback = in_scope_recovery_fallback(&snapshot, true, stale, old, lag(3, 2));
        assert!(fallback.allowed);
        assert_eq!(fallback.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
        let fallback = in_scope_recovery_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            young_stranded,
            lag(3, 2),
        );
        assert!(fallback.allowed);
        assert_eq!(fallback.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
    }

    #[test]
    fn fresh_fallback_uses_bounded_cap_before_age_or_progress_lease() {
        let snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        let stats = FreshLocalDeployStats {
            count: 1,
            oldest_age_millis: FRESH_DEPLOY_MAX_ADMISSION_DELAY_MILLIS,
        };
        let fresh = deploy_inclusion_progress_staleness(
            &DeployInclusionProgress {
                leader: Some(validator(1)),
                latest_deploy: Some(branch_info(0x81, validator(1), 10)),
            },
            11,
            10,
        );
        let stale = DeployInclusionStaleness {
            stale: true,
            block_or_time_stale: true,
            signature_stale: false,
            missing_deploy_metadata: false,
        };

        let fallback = fresh_admission_fallback(&snapshot, true, fresh, stats, lag(3, 1));
        assert!(fallback.allowed);
        assert_eq!(fallback.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
        assert!(fresh_admission_fallback(&snapshot, true, stale, stats, lag(3, 1)).allowed);
        assert!(
            fresh_admission_fallback(
                &snapshot,
                false,
                DeployInclusionStaleness::default(),
                stats,
                lag(3, 1)
            )
            .allowed
        );

        let young = FreshLocalDeployStats {
            count: 1,
            oldest_age_millis: FRESH_DEPLOY_MAX_ADMISSION_DELAY_MILLIS - 1,
        };
        let fallback = fresh_admission_fallback(&snapshot, true, stale, young, lag(3, 1));
        assert!(fallback.allowed);
        assert_eq!(fallback.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
        assert!(
            !fresh_admission_fallback(
                &snapshot,
                true,
                stale,
                FreshLocalDeployStats::default(),
                lag(3, 1)
            )
            .allowed
        );
    }

    #[test]
    fn adaptive_fallback_scales_with_age_and_finality_backpressure() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;

        let medium = fresh_admission_fallback(
            &snapshot,
            false,
            DeployInclusionStaleness::default(),
            FreshLocalDeployStats {
                count: 10,
                oldest_age_millis: FRESH_DEPLOY_ESCALATED_ADMISSION_DELAY_MILLIS,
            },
            lag(10, 9),
        );
        assert_eq!(medium.cap, NON_LEADER_FALLBACK_MEDIUM_ORDINARY_DEPLOY_CAP);
        assert!(!medium.backpressure);

        let max = fresh_admission_fallback(
            &snapshot,
            false,
            DeployInclusionStaleness::default(),
            FreshLocalDeployStats {
                count: 10,
                oldest_age_millis: FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS,
            },
            lag(10, 9),
        );
        assert_eq!(max.cap, NON_LEADER_FALLBACK_MAX_ORDINARY_DEPLOY_CAP);
        assert!(!max.backpressure);

        let soft = fresh_admission_fallback(
            &snapshot,
            false,
            DeployInclusionStaleness::default(),
            FreshLocalDeployStats {
                count: 10,
                oldest_age_millis: FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS,
            },
            stalled_lag(10, 6),
        );
        assert_eq!(soft.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
        assert!(soft.backpressure);

        let hard = fresh_admission_fallback(
            &snapshot,
            false,
            DeployInclusionStaleness::default(),
            FreshLocalDeployStats {
                count: 10,
                oldest_age_millis: FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS,
            },
            lag(10, 2),
        );
        assert_eq!(hard.cap, NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP);
        assert!(hard.backpressure);
    }

    #[test]
    fn non_leader_fresh_admission_cap_follows_its_backlog_without_backpressure() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;

        let fallback = fresh_admission_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            FreshLocalDeployStats {
                count: 26,
                oldest_age_millis: 7_467,
            },
            lag(25, 22),
        );

        assert!(fallback.allowed);
        assert_eq!(fallback.cap, 26);
        assert!(!fallback.backpressure);
    }

    #[test]
    fn non_leader_fresh_admission_cap_is_bounded_by_the_fallback_maximum_and_the_shard_cap() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let large_backlog = FreshLocalDeployStats {
            count: 50,
            oldest_age_millis: 7_467,
        };

        let fallback = fresh_admission_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            large_backlog,
            lag(25, 22),
        );
        assert_eq!(fallback.cap, NON_LEADER_FALLBACK_MAX_ORDINARY_DEPLOY_CAP);

        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 20;
        let fallback = fresh_admission_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            large_backlog,
            lag(25, 22),
        );
        assert_eq!(fallback.cap, 20);
    }

    #[test]
    fn small_non_leader_backlog_keeps_the_base_fallback_cap() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;

        for count in [1, 5, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP] {
            let fallback = fresh_admission_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                FreshLocalDeployStats {
                    count,
                    oldest_age_millis: 7_467,
                },
                lag(25, 22),
            );
            assert_eq!(
                fallback.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP,
                "backlog {count}"
            );
        }
    }

    #[test]
    fn age_escalation_still_raises_the_non_leader_cap_above_a_smaller_backlog() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let cap_for = |count: usize, oldest_age_millis: i64| {
            fresh_admission_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                FreshLocalDeployStats {
                    count,
                    oldest_age_millis,
                },
                lag(25, 22),
            )
            .cap
        };

        assert_eq!(
            cap_for(3, FRESH_DEPLOY_ESCALATED_ADMISSION_DELAY_MILLIS),
            NON_LEADER_FALLBACK_MEDIUM_ORDINARY_DEPLOY_CAP
        );
        assert_eq!(
            cap_for(20, FRESH_DEPLOY_ESCALATED_ADMISSION_DELAY_MILLIS),
            20
        );
        assert_eq!(
            cap_for(3, FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS),
            NON_LEADER_FALLBACK_MAX_ORDINARY_DEPLOY_CAP
        );
    }

    #[test]
    fn in_scope_recovery_cap_does_not_follow_the_in_scope_backlog() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;

        let recovery = in_scope_recovery_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            InScopeLocalDeployStats {
                count: 26,
                oldest_age_millis: 7_467,
                stranded_count: 26,
            },
            lag(25, 22),
        );

        assert!(recovery.allowed);
        assert_eq!(recovery.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
    }

    #[test]
    fn finality_progress_reports_a_stall_after_two_proposals_without_an_lfb_advance() {
        let mut fresh = FinalityProgress::default();
        assert!(!fresh.observe(10), "a first observation is never a stall");

        let mut progress = FinalityProgress::default();
        assert!(!progress.observe(10));
        assert!(!progress.observe(10), "one proposal without an advance");
        assert!(progress.observe(10), "two proposals without an advance");
        assert!(
            progress.observe(10),
            "the stall holds while the LFB does not move"
        );
        assert!(!progress.observe(11), "the first advance clears the stall");
        assert!(!progress.observe(11));
        assert!(progress.observe(11));
    }

    #[test]
    fn deploy_inclusion_leader_keeps_the_normal_cap_whatever_the_fallback_backlog() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let fallback = fresh_admission_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            FreshLocalDeployStats {
                count: 26,
                oldest_age_millis: 7_467,
            },
            lag(25, 22),
        );
        assert_eq!(fallback.cap, 26);

        let policy_at = |finality_lag| {
            ordinary_admission_policy(
                &snapshot,
                false,
                true,
                true,
                true,
                fallback,
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                finality_lag,
            )
        };

        let unloaded = policy_at(lag(25, 22));
        assert!(unloaded.allow_ordinary);
        assert!(!unloaded.fallback);
        assert_eq!(unloaded.ordinary_cap, 128);
        assert_eq!(
            policy_at(stalled_lag(29, 25)).ordinary_cap,
            NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP
        );
        assert_eq!(
            policy_at(lag(29, 21)).ordinary_cap,
            NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP
        );
    }

    #[test]
    fn soft_backpressure_with_an_advancing_lfb_lets_the_non_leader_cap_follow_its_backlog_up_to_16()
    {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let cap_for = |count| {
            fresh_admission_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                FreshLocalDeployStats {
                    count,
                    oldest_age_millis: 6_000,
                },
                lag(30, 26),
            )
        };

        let large = cap_for(20);
        assert_eq!(large.cap, 16);
        assert!(large.backpressure);
        assert_eq!(cap_for(12).cap, 12);
        assert_eq!(cap_for(5).cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
    }

    #[test]
    fn soft_backpressure_gives_the_leader_16_while_the_lfb_advances_and_8_while_it_is_stalled() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let leader_cap = |stale_in_scope_work, staleness, finality_lag| {
            adaptive_normal_ordinary_deploy_cap(
                &snapshot,
                stale_in_scope_work,
                staleness,
                finality_lag,
            )
        };

        let advancing = leader_cap(false, DeployInclusionStaleness::default(), lag(29, 25));
        assert_eq!(advancing, (SOFT_BACKPRESSURE_MAX_ORDINARY_DEPLOY_CAP, true));
        assert_eq!(
            leader_cap(
                false,
                DeployInclusionStaleness::default(),
                stalled_lag(29, 25)
            ),
            (NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP, true)
        );
        assert_eq!(
            leader_cap(
                true,
                DeployInclusionStaleness {
                    stale: true,
                    ..DeployInclusionStaleness::default()
                },
                lag(29, 25)
            ),
            (NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP, true),
            "stale in-scope work still clamps the leader to 8"
        );
        assert_eq!(
            leader_cap(
                true,
                DeployInclusionStaleness {
                    stale: true,
                    signature_stale: true,
                    ..DeployInclusionStaleness::default()
                },
                lag(29, 25)
            ),
            (NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP, true),
            "signature-stale in-scope work still clamps the leader to 4"
        );
    }

    #[test]
    fn a_proposers_lag_stats_report_a_stall_after_two_proposals_at_the_same_lfb() {
        let mut progress = FinalityProgress::default();
        let observed: Vec<bool> = [lag(30, 26), lag(31, 26), lag(32, 26), lag(33, 27)]
            .into_iter()
            .map(|stats| with_finality_progress(stats, &mut progress).stalled)
            .collect();
        assert_eq!(observed, vec![false, false, true, false]);

        let stats = with_finality_progress(lag(34, 27), &mut progress);
        assert_eq!(stats.lag, 7, "progress does not change the lag");
    }

    #[test]
    fn the_admission_policy_reports_the_source_of_its_ordinary_cap() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let non_leader_source = |count, finality_lag| {
            let fallback = fresh_admission_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                FreshLocalDeployStats {
                    count,
                    oldest_age_millis: 6_000,
                },
                finality_lag,
            );
            ordinary_admission_policy(
                &snapshot,
                false,
                true,
                true,
                false,
                fallback,
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                finality_lag,
            )
            .ordinary_cap_source
        };
        assert_eq!(non_leader_source(5, lag(25, 22)), OrdinaryCapSource::Base);
        assert_eq!(
            non_leader_source(20, lag(25, 22)),
            OrdinaryCapSource::Backlog
        );
        assert_eq!(
            non_leader_source(20, lag(30, 26)),
            OrdinaryCapSource::SoftBacklog
        );
        assert_eq!(
            non_leader_source(20, stalled_lag(30, 26)),
            OrdinaryCapSource::SoftStalled
        );
        assert_eq!(non_leader_source(20, lag(40, 32)), OrdinaryCapSource::Hard);

        let leader_source = |stale_in_scope_work, staleness, finality_lag| {
            ordinary_admission_policy(
                &snapshot,
                false,
                true,
                stale_in_scope_work,
                true,
                FreshAdmissionFallback::default(),
                FreshAdmissionFallback::default(),
                staleness,
                finality_lag,
            )
            .ordinary_cap_source
        };
        let fresh = DeployInclusionStaleness::default();
        assert_eq!(
            leader_source(false, fresh, lag(25, 22)),
            OrdinaryCapSource::Normal
        );
        assert_eq!(
            leader_source(false, fresh, lag(30, 26)),
            OrdinaryCapSource::SoftBacklog
        );
        assert_eq!(
            leader_source(false, fresh, stalled_lag(30, 26)),
            OrdinaryCapSource::SoftStalled
        );
        assert_eq!(
            leader_source(
                true,
                DeployInclusionStaleness {
                    stale: true,
                    ..DeployInclusionStaleness::default()
                },
                lag(25, 22)
            ),
            OrdinaryCapSource::Stale
        );
        assert_eq!(
            leader_source(false, fresh, lag(40, 32)),
            OrdinaryCapSource::Hard
        );
    }

    #[test]
    fn the_admission_policy_reports_the_in_scope_recovery_cap_source_separately() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let stranded = InScopeLocalDeployStats {
            count: 20,
            oldest_age_millis: FRESH_DEPLOY_MAX_ADMISSION_DELAY_MILLIS,
            stranded_count: 3,
        };
        let policy_at = |finality_lag| {
            let recovery = in_scope_recovery_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                stranded,
                finality_lag,
            );
            assert!(recovery.allowed);
            ordinary_admission_policy(
                &snapshot,
                false,
                true,
                true,
                false,
                FreshAdmissionFallback::default(),
                recovery,
                DeployInclusionStaleness::default(),
                finality_lag,
            )
        };

        let hard = policy_at(lag(40, 32));
        assert_eq!(hard.in_scope_recovery_cap_source, OrdinaryCapSource::Hard);
        assert_eq!(
            hard.in_scope_recovery_cap,
            NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP
        );
        assert_eq!(
            policy_at(stalled_lag(30, 26)).in_scope_recovery_cap_source,
            OrdinaryCapSource::SoftStalled
        );
        assert_eq!(
            policy_at(lag(25, 22)).in_scope_recovery_cap_source,
            OrdinaryCapSource::Base
        );
    }

    #[test]
    fn the_soft_backpressure_backlog_cap_is_never_above_the_shard_cap() {
        for shard_cap in [10_usize, 5] {
            let mut snapshot =
                crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
            snapshot
                .on_chain_state
                .shard_conf
                .max_user_deploys_per_block = shard_cap as u32;

            let non_leader = fresh_admission_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                FreshLocalDeployStats {
                    count: 20,
                    oldest_age_millis: 6_000,
                },
                lag(30, 26),
            );
            assert_eq!(non_leader.cap, shard_cap);

            let (leader_cap, _) = adaptive_normal_ordinary_deploy_cap(
                &snapshot,
                false,
                DeployInclusionStaleness::default(),
                lag(30, 26),
            );
            assert_eq!(leader_cap, shard_cap);
        }
    }

    #[test]
    fn hard_finality_backpressure_gives_cap_4_on_every_path_whatever_the_backlog_or_progress() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let backlog = FreshLocalDeployStats {
            count: 30,
            oldest_age_millis: FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS,
        };

        for finality_lag in [lag(40, 32), stalled_lag(40, 32)] {
            let non_leader = fresh_admission_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                backlog,
                finality_lag,
            );
            assert_eq!(non_leader.cap, NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP);
            assert!(non_leader.backpressure);

            let recovery = in_scope_recovery_fallback(
                &snapshot,
                true,
                DeployInclusionStaleness::default(),
                InScopeLocalDeployStats {
                    count: 30,
                    oldest_age_millis: FRESH_DEPLOY_MAX_ESCALATED_ADMISSION_DELAY_MILLIS,
                    stranded_count: 1,
                },
                finality_lag,
            );
            assert_eq!(recovery.cap, NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP);

            let leader = ordinary_admission_policy(
                &snapshot,
                false,
                true,
                true,
                true,
                non_leader,
                FreshAdmissionFallback::default(),
                DeployInclusionStaleness::default(),
                finality_lag,
            );
            assert!(!leader.fallback);
            assert_eq!(
                leader.ordinary_cap,
                NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP
            );
        }
    }

    #[test]
    fn a_stalled_lfb_under_backpressure_holds_the_non_leader_cap_whatever_the_backlog() {
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        let backlog = FreshLocalDeployStats {
            count: 26,
            oldest_age_millis: 11_367,
        };

        let soft = fresh_admission_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            backlog,
            stalled_lag(29, 25),
        );
        assert_eq!(soft.cap, NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP);
        assert!(soft.backpressure);

        let hard = fresh_admission_fallback(
            &snapshot,
            true,
            DeployInclusionStaleness::default(),
            backlog,
            lag(29, 21),
        );
        assert_eq!(hard.cap, NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP);
        assert!(hard.backpressure);
    }

    #[test]
    fn newer_branch_deploy_info_breaks_ties_by_sender() {
        let mut existing = branch_info(0x82, validator(1), 10);
        existing.timestamp = 1_000;
        let mut candidate = branch_info(0x83, validator(2), 10);
        candidate.timestamp = 1_000;

        assert_eq!(
            newer_branch_deploy_info(Some(existing), candidate.clone()),
            Some(candidate)
        );
    }

    #[test]
    fn deploy_inclusion_progress_stale_after_block_or_time_lease() {
        let progress = DeployInclusionProgress {
            leader: Some(validator(1)),
            latest_deploy: Some(BranchDeployInfo {
                timestamp: 1_000,
                ..branch_info(0x84, validator(1), 10)
            }),
        };

        assert!(!deploy_inclusion_progress_is_stale(
            &progress,
            12,
            1_000 + DEPLOY_INCLUSION_LEASE_MILLIS - 1
        ));
        assert!(deploy_inclusion_progress_is_stale(&progress, 13, 1_000));
        assert!(deploy_inclusion_progress_is_stale(
            &progress,
            11,
            1_000 + DEPLOY_INCLUSION_LEASE_MILLIS
        ));
        assert!(deploy_inclusion_progress_is_stale(
            &DeployInclusionProgress {
                leader: Some(validator(1)),
                latest_deploy: None,
            },
            11,
            1_000
        ));
        assert!(!deploy_inclusion_progress_is_stale(
            &DeployInclusionProgress::default(),
            11,
            1_000
        ));
    }

    #[test]
    fn deploy_inclusion_progress_is_stale_when_latest_deploy_block_recycles_signatures() {
        let mut recycled = branch_info(0x85, validator(1), 10);
        recycled.new_sig_count = 0;
        recycled.recycled_sig_count = 1;
        let progress = DeployInclusionProgress {
            leader: Some(validator(1)),
            latest_deploy: Some(recycled),
        };

        let staleness = deploy_inclusion_progress_staleness(&progress, 11, 1_000);

        assert!(staleness.stale);
        assert!(!staleness.block_or_time_stale);
        assert!(staleness.signature_stale);
    }

    #[tokio::test]
    async fn deploy_inclusion_progress_counts_recycled_deploy_signatures() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot.on_chain_state.active_validators = vec![validator(1), validator(2), validator(3)];
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 10;

        let lfb_hash = invalid_block_hash(0x86);
        let first_hash = invalid_block_hash(0x87);
        let recycled_hash = invalid_block_hash(0x88);
        let lfb = test_block(lfb_hash.clone(), validator(1), Vec::new(), 1, Vec::new());
        let deploy = crate::rust::util::construct_deploy::basic_deploy_data(
            2,
            None,
            Some("test".to_string()),
        )
        .expect("deploy");
        let first = test_block(
            first_hash.clone(),
            validator(2),
            vec![lfb_hash.clone()],
            2,
            vec![ProcessedDeploy::empty(deploy.clone())],
        );
        let recycled = test_block(
            recycled_hash.clone(),
            validator(2),
            vec![first_hash.clone()],
            3,
            vec![ProcessedDeploy::empty(deploy)],
        );

        block_store.put_block_message(&lfb).expect("put lfb");
        block_store.put_block_message(&first).expect("put first");
        block_store
            .put_block_message(&recycled)
            .expect("put recycled");
        snapshot.last_finalized_block = lfb_hash;
        snapshot.max_block_num = 3;
        snapshot.parents = vec![recycled];

        let progress = deploy_inclusion_progress(&snapshot, &block_store).expect("progress");

        assert_eq!(progress.leader, Some(validator(2)));
        assert_eq!(
            progress.latest_deploy,
            Some(BranchDeployInfo {
                block_hash: recycled_hash,
                sender: validator(2),
                block_number: 3,
                timestamp: 3,
                deploy_sig_count: 1,
                new_sig_count: 0,
                recycled_sig_count: 1,
            })
        );
    }

    #[tokio::test]
    async fn deploy_inclusion_progress_treats_sibling_branch_signatures_as_in_scope() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot.on_chain_state.active_validators = vec![validator(1), validator(2), validator(3)];
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 10;

        let lfb_hash = invalid_block_hash(0x89);
        let sibling_hash = invalid_block_hash(0x8a);
        let duplicate_hash = invalid_block_hash(0x8b);
        let lfb = test_block(lfb_hash.clone(), validator(1), Vec::new(), 1, Vec::new());
        let deploy = crate::rust::util::construct_deploy::basic_deploy_data(
            3,
            None,
            Some("test".to_string()),
        )
        .expect("deploy");
        let sibling = test_block(
            sibling_hash.clone(),
            validator(3),
            vec![lfb_hash.clone()],
            2,
            vec![ProcessedDeploy::empty(deploy.clone())],
        );
        let duplicate = test_block(
            duplicate_hash.clone(),
            validator(2),
            vec![lfb_hash.clone()],
            3,
            vec![ProcessedDeploy::empty(deploy)],
        );

        block_store.put_block_message(&lfb).expect("put lfb");
        block_store
            .put_block_message(&sibling)
            .expect("put sibling");
        block_store
            .put_block_message(&duplicate)
            .expect("put duplicate");
        snapshot.last_finalized_block = lfb_hash;
        snapshot.max_block_num = 3;
        snapshot.parents = vec![duplicate, sibling];

        let progress = deploy_inclusion_progress(&snapshot, &block_store).expect("progress");

        assert_eq!(progress.leader, Some(validator(2)));
        assert_eq!(
            progress.latest_deploy,
            Some(BranchDeployInfo {
                block_hash: duplicate_hash,
                sender: validator(2),
                block_number: 3,
                timestamp: 3,
                deploy_sig_count: 1,
                new_sig_count: 0,
                recycled_sig_count: 1,
            })
        );
    }

    /// The decoding implementation `deploy_inclusion_progress` replaced: one cone
    /// walk per parent over full block decodes, every parent's newest block
    /// classified. Kept as the oracle for the cached walk.
    fn decoding_deploy_inclusion_progress(
        casper_snapshot: &CasperSnapshot,
        block_store: &KeyValueBlockStore,
    ) -> DeployInclusionProgress {
        let lfb_number = block_store
            .get(&casper_snapshot.last_finalized_block)
            .expect("store")
            .map(|block| block.body.state.block_number);
        let earliest = (casper_snapshot.max_block_num + 1)
            .saturating_sub(casper_snapshot.on_chain_state.shard_conf.deploy_lifespan);
        let walk = |roots: Vec<BlockHash>,
                    visit: &mut dyn FnMut(&BlockHash, &BlockMessage) -> bool| {
            let mut stack = roots;
            let mut seen: HashSet<BlockHash> = HashSet::new();
            while let Some(block_hash) = stack.pop() {
                if !seen.insert(block_hash.clone())
                    || block_hash == casper_snapshot.last_finalized_block
                    || casper_snapshot.dag.is_finalized(&block_hash).unwrap()
                {
                    continue;
                }
                let Some(block) = block_store.get(&block_hash).expect("store") else {
                    continue;
                };
                if lfb_number.is_some_and(|n| block.body.state.block_number <= n)
                    || block.body.state.block_number <= earliest
                {
                    continue;
                }
                if !visit(&block_hash, &block) {
                    return;
                }
                stack.extend(block.header.parents_hash_list.iter().cloned());
            }
        };
        let all_parents: Vec<BlockHash> = casper_snapshot
            .parents
            .iter()
            .map(|p| p.block_hash.clone())
            .collect();
        let classify = |mut info: BranchDeployInfo| {
            let Some(block) = block_store.get(&info.block_hash).expect("store") else {
                return info;
            };
            let sigs: HashSet<Bytes> = block
                .body
                .deploys
                .iter()
                .map(|d| Bytes::copy_from_slice(d.identity_bytes()))
                .collect();
            let mut visible: HashSet<Bytes> = HashSet::new();
            walk(all_parents.clone(), &mut |hash, block| {
                if hash != &info.block_hash {
                    visible.extend(
                        block
                            .body
                            .deploys
                            .iter()
                            .map(|d| Bytes::copy_from_slice(d.identity_bytes())),
                    );
                }
                true
            });
            let new = sigs.iter().filter(|s| !visible.contains(*s)).count();
            info.deploy_sig_count = sigs.len();
            info.new_sig_count = new;
            info.recycled_sig_count = sigs.len() - new;
            info
        };
        let validators = current_proposal_validators(casper_snapshot);
        let mut latest = None;
        for parent in &casper_snapshot.parents {
            if parent.sender.is_empty()
                || (!validators.is_empty() && !validators.iter().any(|v| v == &parent.sender))
            {
                continue;
            }
            let mut branch_latest = None;
            walk(vec![parent.block_hash.clone()], &mut |hash, block| {
                if !block.body.deploys.is_empty() {
                    branch_latest =
                        newer_branch_deploy_info(branch_latest.take(), BranchDeployInfo {
                            block_hash: hash.clone(),
                            sender: block.sender.clone(),
                            block_number: block.body.state.block_number,
                            timestamp: block.header.timestamp,
                            deploy_sig_count: block.body.deploys.len(),
                            new_sig_count: 0,
                            recycled_sig_count: 0,
                        });
                }
                true
            });
            if let Some(info) = branch_latest.map(classify) {
                latest = newer_branch_deploy_info(latest, info);
            }
        }
        if let Some(info) = latest {
            let leader = if !info.sender.is_empty()
                && (validators.is_empty() || validators.iter().any(|v| v == &info.sender))
            {
                Some(info.sender.clone())
            } else {
                validators.first().cloned()
            };
            return DeployInclusionProgress {
                leader,
                latest_deploy: Some(info),
            };
        }
        let mut any = false;
        walk(all_parents, &mut |_, block| {
            any = !block.body.deploys.is_empty();
            !any
        });
        if any {
            return DeployInclusionProgress {
                leader: validators.first().cloned(),
                latest_deploy: None,
            };
        }
        DeployInclusionProgress::default()
    }

    #[tokio::test]
    async fn cached_deploy_inclusion_progress_matches_the_decoding_walk_on_generated_dags() {
        let deploys: Vec<Signed<DeployData>> = (0..6)
            .map(|i| {
                crate::rust::util::construct_deploy::basic_deploy_data(
                    i,
                    None,
                    Some("test".to_string()),
                )
                .expect("deploy")
            })
            .collect();
        let mut rng_state: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut next = move |bound: u64| {
            rng_state ^= rng_state << 13;
            rng_state ^= rng_state >> 7;
            rng_state ^= rng_state << 17;
            rng_state % bound
        };
        let mut coverage = InclusionProgressCoverage::default();
        for case in 0u32..300 {
            let mut kvm = InMemoryStoreManager::new();
            let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
                .await
                .expect("block store");
            let mut snapshot =
                crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
            if next(5) > 0 {
                snapshot.on_chain_state.active_validators =
                    vec![validator(1), validator(2), validator(3)];
            }
            snapshot.on_chain_state.shard_conf.deploy_lifespan = 2 + next(9) as i64;
            let hash = |i: usize| -> BlockHash {
                let mut bytes = format!("dip-{case:05}-{i:04}").into_bytes();
                bytes.resize(32, 0);
                bytes.into()
            };
            let block_count = 4 + next(28) as usize;
            let mut blocks: Vec<BlockMessage> = Vec::new();
            for i in 0..block_count {
                let height = if i == 0 {
                    1
                } else {
                    blocks[i - 1].body.state.block_number + next(2) as i64
                };
                let parents: Vec<BlockHash> = if i == 0 {
                    Vec::new()
                } else {
                    let earlier: Vec<usize> = (0..i)
                        .filter(|&j| blocks[j].body.state.block_number < height)
                        .collect();
                    let mut chosen: Vec<BlockHash> = (0..1 + next(3))
                        .filter_map(|_| earlier.get(next(earlier.len().max(1) as u64) as usize))
                        .map(|&j| hash(j))
                        .collect();
                    chosen.dedup();
                    chosen
                };
                let sender = validator(1 + next(4) as u8);
                let carried: Vec<ProcessedDeploy> = (0..next(3))
                    .map(|_| {
                        ProcessedDeploy::empty(deploys[next(deploys.len() as u64) as usize].clone())
                    })
                    .collect();
                let block = test_block(hash(i), sender, parents, height, carried);
                if next(10) > 0 {
                    block_store.put_block_message(&block).expect("put block");
                }
                blocks.push(block);
            }
            snapshot.last_finalized_block = hash(next(1 + block_count as u64 / 3) as usize);
            snapshot.max_block_num = blocks.last().expect("blocks").body.state.block_number;
            snapshot.parents = (0..1 + next(4))
                .map(|_| blocks[block_count - 1 - next(block_count.min(6) as u64) as usize].clone())
                .collect();

            let cached = deploy_inclusion_progress(&snapshot, &block_store).expect("progress");
            let expected = decoding_deploy_inclusion_progress(&snapshot, &block_store);
            assert_eq!(
                cached, expected,
                "case {case} diverged from the decoding walk"
            );
            match &cached.latest_deploy {
                Some(info) if info.recycled_sig_count > 0 => coverage.recycled += 1,
                Some(_) => coverage.fresh += 1,
                None if cached.leader.is_some() => coverage.leader_without_deploy += 1,
                None => coverage.empty += 1,
            }
            if !block_store
                .contains_key(&snapshot.last_finalized_block)
                .expect("store")
            {
                coverage.lfb_not_held += 1;
            }
        }
        assert!(
            coverage.fresh >= 30 && coverage.recycled >= 30 && coverage.empty >= 5,
            "generator stopped covering the outcomes: {coverage:?}"
        );
        assert!(
            coverage.lfb_not_held >= 5,
            "generator stopped covering an unheld LFB: {coverage:?}"
        );
    }

    #[derive(Debug, Default)]
    struct InclusionProgressCoverage {
        fresh: usize,
        recycled: usize,
        leader_without_deploy: usize,
        empty: usize,
        lfb_not_held: usize,
    }

    #[test]
    fn detects_retryable_single_value_batch_errors() {
        let runtime = CasperError::RuntimeError(
            "number channel abc holds 2 values [0, 0]; IntegerAdd single-value invariant violated"
                .to_string(),
        );
        assert!(is_retryable_single_value_batch_error(&runtime));

        let diff_conversion = CasperError::RuntimeError(
            "Expected at most one value for number channel abc, found 2".to_string(),
        );
        assert!(is_retryable_single_value_batch_error(&diff_conversion));

        let other = CasperError::HistoryError(HistoryError::MergeError(
            "MergeType mismatch on channel abc".to_string(),
        ));
        assert!(!is_retryable_single_value_batch_error(&other));
    }

    #[test]
    fn single_value_retry_limit_reaches_one() {
        let mut limit = 100;
        let mut limits = Vec::new();
        while let Some(next) = next_single_value_retry_limit(limit) {
            limits.push(next);
            limit = next;
        }

        assert_eq!(limits, vec![50, 25, 12, 6, 3, 1]);
        assert_eq!(next_single_value_retry_limit(1), None);
        assert_eq!(next_single_value_retry_limit(0), None);
    }

    #[test]
    fn checkpoint_retry_limit_includes_multi_deploy_refund_failures() {
        let payment = CasperError::SystemRuntimeError(
            SystemDeployPlatformFailure::GasPaymentFailure("payment failed".to_string()),
        );
        assert_eq!(next_checkpoint_retry_limit(&payment, 16), Some(8));
        assert_eq!(next_checkpoint_retry_limit(&payment, 1), None);

        let refund = CasperError::SystemRuntimeError(
            SystemDeployPlatformFailure::GasRefundFailure("refund failed".to_string()),
        );
        assert_eq!(next_checkpoint_retry_limit(&refund, 16), Some(8));
        assert_eq!(next_checkpoint_retry_limit(&refund, 1), None);

        let single_value = CasperError::RuntimeError(
            "number channel abc holds 2 values [0, 0]; IntegerAdd single-value invariant violated"
                .to_string(),
        );
        assert_eq!(next_checkpoint_retry_limit(&single_value, 16), Some(8));

        let unrelated = CasperError::RuntimeError("other".to_string());
        assert_eq!(next_checkpoint_retry_limit(&unrelated, 16), None);
    }

    #[tokio::test]
    async fn selected_recovered_deploys_are_drained_from_rejected_buffer() {
        let mut kvm = InMemoryStoreManager::new();
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let recovered = construct_deploy::basic_deploy_data(41, None, Some("test".to_string()))
            .expect("recovered deploy");
        let unrelated = construct_deploy::basic_deploy_data(42, None, Some("test".to_string()))
            .expect("unrelated deploy");
        let never_buffered =
            construct_deploy::basic_deploy_data(43, None, Some("test".to_string()))
                .expect("never buffered deploy");

        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![recovered.clone(), unrelated.clone()])
            .expect("seed rejected buffer");

        let removed = drain_selected_deploys_from_rejected_buffer(&rejected_deploy_buffer, &[
            recovered.clone(),
            never_buffered,
        ])
        .expect("drain selected deploys");

        assert_eq!(removed, 1);
        let guard = rejected_deploy_buffer.lock().expect("rejected buffer lock");
        assert!(!guard
            .contains_sig(&recovered.sig)
            .expect("recovered contains"));
        assert!(guard
            .contains_sig(&unrelated.sig)
            .expect("unrelated contains"));
    }

    // Packaging drains a recovered deploy's ordinary-storage copy only; the
    // rejected-buffer entry must survive packaging (the block may be
    // orphaned) and is purged only when its sig is finalized-won or expired.
    #[tokio::test]
    async fn selected_recovered_deploys_drain_storage_but_keep_buffer_entry() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let recovered = construct_deploy::basic_deploy_data(61, None, Some("test".to_string()))
            .expect("recovered deploy");
        let ordinary = construct_deploy::basic_deploy_data(62, None, Some("test".to_string()))
            .expect("ordinary deploy");
        let unselected_recovered =
            construct_deploy::basic_deploy_data(63, None, Some("test".to_string()))
                .expect("unselected recovered deploy");

        deploy_storage
            .add(vec![
                recovered.clone(),
                ordinary.clone(),
                unselected_recovered.clone(),
            ])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![recovered.clone(), unselected_recovered.clone()])
            .expect("seed rejected buffer");

        let removed = drain_selected_recovered_deploys_from_deploy_storage(
            &deploy_storage,
            &rejected_deploy_buffer,
            &[recovered.clone(), ordinary.clone()],
        )
        .expect("drain selected recovered deploys");

        assert_eq!(removed, 1);
        let storage = deploy_storage.read_all().expect("read storage");
        assert!(!storage.iter().any(|deploy| deploy.sig == recovered.sig));
        assert!(storage.iter().any(|deploy| deploy.sig == ordinary.sig));
        assert!(storage
            .iter()
            .any(|deploy| deploy.sig == unselected_recovered.sig));
        let buffer = rejected_deploy_buffer.lock().expect("rejected buffer lock");
        assert!(buffer
            .contains_sig(&recovered.sig)
            .expect("recovered contains"));
        assert!(buffer
            .contains_sig(&unselected_recovered.sig)
            .expect("unselected recovered contains"));
    }

    #[tokio::test]
    async fn non_leader_skips_storage_deploys_parked_in_rejected_buffer() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let buffered = construct_deploy::basic_deploy_data(71, None, Some("test".to_string()))
            .expect("buffered deploy");
        let ordinary = construct_deploy::basic_deploy_data(72, None, Some("test".to_string()))
            .expect("ordinary deploy");

        deploy_storage
            .add(vec![buffered.clone(), ordinary.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![buffered.clone()])
            .expect("seed rejected buffer");

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            ordinary.data.time_stamp,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            true,
        )
        .await
        .expect("prepare deploys");

        assert_eq!(prepared.deploys.len(), 1);
        assert!(prepared
            .deploys
            .iter()
            .any(|deploy| deploy.sig == ordinary.sig));
        assert!(!prepared
            .deploys
            .iter()
            .any(|deploy| deploy.sig == buffered.sig));
    }

    #[tokio::test]
    async fn rejected_buffer_backlog_requires_selectable_deploy() {
        let mut kvm = InMemoryStoreManager::new();
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("time")
            .as_millis() as i64;
        let mut expired_data = construct_deploy::source_deploy_now(
            "@expired-buffer!(0)".to_string(),
            None,
            Some(10),
            Some("test".to_string()),
        )
        .expect("expired deploy")
        .data;
        expired_data.expiration_timestamp = Some(now - 1);
        let expired = Signed::create(
            expired_data,
            Box::new(Secp256k1),
            construct_deploy::DEFAULT_SEC.clone(),
        )
        .expect("sign expired deploy");
        let old = construct_deploy::source_deploy_now(
            "@old-buffer!(0)".to_string(),
            None,
            Some(-40),
            Some("test".to_string()),
        )
        .expect("old deploy");
        let future = construct_deploy::source_deploy_now(
            "@future-buffer!(0)".to_string(),
            None,
            Some(20),
            Some("test".to_string()),
        )
        .expect("future deploy");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![expired, old, future])
            .expect("seed rejected buffer");

        assert!(!rejected_buffer_has_recoverable_deploys(
            &snapshot,
            20,
            now,
            &rejected_deploy_buffer,
            &block_store,
            None
        )
        .expect("check unselectable buffer"));

        let fresh = construct_deploy::source_deploy_now(
            "@fresh-buffer!(0)".to_string(),
            None,
            Some(19),
            Some("test".to_string()),
        )
        .expect("fresh deploy");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![fresh])
            .expect("seed fresh buffer");

        assert!(rejected_buffer_has_recoverable_deploys(
            &snapshot,
            20,
            now,
            &rejected_deploy_buffer,
            &block_store,
            None
        )
        .expect("check selectable buffer"));
    }

    #[tokio::test]
    async fn prepare_user_deploys_purges_expired_rejected_buffer_entries() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .expect("time")
            .as_millis() as i64;
        let mut expired_data = construct_deploy::source_deploy_now(
            "@expired-purge!(0)".to_string(),
            None,
            Some(10),
            Some("test".to_string()),
        )
        .expect("expired deploy")
        .data;
        expired_data.expiration_timestamp = Some(now - 1);
        let expired = Signed::create(
            expired_data,
            Box::new(Secp256k1),
            construct_deploy::DEFAULT_SEC.clone(),
        )
        .expect("sign expired deploy");
        deploy_storage
            .add(vec![expired.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![expired.clone()])
            .expect("seed rejected buffer");

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            now,
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        assert!(prepared.deploys.is_empty());
        assert!(!deploy_storage
            .read_all()
            .expect("read storage")
            .iter()
            .any(|deploy| deploy.sig == expired.sig));
        assert!(!rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .contains_sig(&expired.sig)
            .expect("buffer contains"));
    }

    #[tokio::test]
    async fn prepare_user_deploys_selects_valid_deploys_past_undecodable_records() {
        use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let valid = construct_deploy::basic_deploy_data(141, None, Some("test".to_string()))
            .expect("deploy");
        deploy_storage
            .add(vec![valid.clone()])
            .expect("seed deploy storage");
        let damaged_key = deploy_storage
            .store
            .encode_key(&vec![7u8; 64])
            .expect("damaged key");
        for name in ["deploy_storage", "rejected_deploy_buffer"] {
            kvm.store(name.to_string())
                .await
                .expect("raw store")
                .put_one(damaged_key.clone(), vec![0xff, 0x01])
                .expect("seed damaged record");
        }

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            valid.data.time_stamp,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        assert_eq!(
            prepared
                .deploys
                .iter()
                .map(|deploy| deploy.sig.clone())
                .collect::<Vec<_>>(),
            vec![valid.sig]
        );
        for name in [
            "deploy_storage_quarantine",
            "rejected_deploy_buffer_quarantine",
        ] {
            assert_eq!(
                kvm.store(name.to_string())
                    .await
                    .expect("quarantine store")
                    .get_one(&damaged_key)
                    .expect("quarantine read"),
                Some(vec![0xff, 0x01]),
                "{name}"
            );
        }
    }

    #[tokio::test]
    async fn ordinary_storage_selection_uses_ordinary_throughput_cap() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 32;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let deploys: Vec<_> = (91..=130)
            .map(|id| {
                construct_deploy::basic_deploy_data(id, None, Some("test".to_string()))
                    .expect("deploy")
            })
            .collect();
        let first = deploys[0].clone();
        let current_time = deploys[2].data.time_stamp;

        deploy_storage.add(deploys).expect("seed deploy storage");

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            current_time,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        assert_eq!(prepared.deploys.len(), 32);
        assert_eq!(prepared.effective_cap, 32);
        assert!(prepared.cap_hit);
        assert!(prepared
            .deploys
            .iter()
            .any(|deploy| deploy.sig == first.sig));
    }

    #[tokio::test]
    async fn ordinary_storage_selection_uses_byte_budget_for_large_stored_event_batches() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let payload = "x".repeat(USER_DEPLOY_BYTE_PROPOSAL_BUDGET / 8);
        let deploys: Vec<_> = (1..=40)
            .map(|id| {
                construct_deploy::source_deploy(
                    format!("@\"{}{}\"!(Nil)", payload, id),
                    1_000 + id as i64,
                    None,
                    None,
                    None,
                    Some(id as i64),
                    Some("test".to_string()),
                )
                .expect("deploy")
            })
            .collect();

        deploy_storage.add(deploys).expect("seed deploy storage");

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            300,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: true,
                ordinary_cap: normal_ordinary_deploy_cap(&snapshot),
                allow_in_scope_recovery: false,
                in_scope_recovery_cap: 0,
                reserve_tail: false,
                fallback: false,
                backpressure: false,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        assert!(!prepared.deploys.is_empty());
        assert!(prepared.deploys.len() < normal_ordinary_deploy_cap(&snapshot));
        assert!(prepared.byte_cap_hit);
        assert!(prepared.cap_hit);
        assert!(prepared.selected_user_deploy_bytes <= USER_DEPLOY_BYTE_PROPOSAL_BUDGET);
        assert!(prepared.deferred_user_deploy_bytes > 0);
    }

    #[tokio::test]
    async fn fallback_ordinary_selection_uses_bounded_oldest_first_cap() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 32;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let deploys: Vec<_> = (1..=20)
            .map(|id| {
                construct_deploy::source_deploy(
                    format!("@{}!({})", id, id),
                    1_000 + id as i64,
                    None,
                    None,
                    None,
                    Some(id as i64),
                    Some("test".to_string()),
                )
                .expect("deploy")
            })
            .collect();

        deploy_storage.add(deploys).expect("seed deploy storage");

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            200,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: true,
                ordinary_cap: NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP,
                allow_in_scope_recovery: false,
                in_scope_recovery_cap: 0,
                reserve_tail: false,
                fallback: true,
                backpressure: false,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        let selected_valid_after: HashSet<i64> = prepared
            .deploys
            .iter()
            .map(|deploy| deploy.data.valid_after_block_number)
            .collect();
        let expected: HashSet<i64> = (1..=NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP as i64).collect();
        assert_eq!(
            prepared.deploys.len(),
            NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP
        );
        assert_eq!(selected_valid_after, expected);
        assert_eq!(
            prepared.effective_cap,
            NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP
        );
        assert!(prepared.cap_hit);
    }

    #[tokio::test]
    async fn already_in_scope_deploys_do_not_consume_fallback_fresh_cap() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 32;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let in_scope: Vec<_> = (1..=95)
            .map(|id| {
                construct_deploy::source_deploy(
                    format!("@{}!({})", id, id),
                    1_000 + id as i64,
                    None,
                    None,
                    None,
                    Some(id as i64),
                    Some("test".to_string()),
                )
                .expect("deploy")
            })
            .collect();
        let fresh: Vec<_> = (100..=109)
            .map(|id| {
                construct_deploy::source_deploy(
                    format!("@{}!({})", id, id),
                    1_000 + id as i64,
                    None,
                    None,
                    None,
                    Some(id as i64),
                    Some("test".to_string()),
                )
                .expect("deploy")
            })
            .collect();
        for deploy in &in_scope {
            snapshot.deploys_in_scope.insert(deploy.sig.clone());
        }
        let fresh_sigs: HashSet<Bytes> = fresh.iter().map(|deploy| deploy.sig.clone()).collect();
        deploy_storage
            .add(in_scope.into_iter().chain(fresh.into_iter()).collect())
            .expect("seed deploy storage");

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            300,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: true,
                ordinary_cap: NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP,
                allow_in_scope_recovery: false,
                in_scope_recovery_cap: 0,
                reserve_tail: false,
                fallback: true,
                backpressure: false,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        assert_eq!(
            prepared.deploys.len(),
            NON_LEADER_FALLBACK_ORDINARY_DEPLOY_CAP
        );
        assert!(prepared
            .deploys
            .iter()
            .all(|deploy| fresh_sigs.contains(&deploy.sig)));
    }

    // Regression for #194: a deploy the DAG-wide scan marks `rejected_in_scope`
    // (a descendant merge rejected it) is only exempt from the scope block when
    // THIS validator also holds it in its own local recovery buffer
    // (`retry_scope_exempt`, line ~845). A validator that only saw the deploy
    // via gossip/another block's inclusion never populates that local buffer,
    // so before this fix the deploy fell into a gap between both recovery
    // routes: excluded from `in_scope_recovery_candidates` because it IS
    // `rejected_in_scope`, and excluded from the local-recovery retry path
    // because it is NOT locally recovered. It was filtered "already in scope"
    // every round with no route back in, matching the testbed audit's
    // asymmetric per-validator stall (some validators stuck, others fine).
    #[tokio::test]
    async fn rejected_in_scope_deploy_without_local_recovery_is_still_selected_for_recovery() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 32;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let deploy = construct_deploy::source_deploy(
            "@stranded_no_local_buffer!(0)".to_string(),
            1_000,
            None,
            None,
            None,
            Some(1),
            Some("test".to_string()),
        )
        .expect("deploy");
        // In scope (some block in the DAG carries it) AND rejected_in_scope
        // (a descendant merge already rejected it) — but the rejected-deploy
        // buffer (below) stays empty, so this validator never locally
        // "recovered" it. No parents are set, so `canonical_won` is empty:
        // the deploy did not land via any canonical parent either.
        snapshot.deploys_in_scope.insert(deploy.sig.clone());
        snapshot.rejected_in_scope.insert(deploy.sig.clone());
        deploy_storage
            .add(vec![deploy.clone()])
            .expect("seed deploy storage");

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            300,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: false,
                ordinary_cap: 0,
                allow_in_scope_recovery: true,
                in_scope_recovery_cap: NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP,
                reserve_tail: false,
                fallback: true,
                backpressure: true,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        assert_eq!(prepared.already_in_scope_count, 1);
        assert_eq!(prepared.selected_in_scope_recovery_count, 1);
        assert_eq!(prepared.deploys.len(), 1);
        assert_eq!(prepared.deploys.iter().next().unwrap().sig, deploy.sig);
    }

    #[tokio::test]
    async fn stale_in_scope_recovery_selects_bounded_oldest_first_batch() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let deploys: Vec<_> = (1..=20)
            .map(|id| {
                construct_deploy::source_deploy(
                    format!("@{}!({})", id, id),
                    1_000 + id as i64,
                    None,
                    None,
                    None,
                    Some(id as i64),
                    Some("test".to_string()),
                )
                .expect("deploy")
            })
            .collect();
        for deploy in &deploys {
            snapshot.deploys_in_scope.insert(deploy.sig.clone());
        }
        let lfb_hash = invalid_block_hash(0x91);
        let user_hash = invalid_block_hash(0x92);
        let lfb = test_block(lfb_hash.clone(), validator(1), Vec::new(), 250, Vec::new());
        let user = test_block(
            user_hash,
            validator(2),
            vec![lfb_hash.clone()],
            299,
            deploys
                .iter()
                .cloned()
                .map(ProcessedDeploy::empty)
                .collect(),
        );
        block_store.put_block_message(&lfb).expect("put lfb");
        block_store.put_block_message(&user).expect("put user");
        snapshot.last_finalized_block = lfb_hash;
        snapshot.max_block_num = 299;
        snapshot.parents = vec![lfb];
        deploy_storage.add(deploys).expect("seed deploy storage");

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let stats = in_scope_local_deploy_stats(
            &snapshot,
            300,
            10_000,
            &stored_deploys,
            &rejected_deploy_buffer,
            &block_store,
            None,
        )
        .expect("in-scope stats");
        assert_eq!(stats.count, 20);

        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            300,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: false,
                ordinary_cap: 0,
                allow_in_scope_recovery: true,
                in_scope_recovery_cap: NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP,
                reserve_tail: false,
                fallback: true,
                backpressure: true,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        let selected_valid_after: HashSet<i64> = prepared
            .deploys
            .iter()
            .map(|deploy| deploy.data.valid_after_block_number)
            .collect();
        let expected: HashSet<i64> =
            (1..=NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP as i64).collect();
        assert_eq!(
            prepared.deploys.len(),
            NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP
        );
        assert_eq!(selected_valid_after, expected);
        assert_eq!(prepared.already_in_scope_count, 20);
        assert_eq!(
            prepared.selected_in_scope_recovery_count,
            NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP
        );
        assert_eq!(prepared.selected_ordinary_count, 0);
    }

    #[tokio::test]
    async fn parent_chain_in_scope_deploys_are_not_selected_for_recovery() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let deploy = construct_deploy::source_deploy(
            "@parent_chain!(0)".to_string(),
            1_000,
            None,
            None,
            None,
            Some(1),
            Some("test".to_string()),
        )
        .expect("deploy");
        snapshot.deploys_in_scope.insert(deploy.sig.clone());
        deploy_storage
            .add(vec![deploy.clone()])
            .expect("seed deploy storage");
        let lfb_hash = invalid_block_hash(0x94);
        let user_hash = invalid_block_hash(0x95);
        let lfb = test_block(lfb_hash.clone(), validator(1), Vec::new(), 250, Vec::new());
        let user = test_block(user_hash, validator(2), vec![lfb_hash.clone()], 299, vec![
            ProcessedDeploy::empty(deploy.clone()),
        ]);
        block_store.put_block_message(&lfb).expect("put lfb");
        block_store.put_block_message(&user).expect("put user");
        snapshot.last_finalized_block = lfb_hash;
        snapshot.max_block_num = 299;
        snapshot.parents = vec![user];

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let stats = in_scope_local_deploy_stats(
            &snapshot,
            300,
            10_000,
            &stored_deploys,
            &rejected_deploy_buffer,
            &block_store,
            None,
        )
        .expect("in-scope stats");
        assert_eq!(stats.count, 0);

        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            300,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: false,
                ordinary_cap: 0,
                allow_in_scope_recovery: true,
                in_scope_recovery_cap: NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP,
                reserve_tail: false,
                fallback: true,
                backpressure: true,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        assert!(prepared.deploys.is_empty());
        assert_eq!(prepared.already_in_scope_count, 1);
        assert_eq!(prepared.selected_in_scope_recovery_count, 0);
    }

    #[tokio::test]
    async fn finalized_sibling_stranded_in_scope_deploy_is_selected_for_recovery() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let deploy = construct_deploy::source_deploy(
            "@stranded!(0)".to_string(),
            1_000,
            None,
            None,
            None,
            Some(1),
            Some("test".to_string()),
        )
        .expect("deploy");
        snapshot.deploys_in_scope.insert(deploy.sig.clone());
        deploy_storage
            .add(vec![deploy.clone()])
            .expect("seed deploy storage");
        let base_hash = invalid_block_hash(0x96);
        let finalized_hash = invalid_block_hash(0x97);
        let losing_hash = invalid_block_hash(0x98);
        let base = test_block(base_hash.clone(), validator(1), Vec::new(), 250, Vec::new());
        let finalized = test_block(
            finalized_hash.clone(),
            validator(1),
            vec![base_hash.clone()],
            300,
            Vec::new(),
        );
        let losing = test_block(
            losing_hash.clone(),
            validator(2),
            vec![base_hash],
            300,
            vec![ProcessedDeploy::empty(deploy.clone())],
        );
        block_store.put_block_message(&base).expect("put base");
        block_store
            .put_block_message(&finalized)
            .expect("put finalized");
        block_store.put_block_message(&losing).expect("put losing");
        snapshot.last_finalized_block = finalized_hash.clone();
        snapshot.max_block_num = 300;
        snapshot.parents = vec![finalized];

        let parent_hashes = vec![finalized_hash];
        let canonical_won =
            interpreter_util::canonical_won_sigs(&block_store, &parent_hashes, -200)
                .expect("canonical wins");
        assert!(!canonical_won.contains(&deploy.sig));

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let stats = in_scope_local_deploy_stats(
            &snapshot,
            301,
            10_000,
            &stored_deploys,
            &rejected_deploy_buffer,
            &block_store,
            None,
        )
        .expect("in-scope stats");
        assert_eq!(stats.count, 1);
        assert_eq!(stats.stranded_count, 1);

        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            301,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: false,
                ordinary_cap: 0,
                allow_in_scope_recovery: true,
                in_scope_recovery_cap: NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP,
                reserve_tail: false,
                fallback: true,
                backpressure: false,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        assert_eq!(prepared.deploys.len(), 1);
        assert!(prepared.deploys.iter().any(|d| d.sig == deploy.sig));
        assert_eq!(prepared.already_in_scope_count, 1);
        assert_eq!(prepared.selected_in_scope_recovery_count, 1);
    }

    #[tokio::test]
    async fn finalized_in_scope_deploys_are_not_selected_for_recovery() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 128;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 500;
        let deploy = construct_deploy::source_deploy(
            "@finalized!(0)".to_string(),
            1_000,
            None,
            None,
            None,
            Some(1),
            Some("test".to_string()),
        )
        .expect("deploy");
        snapshot.deploys_in_scope.insert(deploy.sig.clone());
        deploy_storage
            .add(vec![deploy.clone()])
            .expect("seed deploy storage");
        // Real geometry: the winning inclusion rides a block the parents
        // descend from (here: the parent itself), so the CANONICAL walk
        // over the parents excludes the sig — no finality marker consulted.
        let lfb_hash = invalid_block_hash(0x93);
        let lfb = test_block(lfb_hash.clone(), validator(1), Vec::new(), 250, vec![
            ProcessedDeploy::empty(deploy.clone()),
        ]);
        block_store.put_block_message(&lfb).expect("put lfb");
        snapshot.last_finalized_block = lfb_hash;
        snapshot.max_block_num = 250;
        snapshot.parents = vec![lfb];

        let stored_deploys = deploy_storage.read_all().expect("read deploy storage");
        let stats = in_scope_local_deploy_stats(
            &snapshot,
            300,
            10_000,
            &stored_deploys,
            &rejected_deploy_buffer,
            &block_store,
            None,
        )
        .expect("in-scope stats");
        assert_eq!(stats.count, 0);

        let prepared = prepare_user_deploys_with_policy(
            &snapshot,
            300,
            10_000,
            stored_deploys,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            false,
            DeployAdmissionPolicy {
                allow_ordinary: false,
                ordinary_cap: 0,
                allow_in_scope_recovery: true,
                in_scope_recovery_cap: NON_LEADER_FALLBACK_MIN_ORDINARY_DEPLOY_CAP,
                reserve_tail: false,
                fallback: true,
                backpressure: true,
                ordinary_cap_source: OrdinaryCapSource::Normal,
                in_scope_recovery_cap_source: OrdinaryCapSource::Base,
            },
            None,
        )
        .await
        .expect("prepare deploys");

        assert!(prepared.deploys.is_empty());
        assert_eq!(prepared.already_in_scope_count, 1);
        assert_eq!(prepared.selected_in_scope_recovery_count, 0);
    }

    #[tokio::test]
    async fn ordinary_selection_stays_eligible_while_a_retry_is_gated() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let recovered = construct_deploy::basic_deploy_data(81, None, Some("test".to_string()))
            .expect("recovered deploy");
        let ordinary = construct_deploy::basic_deploy_data(82, None, Some("test".to_string()))
            .expect("ordinary deploy");

        deploy_storage
            .add(vec![recovered.clone(), ordinary.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![recovered.clone()])
            .expect("seed rejected buffer");

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            ordinary.data.time_stamp,
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        // The gated retry (no derivable floor here) must not block ordinary
        // selection: the ordinary deploy rides, the buffered one waits.
        assert_eq!(prepared.deploys.len(), 1);
        assert!(prepared
            .deploys
            .iter()
            .any(|deploy| deploy.sig == ordinary.sig));
        assert!(!prepared
            .deploys
            .iter()
            .any(|deploy| deploy.sig == recovered.sig));

        deploy_storage
            .remove(vec![recovered.clone()])
            .expect("drain recovered deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .remove(vec![recovered.clone()])
            .expect("drain rejected buffer");

        let prepared = prepare_user_deploys(
            &snapshot,
            21,
            ordinary.data.time_stamp,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys after recovery drain");

        assert_eq!(prepared.deploys.len(), 1);
        assert!(prepared
            .deploys
            .iter()
            .any(|deploy| deploy.sig == ordinary.sig));
    }

    #[test]
    fn recovered_retry_selection_is_stable_across_block_numbers() {
        let deploys: HashSet<_> = (1..=20)
            .map(|id| {
                construct_deploy::basic_deploy_data(id, None, Some("test".to_string()))
                    .expect("deploy")
            })
            .collect();

        let selected_a = select_recovered_deploys_for_block(&deploys, 10, 4);
        let selected_b = select_recovered_deploys_for_block(&deploys, 11, 4);

        assert_eq!(selected_a.deploys.len(), 4);
        assert_eq!(selected_a.deploys, selected_b.deploys);
    }

    #[test]
    fn byte_budget_still_selects_one_oversize_deploy() {
        let deploy = construct_deploy::source_deploy(
            format!(
                "@\"{}\"!(Nil)",
                "x".repeat(USER_DEPLOY_BYTE_PROPOSAL_BUDGET + 1)
            ),
            1_000,
            None,
            None,
            None,
            Some(1),
            Some("test".to_string()),
        )
        .expect("deploy");
        let deploys = HashSet::from([deploy]);
        let selected = select_deploys_for_block(
            &deploys,
            128, // count cap irrelevant; the test exercises the byte budget
            false,
            USER_DEPLOY_BYTE_PROPOSAL_BUDGET,
        );

        assert_eq!(selected.deploys.len(), 1);
        assert!(selected.selected_bytes > USER_DEPLOY_BYTE_PROPOSAL_BUDGET);
        assert!(selected.byte_capped);
    }

    #[tokio::test]
    async fn recovered_buffered_deploy_waits_when_seen_in_scope() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let recovered = construct_deploy::basic_deploy_data(91, None, Some("test".to_string()))
            .expect("recovered deploy");

        deploy_storage
            .add(vec![recovered.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![recovered.clone()])
            .expect("seed rejected buffer");
        snapshot.deploys_in_scope.insert(recovered.sig.clone());

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            recovered.data.time_stamp,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        assert!(
            prepared.deploys.is_empty(),
            "recovered deploys must wait while a prior clean inclusion is still in unresolved scope"
        );
    }

    #[tokio::test]
    async fn buffered_retry_without_derivable_floor_is_deferred_not_lost() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let recovered = construct_deploy::basic_deploy_data(92, None, Some("test".to_string()))
            .expect("recovered deploy");

        deploy_storage
            .add(vec![recovered.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![recovered.clone()])
            .expect("seed rejected buffer");
        snapshot.deploys_in_scope.insert(recovered.sig.clone());
        snapshot.rejected_in_scope.insert(recovered.sig.clone());

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            recovered.data.time_stamp,
            deploy_storage,
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        // A parentless snapshot derives no floor, and the retry gate defers
        // every re-proposal it cannot prove settled — delay, never loss: the
        // buffer keeps custody, and nothing is selected.
        assert_eq!(prepared.deploys.len(), 0);
        assert!(rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .contains_sig(&recovered.sig)
            .expect("contains sig"));
    }

    // Inverted contract (issue #197): a block-expired recovered deploy must be
    // excluded and purged, not selected — validation has no recovery carve-out,
    // so selecting it could only wedge the proposer on its own invalid block.
    #[tokio::test]
    async fn recovered_buffered_deploy_is_purged_after_block_expiry() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 10;
        let recovered = construct_deploy::source_deploy_now(
            "@101!(101)".to_string(),
            None,
            Some(0),
            Some("test".to_string()),
        )
        .expect("recovered deploy");

        deploy_storage
            .add(vec![recovered.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![recovered.clone()])
            .expect("seed rejected buffer");

        let prepared = prepare_user_deploys(
            &snapshot,
            20,
            recovered.data.time_stamp,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        assert!(prepared.deploys.is_empty());
    }

    // A canonical-but-unfinalized win purges only the ordinary-storage copy;
    // the rejected-buffer entry survives (the winning block could still be
    // orphaned) until the finalized-won terminal purge removes it.
    #[tokio::test]
    async fn recovered_canonical_wins_are_purged_from_storage_only() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = KeyValueDeployStorage::new(&mut kvm)
            .await
            .expect("deploy storage");
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let recovered_done =
            construct_deploy::basic_deploy_data(51, None, Some("test".to_string()))
                .expect("recovered done deploy");
        let recovered_pending =
            construct_deploy::basic_deploy_data(52, None, Some("test".to_string()))
                .expect("recovered pending deploy");
        let ordinary_done = construct_deploy::basic_deploy_data(53, None, Some("test".to_string()))
            .expect("ordinary done deploy");

        deploy_storage
            .add(vec![
                recovered_done.clone(),
                recovered_pending.clone(),
                ordinary_done.clone(),
            ])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![recovered_done.clone(), recovered_pending.clone()])
            .expect("seed rejected buffer");

        let recovered_sigs: HashSet<Bytes> =
            [recovered_done.sig.clone(), recovered_pending.sig.clone()]
                .into_iter()
                .collect();
        let removed = purge_recovered_already_in_scope(
            &deploy_storage,
            &[recovered_done.clone(), ordinary_done.clone()],
            &recovered_sigs,
        )
        .expect("purge recovered already in scope");

        assert_eq!(removed, 1);
        let storage_remaining = deploy_storage.read_all().expect("read deploy storage");
        assert!(!storage_remaining
            .iter()
            .any(|deploy| deploy.sig == recovered_done.sig));
        assert!(storage_remaining
            .iter()
            .any(|deploy| deploy.sig == recovered_pending.sig));
        assert!(storage_remaining
            .iter()
            .any(|deploy| deploy.sig == ordinary_done.sig));

        let buffer_guard = rejected_deploy_buffer.lock().expect("rejected buffer lock");
        assert!(buffer_guard
            .contains_sig(&recovered_done.sig)
            .expect("recovered done contains"));
        assert!(buffer_guard
            .contains_sig(&recovered_pending.sig)
            .expect("recovered pending contains"));
    }

    #[tokio::test]
    async fn refund_failure_quarantine_removes_recovered_deploy_from_both_stores() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let deploy = construct_deploy::basic_deploy_data(42, None, Some("test".to_string()))
            .expect("deploy");

        deploy_storage
            .add(vec![deploy.clone()])
            .expect("add deploy");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![deploy.clone()])
            .expect("add recovered deploy");

        let msg = format!(
            "(Bug found) Deploy refund failed: Insufficient funds, deploy_sig={}, deployer_pk=04ffc016, refund_amount=4999911287",
            hex::encode(&deploy.sig)
        );
        let removed = quarantine_refund_failure_deploy(
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &msg,
        )
        .expect("quarantine");

        assert_eq!(removed, (true, true));
        assert!(!deploy_storage
            .read_all()
            .expect("read deploy storage")
            .contains(&deploy));
        assert!(!rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .contains_sig(&deploy.sig)
            .expect("contains sig"));
    }

    /// The terminal purge is irreversible, so it may key only on the one
    /// irreversible fact — the deploy's effect present in the FLOOR block's
    /// committed post-state. A win merely marked finalized by this node's
    /// finalizer can still sit above the justification-derived floor, where
    /// a later merge can reject it; evicting on that marker loses the only
    /// re-proposable copy. Absent floor-state evidence, the entry stays.
    #[tokio::test]
    async fn buffer_entry_is_kept_without_floor_state_evidence_of_its_effect() {
        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;
        let buffered = construct_deploy::basic_deploy_data(95, None, Some("test".to_string()))
            .expect("buffered deploy");

        // The node-local finalizer marks the winning block finalized; the
        // floor derivable from this snapshot never covers its effect.
        let won_block = test_block(invalid_block_hash(0x99), validator(1), Vec::new(), 1, vec![
            models::rust::casper::protocol::casper_message::ProcessedDeploy::empty(
                buffered.clone(),
            ),
        ]);
        block_store
            .put_block_message(&won_block)
            .expect("store won block");
        snapshot.last_finalized_block = won_block.block_hash.clone();

        deploy_storage
            .add(vec![buffered.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![buffered.clone()])
            .expect("seed rejected buffer");

        let _prepared = prepare_user_deploys(
            &snapshot,
            20,
            buffered.data.time_stamp,
            deploy_storage,
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        assert!(
            rejected_deploy_buffer
                .lock()
                .expect("rejected buffer lock")
                .contains_sig(&buffered.sig)
                .expect("contains sig"),
            "a buffer entry may be evicted only on floor-state evidence of \
             its effect; a node-local finality marker is not that evidence"
        );
    }

    /// Retry admission and removal read the FLOOR-clock validity window,
    /// not the tip clock. A rejected deploy whose window is closed at the
    /// tip but open at the floor can still land — the merge window and
    /// expiry validity both key on the floor — so selection must keep
    /// offering it and removal (irreversible) must not delete the only
    /// re-proposable copy on the faster clock. The retry gate is OPEN in
    /// this staging: the deploy's kept rejection rides in the floor block
    /// itself, a settled adjudication.
    #[tokio::test]
    async fn tip_expired_floor_live_rejected_deploy_stays_retryable() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };

        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
            .await
            .expect("dag storage");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;

        let retry = construct_deploy::source_deploy(
            "@71!(71)".to_string(),
            1_000,
            None,
            None,
            None,
            Some(6),
            Some("test".to_string()),
        )
        .expect("retry deploy");

        // Floor pinned at #55: the parentless root reads as genesis to the
        // cold frontier walk (finalized by definition), so the derived floor
        // is the root. The tip sits at #60 and proposes #61, so the
        // tip-clock window (edge 6+50 = 56) is closed for the valid_after-6
        // deploy while the floor-clock window (bound 55-50 = 5) is open.
        // The floor block carries the retry's kept rejection record — a
        // settled adjudication inside the walk window (#11..) — so the
        // retry gate is open.
        let mut genesis_block = test_block(
            invalid_block_hash(0xA0),
            validator(1),
            Vec::new(),
            55,
            Vec::new(),
        );
        genesis_block.body.rejected_deploys = vec![
            models::rust::casper::protocol::casper_message::RejectedDeploy {
                sig: retry.sig.clone(),
                duplicate: false,
                carrier: genesis_block.block_hash.clone(),
            },
        ];
        let parent_block = test_block(
            invalid_block_hash(0xA1),
            validator(1),
            vec![genesis_block.block_hash.clone()],
            60,
            Vec::new(),
        );
        block_store
            .put_block_message(&genesis_block)
            .expect("store genesis");
        block_store
            .put_block_message(&parent_block)
            .expect("store parent");
        dag_storage
            .insert(&genesis_block, InsertMode::Approved)
            .expect("insert genesis");
        dag_storage
            .insert(&parent_block, InsertMode::Normal)
            .expect("insert parent");
        snapshot.dag = dag_storage.get_representation().expect("dag");
        snapshot.parents = vec![parent_block];

        deploy_storage
            .add(vec![retry.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![retry.clone()])
            .expect("seed rejected buffer");

        let prepared = prepare_user_deploys(
            &snapshot,
            61,
            10_000,
            deploy_storage,
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys");

        assert!(
            rejected_deploy_buffer
                .lock()
                .expect("rejected buffer lock")
                .contains_sig(&retry.sig)
                .expect("contains sig"),
            "removal is floor-clock: a floor-live entry must not be deleted \
             on the tip clock"
        );
        assert!(
            prepared.deploys.iter().any(|d| d.sig == retry.sig),
            "retry admission is floor-clock: a tip-expired floor-live \
             rejected deploy stays selectable"
        );
    }

    #[tokio::test]
    async fn retry_frontier_defers_then_accepts_covering_parent_or_lease_escape() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };

        let mut kvm = InMemoryStoreManager::new();
        let deploy_storage = Arc::new(
            KeyValueDeployStorage::new(&mut kvm)
                .await
                .expect("deploy storage"),
        );
        let rejected_deploy_buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut kvm)
                .await
                .expect("rejected deploy buffer"),
        ));
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
            .await
            .expect("dag storage");
        let mut snapshot =
            crate::rust::casper::test_helpers::TestCasperWithSnapshot::create_empty_snapshot();
        snapshot
            .on_chain_state
            .shard_conf
            .max_user_deploys_per_block = 10;
        snapshot.on_chain_state.shard_conf.deploy_lifespan = 50;

        let retry = construct_deploy::source_deploy(
            "@71!(71)".to_string(),
            1_000,
            None,
            None,
            None,
            Some(20),
            Some("test".to_string()),
        )
        .expect("retry deploy");
        let mut floor = test_block(
            invalid_block_hash(0xB0),
            validator(1),
            Vec::new(),
            59,
            Vec::new(),
        );
        floor.body.rejected_deploys = vec![
            models::rust::casper::protocol::casper_message::RejectedDeploy {
                sig: retry.sig.clone(),
                duplicate: false,
                carrier: floor.block_hash.clone(),
            },
        ];
        let left = test_block(
            invalid_block_hash(0xB1),
            validator(1),
            vec![floor.block_hash.clone()],
            60,
            Vec::new(),
        );
        let right = test_block(
            invalid_block_hash(0xB2),
            validator(2),
            vec![floor.block_hash.clone()],
            60,
            Vec::new(),
        );
        for block in [&floor, &left, &right] {
            block_store.put_block_message(block).expect("store block");
        }
        dag_storage
            .insert(&floor, InsertMode::Approved)
            .expect("insert floor");
        dag_storage
            .insert(&left, InsertMode::Normal)
            .expect("insert left parent");
        dag_storage
            .insert(&right, InsertMode::Normal)
            .expect("insert right parent");
        snapshot.dag = dag_storage.get_representation().expect("dag");
        snapshot.justifications = [
            Justification {
                validator: validator(1),
                latest_block_hash: left.block_hash.clone(),
            },
            Justification {
                validator: validator(2),
                latest_block_hash: right.block_hash.clone(),
            },
        ]
        .into_iter()
        .collect();
        snapshot.parents = vec![left.clone(), right.clone()];

        deploy_storage
            .add(vec![retry.clone()])
            .expect("seed deploy storage");
        rejected_deploy_buffer
            .lock()
            .expect("rejected buffer lock")
            .add(vec![retry.clone()])
            .expect("seed rejected buffer");

        let prepared = prepare_user_deploys(
            &snapshot,
            61,
            10_000,
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys without covering parent");

        assert!(
            prepared.deploys.is_empty(),
            "merged-frontier retry packaging must defer a retry over visible sibling parents"
        );

        let covering = test_block(
            invalid_block_hash(0xB3),
            validator(1),
            vec![left.block_hash.clone(), right.block_hash.clone()],
            61,
            Vec::new(),
        );
        block_store
            .put_block_message(&covering)
            .expect("store covering parent");
        dag_storage
            .insert(&covering, InsertMode::Normal)
            .expect("insert covering parent");
        snapshot.dag = dag_storage.get_representation().expect("updated dag");
        snapshot.parents = vec![covering, left.clone()];

        let prepared = prepare_user_deploys(
            &snapshot,
            62,
            10_000,
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys with covering parent");

        assert!(
            prepared
                .deploys
                .iter()
                .any(|deploy| deploy.sig == retry.sig),
            "a covering parent must admit the retry when another selected parent is redundant"
        );

        // Reflexive cover: a selected parent that IS the sole valid latest
        // message covers the frontier by itself, inside the lease.
        snapshot.justifications = [Justification {
            validator: validator(1),
            latest_block_hash: left.block_hash.clone(),
        }]
        .into_iter()
        .collect();
        snapshot.parents = vec![left.clone()];
        let prepared = prepare_user_deploys(
            &snapshot,
            61,
            10_000,
            deploy_storage.clone(),
            rejected_deploy_buffer.clone(),
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys with a parent that is a latest message");

        assert!(
            prepared
                .deploys
                .iter()
                .any(|deploy| deploy.sig == retry.sig),
            "a parent that is itself the latest message must count as covering it"
        );

        snapshot.justifications = [
            Justification {
                validator: validator(1),
                latest_block_hash: left.block_hash.clone(),
            },
            Justification {
                validator: validator(2),
                latest_block_hash: right.block_hash.clone(),
            },
        ]
        .into_iter()
        .collect();
        snapshot.parents = vec![left, right];
        let prepared = prepare_user_deploys(
            &snapshot,
            63,
            10_000,
            deploy_storage,
            rejected_deploy_buffer,
            &block_store,
            true,
            true,
        )
        .await
        .expect("prepare deploys after frontier deferral lease");

        assert!(
            prepared
                .deploys
                .iter()
                .any(|deploy| deploy.sig == retry.sig),
            "the bounded lease must prevent frontier deferral from consuming the validity window"
        );
    }
}

#[cfg(test)]
mod stage_metric_tests {
    use metrics_util::debugging::{DebugValue, DebuggingRecorder, Snapshotter};

    use super::*;
    use crate::rust::metrics_constants::{
        BLOCK_CREATOR_EMPTY_BLOCK_BUILT_METRIC, BLOCK_CREATOR_EMPTY_BLOCK_SKIPPED_METRIC,
        BLOCK_CREATOR_ORDINARY_DEPLOYS_DEFERRED_METRIC,
        BLOCK_CREATOR_ORDINARY_LANE_DISABLED_METRIC, DEPLOY_SELECTION_AGE_TIME_METRIC,
    };

    /// One snapshot per test: the debugging recorder drains histogram
    /// samples on every snapshot.
    fn take(snapshotter: &Snapshotter) -> HashMap<String, (u64, Vec<f64>)> {
        let mut values: HashMap<String, (u64, Vec<f64>)> = HashMap::new();
        for (key, (_, _, value)) in snapshotter.snapshot().into_hashmap() {
            let entry = values.entry(key.key().name().to_owned()).or_default();
            match value {
                DebugValue::Counter(c) => entry.0 += c,
                DebugValue::Histogram(s) => entry.1.extend(s.iter().map(|v| v.into_inner())),
                _ => {}
            }
        }
        values
    }

    #[test]
    fn each_ordinary_cap_decision_is_counted_under_its_source() {
        use crate::rust::metrics_constants::{
            BLOCK_CREATOR_CAP_SOURCE_HARD_METRIC, BLOCK_CREATOR_CAP_SOURCE_SOFT_BACKLOG_METRIC,
            BLOCK_CREATOR_CAP_SOURCE_SOFT_STALLED_METRIC,
        };
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        record_cap_source(OrdinaryCapSource::Hard);
        record_cap_source(OrdinaryCapSource::Hard);
        record_cap_source(OrdinaryCapSource::SoftBacklog);

        let recorded = take(&snapshotter);
        let count = |name: &str| recorded.get(name).map_or(0, |v| v.0);
        assert_eq!(count(BLOCK_CREATOR_CAP_SOURCE_HARD_METRIC), 2);
        assert_eq!(count(BLOCK_CREATOR_CAP_SOURCE_SOFT_BACKLOG_METRIC), 1);
        assert_eq!(count(BLOCK_CREATOR_CAP_SOURCE_SOFT_STALLED_METRIC), 0);
    }

    #[test]
    fn deferred_ordinary_candidates_are_counted_by_number() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        record_ordinary_admission(true, 10, 4);
        record_ordinary_admission(true, 3, 3);

        let recorded = take(&snapshotter);
        let deferred = recorded.get(BLOCK_CREATOR_ORDINARY_DEPLOYS_DEFERRED_METRIC);
        assert_eq!(deferred.map_or(0, |v| v.0), 6);
        let disabled = recorded.get(BLOCK_CREATOR_ORDINARY_LANE_DISABLED_METRIC);
        assert_eq!(disabled.map_or(0, |v| v.0), 0);
    }

    #[test]
    fn a_disabled_ordinary_lane_is_counted_once_per_preparation() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        record_ordinary_admission(false, 0, 0);
        record_ordinary_admission(false, 0, 0);

        let recorded = take(&snapshotter);
        let disabled = recorded.get(BLOCK_CREATOR_ORDINARY_LANE_DISABLED_METRIC);
        assert_eq!(disabled.map_or(0, |v| v.0), 2);
    }

    #[test]
    fn each_selected_deploy_records_its_age_in_seconds() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        record_selected_deploy_ages([10_000, 7_500, 13_000], 12_000);

        let recorded = take(&snapshotter);
        let mut ages = recorded
            .get(DEPLOY_SELECTION_AGE_TIME_METRIC)
            .map(|v| v.1.clone())
            .unwrap_or_default();
        ages.sort_by(|a, b| a.partial_cmp(b).unwrap());
        assert_eq!(ages, vec![0.0, 2.0, 4.5], "a future timestamp records zero");
    }

    #[test]
    fn an_empty_block_skip_is_counted() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        record_empty_block_skip();

        let recorded = take(&snapshotter);
        let skipped = recorded.get(BLOCK_CREATOR_EMPTY_BLOCK_SKIPPED_METRIC);
        assert_eq!(skipped.map_or(0, |v| v.0), 1);
    }

    #[test]
    fn an_empty_block_build_is_counted_apart_from_a_skip() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        record_empty_block_build();
        record_empty_block_build();
        record_empty_block_skip();

        let recorded = take(&snapshotter);
        let built = recorded.get(BLOCK_CREATOR_EMPTY_BLOCK_BUILT_METRIC);
        assert_eq!(built.map_or(0, |v| v.0), 2);
        let skipped = recorded.get(BLOCK_CREATOR_EMPTY_BLOCK_SKIPPED_METRIC);
        assert_eq!(skipped.map_or(0, |v| v.0), 1);
    }
}
