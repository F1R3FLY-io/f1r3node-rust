// See casper/src/main/scala/coop/rchain/casper/util/rholang/InterpreterUtil.scala

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::deploy::key_value_deploy_storage::{
    KeyValueRejectedDeployBuffer, PendingDeployCandidate,
};
use block_storage::rust::key_value_block_store::{DeployIdentity, KeyValueBlockStore};
use crypto::rust::signatures::signed::Signed;
use models::rhoapi::Par;
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, DeployData, ProcessedDeploy, ProcessedSystemDeploy, ProcessedUserDeploy,
    RejectedDeploy,
};
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::deploy_id::{DeployIdV6, DeployLookupId};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::blocking::in_blocking;
use shared::rust::store::key_value_store::MissingBlockContext;

use super::replay_failure::ReplayFailure;
use super::runtime_manager::RuntimeManager;
use crate::rust::block_status::{BlockError, BlockStatus};
use crate::rust::casper::CasperSnapshot;
use crate::rust::errors::CasperError;
use crate::rust::finality::block_facts::{block_facts, held_block_facts};
use crate::rust::merging::block_index::BlockIndex;
use crate::rust::merging::dag_merger;
use crate::rust::merging::deploy_chain_index::DeployChainIndex;
use crate::rust::metrics_constants::{
    BLOCK_PROCESSING_REPLAY_TIME_METRIC, CASPER_METRICS_SOURCE,
    PARENTS_POST_STATE_BASE_HOLDS_FLOOR_TIME_METRIC,
    PARENTS_POST_STATE_BASE_LINEAGE_WALK_TIME_METRIC, PARENTS_POST_STATE_CACHE_LOOKUP_TIME_METRIC,
    PARENTS_POST_STATE_COLLECT_ANCESTORS_TIME_METRIC,
    PARENTS_POST_STATE_ENSURE_MERGEABLE_TIME_METRIC, PARENTS_POST_STATE_FLOOR_DERIVE_TIME_METRIC,
    PARENTS_POST_STATE_MERGE_CALL_TIME_METRIC, PARENTS_POST_STATE_POST_MERGE_TIME_METRIC,
    PARENTS_POST_STATE_PRIOR_REJECTION_COUNTS_TIME_METRIC,
    PARENTS_POST_STATE_SETTLED_FLOOR_INDEX_BLOCKS_METRIC,
    PARENTS_POST_STATE_SETTLED_FLOOR_INDEX_BUILD_TIME_METRIC,
    PARENTS_POST_STATE_SETTLED_INDEX_BLOCKS_METRIC,
    PARENTS_POST_STATE_SETTLED_INDEX_BUILD_TIME_METRIC,
    PARENTS_POST_STATE_SETTLED_PROBE_CALLS_METRIC, PARENTS_POST_STATE_SETTLED_PROBE_TIME_NS_METRIC,
};
use crate::rust::util::proto_util;
use crate::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
use crate::rust::util::rholang::costacc::v6_merge::fast::{try_compose, FastPathInputs};
use crate::rust::util::rholang::costacc::v6_merge::{self, MergeRule};
use crate::rust::BlockProcessing;

pub fn mk_term(rho: &str, normalizer_env: HashMap<String, Par>) -> Result<Par, InterpreterError> {
    Compiler::source_to_adt_with_normalizer_env(rho, normalizer_env)
}

/// The sigs a merge applied: sorted, since the set is unordered, and bounded.
fn named_sigs(sigs: &std::collections::HashSet<prost::bytes::Bytes>) -> String {
    const NAMED: usize = 8;
    let mut ids: Vec<String> = sigs
        .iter()
        .map(|sig| hex::encode(&sig[..8.min(sig.len())]))
        .collect();
    ids.sort();
    ids.truncate(NAMED);
    ids.join(",")
}

/// Sigs whose LATEST canonical disposition across the FULL merge scope is a WIN.
/// BFS-walks the closure of ALL `parents` (not just the main-parent chain) down to
/// the deploy-lifespan floor, recording each sig's highest-block disposition: in a
/// block's `body.deploys` it is a WIN, in `body.rejected_deploys` a REJECTION.
/// Returns the sigs whose highest-block disposition is a WIN — their effect is in
/// the merge base the proposing block builds on, so re-proposing them would
/// double-apply. Walking ALL parents (not only `parents[0]`) catches a deploy
/// already won on a CO-PARENT of a multi-parent merge, which a main-parent-only
/// walk misses and re-proposes into a double-apply; a real recovery loser is still
/// exempt because the merge that rejected it sits at a strictly higher block than
/// its inclusion. Reads only signed block bodies, so the result is node-identical.
pub fn canonical_won_sigs(
    block_store: &KeyValueBlockStore,
    parents: &[BlockHash],
    earliest_block_number: i64,
) -> Result<HashSet<Bytes>, CasperError> {
    canonical_disposition_sigs(block_store, parents, earliest_block_number, true)
}

/// True iff `hash`'s content is NOT already represented in the merge base's
/// committed state, so this merge has to collect it.
///
/// The base is the block's MAIN PARENT. Its own history is in the base by
/// construction; content it merged in from elsewhere sits in its state but not
/// on its ancestry, and the settled-sig dedup drops those copies. The base
/// itself is never in its own scope.
fn block_in_base_merge_scope(
    dag: &KeyValueDagRepresentation,
    hash: &BlockHash,
    base_hash: &BlockHash,
    base_block_number: i64,
) -> Result<bool, shared::rust::store::key_value_store::KvStoreError> {
    if hash == base_hash {
        return Ok(false);
    }
    let meta = dag.lookup_unsafe(hash)?;
    if meta.block_number > base_block_number {
        return Ok(true);
    }
    Ok(!dag.is_dag_ancestor(hash, base_hash)?)
}

/// Per-sig canonical disposition facts over one operation's parent cone.
/// One walk collects everything recovery reads: the latest disposition
/// (who currently stands), the latest kept rejection record (the
/// adjudication a retry settles against), and the first carrier (whose
/// sender is the deploy's recovery owner).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct SigDisposition {
    /// Latest disposition as `(height, won)`. A win and a rejection never
    /// share a height (a merge sits one block above its siblings), so the
    /// highest-block disposition is the latest; a same-height tie prefers
    /// REJECTION so a keep-one loser stays re-proposable.
    pub latest: (i64, bool),
    /// The highest-block kept rejection RECORD naming this sig, as
    /// `(height, record-bearing block)`. A same-height tie breaks to the
    /// lexicographically LARGER hash so every node lands on one block.
    pub latest_kept_rejection: Option<(i64, BlockHash)>,
    /// The lowest-block INCLUSION of this sig, as
    /// `(height, carrier, carrier sender)`. A same-height tie breaks to
    /// the lexicographically SMALLER hash.
    pub first_carrier: Option<(i64, BlockHash, Bytes)>,
}

impl SigDisposition {
    pub fn won(&self) -> bool { self.latest.1 }
}

/// The latest-disposition tie logic shared by every disposition map: keep
/// the higher block; at equal height an existing REJECTION stands.
fn update_latest(latest: &mut (i64, bool), bn: i64, won: bool) {
    let (best_bn, best_won) = *latest;
    if best_bn > bn || (best_bn == bn && !best_won) {
        return;
    }
    *latest = (bn, won);
}

fn note_inclusion(
    dispositions: &mut HashMap<Bytes, SigDisposition>,
    sig: Bytes,
    bn: i64,
    carrier: &BlockHash,
    sender: &Bytes,
) {
    let disposition = dispositions.entry(sig).or_insert(SigDisposition {
        latest: (bn, true),
        latest_kept_rejection: None,
        first_carrier: None,
    });
    update_latest(&mut disposition.latest, bn, true);
    match &disposition.first_carrier {
        Some((h, b, _)) if *h < bn || (*h == bn && b <= carrier) => {}
        _ => disposition.first_carrier = Some((bn, carrier.clone(), sender.clone())),
    }
}

fn note_kept_rejection(
    dispositions: &mut HashMap<Bytes, SigDisposition>,
    sig: Bytes,
    bn: i64,
    record_block: &BlockHash,
) {
    let disposition = dispositions.entry(sig).or_insert(SigDisposition {
        latest: (bn, false),
        latest_kept_rejection: None,
        first_carrier: None,
    });
    update_latest(&mut disposition.latest, bn, false);
    match &disposition.latest_kept_rejection {
        Some((h, b)) if *h > bn || (*h == bn && b >= record_block) => {}
        _ => disposition.latest_kept_rejection = Some((bn, record_block.clone())),
    }
}

/// BFS-walk the closure of `parents` down to `earliest_block_number`,
/// collecting each sig's `SigDisposition`.
pub(crate) fn canonical_dispositions(
    block_store: &KeyValueBlockStore,
    parents: &[BlockHash],
    earliest_block_number: i64,
) -> Result<HashMap<Bytes, SigDisposition>, CasperError> {
    in_blocking(|| {
        let mut dispositions: HashMap<Bytes, SigDisposition> = HashMap::new();
        let mut visited: HashSet<BlockHash> = HashSet::new();
        let mut queue: VecDeque<BlockHash> = parents.iter().cloned().collect();
        while let Some(hash) = queue.pop_front() {
            if !visited.insert(hash.clone()) {
                continue;
            }
            // A block this walk cannot read is a gap, not a "no": a partial
            // disposition map silently misreads the retry gate and the
            // canonical-won filter. Absence keeps its name so callers defer.
            let facts = block_facts(block_store, &hash, "parents-post-state body read")?;
            let bn = facts.block_number;
            if bn < earliest_block_number {
                continue;
            }
            for sig in &facts.deploy_sigs {
                note_inclusion(&mut dispositions, sig.clone(), bn, &hash, &facts.sender);
            }
            for rd in facts.kept_rejected() {
                note_kept_rejection(&mut dispositions, rd.sig.clone(), bn, &hash);
            }
            queue.extend(facts.parents.iter().cloned());
        }
        Ok(dispositions)
    })
}

fn canonical_disposition_sigs(
    block_store: &KeyValueBlockStore,
    parents: &[BlockHash],
    earliest_block_number: i64,
    target_won: bool,
) -> Result<HashSet<Bytes>, CasperError> {
    Ok(
        canonical_dispositions(block_store, parents, earliest_block_number)?
            .into_iter()
            .filter_map(|(sig, disposition)| (disposition.won() == target_won).then_some(sig))
            .collect(),
    )
}

// Changed by the dev merge of 2026-11-18 (DR-138, c72818024): only the
// disposition tests call this check, because the populate step no longer
// suppresses custody on it.
#[cfg(test)]
fn rejected_sig_has_visible_non_source_win(
    block_store: &KeyValueBlockStore,
    visible_blocks: &HashSet<BlockHash>,
    sig: &Bytes,
    source_block: &BlockHash,
) -> Result<bool, CasperError> {
    let mut disposition: HashMap<Bytes, (i64, bool)> = HashMap::new();
    for hash in visible_blocks {
        if hash == source_block {
            continue;
        }
        let Some(facts) = held_block_facts(block_store, hash)? else {
            continue;
        };
        let bn = facts.block_number;
        if facts.deploy_sigs.contains(sig) {
            record_disposition(&mut disposition, sig.clone(), bn, true);
        }
        if facts.kept_rejected().any(|rd| rd.sig == *sig) {
            record_disposition(&mut disposition, sig.clone(), bn, false);
        }
    }
    Ok(disposition.get(sig).map(|(_, won)| *won).unwrap_or(false))
}

/// Record-emission dedup, carrier-exact: a computed record is redundant —
/// and only then suppressible — when a visible block already carries the
/// IDENTICAL record (same sig, same carrier, same duplicate flag). A
/// record adjudicates exactly the copy its carrier names; a visible record
/// naming a sibling carrier of the same sig covers nothing about this one,
/// and suppressing on it leaves an adjudicated copy permanently
/// unrecorded — the copy then reads as a standing win and recovery stands
/// down on lost work. Flag-differing records are distinct testimony (the
/// same copy can be adjudicated redundant by one merge and effect-dropping
/// by another base) and never suppress each other.
fn suppress_already_recorded_rejections(
    block_store: &KeyValueBlockStore,
    visible_blocks: &HashSet<BlockHash>,
    rejected_records: &mut Vec<RejectedDeploy>,
) -> Result<usize, CasperError> {
    if rejected_records.is_empty() {
        return Ok(0);
    }

    let mut visible_records: HashSet<RejectedDeploy> = HashSet::new();
    for hash in visible_blocks {
        if let Some(facts) = held_block_facts(block_store, hash)? {
            visible_records.extend(facts.rejected.iter().cloned());
        }
    }
    if visible_records.is_empty() {
        return Ok(0);
    }

    let before = rejected_records.len();
    rejected_records.retain(|record| !visible_records.contains(record));
    Ok(before.saturating_sub(rejected_records.len()))
}

/// Buffer retain as a pure floor-window rule: keep a rejected deploy while
/// its validity window is open at the merging block's floor
/// (node-identical — the floor derives from the block's frozen
/// justifications), drop it only once the floor passes the window. A
/// window-closed deploy could never land again anyway, and no node-local
/// verdict may shorten the buffer's custody: the floor is the only
/// irreversibility line — a win merely marked finalized by this node's
/// finalizer can still sit above the floor where a later merge can reject
/// it, and the buffer holds the only re-proposable copy. Settled work
/// leaves through the terminal purge or at window close, never through a
/// local verdict.
fn retain_recoverable_rejected_deploys_for_buffer(
    floor_block_number: i64,
    deploy_lifespan: i64,
    deploys: &mut Vec<Signed<DeployData>>,
) -> usize {
    let before = deploys.len();
    deploys.retain(|deploy| {
        deploy
            .data
            .valid_after_block_number
            .saturating_add(deploy_lifespan)
            > floor_block_number
    });
    before - deploys.len()
}

/// Added by DR-116 (gap G6): the window rule of
/// `retain_recoverable_rejected_deploys_for_buffer`, for offered envelopes.
fn retain_recoverable_rejected_envelopes_for_buffer(
    floor_block_number: i64,
    deploy_lifespan: i64,
    envelopes: &mut Vec<DeployEnvelope>,
) -> usize {
    let before = envelopes.len();
    envelopes.retain(|envelope| {
        envelope
            .body()
            .valid_after_block_number
            .saturating_add(deploy_lifespan)
            > floor_block_number
    });
    before - envelopes.len()
}

fn populate_rejected_deploy_buffer(
    buffer: &std::sync::Mutex<KeyValueRejectedDeployBuffer>,
    deploys: Vec<Signed<DeployData>>,
    floor_block_number: i64,
) -> Result<(), CasperError> {
    if deploys.is_empty() {
        return Ok(());
    }
    let store = buffer.lock()?.clone();
    let mut prepared = Vec::with_capacity(deploys.len());
    let mut accepted = Vec::with_capacity(deploys.len());
    for deploy in deploys {
        match store.prepare(&deploy) {
            Ok(record) => {
                prepared.push(record);
                accepted.push((deploy.sig, deploy.data.valid_after_block_number));
            }
            Err(error) => {
                tracing::warn!(
                    deploy_sig = %hex::encode(&deploy.sig),
                    %error,
                    "RejectedDeployBuffer populate: invalid deploy skipped"
                );
            }
        }
    }
    if prepared.is_empty() {
        return Ok(());
    }
    buffer.lock()?.add_prepared(prepared)?;
    for (sig, valid_after_block) in accepted {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "buffer_added",
            deploy_sig = %hex::encode(&sig),
            valid_after_block,
            floor_block = floor_block_number,
            "deploy lifecycle"
        );
    }
    Ok(())
}

/// Update `disposition[sig]` toward the latest (highest-block) verdict. A higher
/// block wins; at a tie a REJECTION overrides a WIN (a loser must stay re-proposable).
// Changed by the dev merge of 2026-11-18 (DR-138, c72818024): only the visible-win
// check and its tests call this update, and the check is test-only now.
#[cfg(test)]
fn record_disposition(
    disposition: &mut HashMap<Bytes, (i64, bool)>,
    sig: Bytes,
    bn: i64,
    won: bool,
) {
    match disposition.entry(sig) {
        std::collections::hash_map::Entry::Occupied(mut entry) => {
            update_latest(entry.get_mut(), bn, won)
        }
        std::collections::hash_map::Entry::Vacant(entry) => {
            entry.insert((bn, won));
        }
    }
}

/// The applied set and merge base are frozen merge facts the
/// state-membership walk reads; a block recording facts its
/// validator-recomputed merge did not produce is invalid, the same
/// contract as the rejected records.
fn state_facts_mismatch(
    block: &BlockMessage,
    merged: &super::runtime_manager::MergedPreState,
) -> bool {
    let block_applied: HashSet<Bytes> = block.body.applied_from_scope.iter().cloned().collect();
    let block_base: Option<BlockHash> = if block.body.merge_base.is_empty() {
        None
    } else {
        Some(block.body.merge_base.clone())
    };
    block_applied != merged.applied_from_scope || block_base != merged.merge_base
}

// Returns (None, checkpoints) if the block's tuplespace hash
// does not match the computed hash based on the deploys
pub async fn validate_block_checkpoint(
    block: &BlockMessage,
    block_store: &KeyValueBlockStore,
    s: &mut CasperSnapshot,
    runtime_manager: &RuntimeManager,
    rejected_deploy_buffer: Option<
        &std::sync::Arc<
            std::sync::Mutex<
                block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer,
            >,
        >,
    >,
    floor_ctx: Option<&crate::rust::finality::floor_context::FloorContext>,
    // This node's validator identity. The rejected-deploy buffer is
    // OWNER-SCOPED: only the sender of a rejected copy's carrier buffers
    // its retries, so the populate must know who "we" are. `None`
    // (observers, exploratory contexts) buffers nothing.
    local_validator: Option<&Validator>,
) -> Result<BlockProcessing<Option<StateHash>>, CasperError> {
    validate_block_checkpoint_with_policy(
        block,
        block_store,
        s,
        runtime_manager,
        rejected_deploy_buffer,
        floor_ctx,
        local_validator,
        None,
    )
    .await
}

pub async fn validate_block_checkpoint_with_policy(
    block: &BlockMessage,
    block_store: &KeyValueBlockStore,
    s: &mut CasperSnapshot,
    runtime_manager: &RuntimeManager,
    rejected_deploy_buffer: Option<
        &std::sync::Arc<
            std::sync::Mutex<
                block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer,
            >,
        >,
    >,
    floor_ctx: Option<&crate::rust::finality::floor_context::FloorContext>,
    local_validator: Option<&Validator>,
    adopted: Option<&AdoptedResourcePolicy>,
) -> Result<BlockProcessing<Option<StateHash>>, CasperError> {
    tracing::trace!(target: "f1r3fly.casper.block_validation", "before-unsafe-get-parents");
    let incoming_pre_state_hash = proto_util::pre_state_hash(block);
    let parents = proto_util::get_parents(block_store, block);
    tracing::debug!(target: "f1r3fly.casper.block_validation", block = %hex::encode(&block.block_hash[..8.min(block.block_hash.len())]), seq = block.seq_num, n_parents = parents.len(), "validate.block_checkpoint ENTER (recompute parents post-state, then replay)");
    tracing::trace!(target: "f1r3fly.casper.block_validation", parent_count = parents.len(), "before-compute-parents-post-state");
    let parents_post_state_start = std::time::Instant::now();
    // Validate: the floor must be derived from the BLOCK's own recorded
    // justifications (node-identical), not the validating node's live view.
    let latest_messages: BTreeMap<Validator, BlockHash> = block
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let computed_parents_info = compute_parents_post_state(
        block_store,
        parents.clone(),
        s,
        runtime_manager,
        &latest_messages,
        rejected_deploy_buffer,
        floor_ctx,
        local_validator,
        // Added by DR-134 (DR-66): the adopted policy for the recompute.
        adopted,
    )
    .await;
    metrics::histogram!(
        crate::rust::metrics_constants::BLOCK_PROCESSING_PARENTS_POST_STATE_TIME_METRIC,
        "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
    )
    .record(parents_post_state_start.elapsed().as_secs_f64());

    tracing::info!(
        "Computed parents post state for {}.",
        PrettyPrinter::build_string_block_message(block, false)
    );

    match computed_parents_info {
        Ok(merged) => {
            let computed_pre_state_hash = merged.state.clone();
            // The rejected-record equality is exact and total: every record
            // the recomputed merge formed must appear in the block — sig,
            // carrier, and duplicate flag — and nothing else may. There is
            // deliberately NO carve-out for sigs the block also carries in
            // `body.deploys`: a record is consensus content regardless of
            // whether its subject rides fresh in the same block, and
            // excusing that overlap let a block drop the adjudication its
            // own merge computed while executing the adjudicated deploy.
            let computed_rejected: HashSet<RejectedDeploy> =
                merged.rejected_user.iter().cloned().collect();
            let block_rejected: HashSet<RejectedDeploy> =
                block.body.rejected_deploys.iter().cloned().collect();

            if incoming_pre_state_hash != computed_pre_state_hash {
                tracing::debug!(target: "f1r3fly.casper.block_validation", block = %hex::encode(&block.block_hash[..8.min(block.block_hash.len())]), computed = %hex::encode(&computed_pre_state_hash[..8.min(computed_pre_state_hash.len())]), incoming = %hex::encode(&incoming_pre_state_hash[..8.min(incoming_pre_state_hash.len())]), "validate.block_checkpoint: PRE-STATE MISMATCH (recomputed merge != block's recorded pre-state) -> reject, NO replay");
                // TODO: at this point we may just as well terminate the replay, there's no way it will succeed.
                tracing::warn!(
                    "Computed pre-state hash {} does not equal block's pre-state hash {}.",
                    PrettyPrinter::build_string_bytes(&computed_pre_state_hash),
                    PrettyPrinter::build_string_bytes(&incoming_pre_state_hash)
                );

                Ok(Either::Right(None))
            } else if computed_rejected != block_rejected {
                // Detailed logging for InvalidRejectedDeploy mismatch: a
                // record differing in ANY field — sig, carrier, or
                // duplicate flag — is a disagreement.
                let describe = |record: &RejectedDeploy| {
                    format!(
                        "{}@{}{}",
                        hex::encode(&record.sig[..8.min(record.sig.len())]),
                        hex::encode(&record.carrier[..8.min(record.carrier.len())]),
                        if record.duplicate { "(dup)" } else { "" }
                    )
                };
                let extra_in_computed: Vec<String> = computed_rejected
                    .difference(&block_rejected)
                    .map(describe)
                    .collect();
                let missing_in_computed: Vec<String> = block_rejected
                    .difference(&computed_rejected)
                    .map(describe)
                    .collect();

                // Find duplicates across all deploy sigs in the block
                let mut sig_counts: HashMap<Bytes, usize> = HashMap::new();
                for pd in &block.body.deploys {
                    *sig_counts
                        .entry(Bytes::copy_from_slice(pd.identity_bytes()))
                        .or_insert(0) += 1;
                }
                for rd in &block.body.rejected_deploys {
                    *sig_counts.entry(rd.sig.clone()).or_insert(0) += 1;
                }
                let duplicate_count = sig_counts.values().filter(|&&c| c > 1).count();

                tracing::error!(
                    block_num = block.body.state.block_number,
                    block_hash = %PrettyPrinter::build_string_bytes(&block.block_hash),
                    sender = %PrettyPrinter::build_string_bytes(&block.sender),
                    validator_rejected = computed_rejected.len(),
                    block_rejected = block_rejected.len(),
                    extra_count = extra_in_computed.len(),
                    missing_count = missing_in_computed.len(),
                    extra_in_computed = ?extra_in_computed,
                    missing_in_computed = ?missing_in_computed,
                    duplicate_count,
                    "rejected deploy mismatch: validator and block creator disagree on rejected records"
                );

                Ok(Either::Left(BlockStatus::invalid_rejected_deploy()))
            } else if state_facts_mismatch(block, &merged) {
                tracing::error!(
                    target: "f1r3fly.casper.block_validation",
                    block_num = block.body.state.block_number,
                    block_hash = %PrettyPrinter::build_string_bytes(&block.block_hash),
                    sender = %PrettyPrinter::build_string_bytes(&block.sender),
                    block_applied = block.body.applied_from_scope.len(),
                    validator_applied = merged.applied_from_scope.len(),
                    block_base = %PrettyPrinter::build_string_bytes(&block.body.merge_base),
                    "applied-from-scope / merge-base mismatch: validator and \
                     block creator disagree on the merge's recorded state facts"
                );

                Ok(Either::Left(BlockStatus::invalid_rejected_deploy()))
            } else {
                tracing::debug!(target: "f1r3fly.casper.replay_block", "before-process-pre-state-hash");
                // Using tracing events for async - Span[F] equivalent from Scala
                tracing::debug!(target: "f1r3fly.casper.replay_block", "replay-block-started");
                let replay_start = std::time::Instant::now();
                // Changed by the dev merge of 2026-11-18 (DR-138): dev's replay takes
                // no DAG.
                // let replay_result = replay_block(
                //     incoming_pre_state_hash,
                //     block,
                //     &mut s.dag,
                //     runtime_manager,
                //     adopted,
                // )
                // .await?;
                let replay_result =
                    replay_block(incoming_pre_state_hash, block, runtime_manager, adopted).await?;
                metrics::histogram!(BLOCK_PROCESSING_REPLAY_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .record(replay_start.elapsed().as_secs_f64());
                tracing::debug!(target: "f1r3fly.casper.replay_block", "replay-block-finished");

                handle_errors(proto_util::post_state_hash(block), replay_result)
            }
        }
        Err(ex) => Ok(Either::Left(BlockError::from_validation_error(ex))),
    }
}

async fn replay_block(
    initial_state_hash: StateHash,
    block: &BlockMessage,
    runtime_manager: &RuntimeManager,
    adopted: Option<&AdoptedResourcePolicy>,
) -> Result<Either<ReplayFailure, StateHash>, CasperError> {
    // Extract deploys and system deploys from the block
    let internal_deploys = proto_util::deploys(block);
    let internal_system_deploys = proto_util::system_deploys(block);

    // Check for duplicate deploys in the block before replay
    let mut all_deploy_sigs: Vec<Bytes> = internal_deploys
        .iter()
        .map(|pd| Bytes::copy_from_slice(pd.identity_bytes()))
        .collect();
    all_deploy_sigs.extend(block.body.rejected_deploys.iter().map(|rd| rd.sig.clone()));

    let mut sig_counts: HashMap<Bytes, usize> = HashMap::new();
    for sig in &all_deploy_sigs {
        *sig_counts.entry(sig.clone()).or_insert(0) += 1;
    }
    let deploy_duplicates: HashMap<Bytes, usize> = sig_counts
        .into_iter()
        .filter(|(_, count)| *count > 1)
        .collect();

    if !deploy_duplicates.is_empty() {
        let duplicates_str: String = deploy_duplicates
            .iter()
            .map(|(sig, count)| {
                format!(
                    "  {} (appears {} times)",
                    PrettyPrinter::build_string_bytes(sig),
                    count
                )
            })
            .collect::<Vec<_>>()
            .join("\n");

        tracing::warn!(
            "\n=== Duplicate Deploys Detected in Block ===\n\
            Block #{} ({})\n\
            Found {} duplicate deploy signatures:\n{}\n\
            Total deploys: {}\n\
            Total rejected: {}\n\
            ============================================",
            block.body.state.block_number,
            PrettyPrinter::build_string_bytes(&block.block_hash),
            deploy_duplicates.len(),
            duplicates_str,
            internal_deploys.len(),
            block.body.rejected_deploys.len()
        );
    } else {
        tracing::debug!(
            "Block #{}: replaying {} deploys, {} rejected",
            block.body.state.block_number,
            internal_deploys.len(),
            block.body.rejected_deploys.len()
        );
    }

    // The map is produced into a content-addressed COMM, so creation and replay
    // must build it identically: it comes from the block's own slash evidence.
    let invalid_blocks: HashMap<BlockHash, Validator> =
        proto_util::slash_evidence_senders(proto_util::slash_evidence(block));

    // Create block data and check if genesis
    let block_data = BlockData::from_block(block);
    let is_genesis = block.header.parents_hash_list.is_empty();

    // Implement retry logic with limit of 3 retries
    let mut attempts = 0;
    const MAX_RETRIES: usize = 3;

    loop {
        // Call the async replay_compute_state method
        let replay_result = runtime_manager
            .replay_compute_state_envelopes_with_policy(
                &initial_state_hash,
                internal_deploys.clone(),
                internal_system_deploys.clone(),
                &block_data,
                Some(invalid_blocks.clone()),
                is_genesis,
                adopted,
                Some(&block.body.state.post_state_hash),
            )
            .await;

        match replay_result {
            Ok(computed_state_hash) => {
                // Check if computed hash matches expected hash
                if computed_state_hash == block.body.state.post_state_hash {
                    // Success - hashes match
                    return Ok(Either::Right(computed_state_hash));
                } else if attempts >= MAX_RETRIES {
                    // Give up after max retries
                    tracing::error!(
                        block_hash = %PrettyPrinter::build_string_no_limit(&block.block_hash),
                        expected = %PrettyPrinter::build_string_no_limit(&block.body.state.post_state_hash),
                        computed = %PrettyPrinter::build_string_no_limit(&computed_state_hash),
                        attempts,
                        "replay tuple space mismatch: giving up after max retries"
                    );
                    return Ok(Either::Right(computed_state_hash));
                } else {
                    // Retry - log error and continue
                    tracing::error!(
                        block_hash = %PrettyPrinter::build_string_no_limit(&block.block_hash),
                        expected = %PrettyPrinter::build_string_no_limit(&block.body.state.post_state_hash),
                        computed = %PrettyPrinter::build_string_no_limit(&computed_state_hash),
                        attempt = attempts + 1,
                        "replay tuple space mismatch: retrying"
                    );
                    attempts += 1;
                }
            }
            Err(replay_error) => {
                if attempts >= MAX_RETRIES {
                    tracing::error!(
                        block_hash = %PrettyPrinter::build_string_no_limit(&block.block_hash),
                        error = ?replay_error,
                        attempts,
                        "replay failed: giving up after max retries"
                    );
                    return Ok(Either::Left(match replay_error {
                        CasperError::ReplayFailure(replay_failure) => replay_failure,
                        // Availability is not a replay failure. Stringifying it
                        // here is what laundered "I do not hold that root" into
                        // an InternalError, then a RuntimeError, then a
                        // slashable verdict. Surface it typed; the caller's
                        // classifier turns it into a deferral.
                        other if other.is_availability() => return Err(other),
                        other => ReplayFailure::internal_error(other.to_string()),
                    }));
                } else {
                    // Retry - log error and continue
                    tracing::error!(
                        block_hash = %PrettyPrinter::build_string_no_limit(&block.block_hash),
                        error = ?replay_error,
                        attempt = attempts + 1,
                        "replay failed: retrying"
                    );
                    attempts += 1;
                }
            }
        }
    }
}

fn handle_errors(
    ts_hash: StateHash,
    result: Either<ReplayFailure, StateHash>,
) -> Result<BlockProcessing<Option<StateHash>>, CasperError> {
    match result {
        Either::Left(replay_failure) => match replay_failure {
            ReplayFailure::InternalError { msg } => {
                let exception = CasperError::RuntimeError(format!(
                    "Internal errors encountered while processing deploy: {}",
                    msg
                ));
                Ok(Either::Left(BlockError::from_validation_error(exception)))
            }

            ReplayFailure::ReplayStatusMismatch {
                initial_failed,
                replay_failed,
            } => {
                tracing::warn!(
                    "Found replay status mismatch; replay failure is {} and orig failure is {}",
                    replay_failed,
                    initial_failed
                );
                Ok(Either::Right(None))
            }

            ReplayFailure::UnusedCOMMEvent { msg } => {
                tracing::warn!("Found replay exception: {}", msg);
                Ok(Either::Right(None))
            }

            ReplayFailure::ReplayCostMismatch {
                initial_cost,
                replay_cost,
            } => {
                tracing::warn!(
                    "Found replay cost mismatch: initial deploy cost = {}, replay deploy cost = {}",
                    initial_cost,
                    replay_cost
                );
                Ok(Either::Right(None))
            }

            ReplayFailure::SystemDeployErrorMismatch {
                play_error,
                replay_error,
            } => {
                tracing::warn!(
                        "Found system deploy error mismatch: initial deploy error message = {}, replay deploy error message = {}",
                        play_error, replay_error
                    );
                Ok(Either::Right(None))
            }

            // Added by the dev merge of 2026-11-18 (DR-138, P-TWIN): the offered
            // replay compares its post-state with the block's before it saves the
            // mergeable entry, and reports a difference here. The replay of dev
            // returns the computed hash, which the comparison below judges the
            // same way.
            ReplayFailure::OfferedPostStateMismatch { msg } => {
                tracing::warn!("Found offered replay post-state mismatch: {}", msg);
                Ok(Either::Right(None))
            }
        },

        Either::Right(computed_state_hash) => {
            if ts_hash == computed_state_hash {
                // State hash in block matches computed hash!
                Ok(Either::Right(Some(computed_state_hash)))
            } else {
                // State hash in block does not match computed hash -- invalid!
                // return no state hash, do not update the state hash set
                tracing::warn!(
                    "Tuplespace hash {} does not match computed hash {}.",
                    PrettyPrinter::build_string_bytes(&ts_hash),
                    PrettyPrinter::build_string_bytes(&computed_state_hash)
                );
                Ok(Either::Right(None))
            }
        }
    }
}

pub fn print_deploy_errors(deploy_sig: &Bytes, errors: &[InterpreterError]) {
    let deploy_info = PrettyPrinter::build_string_sig(deploy_sig);
    let error_messages: String = errors
        .iter()
        .map(|e| e.to_string())
        .collect::<Vec<_>>()
        .join(", ");

    tracing::warn!("Deploy ({}) errors: {}", deploy_info, error_messages);
}

/// The result of executing a block's deploys against its merged pre-state
/// — everything block packaging needs, named. The rejected records travel
/// exactly as the merge formed them: sig, carrier, and duplicate flag are
/// all consensus content, re-derived and compared by every validator.
pub struct DeploysCheckpoint {
    pub pre_state_hash: StateHash,
    pub post_state_hash: StateHash,
    pub deploys: Vec<ProcessedDeploy>,
    pub rejected_deploys: Vec<RejectedDeploy>,
    pub system_deploys: Vec<ProcessedSystemDeploy>,
    pub bonds: Vec<Bond>,
    // The merge's recorded state-construction facts, packaged into the
    // block body (sorted sigs; base empty where the header derives it)
    // and consensus-checked at validation beside the rejected records.
    pub applied_from_scope: Vec<Bytes>,
    pub merge_base: Option<BlockHash>,
    // Per-deploy Merkle leaves in commit order (user deploys first,
    // then system deploys).  Fed to `proto_util::hash_block_with_leaves`
    // in `block_creator::package_block` to avoid rehashing the body at
    // block-hash time.  See the Merkle-block-hash scheme in
    // `proto_util.rs::hash_block`.
    pub block_hash_leaves: Vec<[u8; 32]>,
}

pub struct DeploysEnvelopeCheckpoint {
    pub pre_state_hash: StateHash,
    pub post_state_hash: StateHash,
    pub deploys: Vec<ProcessedUserDeploy>,
    pub rejected_deploys: Vec<RejectedDeploy>,
    pub system_deploys: Vec<ProcessedSystemDeploy>,
    pub bonds: Vec<Bond>,
    pub applied_from_scope: Vec<Bytes>,
    pub merge_base: Option<BlockHash>,
    pub block_hash_leaves: Vec<[u8; 32]>,
}

pub async fn compute_deploys_checkpoint(
    block_store: &mut KeyValueBlockStore,
    parents: Vec<BlockMessage>,
    deploys: Vec<Signed<DeployData>>,
    system_deploys: Vec<super::system_deploy_enum::SystemDeployEnum>,
    s: &CasperSnapshot,
    runtime_manager: &RuntimeManager,
    block_data: BlockData,
    invalid_blocks: HashMap<BlockHash, Validator>,
    rejected_deploy_buffer: Option<
        &std::sync::Arc<
            std::sync::Mutex<
                block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer,
            >,
        >,
    >,
    floor_ctx: Option<&crate::rust::finality::floor_context::FloorContext>,
    local_validator: Option<&Validator>,
) -> Result<DeploysCheckpoint, CasperError> {
    let checkpoint = compute_deploys_checkpoint_envelopes(
        block_store,
        parents,
        deploys
            .into_iter()
            .map(PendingDeployCandidate::Legacy)
            .collect(),
        system_deploys,
        s,
        runtime_manager,
        None,
        block_data,
        invalid_blocks,
        rejected_deploy_buffer,
        floor_ctx,
        local_validator,
    )
    .await?;
    let deploys = checkpoint
        .deploys
        .into_iter()
        .map(|deploy| match deploy {
            ProcessedUserDeploy::Legacy(legacy) => Ok(legacy),
            ProcessedUserDeploy::Offered(_) => Err(CasperError::RuntimeError(
                "legacy checkpoint returned an offered-funded deploy".to_string(),
            )),
        })
        .collect::<Result<Vec<_>, _>>()?;
    Ok(DeploysCheckpoint {
        pre_state_hash: checkpoint.pre_state_hash,
        post_state_hash: checkpoint.post_state_hash,
        deploys,
        rejected_deploys: checkpoint.rejected_deploys,
        system_deploys: checkpoint.system_deploys,
        bonds: checkpoint.bonds,
        applied_from_scope: checkpoint.applied_from_scope,
        merge_base: checkpoint.merge_base,
        block_hash_leaves: checkpoint.block_hash_leaves,
    })
}

pub async fn compute_deploys_checkpoint_envelopes(
    block_store: &mut KeyValueBlockStore,
    parents: Vec<BlockMessage>,
    deploys: Vec<PendingDeployCandidate>,
    system_deploys: Vec<super::system_deploy_enum::SystemDeployEnum>,
    s: &CasperSnapshot,
    runtime_manager: &RuntimeManager,
    // Changed by DR-99: the policy adopted at start replaces the approved genesis.
    // approved_genesis: Option<&BlockMessage>,
    adopted_policy: Option<&AdoptedResourcePolicy>,
    block_data: BlockData,
    invalid_blocks: HashMap<BlockHash, Validator>,
    rejected_deploy_buffer: Option<
        &std::sync::Arc<
            std::sync::Mutex<
                block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer,
            >,
        >,
    >,
    floor_ctx: Option<&crate::rust::finality::floor_context::FloorContext>,
    local_validator: Option<&Validator>,
) -> Result<DeploysEnvelopeCheckpoint, CasperError> {
    let checkpoint_started = std::time::Instant::now();
    // Using tracing events for async - Span[F] equivalent from Scala
    tracing::debug!(target: "f1r3fly.casper.compute_deploys_checkpoint", "compute-deploys-checkpoint-started");
    tracing::debug!(target: "f1r3fly.casper.compute_deploys_checkpoint", n_deploys = deploys.len(), n_parents = parents.len(), "propose.compute_deploys_checkpoint ENTER (merge parents, then run deploys)");
    // Ensure parents are not empty
    if parents.is_empty() {
        return Err(CasperError::RuntimeError(
            "Parents must not be empty".to_string(),
        ));
    }

    // Compute parents post state
    let parents_started = std::time::Instant::now();
    // Propose: the floor is derived from the proposer's justification snapshot,
    // which is exactly what gets packaged into this block's header — so the floor
    // the proposer builds on equals the floor every validator re-derives.
    let latest_messages: BTreeMap<Validator, BlockHash> = s
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let computed_parents_info = compute_parents_post_state(
        block_store,
        parents,
        s,
        runtime_manager,
        &latest_messages,
        rejected_deploy_buffer,
        floor_ctx,
        local_validator,
        // Added by DR-134 (DR-66): the adopted policy for the recompute.
        adopted_policy,
    )
    .await?;
    let parents_ms = parents_started.elapsed().as_millis();
    let pre_state_hash = computed_parents_info.state.clone();
    let adopted = if deploys
        .iter()
        .any(|candidate| matches!(candidate, PendingDeployCandidate::Envelope(_)))
    {
        // Changed by DR-99 (joined-node policy adoption): the proposal takes
        // the policy adopted at start and checks it against the snapshot's
        // shard configuration, without new exploratory evaluations.
        // let approved_genesis = approved_genesis.ok_or_else(|| {
        //     CasperError::RuntimeError(
        //         "offered proposal requires its authenticated approved genesis".to_string(),
        //     )
        // })?;
        // Some(
        //     AdoptedResourcePolicy::load(
        //         runtime_manager,
        //         approved_genesis,
        //         &s.on_chain_state.shard_conf,
        //     )
        //     .await?,
        // )
        let adopted_policy = adopted_policy.ok_or_else(|| {
            CasperError::RuntimeError(
                "offered proposal requires the adopted genesis resource policy".to_string(),
            )
        })?;
        Some(
            adopted_policy
                .genesis()
                .clone()
                .adopt(&s.on_chain_state.shard_conf)?,
        )
    } else {
        None
    };
    let rejected_deploys: Vec<RejectedDeploy> = computed_parents_info.rejected_user.clone();
    // Sorted so the packaged field is deterministic — the equality check at
    // validation compares recomputed sets, but the block bytes must not
    // depend on HashSet iteration order.
    let applied_from_scope: Vec<Bytes> = {
        let mut sigs: Vec<Bytes> = computed_parents_info
            .applied_from_scope
            .iter()
            .cloned()
            .collect();
        sigs.sort();
        sigs
    };
    let merge_base = computed_parents_info.merge_base.clone();

    // Compute state and bonds using one spawned runtime
    let compute_state_started = std::time::Instant::now();
    let play_budget = s.on_chain_state.shard_conf.deploy_play_budget;
    let result = runtime_manager
        .compute_state_with_bonds_envelopes(
            &pre_state_hash,
            deploys,
            system_deploys,
            block_data,
            Some(invalid_blocks),
            play_budget,
            adopted.as_ref(),
        )
        .await?;
    let compute_state_ms = compute_state_started.elapsed().as_millis();

    let (post_state_hash, processed_deploys, processed_system_deploys, bonds, block_hash_leaves) =
        result;
    tracing::debug!(
        target: "f1r3fly.casper.compute_deploys_checkpoint.timing",
        "compute_deploys_checkpoint timing: parents_post_state_ms={}, compute_state_ms={}, total_ms={}, processed_deploys={}, processed_system_deploys={}, rejected_deploys={}",
        parents_ms,
        compute_state_ms,
        checkpoint_started.elapsed().as_millis(),
        processed_deploys.len(),
        processed_system_deploys.len(),
        rejected_deploys.len()
    );

    Ok(DeploysEnvelopeCheckpoint {
        pre_state_hash,
        post_state_hash,
        deploys: processed_deploys,
        rejected_deploys,
        system_deploys: processed_system_deploys,
        bonds,
        applied_from_scope,
        merge_base,
        block_hash_leaves,
    })
}

/// The name seeds of every user deploy in `scope`, and for each, the deploy
/// already holding it in the base's state. Deploys sharing a seed share a
/// valid-after block and land only above it, so the walk down the base's
/// ancestry stops below the scope's lowest one.
fn merge_name_seeds(
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    scope: &HashSet<BlockHash>,
    base: &BlockHash,
    settled_in_base: &dyn Fn(&Bytes) -> Result<bool, CasperError>,
) -> Result<dag_merger::NameSeeds, CasperError> {
    let identities_of = |hash: &BlockHash| -> Result<Arc<Vec<DeployIdentity>>, CasperError> {
        block_store.deploy_identities(hash)?.ok_or_else(|| {
            CasperError::BlockNotHeld(hash.clone(), MissingBlockContext::new("merge name seeds"))
        })
    };
    let mut of_scope_deploys: HashMap<Bytes, Vec<u8>> = HashMap::new();
    let mut lowest_valid_after: Option<i64> = None;
    for hash in scope {
        for identity in identities_of(hash)?.iter() {
            lowest_valid_after = Some(
                lowest_valid_after.map_or(identity.valid_after_block_number, |lowest| {
                    lowest.min(identity.valid_after_block_number)
                }),
            );
            of_scope_deploys.insert(identity.sig.clone().into(), identity.seed.clone());
        }
    }
    let mut held_by_base: HashMap<Vec<u8>, Bytes> = HashMap::new();
    if let Some(lowest_valid_after) = lowest_valid_after {
        let scan_start = lowest_valid_after + 1;
        let scan_seeds: HashSet<&Vec<u8>> = match proto_util::seeds_needing_scan(
            dag,
            of_scope_deploys
                .iter()
                .map(|(sig, seed)| (seed, sig.as_ref())),
            scan_start,
        )? {
            Some(needing) => of_scope_deploys
                .values()
                .filter(|seed| needing.contains(*seed))
                .collect(),
            None => of_scope_deploys.values().collect(),
        };
        if !scan_seeds.is_empty() {
            let base_metadata = dag.lookup(base)?.ok_or_else(|| {
                CasperError::BlockNotHeld(
                    base.clone(),
                    MissingBlockContext::new("merge name seeds"),
                )
            })?;
            proto_util::walk_blocks_in_scope(
                dag,
                [base_metadata],
                scan_start,
                proto_util::UnheldParent::Surface,
                |hash| {
                    for identity in identities_of(hash)?.iter() {
                        if !scan_seeds.contains(&identity.seed) {
                            continue;
                        }
                        let sig: Bytes = identity.sig.clone().into();
                        if settled_in_base(&sig)? {
                            held_by_base
                                .entry(identity.seed.clone())
                                .and_modify(|held| {
                                    if sig < *held {
                                        *held = sig.clone();
                                    }
                                })
                                .or_insert(sig);
                        }
                    }
                    Ok(false)
                },
            )?;
        }
    }
    Ok(dag_merger::NameSeeds {
        of_scope_deploys,
        held_by_base,
    })
}

/// Ensure every block in the merge `scope` has its mergeable-channels entry
/// materialized before `dag_merger::merge` reads them through the (synchronous)
/// `block_index_f` closure. A block imported via LFS without replay — or rejected
/// locally and never replayed — lacks it, and `load_mergeable_channels`
/// hard-errors `KeyNotFound`, which made merge validity node-local (the same
/// block could finalize on nodes that replayed it and be rejected on nodes that
/// did not — forking the DAG). Recomputing the missing entries here (a
/// deterministic full replay) makes mergeable presence a function of block
/// content on every node. Healthy nodes pay only a cached-presence check.
pub(crate) async fn ensure_scope_mergeable_present(
    block_store: &KeyValueBlockStore,
    runtime_manager: &RuntimeManager,
    scope: &HashSet<BlockHash>,
    // Added by DR-134 (DR-66): the recompute of an offered block needs the
    // adopted policy.
    adopted: Option<&AdoptedResourcePolicy>,
) -> Result<(), CasperError> {
    for hash in scope {
        // Fast path: a cached BlockIndex implies load_mergeable_channels already
        // succeeded for this block, so its persistent entry is present.
        if runtime_manager.block_index_cache.contains_key(hash) {
            continue;
        }
        let block = block_store.get_unsafe(hash);
        if runtime_manager.has_mergeable_entry(&block)? {
            continue;
        }

        let invalid_blocks: HashMap<BlockHash, Validator> =
            proto_util::slash_evidence_senders(proto_util::slash_evidence(&block));

        // Changed by DR-134 (DR-66): the recompute passes the adopted policy.
        // runtime_manager
        //     .ensure_mergeable_entry(&block, invalid_blocks)
        //     .await?;
        runtime_manager
            .ensure_mergeable_entry(&block, invalid_blocks, adopted)
            .await?;

        tracing::info!(
            target: "f1r3fly.casper.mergeable_recompute",
            block_hash = %hex::encode(&hash[..hash.len().min(8)]),
            seq_num = block.seq_num,
            "recomputed missing mergeable entry for merge-scope block",
        );
    }

    Ok(())
}

/// Cap on the finalized-floor distance Δ = num(maxParent) − num(floor) that a
/// single multi-parent merge may span. The DETERMINISTIC backstop: Δ is a pure
/// function of the block's frozen justifications, so every honest node computes
/// the same Δ. Beyond the cap, `compute_parents_post_state` returns `Err` (the
/// proposer parks; a validator deterministically rejects) instead of silently
/// substituting one parent's post-state and dropping the others' writes.
pub const MAX_FLOOR_DISTANCE_BLOCKS: i64 = 256;

/// Advisory cap on the merge scope `|visible_blocks|`. This is NOT node-
/// deterministic (branch width differs across each node's view), so it MUST NOT
/// gate admission — a divergent reject would fork. Recorded as a metric/warning
/// only; the deterministic Δ backstop above is what bounds the merge.
pub(crate) const MAX_PARENT_MERGE_SCOPE_BLOCKS: usize = 512;

/// The deterministic merge-scope backstop decision: refuse (`Err`) iff the floor
/// distance exceeds the cap. A pure function of Δ ONLY — the scope size never
/// gates (see `MAX_PARENT_MERGE_SCOPE_BLOCKS`). Extracted for direct unit testing
/// of the "reject on Δ only, never on scope" property.
pub(crate) fn merge_scope_backstop_exceeded(floor_distance: i64) -> bool {
    floor_distance > MAX_FLOOR_DISTANCE_BLOCKS
}

/// Resolve the floor for a merge derivation: from the caller's
/// `FloorContext` when present, else derived from the frozen justification
/// snapshot (same inputs, same result), plus the floor block's committed
/// post-state — the merge base.
async fn resolve_merge_floor(
    block_store: &KeyValueBlockStore,
    s: &CasperSnapshot,
    parent_hashes: &[BlockHash],
    latest_messages: &BTreeMap<Validator, BlockHash>,
    floor_ctx: Option<&crate::rust::finality::floor_context::FloorContext>,
) -> Result<
    (
        BlockHash,
        Blake2b256Hash,
        i64,
        Vec<crate::rust::finality::floor::Floor>,
    ),
    CasperError,
> {
    match floor_ctx {
        Some(ctx) => Ok((
            ctx.floor.hash.clone(),
            ctx.floor_state_hash(),
            ctx.floor.block_number,
            ctx.settled_floors.clone(),
        )),
        None => {
            let (floor, settled_floors) =
                crate::rust::finality::floor::finalized_floor_with_candidates(
                    &s.dag,
                    block_store,
                    parent_hashes,
                    latest_messages,
                    crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
                        s.on_chain_state.shard_conf.fault_tolerance_threshold_ppm,
                    ),
                )
                .await?;
            let floor_hash = floor.hash.clone();

            // The floor block's committed post-state is FS(floor) — the merge base.
            // The floor is an ancestor of the parents (which are stored), so this is
            // present in normal operation; surface a clear error instead of panicking
            // if the block store and DAG ever desynchronize.
            let floor_block = block_store.get(&floor_hash)?.ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "finalized-floor block {} not in block store (DAG/store desync)",
                    hex::encode(&floor_hash[..8.min(floor_hash.len())])
                ))
            })?;
            let floor_state =
                Blake2b256Hash::from_bytes_prost(&floor_block.body.state.post_state_hash);
            Ok((
                floor_hash,
                floor_state,
                floor_block.body.state.block_number,
                settled_floors,
            ))
        }
    }
}

/// True iff `parent`'s committed state carries everything settled in the
/// floor's state — the precondition for taking a parent's post-state
/// verbatim. A fast path may skip the merge only when the parent's state
/// lineage already holds the floor; otherwise the block goes through the
/// full merge, where this same question decides the base and a parent that
/// fails it is replaced by the floor, so the scope re-collects what the
/// parent is missing. A verbatim state has no such repair available — it
/// is missing settled content, collects no scope to recover it, and every
/// witnessed descendant is then refused by containment while unfinalized
/// width piles up (the 3cd723b6 finalization stall).
fn parent_state_holds_floor(
    dag: &KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    parent: &BlockMessage,
    floor_hash: &BlockHash,
    floor_block_number: i64,
) -> Result<bool, CasperError> {
    crate::rust::finality::floor::state_contains(
        dag,
        block_store,
        &crate::rust::finality::floor::Floor {
            hash: parent.block_hash.clone(),
            block_number: parent.body.state.block_number,
        },
        &crate::rust::finality::floor::Floor {
            hash: floor_hash.clone(),
            block_number: floor_block_number,
        },
        &mut crate::rust::finality::floor::IntroducedSigsMemo::new(),
    )
}

/// Compute the merged post-state from multiple parent blocks.
pub async fn compute_parents_post_state(
    block_store: &KeyValueBlockStore,
    parents: Vec<BlockMessage>,
    s: &CasperSnapshot,
    runtime_manager: &RuntimeManager,
    // The block's frozen justification snapshot (proposer's justifications at
    // propose, the block's recorded justifications at validate) — NEVER the live
    // DAG view. The finalized floor is derived from this so it is node-identical.
    latest_messages: &BTreeMap<Validator, BlockHash>,
    rejected_deploy_buffer: Option<
        &std::sync::Arc<
            std::sync::Mutex<
                block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer,
            >,
        >,
    >,
    // The caller's per-operation derivation context. When present, the
    // floor (and its post-state) come from it instead of a second
    // derivation, and the settled-sig probes share its memo. `None`
    // derives locally — same inputs, same result.
    floor_ctx: Option<&crate::rust::finality::floor_context::FloorContext>,
    // This node's validator identity for the OWNER-SCOPED buffer populate;
    // `None` buffers nothing.
    local_validator: Option<&Validator>,
    // Added by DR-134 (DR-66): the policy adopted at start. The recompute of a
    // missing mergeable entry of an offered block replays it with this policy.
    adopted: Option<&AdoptedResourcePolicy>,
) -> Result<super::runtime_manager::MergedPreState, CasperError> {
    use super::runtime_manager::MergedPreState;
    let total_started = std::time::Instant::now();

    // No entered span guard here: the function is async (it awaits floor
    // derivation), and an `.entered()` guard is not `Send` across an await.
    // The individual tracing events below carry their own targets.
    tracing::debug!(
        target: "f1r3fly.merge.cpps",
        step = "compute_parents_post_state.ENTER",
        n_parents = parents.len(),
        latest_messages = latest_messages.len(),
        "merge.cpps: enter compute_parents_post_state"
    );
    match parents.len() {
        // For genesis, use empty trie's root hash
        0 => {
            let state = RuntimeManager::empty_state_hash_fixed();
            tracing::debug!(
                target: "f1r3fly.casper.compute_parents_post_state.timing",
                "compute_parents_post_state timing: path=genesis, parents=0, total_ms={}",
                total_started.elapsed().as_millis()
            );
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "compute_parents_post_state.EXIT",
                path = "genesis",
                post_state = %hex::encode(&state[..8.min(state.len())]),
                "merge.cpps: exit compute_parents_post_state"
            );
            Ok(MergedPreState {
                state,
                rejected_user: Vec::new(),
                applied_from_scope: HashSet::new(),
                merge_base: None,
            })
        }

        // One or more parents. The two fast paths (single parent; a parent
        // that DAG-covers every other) may take a parent's post-state
        // verbatim ONLY when that parent's state lineage holds the derived
        // floor — otherwise the block re-bases through the full merge.
        _ => {
            let cache_lookup_started = std::time::Instant::now();
            let parent_hashes: Vec<BlockHash> =
                parents.iter().map(|p| p.block_hash.clone()).collect();
            let mut pre_resolved: Option<(
                BlockHash,
                Blake2b256Hash,
                i64,
                Vec<crate::rust::finality::floor::Floor>,
            )> = None;

            if parents.len() == 1 {
                let parent = &parents[0];
                let resolved =
                    resolve_merge_floor(block_store, s, &parent_hashes, latest_messages, floor_ctx)
                        .await?;
                if parent_state_holds_floor(&s.dag, block_store, parent, &resolved.0, resolved.2)? {
                    let state = proto_util::post_state_hash(parent);
                    tracing::debug!(
                        target: "f1r3fly.casper.compute_parents_post_state.timing",
                        "compute_parents_post_state timing: path=single_parent, parents=1, total_ms={}",
                        total_started.elapsed().as_millis()
                    );
                    tracing::debug!(
                        target: "f1r3fly.merge.cpps",
                        step = "compute_parents_post_state.EXIT",
                        path = "single_parent",
                        post_state = %hex::encode(&state[..8.min(state.len())]),
                        "merge.cpps: exit compute_parents_post_state"
                    );
                    return Ok(MergedPreState {
                        state,
                        rejected_user: Vec::new(),
                        applied_from_scope: HashSet::new(),
                        merge_base: None,
                    });
                }
                tracing::debug!(
                    target: "f1r3fly.merge.cpps",
                    step = "compute_parents_post_state.REBASE",
                    path = "single_parent_rebase",
                    floor = %hex::encode(&resolved.0[..8.min(resolved.0.len())]),
                    floor_block = resolved.2,
                    "merge.cpps: parent lineage does not hold the floor; re-basing"
                );
                pre_resolved = Some(resolved);
            } else {
                // A parent that DAG-covers every other parent already carries their
                // effects in its post-state, deploys included — merging a block with
                // its own ancestors is degenerate (the merger assumes siblings), so
                // the covering parent short-circuits regardless of deploy content —
                // provided its state lineage holds the floor.
                // (Port note: 6981b37a's empty-deploys guard is deliberately NOT
                // taken — it re-exposed ancestor-merges on linear chains here.)
                for candidate in &parents {
                    let mut covers_all = true;
                    for parent in parents
                        .iter()
                        .filter(|p| p.block_hash != candidate.block_hash)
                    {
                        if !s
                            .dag
                            .is_dag_ancestor(&parent.block_hash, &candidate.block_hash)?
                        {
                            covers_all = false;
                            break;
                        }
                    }
                    if covers_all {
                        let resolved = resolve_merge_floor(
                            block_store,
                            s,
                            &parent_hashes,
                            latest_messages,
                            floor_ctx,
                        )
                        .await?;
                        if parent_state_holds_floor(
                            &s.dag,
                            block_store,
                            candidate,
                            &resolved.0,
                            resolved.2,
                        )? {
                            tracing::debug!(
                                target: "f1r3fly.casper.compute_parents_post_state.fast_path",
                                "compute_parents_post_state fast path: descendant parent {} covers all {} parents",
                                PrettyPrinter::build_string_bytes(&candidate.block_hash),
                                parents.len()
                            );
                            let state = proto_util::post_state_hash(candidate);
                            tracing::debug!(
                                target: "f1r3fly.casper.compute_parents_post_state.timing",
                                "compute_parents_post_state timing: path=descendant_fast_path, parents={}, cache_lookup_ms={}, total_ms={}",
                                parents.len(),
                                cache_lookup_started.elapsed().as_millis(),
                                total_started.elapsed().as_millis()
                            );
                            tracing::debug!(
                                target: "f1r3fly.merge.cpps",
                                step = "compute_parents_post_state.EXIT",
                                path = "descendant_fast_path",
                                post_state = %hex::encode(&state[..8.min(state.len())]),
                                "merge.cpps: exit compute_parents_post_state"
                            );
                            // The covering parent is the state parent. Multi-parent
                            // headers cannot derive which parent carried the state,
                            // so the fast path records it — the state-membership
                            // walk continues there instead of guessing.
                            return Ok(MergedPreState {
                                state,
                                rejected_user: Vec::new(),
                                applied_from_scope: HashSet::new(),
                                merge_base: Some(candidate.block_hash.clone()),
                            });
                        }
                        tracing::debug!(
                            target: "f1r3fly.merge.cpps",
                            step = "compute_parents_post_state.REBASE",
                            path = "descendant_rebase",
                            floor = %hex::encode(&resolved.0[..8.min(resolved.0.len())]),
                            floor_block = resolved.2,
                            "merge.cpps: covering parent's lineage does not hold the floor; re-basing"
                        );
                        pre_resolved = Some(resolved);
                        break;
                    }
                }
            }

            let mut parent_hashes_for_key: Vec<BlockHash> =
                parents.iter().map(|p| p.block_hash.clone()).collect();
            parent_hashes_for_key.sort();
            let cache_key = super::runtime_manager::ParentsPostStateCacheKey {
                sorted_parent_hashes: parent_hashes_for_key,
                snapshot_lfb_hash: s.last_finalized_block.clone(),
                // BTreeMap iteration is key-ordered, so this is deterministic.
                sorted_latest_messages: latest_messages
                    .iter()
                    .map(|(v, h)| (v.clone(), h.clone()))
                    .collect(),
                buffer_populated: rejected_deploy_buffer.is_some(),
            };
            if let Some(cached) = runtime_manager.get_cached_parents_post_state(&cache_key) {
                let cache_lookup_elapsed = cache_lookup_started.elapsed();
                metrics::histogram!(PARENTS_POST_STATE_CACHE_LOOKUP_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "result" => "hit")
                    .record(cache_lookup_elapsed.as_secs_f64());
                tracing::debug!(
                    target: "f1r3fly.casper.compute_parents_post_state.cache",
                    "compute_parents_post_state cache hit: parents={}, rejected_deploys={}",
                    cache_key.sorted_parent_hashes.len(),
                    cached.rejected_user.len()
                );
                tracing::debug!(
                    target: "f1r3fly.casper.compute_parents_post_state.timing",
                    "compute_parents_post_state timing: path=cache_hit, parents={}, cache_lookup_ms={}, total_ms={}",
                    cache_key.sorted_parent_hashes.len(),
                    cache_lookup_elapsed.as_millis(),
                    total_started.elapsed().as_millis()
                );
                tracing::debug!(
                    target: "f1r3fly.merge.cpps",
                    step = "compute_parents_post_state.CACHE_SKIP",
                    path = "cache_hit",
                    post_state = %hex::encode(&cached.state[..8.min(cached.state.len())]),
                    n_rejected = cached.rejected_user.len(),
                    // The FLOOR line carries this on a miss; without it here the
                    // block's state parent goes unrecorded.
                    base = cached.merge_base.as_ref().map(|hash| hex::encode(&hash[..8.min(hash.len())])),
                    n_applied = cached.applied_from_scope.len(),
                    applied = %named_sigs(&cached.applied_from_scope),
                    "merge.cpps: cache hit, merge skipped"
                );
                return Ok(cached);
            }
            let cache_lookup_elapsed = cache_lookup_started.elapsed();
            let cache_lookup_ms = cache_lookup_elapsed.as_millis();
            metrics::histogram!(PARENTS_POST_STATE_CACHE_LOOKUP_TIME_METRIC, "source" => CASPER_METRICS_SOURCE, "result" => "miss")
                .record(cache_lookup_elapsed.as_secs_f64());

            // Function to get or compute BlockIndex for each parent block hash
            let block_index_f = |v: &BlockHash| -> Result<BlockIndex, CasperError> {
                if let Some(cached) = runtime_manager.cached_block_index(v) {
                    return Ok(cached);
                }
                let b = block_store.get_unsafe(v);
                let mergeable_chs = runtime_manager.load_mergeable_channels(
                    &b.body.state.post_state_hash,
                    b.sender.clone(),
                    b.seq_num,
                )?;
                runtime_manager.get_or_compute_block_index(
                    &b.block_hash,
                    b.body.state.block_number,
                    &b.body.deploys,
                    &b.body.system_deploys,
                    &Blake2b256Hash::from_bytes_prost(&b.body.state.pre_state_hash),
                    &Blake2b256Hash::from_bytes_prost(&b.body.state.post_state_hash),
                    &mergeable_chs,
                )
            };

            // Compute scope: the band not already represented by the merge
            // base's committed state.
            //
            // The floor is derived BEFORE the scope is collected because the
            // base depends on it — the base is the main parent only while that
            // parent's state holds the floor's settled content. Once the base
            // is fixed, the ancestor walk drops exactly the blocks it already
            // carries. A block at or below the base's height can still be a
            // direct parent off its ancestry, and its effects are not in the
            // base's post-state.
            let max_parent_block_number = parents
                .iter()
                .map(|p| p.body.state.block_number)
                .max()
                .unwrap_or(0);

            // Node-deterministic finalized floor, derived from the block's frozen
            // justification snapshot (already resolved when a fast-path guard
            // refused). The floor is no longer the base — it is the finality
            // clock: it keys the validity window, supplies the bonds committee,
            // bounds the base's lineage walk, and is the base of last resort
            // when the main parent's state does not hold its settled content.
            let floor_derive_started = std::time::Instant::now();
            let (floor_hash, floor_state, floor_block_number, settled_floors) = match pre_resolved {
                Some(resolved) => resolved,
                None => {
                    resolve_merge_floor(block_store, s, &parent_hashes, latest_messages, floor_ctx)
                        .await?
                }
            };
            let floor_derive_elapsed = floor_derive_started.elapsed();
            let floor_derive_ms = floor_derive_elapsed.as_millis();
            metrics::histogram!(PARENTS_POST_STATE_FLOOR_DERIVE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(floor_derive_elapsed.as_secs_f64());

            // Δ is a pure function of the block's parents and frozen
            // justifications, so every honest node computes the same value and
            // the refusal cannot fork. It is checked before the scope walk,
            // which over a stalled floor is the expensive part of a merge.
            let floor_distance = max_parent_block_number - floor_block_number;
            metrics::histogram!(
                crate::rust::metrics_constants::FLOOR_DISTANCE_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
            )
            .record(floor_distance as f64);
            if merge_scope_backstop_exceeded(floor_distance) {
                metrics::counter!(
                    crate::rust::metrics_constants::MERGE_SCOPE_BACKSTOP_ERROR_METRIC,
                    "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
                )
                .increment(1);
                tracing::warn!(
                    target: "f1r3fly.casper.compute_parents_post_state.backstop",
                    floor_distance,
                    max_floor_distance = MAX_FLOOR_DISTANCE_BLOCKS,
                    floor = %hex::encode(&floor_hash[..8.min(floor_hash.len())]),
                    floor_block = floor_block_number,
                    n_parents = parents.len(),
                    "compute_parents_post_state backstop: floor distance exceeds cap; refusing the merge"
                );
                return Err(CasperError::FloorDistanceExceeded {
                    distance: floor_distance,
                    cap: MAX_FLOOR_DISTANCE_BLOCKS,
                    floor_block: floor_block_number,
                    parents: parents.len(),
                });
            }

            // The merge base is the MAIN PARENT, not the floor. A block extends
            // its main parent on the spine, so building its state from anywhere
            // else is what lets the two come apart: the spine says the parent's
            // content is there and the state says it is gone. Basing on the
            // parent makes `state(B) >= state(parents[0])` hold by construction
            // rather than by preference, and bounds the merge to the branches
            // that actually diverged instead of replaying everything since
            // finality.
            //
            // The floor is still derived — it is the finality clock, the bonds
            // committee, and the validity-window key — it is just no longer the
            // base.
            let main_parent_hash = parent_hashes[0].clone();
            let main_parent_block = block_store.get(&main_parent_hash)?.ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "main parent {} not in block store (DAG/store desync)",
                    hex::encode(&main_parent_hash[..8.min(main_parent_hash.len())])
                ))
            })?;
            let base_block_number = main_parent_block.body.state.block_number;

            // Basing on the main parent inherits whatever the parent's state
            // holds — including what it does NOT hold. A merge may legally
            // reject a chain that is not yet settled in its own view; once that
            // chain settles, a descendant basing on it would carry the omission
            // forever, because the parent's own ancestry is out of scope.
            //
            // So the scope anchors at the main parent only while the parent's
            // state actually contains the floor's settled content. When it does
            // not, the anchor drops to the floor and the settled-sig dedup
            // re-collects exactly what the base is missing — the repair the old
            // floor-wide rebase performed on every merge, now paid for only
            // when it is needed.
            let base_holds_floor_started = std::time::Instant::now();
            let mut containment_memo = crate::rust::finality::floor::IntroducedSigsMemo::new();
            let base_holds_floor = in_blocking(|| {
                crate::rust::finality::floor::state_contains(
                    &s.dag,
                    block_store,
                    &crate::rust::finality::floor::Floor {
                        hash: main_parent_hash.clone(),
                        block_number: base_block_number,
                    },
                    &crate::rust::finality::floor::Floor {
                        hash: floor_hash.clone(),
                        block_number: floor_block_number,
                    },
                    &mut containment_memo,
                )
            })?;
            metrics::histogram!(PARENTS_POST_STATE_BASE_HOLDS_FLOOR_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(base_holds_floor_started.elapsed().as_secs_f64());
            // The BASE moves with the anchor, not just the scope. Widening the
            // scope alone is not enough: the base's own content cannot be
            // adjudicated away, so a settled chain re-collected into scope would
            // still lose to the very parent that wrongly dropped it. Settled
            // content has to outrank the base, and the only way for that to hold
            // is for the base not to be that parent.
            let (scope_anchor_hash, scope_anchor_number) = if base_holds_floor {
                (main_parent_hash.clone(), base_block_number)
            } else {
                tracing::debug!(
                    target: "f1r3fly.merge.cpps",
                    step = "compute_parents_post_state.BASE_FALLS_BACK_TO_FLOOR",
                    main_parent = %hex::encode(&main_parent_hash[..8.min(main_parent_hash.len())]),
                    floor = %hex::encode(&floor_hash[..8.min(floor_hash.len())]),
                    "main parent's state lacks settled content; basing on the floor instead"
                );
                (floor_hash.clone(), floor_block_number)
            };
            // The base's own work since the parents diverged: blocks on its
            // main-parent chain that at least one other parent has not seen.
            // Bounded BELOW by the floor — anything at or under it is in every
            // base by definition, so it can never be the base's distinct
            // contribution. Without that bound a genesis co-parent (one bonded
            // validator that has not spoken) makes "seen by every other parent"
            // unsatisfiable and the walk runs to genesis.
            let base_lineage_walk_started = std::time::Instant::now();
            let base_lineage_blocks =
                in_blocking(|| -> Result<HashSet<BlockHash>, CasperError> {
                    let mut base_lineage_blocks: HashSet<BlockHash> = HashSet::new();
                    let mut cursor = Some(scope_anchor_hash.clone());
                    while let Some(hash) = cursor {
                        let number = s
                            .dag
                            .block_number_unsafe(&hash)
                            .map_err(CasperError::from)?;
                        if number <= floor_block_number {
                            break;
                        }
                        let mut seen_by_every_other_parent = true;
                        for other in parent_hashes.iter().skip(1) {
                            if !s.dag.is_dag_ancestor(&hash, other)? {
                                seen_by_every_other_parent = false;
                                break;
                            }
                        }
                        if seen_by_every_other_parent {
                            break;
                        }
                        base_lineage_blocks.insert(hash.clone());
                        cursor = s.dag.main_parent(&hash)?;
                    }
                    Ok(base_lineage_blocks)
                })?;
            metrics::histogram!(PARENTS_POST_STATE_BASE_LINEAGE_WALK_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(base_lineage_walk_started.elapsed().as_secs_f64());

            let anchor_block = block_store.get(&scope_anchor_hash)?.ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "merge base {} not in block store (DAG/store desync)",
                    hex::encode(&scope_anchor_hash[..8.min(scope_anchor_hash.len())])
                ))
            })?;
            let base_state =
                Blake2b256Hash::from_bytes_prost(&anchor_block.body.state.post_state_hash);

            // Get all ancestors of all parents (including the parents themselves)
            // Use bounded traversal that stops once the floor's represented past is reached.
            let collect_ancestors_started = std::time::Instant::now();
            let visible_ancestor_sets_with_parents =
                in_blocking(|| -> Result<Vec<HashSet<BlockHash>>, CasperError> {
                    let mut visible_ancestor_sets_with_parents: Vec<HashSet<BlockHash>> =
                        Vec::new();
                    for parent_hash in &parent_hashes {
                        let visible_ancestors =
                            s.dag.try_with_ancestors(parent_hash.clone(), |bh| {
                                block_in_base_merge_scope(
                                    &s.dag,
                                    bh,
                                    &scope_anchor_hash,
                                    scope_anchor_number,
                                )
                            })?;
                        let mut visible_ancestors_with_parent = visible_ancestors;
                        visible_ancestors_with_parent.insert(parent_hash.clone());
                        visible_ancestor_sets_with_parents.push(visible_ancestors_with_parent);
                    }
                    Ok(visible_ancestor_sets_with_parents)
                })?;
            let collect_ancestors_ms = collect_ancestors_started.elapsed().as_millis();

            // Flatten all ancestor sets to get visible blocks
            let flatten_visible_started = std::time::Instant::now();
            let mut visible_blocks: HashSet<BlockHash> = visible_ancestor_sets_with_parents
                .iter()
                .flat_map(|s| s.iter().cloned())
                .collect();
            let flatten_visible_ms = flatten_visible_started.elapsed().as_millis();

            // Scope visible_blocks to blocks not represented by the floor.
            let pre_filter_count = visible_blocks.len();
            let pre_filter_blocks: Option<Vec<BlockHash>> = if tracing::enabled!(target: "f1r3fly.merge.cpps", tracing::Level::DEBUG)
            {
                Some(visible_blocks.iter().cloned().collect())
            } else {
                None
            };
            visible_blocks = in_blocking(|| -> Result<HashSet<BlockHash>, CasperError> {
                let mut scoped_visible_blocks = HashSet::new();
                for hash in visible_blocks {
                    if block_in_base_merge_scope(
                        &s.dag,
                        &hash,
                        &scope_anchor_hash,
                        scope_anchor_number,
                    )? {
                        scoped_visible_blocks.insert(hash);
                    }
                }
                Ok(scoped_visible_blocks)
            })?;
            metrics::histogram!(PARENTS_POST_STATE_COLLECT_ANCESTORS_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(collect_ancestors_started.elapsed().as_secs_f64());
            if tracing::enabled!(target: "f1r3fly.merge.cpps", tracing::Level::DEBUG) {
                let dropped: Vec<String> = match &pre_filter_blocks {
                    Some(pre) => pre
                        .iter()
                        .filter(|bh| !visible_blocks.contains(*bh))
                        .map(|bh| hex::encode(&bh[..8.min(bh.len())]))
                        .collect(),
                    None => Vec::new(),
                };
                tracing::debug!(
                    target: "f1r3fly.merge.cpps",
                    step = "compute_parents_post_state.FLOOR",
                    floor = %hex::encode(&floor_hash[..8.min(floor_hash.len())]),
                    floor_block = floor_block_number,
                    floor_state = %hex::encode(&floor_state.bytes()[..8]),
                    base = %hex::encode(&scope_anchor_hash[..8.min(scope_anchor_hash.len())]),
                    base_block = scope_anchor_number,
                    base_state = %hex::encode(&base_state.bytes()[..8]),
                    scope_before = pre_filter_count,
                    scope_after = visible_blocks.len(),
                    n_dropped = dropped.len(),
                    dropped = ?dropped,
                    n_parents = parents.len(),
                    "merge.cpps: floor derived; base=anchor.post_state; scope filtered to the band above the base"
                );
            }
            tracing::debug!(target: "f1r3fly.casper.compute_parents_post_state", floor = %hex::encode(&floor_hash[..8.min(floor_hash.len())]), floor_block = floor_block_number, base = %hex::encode(&scope_anchor_hash[..8.min(scope_anchor_hash.len())]), base_state = %hex::encode(&base_state.bytes()[..8]), scope_blocks = visible_blocks.len(), n_parents = parents.len(), "merge.compute_parents_post_state: floor+base+scope computed");
            if visible_blocks.len() < pre_filter_count {
                tracing::debug!(
                    target: "f1r3fly.casper.compute_parents_post_state",
                    "floor-scoped merge: reduced visible_blocks from {} to {} (floor at block #{})",
                    pre_filter_count,
                    visible_blocks.len(),
                    floor_block_number,
                );
            }

            if tracing::enabled!(tracing::Level::DEBUG) {
                let parent_hash_str: Vec<String> = parent_hashes
                    .iter()
                    .map(|h| hex::encode(&h[..std::cmp::min(10, h.len())]))
                    .collect();
                tracing::debug!(
                    "computeParentsPostState: parents=[{}], floor={} (block {}), visibleBlocks={}",
                    parent_hash_str.join(", "),
                    hex::encode(&floor_hash[..std::cmp::min(10, floor_hash.len())]),
                    floor_block_number,
                    visible_blocks.len()
                );
            }

            let visible_blocks_len = visible_blocks.len();
            metrics::histogram!(
                crate::rust::metrics_constants::MERGE_SCOPE_SIZE_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
            )
            .record(visible_blocks_len as f64);
            if visible_blocks_len > MAX_PARENT_MERGE_SCOPE_BLOCKS {
                // The scope size is NOT node-deterministic (branch width differs
                // across each node's view), so it must NEVER gate admission — a
                // reject that differs across nodes would fork. Log as an anomaly
                // only; the deterministic floor-distance backstop above is what
                // gates admission.
                tracing::warn!(
                    target: "f1r3fly.casper.compute_parents_post_state",
                    visible_blocks = visible_blocks_len,
                    floor_distance,
                    max_scope = MAX_PARENT_MERGE_SCOPE_BLOCKS,
                    "merge scope unusually large; NOT rejecting (scope size is not node-deterministic) — watch floor distance"
                );
            }

            // Every scope block's mergeable entry must be loadable before the
            // merge builds indices; recompute any this node never replayed
            // (otherwise a missing entry makes the merge fail node-locally → fork).
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "compute_parents_post_state.ENSURE_MERGEABLE_PRE",
                scope_blocks = visible_blocks_len,
                "merge.cpps: ensure_scope_mergeable_present begin"
            );
            // The base's own lineage blocks are indexed too — the merge builds
            // their combined event log to see what the base already holds — but
            // they are not in `visible_blocks`, so they need the same guarantee.
            let mergeable_required: HashSet<BlockHash> = visible_blocks
                .iter()
                .chain(base_lineage_blocks.iter())
                .cloned()
                .collect();
            let ensure_mergeable_started = std::time::Instant::now();
            // Changed by DR-134 (DR-66): the recompute passes the adopted policy.
            // ensure_scope_mergeable_present(
            //     block_store,
            //     runtime_manager,
            //     &s.dag,
            //     &mergeable_required,
            // )
            // .await?;
            // Changed by the dev merge of 2026-11-18 (DR-138): dev's recompute takes
            // no DAG.
            // ensure_scope_mergeable_present(
            //     block_store,
            //     runtime_manager,
            //     &s.dag,
            //     &mergeable_required,
            //     adopted,
            // )
            // .await?;
            ensure_scope_mergeable_present(
                block_store,
                runtime_manager,
                &mergeable_required,
                adopted,
            )
            .await?;
            metrics::histogram!(PARENTS_POST_STATE_ENSURE_MERGEABLE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(ensure_mergeable_started.elapsed().as_secs_f64());
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "compute_parents_post_state.ENSURE_MERGEABLE_POST",
                scope_blocks = visible_blocks_len,
                "merge.cpps: ensure_scope_mergeable_present done"
            );

            // Use DagMerger to merge parent states with scope
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "compute_parents_post_state.MERGE_PRE",
                floor = %hex::encode(&floor_hash[..8.min(floor_hash.len())]),
                base = %hex::encode(&scope_anchor_hash[..8.min(scope_anchor_hash.len())]),
                base_state = %hex::encode(&base_state.bytes()[..8.min(base_state.bytes().len())]),
                scope_blocks = visible_blocks_len,
                "merge.cpps: dag_merger::merge begin"
            );
            // Settled-sig probe for the merge dedup: a sig whose effect is
            // already in the base's committed state has no legitimate scope
            // copy — every one is a stale duplicate no rejection record
            // covers. Memoization lives inside the merge (one probe per
            // unique sig per merge call). The walk bound is the validity
            // window's floor edge: a scope-live sig's window was open at
            // its execution, so nothing deeper can hold its effect.
            let settled_walk_bound =
                floor_block_number - s.on_chain_state.shard_conf.deploy_lifespan;
            // The base is the main parent, so "already settled in the base"
            // asks about the MAIN PARENT's state. This is what drops scope
            // copies of content the parent merged in from elsewhere: those
            // blocks are not on its ancestry, so the scope filter keeps them,
            // but their effects are already in the base and re-applying would
            // double them. The floor context's memo is keyed on the floor and
            // cannot answer this question.
            // The probe closures run per unique sig from inside the merge, so
            // the counter handles are registered once here; only the plain
            // increments run on the hot path.
            //
            // Batched settled-sig index (CLAIM-FINALITY-001, C2): the run
            // 33099406770 telemetry put these probes at 92% of merge_call —
            // ~30 per-sig lineage walks per merge, each loading full block
            // bodies. Each closure now builds its applied-sig set with ONE
            // walk on the first probe (`settled_sigs_of_lineage`, backed by
            // the block-facts cache) and answers every probe by
            // membership. Built lazily so a merge that never probes never
            // walks; RefCell suffices because the merge is synchronous on
            // this thread. The FIRST probe's wrapper-counter sample folds
            // the index build in; the build histograms isolate it, so the
            // spike stays attributable when reading the telemetry.
            let settled_probe_calls = metrics::counter!(PARENTS_POST_STATE_SETTLED_PROBE_CALLS_METRIC, "source" => CASPER_METRICS_SOURCE);
            let settled_probe_time_ns = metrics::counter!(PARENTS_POST_STATE_SETTLED_PROBE_TIME_NS_METRIC, "source" => CASPER_METRICS_SOURCE);
            let base_settled_sigs: std::cell::RefCell<Option<HashSet<Bytes>>> =
                std::cell::RefCell::new(None);
            let sig_settled_in_base = |sig: &Bytes| -> Result<bool, CasperError> {
                let probe_started = std::time::Instant::now();
                let result = (|| {
                    let mut cell = base_settled_sigs.borrow_mut();
                    if cell.is_none() {
                        let build_started = std::time::Instant::now();
                        let (sigs, walked) =
                            crate::rust::finality::deploy_lifecycle::settled_sigs_of_lineage(
                                block_store,
                                &main_parent_hash,
                                settled_walk_bound,
                            )?;
                        metrics::histogram!(PARENTS_POST_STATE_SETTLED_INDEX_BUILD_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                            .record(build_started.elapsed().as_secs_f64());
                        metrics::histogram!(PARENTS_POST_STATE_SETTLED_INDEX_BLOCKS_METRIC, "source" => CASPER_METRICS_SOURCE)
                            .record(walked as f64);
                        *cell = Some(sigs);
                    }
                    Ok(cell.as_ref().expect("just built").contains(sig))
                })();
                settled_probe_calls.increment(1);
                settled_probe_time_ns.increment(probe_started.elapsed().as_nanos() as u64);
                result
            };
            // Prior-rejection counts (issue #294): kept records from every
            // block this merge can see. The base's main-chain ancestry down
            // to the window edge is load-bearing — the retry gate settles a
            // rejection below the floor before the retry runs, so the record
            // that must raise the retry's priority is no longer in the scope.
            // The walk bound is the same window edge the settled-sig probe
            // uses: records for window-closed deploys cannot matter.
            //
            // The counts are consensus input: they shape the rejection set
            // peers check with `InvalidRejectedDeploy`. A block this node
            // does not hold is therefore `BlockNotHeld` (deferral), never a
            // silently shorter walk or an empty record list — two nodes with
            // different block availability must not derive different counts
            // from the same parents. The walk reads DAG metadata only; block
            // bodies load once, inside `records_of`.
            let prior_rejection_started = std::time::Instant::now();
            let prior_rejection_counts = in_blocking(|| {
                let mut count_visible: HashSet<BlockHash> = visible_blocks
                    .iter()
                    .chain(base_lineage_blocks.iter())
                    .cloned()
                    .collect();
                let mut cursor = Some(scope_anchor_hash.clone());
                while let Some(hash) = cursor {
                    // Metadata absent for a block on the main-parent chain is
                    // a held-set gap, not the window edge: defer, never walk a
                    // shorter lineage. `main_parent` is `None` only for a block
                    // whose metadata is present and records no parent (genesis).
                    let number = s.dag.block_number(&hash)?.ok_or_else(|| {
                        CasperError::BlockNotHeld(
                            hash.clone(),
                            MissingBlockContext::new("rejected-slash lineage walk"),
                        )
                    })?;
                    if number < settled_walk_bound {
                        break;
                    }
                    cursor = s.dag.main_parent(&hash)?;
                    count_visible.insert(hash);
                }
                dag_merger::scope_prior_rejection_counts(count_visible, |hash: &BlockHash| {
                    block_facts(block_store, hash, "prior-rejection records read")
                        .map(|facts| facts.rejected.as_ref().clone())
                })
            })?;
            let prior_rejection_elapsed = prior_rejection_started.elapsed();
            let prior_rejection_counts_ms = prior_rejection_elapsed.as_millis();
            metrics::histogram!(PARENTS_POST_STATE_PRIOR_REJECTION_COUNTS_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(prior_rejection_elapsed.as_secs_f64());
            // Settled-floor probe for the merge's settled-content protection
            // (#341): the same settled definition as the post-merge
            // `assert_no_settled_rejection` tripwire, evaluated BEFORE
            // adjudication so a settled chain is protected rather than
            // rejected-then-tripped. Derived from the block's frozen
            // justification snapshot (the settled floors), so replay
            // answers identically.
            // Batched like the base probe, but with the reference loop's
            // PER-FLOOR short-circuit preserved: `FloorSettledProbe` builds
            // each floor's applied-sig set lazily the first time the
            // in-order scan reaches it, so a floor after the answering one
            // is never read and its unavailability cannot poison the probe.
            // RefCell suffices for the same reason as the base probe: the
            // merge invokes the closures synchronously on this thread (the
            // `&dyn Fn` params of `dag_merger::merge` are not Send/Sync,
            // and no await point exists between here and the merge call).
            let floor_probe: std::cell::RefCell<
                crate::rust::finality::deploy_lifecycle::FloorSettledProbe,
            > = std::cell::RefCell::new(
                crate::rust::finality::deploy_lifecycle::FloorSettledProbe::new(
                    settled_floors
                        .iter()
                        .map(|floor| {
                            (
                                floor.hash.clone(),
                                floor
                                    .block_number
                                    .saturating_sub(s.on_chain_state.shard_conf.deploy_lifespan),
                            )
                        })
                        .collect(),
                ),
            );
            let sig_settled_in_floor = |sig: &Bytes| -> Result<bool, CasperError> {
                let probe_started = std::time::Instant::now();
                let mut probe = floor_probe.borrow_mut();
                let walked_before = probe.total_walked;
                let result = probe.settled(block_store, sig);
                let walked_now = probe.total_walked;
                if walked_now > walked_before {
                    // This probe extended the lazy floor index; attribute
                    // the growth so first-probe spikes stay explainable.
                    metrics::histogram!(PARENTS_POST_STATE_SETTLED_FLOOR_INDEX_BUILD_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                        .record(probe_started.elapsed().as_secs_f64());
                    metrics::histogram!(PARENTS_POST_STATE_SETTLED_FLOOR_INDEX_BLOCKS_METRIC, "source" => CASPER_METRICS_SOURCE)
                        .record((walked_now - walked_before) as f64);
                }
                settled_probe_calls.increment(1);
                settled_probe_time_ns.increment(probe_started.elapsed().as_nanos() as u64);
                result
            };
            // Added by DR-120 (gap G9): a conflict-free v6 scope composes without merge analysis.
            let merge_rule = v6_merge::rule_for(&parents, &visible_blocks, block_store)?;
            if let MergeRule::OfferedV6 = merge_rule {
                if let Some(composed) = try_compose(&FastPathInputs {
                    dag: &s.dag,
                    block_store,
                    history_repository: &runtime_manager.history_repo,
                    base: &scope_anchor_hash,
                    base_post_state: &base_state,
                    base_holds_floor,
                    scope: &visible_blocks,
                    base_lineage_blocks: &base_lineage_blocks,
                    floor_block_number,
                    deploy_lifespan: s.on_chain_state.shard_conf.deploy_lifespan,
                    index: &|hash| Ok(block_index_f(hash)?.deploy_chains),
                    prior_rejection_counts: &prior_rejection_counts,
                })? {
                    let merged = composed.into_merged_pre_state(scope_anchor_hash.clone());
                    runtime_manager.put_cached_parents_post_state(cache_key, merged.clone());
                    return Ok(merged);
                }
            }
            // Added by the dev merge of 2026-11-18 (DR-138, P-SEED): the seeds of the
            // scope deploys, for dev's one-deploy-per-seed rule in the merge.
            let name_seeds = in_blocking(|| {
                merge_name_seeds(
                    &s.dag,
                    block_store,
                    &visible_blocks,
                    &main_parent_hash,
                    &sig_settled_in_base,
                )
            })?;
            let merge_started = std::time::Instant::now();
            // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): dev runs the
            // merge off the async workers and passes the name seeds.
            // let merger_result = dag_merger::merge_with_rule(
            //     merge_rule,
            //     &s.dag,
            //     &scope_anchor_hash,
            //     &base_state,
            //     |hash: &BlockHash| -> Result<Vec<DeployChainIndex>, CasperError> {
            //         let block_index = block_index_f(hash)?;
            //         Ok(block_index.deploy_chains)
            //     },
            //     &runtime_manager.history_repo,
            //     dag_merger::cost_optimal_rejection_alg(),
            //     Some(visible_blocks.clone()),
            //     floor_block_number,
            //     s.on_chain_state.shard_conf.deploy_lifespan,
            //     &sig_settled_in_base,
            //     &sig_settled_in_floor,
            //     &base_lineage_blocks,
            //     &prior_rejection_counts,
            // )?;
            let merger_result = in_blocking(|| {
                dag_merger::merge_with_rule(
                    merge_rule,
                    &s.dag,
                    &scope_anchor_hash,
                    &base_state,
                    |hash: &BlockHash| -> Result<Vec<DeployChainIndex>, CasperError> {
                        let block_index = block_index_f(hash)?;
                        Ok(block_index.deploy_chains)
                    },
                    &runtime_manager.history_repo,
                    dag_merger::cost_optimal_rejection_alg(),
                    Some(visible_blocks.clone()),
                    floor_block_number,
                    s.on_chain_state.shard_conf.deploy_lifespan,
                    &sig_settled_in_base,
                    &sig_settled_in_floor,
                    &base_lineage_blocks,
                    &prior_rejection_counts,
                    &name_seeds,
                )
            })?;
            let merge_elapsed = merge_started.elapsed();
            let merge_ms = merge_elapsed.as_millis();
            metrics::histogram!(PARENTS_POST_STATE_MERGE_CALL_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(merge_elapsed.as_secs_f64());
            let post_merge_started = std::time::Instant::now();

            let (state, mut rejected_user_records, applied_user_sigs) = merger_result;
            // The tripwire runs on the PRE-suppression records: suppression
            // drops a record whose identical copy is visible elsewhere in
            // scope, but the drop it testifies to still happened in THIS
            // merge — a settled chain kept out must trip regardless of
            // whether its record is re-emitted.
            let suppressed = in_blocking(|| -> Result<usize, CasperError> {
                assert_no_settled_rejection(
                    block_store,
                    &settled_floors,
                    &rejected_user_records,
                    s.on_chain_state.shard_conf.deploy_lifespan,
                )?;
                suppress_already_recorded_rejections(
                    block_store,
                    &visible_blocks,
                    &mut rejected_user_records,
                )
            })?;
            if suppressed > 0 {
                tracing::debug!(
                    target: "f1r3fly.casper.recovery",
                    "compute_parents_post_state: suppressed {} already-recorded rejection(s)",
                    suppressed
                );
            }
            for record in &rejected_user_records {
                tracing::info!(
                    target: "f1r3fly.casper.deploy_lifecycle",
                    event = "merge_rejected",
                    deploy_sig = %hex::encode(&record.sig),
                    carrier = %hex::encode(&record.carrier),
                    duplicate = record.duplicate,
                    floor_block = floor_block_number,
                    "deploy lifecycle"
                );
            }
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "compute_parents_post_state.MERGE_POST",
                new_state = %hex::encode(&state.bytes()[..8.min(state.bytes().len())]),
                n_rejected_user = rejected_user_records.len(),
                merge_ms,
                "merge.cpps: dag_merger::merge returned"
            );
            tracing::debug!(target: "f1r3fly.casper.compute_parents_post_state", merged_state = %hex::encode(&state.bytes()[..8.min(state.bytes().len())]), n_rejected_user = rejected_user_records.len(), merge_ms, "merge.compute_parents_post_state: DagMerger produced merged state");

            // Populate the rejected-deploy buffer from the records' (sig,
            // carrier) naming. Looking up the `Signed<DeployData>` from the
            // carrier block lets the block creator re-propose these deploys
            // in a subsequent block. Fetching each carrier at most once
            // keeps the cost proportional to the number of distinct
            // carriers. Duplicate-flagged records buffer nothing: their
            // copy's effect already stands, so a re-proposal could only be
            // executed onto a state that carries it.
            if let Some(buffer) = rejected_deploy_buffer {
                if !rejected_user_records.is_empty() {
                    // Bounded to the deploy-lifespan window below the floor:
                    // a win deeper than that belongs to a deploy whose
                    // validity window is closed at this floor, and the
                    // buffer retain drops window-closed deploys regardless —
                    // so the unbounded walk to genesis bought nothing.
                    let floor_won = canonical_won_sigs(
                        block_store,
                        std::slice::from_ref(&floor_hash),
                        floor_block_number - s.on_chain_state.shard_conf.deploy_lifespan,
                    )?;
                    let mut by_block: HashMap<BlockHash, Vec<Bytes>> = HashMap::new();
                    for record in &rejected_user_records {
                        let (sig, src_block) = (&record.sig, &record.carrier);
                        if record.duplicate {
                            tracing::info!(
                                target: "f1r3fly.casper.deploy_lifecycle",
                                event = "buffer_suppressed",
                                deploy_sig = %hex::encode(sig),
                                carrier = %hex::encode(src_block),
                                reason = "duplicate_rejection",
                                floor_block = floor_block_number,
                                "deploy lifecycle"
                            );
                            continue;
                        }
                        // Changed by the dev merge of 2026-11-18 (DR-138, c72818024): a copy of
                        // the identity in another visible block no longer suppresses the
                        // custody of the owner. The record is not flagged duplicate, so no
                        // copy took effect in this merge or in its base: a visible copy is
                        // one that the freshness dedup of the merge dropped. Read as a win,
                        // it stranded the deploy, because the owner did not buffer it and no
                        // lane takes an in-scope identity that no buffer holds. The retry
                        // gate, the purge of floor-settled work and the double-apply guard
                        // keep the retry exactly once. `dev` made this change in c72818024,
                        // and its merges of 2026-08-19 and 2026-08-20 lost it.
                        // if floor_won.contains(sig)
                        //     || rejected_sig_has_visible_non_source_win(
                        //         block_store,
                        //         &visible_blocks,
                        //         sig,
                        //         src_block,
                        //     )?
                        // {
                        if floor_won.contains(sig) {
                            tracing::info!(
                                target: "f1r3fly.casper.deploy_lifecycle",
                                event = "buffer_suppressed",
                                deploy_sig = %hex::encode(sig),
                                carrier = %hex::encode(src_block),
                                reason = "floor_win",
                                floor_block = floor_block_number,
                                "deploy lifecycle"
                            );
                            continue;
                        }
                        by_block
                            .entry(src_block.clone())
                            .or_default()
                            .push(sig.clone());
                    }
                    let mut deploys_to_buffer: Vec<Signed<DeployData>> = Vec::new();
                    // Added by DR-116 (gap G6): rejected offered envelopes, and the
                    // failed offered deploys whose recovery custody ends.
                    let mut envelopes_to_buffer: Vec<DeployEnvelope> = Vec::new();
                    let mut custody_ended: Vec<DeployIdV6> = Vec::new();
                    for (src_block, sigs) in by_block {
                        let sig_set: HashSet<Bytes> = sigs.into_iter().collect();
                        match block_store.get(&src_block) {
                            Ok(Some(block)) => {
                                // Owner-only recovery custody: the buffer
                                // belongs to the validator that sent the
                                // rejected copy's carrier — the deploy's
                                // single holder, matching the one-validator
                                // deploy model. Everyone else drops the pair
                                // (the deploy body stays on-chain in the
                                // carrier; nothing is lost), which
                                // structurally eliminates same-sig retry
                                // fan-out. `None` (observers, exploratory
                                // contexts) buffers nothing.
                                let owned = local_validator.is_some_and(|me| block.sender == *me);
                                if !owned {
                                    tracing::debug!(
                                        target: "f1r3fly.casper.recovery",
                                        "RejectedDeployBuffer populate: not the owner of carrier {}; dropping {} pair(s)",
                                        PrettyPrinter::build_string_bytes(&src_block),
                                        sig_set.len()
                                    );
                                    continue;
                                }
                                for pd in &block.body.deploys {
                                    let id = Bytes::copy_from_slice(pd.identity_bytes());
                                    if sig_set.contains(&id) {
                                        tracing::info!(
                                            target: "f1r3fly.casper.deploy_lifecycle",
                                            event = "buffer_candidate",
                                            deploy_sig = %hex::encode(pd.identity_bytes()),
                                            carrier = %hex::encode(&src_block),
                                            carrier_block = block.body.state.block_number,
                                            valid_after_block = pd.valid_after_block_number(),
                                            floor_block = floor_block_number,
                                            "deploy lifecycle"
                                        );
                                        // Changed by DR-116 (gap G6): the buffer carries a
                                        // rejected offered envelope in its own table.
                                        // let legacy = pd.as_legacy().ok_or_else(|| {
                                        //     CasperError::RuntimeError(
                                        //         "offered-funded recovery requires an envelope buffer"
                                        //             .to_string(),
                                        //     )
                                        // })?;
                                        // deploys_to_buffer.push(legacy.deploy.clone());
                                        match pd {
                                            ProcessedUserDeploy::Legacy(legacy) => {
                                                deploys_to_buffer.push(legacy.deploy.clone());
                                            }
                                            // A failed deploy is final in Casper: the dev
                                            // merge index never held one, so recovery never
                                            // retried one. A failed offered deploy that a
                                            // merge rejects therefore ends its recovery
                                            // custody (user decision, DR-116).
                                            ProcessedUserDeploy::Offered(offered)
                                                if offered.is_failed() =>
                                            {
                                                tracing::info!(
                                                    target: "f1r3fly.casper.deploy_lifecycle",
                                                    event = "buffer_suppressed",
                                                    deploy_sig = %hex::encode(pd.identity_bytes()),
                                                    carrier = %hex::encode(&src_block),
                                                    reason = "failed_offered_settlement",
                                                    floor_block = floor_block_number,
                                                    "deploy lifecycle"
                                                );
                                                if let DeployLookupId::V6(deploy_id) =
                                                    offered.envelope().identity()
                                                {
                                                    custody_ended.push(*deploy_id);
                                                }
                                            }
                                            ProcessedUserDeploy::Offered(offered) => {
                                                envelopes_to_buffer
                                                    .push(offered.envelope().clone());
                                            }
                                        }
                                    }
                                }
                            }
                            Ok(None) => {
                                tracing::warn!(
                                    "RejectedDeployBuffer populate: source block {} not in store",
                                    PrettyPrinter::build_string_bytes(&src_block)
                                );
                            }
                            Err(err) => {
                                tracing::warn!(
                                    "RejectedDeployBuffer populate: failed to load {}: {}",
                                    PrettyPrinter::build_string_bytes(&src_block),
                                    err
                                );
                            }
                        }
                    }
                    let skipped = retain_recoverable_rejected_deploys_for_buffer(
                        floor_block_number,
                        s.on_chain_state.shard_conf.deploy_lifespan,
                        &mut deploys_to_buffer,
                    );
                    if skipped > 0 {
                        tracing::info!(
                            target: "f1r3fly.casper.recovery",
                            "RejectedDeployBuffer populate: skipped {} window-closed deploy(s)",
                            skipped
                        );
                    }
                    if let Err(err) = populate_rejected_deploy_buffer(
                        buffer,
                        deploys_to_buffer,
                        floor_block_number,
                    ) {
                        tracing::warn!("RejectedDeployBuffer add failed: {}", err);
                    }
                    // Added by DR-116 (gap G6): the same window rule for offered
                    // envelopes. A failed copy of an identity ends custody even when
                    // the same merge also rejects a successful copy of it.
                    let skipped_envelopes = retain_recoverable_rejected_envelopes_for_buffer(
                        floor_block_number,
                        s.on_chain_state.shard_conf.deploy_lifespan,
                        &mut envelopes_to_buffer,
                    );
                    if skipped_envelopes > 0 {
                        tracing::info!(
                            target: "f1r3fly.casper.recovery",
                            "RejectedDeployBuffer populate: skipped {} window-closed envelope(s)",
                            skipped_envelopes
                        );
                    }
                    envelopes_to_buffer.retain(|envelope| match envelope.identity() {
                        DeployLookupId::V6(deploy_id) => !custody_ended.contains(deploy_id),
                        _ => true,
                    });
                    if !envelopes_to_buffer.is_empty() || !custody_ended.is_empty() {
                        for envelope in &envelopes_to_buffer {
                            tracing::info!(
                                target: "f1r3fly.casper.deploy_lifecycle",
                                event = "buffer_added",
                                deploy_sig = %hex::encode(envelope.identity().as_bytes()),
                                valid_after_block = envelope.body().valid_after_block_number,
                                floor_block = floor_block_number,
                                "deploy lifecycle"
                            );
                        }
                        // One lock section: a proposer never reads an entry whose
                        // custody this merge ends.
                        match buffer.lock() {
                            Ok(guard) => {
                                if !envelopes_to_buffer.is_empty() {
                                    if let Err(err) = guard.add_envelopes(&envelopes_to_buffer) {
                                        tracing::warn!(
                                            "RejectedDeployBuffer add_envelopes failed: {}",
                                            err
                                        );
                                    }
                                }
                                for deploy_id in &custody_ended {
                                    if let Err(err) = guard.remove_envelope_by_id(deploy_id) {
                                        tracing::warn!(
                                            "RejectedDeployBuffer remove_envelope_by_id failed: {}",
                                            err
                                        );
                                    }
                                }
                            }
                            Err(_) => {
                                tracing::warn!(
                                    "RejectedDeployBuffer lock poisoned; skipping envelope populate"
                                );
                            }
                        }
                    }
                }
            }

            let computed_state = prost::bytes::Bytes::copy_from_slice(&state.bytes());
            let merged = MergedPreState {
                state: computed_state.clone(),
                rejected_user: rejected_user_records,
                applied_from_scope: applied_user_sigs,
                merge_base: Some(scope_anchor_hash.clone()),
            };
            // The floor is a deterministic function of the block's justifications,
            // so the merged state is always cacheable (no snapshot-LFB fallback).
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "compute_parents_post_state.CACHE_PUT",
                path = "merged",
                post_state = %hex::encode(&computed_state[..8.min(computed_state.len())]),
                n_rejected = merged.rejected_user.len(),
                n_applied = merged.applied_from_scope.len(),
                applied = %named_sigs(&merged.applied_from_scope),
                "merge.cpps: cache put merged parents-post-state"
            );
            runtime_manager.put_cached_parents_post_state(cache_key, merged.clone());
            let post_merge_elapsed = post_merge_started.elapsed();
            metrics::histogram!(PARENTS_POST_STATE_POST_MERGE_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
                .record(post_merge_elapsed.as_secs_f64());
            tracing::debug!(
                target: "f1r3fly.casper.compute_parents_post_state.timing",
                "compute_parents_post_state timing: path=merged, parents={}, cache_lookup_ms={}, collect_ancestors_ms={}, flatten_visible_ms={}, floor_derive_ms={}, prior_rejection_counts_ms={}, merge_ms={}, post_merge_ms={}, visible_blocks={}, rejected_deploys={}, total_ms={}",
                parents.len(),
                cache_lookup_ms,
                collect_ancestors_ms,
                flatten_visible_ms,
                floor_derive_ms,
                prior_rejection_counts_ms,
                merge_ms,
                post_merge_elapsed.as_millis(),
                visible_blocks_len,
                merged.rejected_user.len(),
                total_started.elapsed().as_millis()
            );
            tracing::debug!(
                target: "f1r3fly.merge.cpps",
                step = "compute_parents_post_state.EXIT",
                path = "merged",
                post_state = %hex::encode(&computed_state[..8.min(computed_state.len())]),
                n_rejected = merged.rejected_user.len(),
                "merge.cpps: exit compute_parents_post_state"
            );
            Ok(merged)
        }
    }
}

/// The merge-time settled-rejection tripwire: no merge may reject a chain
/// whose effect is settled in any of the derivation's settled floors. It
/// runs on the merge's PRE-suppression records — the complete drop set for
/// in-scope chains — and is the guard for the floor derivation's re-merge
/// arm: a non-ancestor floor's chains provably re-enter the merge's scope,
/// and a settled chain among them must land, never be kept out. A drop of
/// settled content is a finalized-floor safety violation surfaced here,
/// never a silent erasure. Duplicate records discarded a redundant copy of
/// an effect that is still present and are exempt.
fn assert_no_settled_rejection(
    block_store: &KeyValueBlockStore,
    settled_floors: &[crate::rust::finality::floor::Floor],
    rejected: &[RejectedDeploy],
    deploy_lifespan: i64,
) -> Result<(), CasperError> {
    for record in rejected.iter().filter(|r| !r.duplicate) {
        for floor in settled_floors {
            let min_height = floor.block_number.saturating_sub(deploy_lifespan);
            if crate::rust::finality::deploy_lifecycle::effect_in_state_of(
                block_store,
                &floor.hash,
                &record.sig,
                min_height,
            )? {
                return Err(CasperError::Other(format!(
                    "finalized-floor safety violation: merge rejected sig {} whose \
                     effect is settled in floor {}#{} — a settled chain must be \
                     re-applied, never kept out",
                    hex::encode(&record.sig[..8.min(record.sig.len())]),
                    PrettyPrinter::build_string_bytes(&floor.hash),
                    floor.block_number,
                )));
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod backstop_tests {
    use std::collections::HashSet;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    use block_storage::rust::dag::block_dag_key_value_storage::{
        BlockDagKeyValueStorage, InsertMode,
    };
    use block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer;
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use crypto::rust::private_key::PrivateKey;
    use crypto::rust::public_key::PublicKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::block_hash::BlockHash;
    use models::rust::block_implicits;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, ProcessedDeploy, RejectedDeploy,
    };
    use prost::bytes::Bytes;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    use super::{
        block_in_base_merge_scope, canonical_dispositions, canonical_won_sigs,
        merge_scope_backstop_exceeded, populate_rejected_deploy_buffer,
        rejected_sig_has_visible_non_source_win, retain_recoverable_rejected_deploys_for_buffer,
        suppress_already_recorded_rejections, MAX_FLOOR_DISTANCE_BLOCKS,
    };
    use crate::rust::util::construct_deploy;

    #[derive(Clone)]
    struct CheckBufferLock {
        buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
        checks: Arc<AtomicUsize>,
    }

    impl std::fmt::Debug for CheckBufferLock {
        fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            formatter.write_str("CheckBufferLock")
        }
    }

    impl SignaturesAlg for CheckBufferLock {
        fn verify(&self, data: &[u8], signature: &[u8], pub_key: &[u8]) -> bool {
            assert!(self.buffer.try_lock().is_ok());
            self.checks.fetch_add(1, Ordering::SeqCst);
            Secp256k1.verify(data, signature, pub_key)
        }

        fn sign(&self, data: &[u8], sec: &[u8]) -> Vec<u8> { Secp256k1.sign(data, sec) }

        fn to_public(&self, sec: &PrivateKey) -> PublicKey { Secp256k1.to_public(sec) }

        fn new_key_pair(&self) -> (PrivateKey, PublicKey) { Secp256k1.new_key_pair() }

        fn name(&self) -> String { Secp256k1.name() }

        fn sig_length(&self) -> usize { Secp256k1.sig_length() }

        fn eq(&self, other: &dyn SignaturesAlg) -> bool { self.name() == other.name() }

        fn box_clone(&self) -> Box<dyn SignaturesAlg> { Box::new(self.clone()) }
    }

    #[tokio::test]
    async fn rejected_buffer_prepares_without_its_mutex_and_preserves_valid_batch_entries() {
        let mut manager = InMemoryStoreManager::new();
        let buffer = Arc::new(Mutex::new(
            KeyValueRejectedDeployBuffer::new(&mut manager)
                .await
                .unwrap(),
        ));
        let checks = Arc::new(AtomicUsize::new(0));
        let mut deploys = (1..=3)
            .map(|n| {
                let mut deploy = construct_deploy::basic_deploy_data(n, None, None).unwrap();
                deploy.sig_algorithm = Box::new(CheckBufferLock {
                    buffer: buffer.clone(),
                    checks: checks.clone(),
                });
                deploy
            })
            .collect::<Vec<_>>();
        let expected = HashSet::from([deploys[0].clone(), deploys[2].clone()]);
        deploys[1].data.phlo_limit += 1;

        populate_rejected_deploy_buffer(&buffer, deploys, 0).unwrap();

        assert_eq!(checks.load(Ordering::SeqCst), 3);
        assert_eq!(buffer.lock().unwrap().read_all().unwrap(), expected);
    }

    #[test]
    fn backstop_rejects_only_on_floor_distance_over_cap() {
        // At or below the cap: proceed (no backstop, build the merge).
        assert!(!merge_scope_backstop_exceeded(0));
        assert!(!merge_scope_backstop_exceeded(MAX_FLOOR_DISTANCE_BLOCKS));
        // Strictly above the cap: refuse — deterministic Err (propose parks;
        // validate rejects), never a silent lossy single-parent substitution.
        assert!(merge_scope_backstop_exceeded(MAX_FLOOR_DISTANCE_BLOCKS + 1));
        assert!(merge_scope_backstop_exceeded(i64::MAX));
    }

    #[test]
    fn backstop_decision_depends_on_floor_distance_only() {
        // The backstop is a pure function of the (node-deterministic) floor
        // distance Δ. The scope size |visible_blocks| is NOT a parameter — it
        // cannot influence the decision by construction, which is exactly the
        // anti-fork property (scope size is not node-deterministic, so gating on
        // it could reject differently across nodes and fork). This test pins that
        // the signature carries Δ only.
        let below = merge_scope_backstop_exceeded(MAX_FLOOR_DISTANCE_BLOCKS);
        let above = merge_scope_backstop_exceeded(MAX_FLOOR_DISTANCE_BLOCKS + 1);
        assert!(!below && above);
    }

    /// The walk collects three facts per sig in ONE pass; each has its own
    /// determinism contract. First carrier: LOWEST block, same-height tie to
    /// the lexicographically SMALLER hash; its sender is the recovery owner.
    /// Latest disposition: highest block, rejection wins a same-height tie.
    #[tokio::test]
    async fn disposition_walk_first_carrier_is_lowest_block_smaller_hash_tie() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let deploy = construct_deploy::source_deploy_now_full(
            "@7!(7)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("deploy");
        let sig = deploy.sig.clone();
        let secp = Secp256k1;
        let (_, s_root) = secp.new_key_pair();
        let (_, s_b) = secp.new_key_pair();
        let (_, s_c) = secp.new_key_pair();

        let root = disposition_test_block(1, s_root.bytes.clone(), Vec::new(), Vec::new());
        // Two same-height sibling carriers with distinct senders, then a
        // higher inclusion — the walk must pick the smaller-hash sibling
        // and ignore the later copy for first-carrier purposes.
        let carrier_b =
            disposition_test_block(2, s_b.bytes.clone(), vec![root.block_hash.clone()], vec![
                ProcessedDeploy::empty(deploy.clone()),
            ]);
        let carrier_c =
            disposition_test_block(2, s_c.bytes.clone(), vec![root.block_hash.clone()], vec![
                ProcessedDeploy::empty(deploy.clone()),
            ]);
        let tip = disposition_test_block(
            3,
            s_root.bytes.clone(),
            vec![carrier_b.block_hash.clone(), carrier_c.block_hash.clone()],
            vec![ProcessedDeploy::empty(deploy)],
        );
        for block in [&root, &carrier_b, &carrier_c, &tip] {
            block_store.put_block_message(block).expect("store block");
        }

        let dispositions =
            canonical_dispositions(&block_store, &[tip.block_hash.clone()], i64::MIN)
                .expect("walk");
        let disposition = dispositions.get(&sig).expect("sig disposition");

        assert_eq!(disposition.latest, (3, true), "latest is the tip inclusion");
        let (expected_hash, expected_sender) = if carrier_b.block_hash <= carrier_c.block_hash {
            (carrier_b.block_hash.clone(), s_b.bytes.clone())
        } else {
            (carrier_c.block_hash.clone(), s_c.bytes.clone())
        };
        assert_eq!(
            disposition.first_carrier,
            Some((2, expected_hash, expected_sender)),
            "first carrier is the lowest inclusion; the same-height tie \
             breaks to the smaller hash, and its sender is the owner",
        );
    }

    /// Latest kept rejection: HIGHEST record-bearing block, same-height tie
    /// to the lexicographically LARGER hash — the adjudication the retry
    /// gate settles against must be node-identical.
    #[tokio::test]
    async fn disposition_walk_latest_kept_rejection_is_highest_block_larger_hash_tie() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let deploy = construct_deploy::source_deploy_now_full(
            "@8!(8)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("deploy");
        let sig = deploy.sig.clone();
        let secp = Secp256k1;
        let (_, s_root) = secp.new_key_pair();

        let carrier = disposition_test_block(1, s_root.bytes.clone(), Vec::new(), vec![
            ProcessedDeploy::empty(deploy),
        ]);
        let mut record_d = disposition_test_block(
            2,
            s_root.bytes.clone(),
            vec![carrier.block_hash.clone()],
            Vec::new(),
        );
        record_d.body.rejected_deploys = vec![RejectedDeploy {
            sig: sig.clone(),
            duplicate: false,
            carrier: carrier.block_hash.clone(),
        }];
        let mut record_e = disposition_test_block(
            2,
            s_root.bytes.clone(),
            vec![carrier.block_hash.clone()],
            Vec::new(),
        );
        record_e.body.rejected_deploys = vec![RejectedDeploy {
            sig: sig.clone(),
            duplicate: false,
            carrier: carrier.block_hash.clone(),
        }];
        let tip = disposition_test_block(
            3,
            s_root.bytes.clone(),
            vec![record_d.block_hash.clone(), record_e.block_hash.clone()],
            Vec::new(),
        );
        for block in [&carrier, &record_d, &record_e, &tip] {
            block_store.put_block_message(block).expect("store block");
        }

        let dispositions =
            canonical_dispositions(&block_store, &[tip.block_hash.clone()], i64::MIN)
                .expect("walk");
        let disposition = dispositions.get(&sig).expect("sig disposition");

        assert_eq!(
            disposition.latest,
            (2, false),
            "the height-2 rejection outranks the height-1 inclusion",
        );
        let expected_hash = std::cmp::max(record_d.block_hash.clone(), record_e.block_hash.clone());
        assert_eq!(
            disposition.latest_kept_rejection,
            Some((2, expected_hash)),
            "the latest kept rejection is the highest record-bearing block; \
             the same-height tie breaks to the larger hash",
        );
        assert_eq!(
            disposition
                .first_carrier
                .as_ref()
                .map(|(h, b, _)| (*h, b.clone())),
            Some((1, carrier.block_hash.clone())),
            "the height-1 inclusion is the first carrier",
        );
    }

    #[tokio::test]
    async fn a_repeat_disposition_walk_decodes_no_block_body() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let deploy = construct_deploy::source_deploy_now_full(
            "@9!(9)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("deploy");
        let sig = deploy.sig.clone();
        let (_, sender) = Secp256k1.new_key_pair();
        let carrier = disposition_test_block(1, sender.bytes.clone(), Vec::new(), vec![
            ProcessedDeploy::empty(deploy),
        ]);
        block_store
            .put_block_message(&carrier)
            .expect("store block");
        let first = canonical_dispositions(&block_store, &[carrier.block_hash.clone()], i64::MIN)
            .expect("walk");
        assert!(first.contains_key(&sig));

        // A body stored under an existing hash is visible only to a walk that decodes it again.
        let mut rewritten = carrier.clone();
        rewritten.body.deploys.clear();
        block_store
            .put_block_message(&rewritten)
            .expect("overwrite body");

        let second = canonical_dispositions(&block_store, &[carrier.block_hash.clone()], i64::MIN)
            .expect("walk");
        assert!(
            second.contains_key(&sig),
            "the second walk must read the block's cached facts, not its body"
        );
    }

    #[tokio::test]
    async fn cached_disposition_walk_matches_a_body_decoding_walk() {
        fn decoding_walk(
            block_store: &KeyValueBlockStore,
            parents: &[BlockHash],
            earliest_block_number: i64,
        ) -> std::collections::HashMap<Bytes, super::SigDisposition> {
            let mut dispositions = std::collections::HashMap::new();
            let mut visited = HashSet::new();
            let mut queue: std::collections::VecDeque<BlockHash> =
                parents.iter().cloned().collect();
            while let Some(hash) = queue.pop_front() {
                if !visited.insert(hash.clone()) {
                    continue;
                }
                let block = block_store.get(&hash).expect("read").expect("held");
                let bn = block.body.state.block_number;
                if bn < earliest_block_number {
                    continue;
                }
                for pd in &block.body.deploys {
                    super::note_inclusion(
                        &mut dispositions,
                        Bytes::copy_from_slice(pd.identity_bytes()),
                        bn,
                        &hash,
                        &block.sender,
                    );
                }
                for rd in block
                    .body
                    .rejected_deploys
                    .iter()
                    .filter(|rd| !rd.duplicate)
                {
                    super::note_kept_rejection(&mut dispositions, rd.sig.clone(), bn, &hash);
                }
                queue.extend(block.header.parents_hash_list.iter().cloned());
            }
            dispositions
        }

        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let dag = generated_disposition_dag(&block_store);
        let layer = dag.tips;

        for earliest in [i64::MIN, 4, 9] {
            let expected = decoding_walk(&block_store, &layer, earliest);
            for _pass in 0..2 {
                let actual = canonical_dispositions(&block_store, &layer, earliest).expect("walk");
                assert_eq!(
                    actual, expected,
                    "cached walk diverged at earliest {}",
                    earliest
                );
            }
        }
    }

    #[tokio::test]
    async fn cached_visible_win_check_matches_a_body_decoding_check() {
        fn decoding_check(
            block_store: &KeyValueBlockStore,
            visible_blocks: &HashSet<BlockHash>,
            sig: &Bytes,
            source_block: &BlockHash,
        ) -> bool {
            let mut disposition = std::collections::HashMap::new();
            for hash in visible_blocks {
                if hash == source_block {
                    continue;
                }
                let block = block_store.get(hash).expect("read").expect("held");
                let bn = block.body.state.block_number;
                for pd in &block.body.deploys {
                    if pd.identity_bytes() == sig.as_ref() {
                        super::record_disposition(&mut disposition, sig.clone(), bn, true);
                    }
                }
                for rd in block
                    .body
                    .rejected_deploys
                    .iter()
                    .filter(|rd| !rd.duplicate)
                {
                    if rd.sig == *sig {
                        super::record_disposition(&mut disposition, sig.clone(), bn, false);
                    }
                }
            }
            disposition.get(sig).map(|(_, won)| *won).unwrap_or(false)
        }

        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let dag = generated_disposition_dag(&block_store);
        let visible: HashSet<BlockHash> = dag.blocks.iter().cloned().collect();

        for _pass in 0..2 {
            for sig in &dag.sigs {
                for source in &dag.blocks {
                    assert_eq!(
                        rejected_sig_has_visible_non_source_win(
                            &block_store,
                            &visible,
                            sig,
                            source
                        )
                        .expect("check"),
                        decoding_check(&block_store, &visible, sig, source),
                        "cached visible-win check diverged for source {}",
                        hex::encode(&source[..8.min(source.len())]),
                    );
                }
            }
        }
    }

    struct GeneratedDispositionDag {
        blocks: Vec<BlockHash>,
        tips: Vec<BlockHash>,
        sigs: Vec<Bytes>,
    }

    /// Twelve layers of 1–3 blocks with random multi-parent links, repeated and
    /// failed deploys of six sigs, and kept and duplicate-flagged rejection records.
    fn generated_disposition_dag(block_store: &KeyValueBlockStore) -> GeneratedDispositionDag {
        let mut seed: u64 = 0x5eed;
        let mut rand = |n: u64| {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 33) % n
        };
        let senders: Vec<Bytes> = (0..3).map(|_| Secp256k1.new_key_pair().1.bytes).collect();
        let deploys: Vec<_> = (0..6)
            .map(|n| construct_deploy::basic_deploy_data(900 + n, None, None).expect("deploy"))
            .collect();

        let mut layer: Vec<BlockHash> = Vec::new();
        let mut blocks: Vec<BlockHash> = Vec::new();
        for height in 0..12 {
            let mut next = Vec::new();
            for _ in 0..=rand(3) {
                let parents: Vec<BlockHash> = layer
                    .iter()
                    .filter(|_| rand(2) == 0)
                    .cloned()
                    .chain(layer.first().cloned())
                    .collect::<std::collections::BTreeSet<_>>()
                    .into_iter()
                    .collect();
                let body_deploys = (0..rand(3))
                    .map(|_| {
                        let mut pd = ProcessedDeploy::empty(deploys[rand(6) as usize].clone());
                        pd.is_failed = rand(4) == 0;
                        pd
                    })
                    .collect();
                let mut block = disposition_test_block(
                    height,
                    senders[rand(3) as usize].clone(),
                    parents,
                    body_deploys,
                );
                block.body.rejected_deploys = (0..rand(3))
                    .filter(|_| !blocks.is_empty())
                    .map(|_| RejectedDeploy {
                        sig: deploys[rand(6) as usize].sig.clone(),
                        duplicate: rand(3) == 0,
                        carrier: blocks[rand(blocks.len() as u64) as usize].clone(),
                    })
                    .collect();
                block_store.put_block_message(&block).expect("store block");
                next.push(block.block_hash.clone());
            }
            blocks.extend(next.iter().cloned());
            layer = next;
        }
        GeneratedDispositionDag {
            blocks,
            tips: layer,
            sigs: deploys.iter().map(|d| d.sig.clone()).collect(),
        }
    }

    /// The tripwire errors exactly when a NON-duplicate record rejects a
    /// sig whose effect is settled in a settled floor's state: duplicate
    /// records (redundant-copy discards) and unsettled sigs pass.
    #[tokio::test]
    async fn settled_rejection_tripwire_fires_on_settled_content_only() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let settled_deploy = construct_deploy::source_deploy_now_full(
            "@8!(8)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("settled deploy");
        let stranger = construct_deploy::source_deploy_now_full(
            "@9!(9)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("stranger deploy");
        let secp = Secp256k1;
        let (_, s_e) = secp.new_key_pair();
        let floor_block = disposition_test_block(1, s_e.bytes.clone(), Vec::new(), vec![
            ProcessedDeploy::empty(settled_deploy.clone()),
        ]);
        block_store
            .put_block_message(&floor_block)
            .expect("store floor block");
        let settled = vec![crate::rust::finality::floor::Floor {
            hash: floor_block.block_hash.clone(),
            block_number: 1,
        }];
        let record = |sig: &Bytes, duplicate: bool| RejectedDeploy {
            sig: sig.clone(),
            duplicate,
            carrier: floor_block.block_hash.clone(),
        };

        let err = super::assert_no_settled_rejection(
            &block_store,
            &settled,
            &[record(&settled_deploy.sig, false)],
            50,
        )
        .unwrap_err();
        assert!(
            err.to_string().contains("finalized-floor safety violation"),
            "a non-duplicate rejection of settled content must be a hard error: {err}"
        );
        super::assert_no_settled_rejection(
            &block_store,
            &settled,
            &[record(&settled_deploy.sig, true)],
            50,
        )
        .expect("a duplicate record discards a redundant copy — exempt");
        super::assert_no_settled_rejection(
            &block_store,
            &settled,
            &[record(&stranger.sig, false)],
            50,
        )
        .expect("rejecting an unsettled sig is ordinary adjudication");
    }

    fn disposition_test_block(
        block_number: i64,
        sender: Bytes,
        parents: Vec<BlockHash>,
        deploys: Vec<ProcessedDeploy>,
    ) -> BlockMessage {
        block_implicits::get_random_block(
            Some(block_number),
            Some(1),
            None,
            None,
            Some(sender),
            Some(1),
            Some(0),
            Some(parents),
            Some(Vec::new()),
            Some(deploys),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        )
    }

    fn scope_test_block(
        block_number: i64,
        seq_num: i32,
        sender: Bytes,
        parents: Vec<BlockHash>,
    ) -> BlockMessage {
        block_implicits::get_random_block(
            Some(block_number),
            Some(seq_num),
            None,
            None,
            Some(sender),
            Some(1),
            Some(0),
            Some(parents),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        )
    }

    #[tokio::test]
    async fn floor_scope_drops_finalized_off_main_dag_ancestors() {
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
            .await
            .expect("dag storage");
        let secp = Secp256k1;
        let (_, v1_pk) = secp.new_key_pair();
        let (_, v2_pk) = secp.new_key_pair();
        let (_, v3_pk) = secp.new_key_pair();
        let v1 = v1_pk.bytes;
        let v2 = v2_pk.bytes;
        let v3 = v3_pk.bytes;
        let genesis = scope_test_block(0, 0, v1.clone(), Vec::new());
        let main = scope_test_block(1, 1, v1.clone(), vec![genesis.block_hash.clone()]);
        let off_main = scope_test_block(1, 1, v2.clone(), vec![genesis.block_hash.clone()]);
        let floor = scope_test_block(2, 2, v1.clone(), vec![
            main.block_hash.clone(),
            off_main.block_hash.clone(),
        ]);
        let outside = scope_test_block(1, 1, v3.clone(), vec![genesis.block_hash.clone()]);
        let outside_same_height =
            scope_test_block(2, 2, v3.clone(), vec![outside.block_hash.clone()]);
        let descendant = scope_test_block(3, 3, v1, vec![floor.block_hash.clone()]);

        for (block, mode) in [
            (&genesis, InsertMode::Approved),
            (&main, InsertMode::Normal),
            (&off_main, InsertMode::Normal),
            (&floor, InsertMode::Normal),
            (&outside, InsertMode::Normal),
            (&outside_same_height, InsertMode::Normal),
            (&descendant, InsertMode::Normal),
        ] {
            dag_storage.insert(block, mode).expect("insert block");
        }
        dag_storage
            .record_directly_finalized(floor.block_hash.clone(), 1.0, |_| async { Ok(()) })
            .await
            .expect("record floor finalized");
        let dag = dag_storage
            .get_representation()
            .expect("dag representation");
        let floor_block_number = dag
            .lookup_unsafe(&floor.block_hash)
            .expect("floor metadata")
            .block_number;

        assert!(dag.is_finalized(&off_main.block_hash).unwrap());
        assert!(!dag
            .is_in_main_chain(&off_main.block_hash, &floor.block_hash)
            .expect("main-chain query"));
        assert!(dag
            .is_dag_ancestor(&off_main.block_hash, &floor.block_hash)
            .expect("dag ancestor query"));

        let mut visible_blocks: HashSet<_> = [
            genesis.block_hash.clone(),
            main.block_hash.clone(),
            off_main.block_hash.clone(),
            floor.block_hash.clone(),
            outside.block_hash.clone(),
            outside_same_height.block_hash.clone(),
            descendant.block_hash.clone(),
        ]
        .into_iter()
        .collect();
        visible_blocks.retain(|hash| {
            block_in_base_merge_scope(&dag, hash, &floor.block_hash, floor_block_number)
                .expect("scope predicate")
        });

        assert!(!visible_blocks.contains(&genesis.block_hash));
        assert!(!visible_blocks.contains(&main.block_hash));
        assert!(!visible_blocks.contains(&off_main.block_hash));
        assert!(!visible_blocks.contains(&floor.block_hash));
        assert!(visible_blocks.contains(&outside.block_hash));
        assert!(visible_blocks.contains(&outside_same_height.block_hash));
        assert!(visible_blocks.contains(&descendant.block_hash));
    }

    #[tokio::test]
    // Changed by the dev merge of 2026-11-18 (DR-138, c72818024): the check no
    // longer blocks recovery admission, so the test names what it checks.
    // async fn visible_non_source_win_in_lower_block_still_blocks_recovery_admission() {
    async fn visible_non_source_win_in_lower_block_is_detected() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let deploy = construct_deploy::source_deploy_now_full(
            "@9!(9)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("deploy");
        let sig = deploy.sig.clone();
        let lower_clean = block_implicits::get_random_block(
            Some(14),
            Some(1),
            None,
            None,
            None,
            None,
            Some(0),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(vec![ProcessedDeploy::empty(deploy.clone())]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        let higher_source = block_implicits::get_random_block(
            Some(23),
            Some(1),
            None,
            None,
            None,
            None,
            Some(0),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(vec![ProcessedDeploy::empty(deploy)]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        block_store
            .put_block_message(&lower_clean)
            .expect("store lower clean");
        block_store
            .put_block_message(&higher_source)
            .expect("store source");

        let visible_blocks: HashSet<_> = [
            lower_clean.block_hash.clone(),
            higher_source.block_hash.clone(),
        ]
        .into_iter()
        .collect();

        assert!(rejected_sig_has_visible_non_source_win(
            &block_store,
            &visible_blocks,
            &sig,
            &higher_source.block_hash,
        )
        .expect("visible win check"));
    }

    #[tokio::test]
    async fn later_visible_non_source_rejection_reopens_recovery_admission() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let deploy = construct_deploy::source_deploy_now_full(
            "@9!(9)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("deploy");
        let sig = deploy.sig.clone();
        let lower_clean = block_implicits::get_random_block(
            Some(14),
            Some(1),
            None,
            None,
            None,
            None,
            Some(0),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(vec![ProcessedDeploy::empty(deploy.clone())]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        let higher_source = block_implicits::get_random_block(
            Some(23),
            Some(1),
            None,
            None,
            None,
            None,
            Some(0),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(vec![ProcessedDeploy::empty(deploy)]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        let mut later_rejection = block_implicits::get_random_block(
            Some(24),
            Some(1),
            None,
            None,
            None,
            None,
            Some(0),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        later_rejection.body.rejected_deploys = vec![RejectedDeploy {
            sig: sig.clone(),
            duplicate: false,
            carrier: Bytes::new(),
        }];
        block_store
            .put_block_message(&lower_clean)
            .expect("store lower clean");
        block_store
            .put_block_message(&higher_source)
            .expect("store source");
        block_store
            .put_block_message(&later_rejection)
            .expect("store later rejection");

        let visible_blocks: HashSet<_> = [
            lower_clean.block_hash.clone(),
            higher_source.block_hash.clone(),
            later_rejection.block_hash.clone(),
        ]
        .into_iter()
        .collect();

        assert!(!rejected_sig_has_visible_non_source_win(
            &block_store,
            &visible_blocks,
            &sig,
            &higher_source.block_hash,
        )
        .expect("visible win check"));
    }

    /// The disposition walk refuses to judge from partial data: a block it
    /// cannot read surfaces as `BlockNotHeld`, never as a smaller answer.
    #[tokio::test]
    async fn canonical_walk_reports_missing_blocks_instead_of_guessing() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let missing = Bytes::from(vec![0xAB; 32]);

        let result = canonical_won_sigs(&block_store, &[missing.clone()], i64::MIN);

        assert!(
            matches!(result, Err(crate::rust::errors::CasperError::BlockNotHeld(ref hash, _)) if *hash == missing),
            "a walk over an unreadable chain must name the absent block, got {:?}",
            result
        );
    }

    #[tokio::test]
    async fn floor_rejection_is_not_canonical_win() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let rejected_sig = Bytes::from_static(b"floor-rejected");
        let deploy = construct_deploy::source_deploy_now_full(
            "@7!(7)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("deploy");
        let mut rejected_floor = block_implicits::get_random_block(
            Some(10),
            Some(1),
            None,
            None,
            None,
            None,
            Some(10),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        rejected_floor.body.rejected_deploys = vec![RejectedDeploy {
            sig: rejected_sig.clone(),
            duplicate: false,
            carrier: Bytes::new(),
        }];
        // The included deploy carries NO effect channels: canonical wins are
        // decided from block metadata (deploy lists + records), never from
        // an effect probe, so an effect-less deploy still wins.
        let included = ProcessedDeploy::empty(deploy.clone());
        assert!(included.deploy_log.is_empty());
        let clean_floor = block_implicits::get_random_block(
            Some(11),
            Some(1),
            None,
            None,
            None,
            None,
            Some(11),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(vec![included]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        block_store
            .put_block_message(&rejected_floor)
            .expect("store rejected floor");
        block_store
            .put_block_message(&clean_floor)
            .expect("store clean floor");

        let rejected_floor_wins = canonical_won_sigs(
            &block_store,
            std::slice::from_ref(&rejected_floor.block_hash),
            i64::MIN,
        )
        .expect("canonical wins for rejected floor");
        let clean_floor_wins = canonical_won_sigs(
            &block_store,
            std::slice::from_ref(&clean_floor.block_hash),
            i64::MIN,
        )
        .expect("canonical wins for clean floor");

        assert!(!rejected_floor_wins.contains(&rejected_sig));
        assert!(clean_floor_wins.contains(&deploy.sig));
    }

    /// Emission dedup is exact: only a visible record IDENTICAL in sig,
    /// carrier, and flag makes re-emission redundant. A visible record of
    /// the same sig naming a different carrier is testimony about a
    /// different copy and suppresses nothing.
    #[tokio::test]
    async fn only_the_identical_visible_record_suppresses_re_emission() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let recovered_sig = Bytes::from_static(b"recovered");
        let duplicate_sig = Bytes::from_static(b"duplicate");
        let source = block_implicits::get_random_block(
            Some(20),
            Some(1),
            None,
            None,
            None,
            None,
            Some(20),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        // A visible record of `recovered_sig` naming a DIFFERENT carrier:
        // it adjudicated a sibling copy, not the one at `source`.
        let mut sibling_record_block = block_implicits::get_random_block(
            Some(10),
            Some(1),
            None,
            None,
            None,
            None,
            Some(10),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        sibling_record_block.body.rejected_deploys = vec![RejectedDeploy {
            sig: recovered_sig.clone(),
            duplicate: false,
            carrier: Bytes::from(vec![0xD7; 32]),
        }];
        // A visible record IDENTICAL to the computed one for
        // `duplicate_sig`: same sig, same carrier, same flag.
        let mut identical_record_block = block_implicits::get_random_block(
            Some(21),
            Some(1),
            None,
            None,
            None,
            None,
            Some(21),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        identical_record_block.body.rejected_deploys = vec![RejectedDeploy {
            sig: duplicate_sig.clone(),
            duplicate: false,
            carrier: source.block_hash.clone(),
        }];
        block_store
            .put_block_message(&sibling_record_block)
            .expect("store sibling record");
        block_store
            .put_block_message(&source)
            .expect("store source");
        block_store
            .put_block_message(&identical_record_block)
            .expect("store identical record");

        let visible_blocks: HashSet<_> = [
            sibling_record_block.block_hash.clone(),
            source.block_hash.clone(),
            identical_record_block.block_hash.clone(),
        ]
        .into_iter()
        .collect();
        let retained_record = RejectedDeploy {
            sig: recovered_sig.clone(),
            duplicate: false,
            carrier: source.block_hash.clone(),
        };
        let mut rejected_records = vec![retained_record.clone(), RejectedDeploy {
            sig: duplicate_sig.clone(),
            duplicate: false,
            carrier: source.block_hash.clone(),
        }];

        let suppressed = suppress_already_recorded_rejections(
            &block_store,
            &visible_blocks,
            &mut rejected_records,
        )
        .expect("suppress rejected records");

        assert_eq!(suppressed, 1);
        assert_eq!(rejected_records, vec![retained_record]);
    }

    /// A record adjudicates the copy its carrier names, and ONLY that copy.
    /// A visible record naming a SIBLING carrier of the same sig covers
    /// nothing about this carrier's copy — suppressing this pair on it
    /// leaves the sibling's adjudication permanently unrecorded: the copy
    /// reads as a standing win, recovery stands down, and the work is lost
    /// while the record plane looks complete.
    #[tokio::test]
    async fn record_naming_a_sibling_carrier_does_not_suppress_this_carriers_pair() {
        let mut kvm = InMemoryStoreManager::new();
        let block_store = KeyValueBlockStore::create_from_kvm(&mut kvm)
            .await
            .expect("block store");
        let deploy = construct_deploy::source_deploy_now_full(
            "@11!(11)".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .expect("deploy");
        let sig = deploy.sig.clone();

        // This carrier: holds the copy the computed pair adjudicates.
        let this_carrier = block_implicits::get_random_block(
            Some(20),
            Some(1),
            None,
            None,
            None,
            None,
            Some(20),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(vec![ProcessedDeploy::empty(deploy)]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        // A later visible record of the SAME sig naming a DIFFERENT carrier
        // (a sibling copy adjudicated elsewhere).
        let mut sibling_record_block = block_implicits::get_random_block(
            Some(21),
            Some(1),
            None,
            None,
            None,
            None,
            Some(21),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some("root".to_string()),
            None,
        );
        sibling_record_block.body.rejected_deploys = vec![RejectedDeploy {
            sig: sig.clone(),
            duplicate: false,
            carrier: Bytes::from(vec![0xC4; 32]),
        }];
        block_store
            .put_block_message(&this_carrier)
            .expect("store this carrier");
        block_store
            .put_block_message(&sibling_record_block)
            .expect("store sibling record");

        let visible_blocks: HashSet<BlockHash> = [
            this_carrier.block_hash.clone(),
            sibling_record_block.block_hash.clone(),
        ]
        .into_iter()
        .collect();
        let this_record = RejectedDeploy {
            sig: sig.clone(),
            duplicate: false,
            carrier: this_carrier.block_hash.clone(),
        };
        let mut rejected_records = vec![this_record.clone()];

        let suppressed = suppress_already_recorded_rejections(
            &block_store,
            &visible_blocks,
            &mut rejected_records,
        )
        .expect("suppress rejected records");

        assert_eq!(
            suppressed, 0,
            "a record naming a sibling carrier covers nothing about this copy"
        );
        assert_eq!(
            rejected_records,
            vec![this_record],
            "the record for this carrier must be emitted"
        );
    }

    /// The retain is a pure floor-window rule: a rejected deploy whose
    /// validity window is OPEN at the merging block's floor stays
    /// buffered, regardless of any node-local verdict about it. The floor
    /// is the only irreversibility line — a win merely marked finalized by
    /// this node's finalizer can still sit above the floor, inside the
    /// merge scope of future blocks, where a later merge can reject it;
    /// the buffer holds the only re-proposable copy. Settled work leaves
    /// through the purge (effect in floor state) or at window close.
    #[test]
    fn window_open_rejected_deploys_stay_buffered_and_window_closed_drop() {
        let open = construct_deploy::source_deploy_now_full(
            "@31!(31)".to_string(),
            None,
            None,
            None,
            Some(60),
            None,
        )
        .expect("window-open deploy");
        let closed = construct_deploy::source_deploy_now_full(
            "@32!(32)".to_string(),
            None,
            None,
            None,
            Some(0),
            None,
        )
        .expect("window-closed deploy");

        // Floor at #100, lifespan 50: valid_after 60 keeps its window open
        // (60 + 50 > 100); valid_after 0 closed it at floor #50.
        let mut deploys = vec![open.clone(), closed.clone()];
        let skipped = retain_recoverable_rejected_deploys_for_buffer(100, 50, &mut deploys);

        assert_eq!(
            skipped, 1,
            "exactly the window-closed deploy leaves the buffer"
        );
        assert_eq!(deploys.len(), 1);
        assert_eq!(
            deploys[0].sig, open.sig,
            "the window-open deploy stays buffered regardless of local verdicts"
        );

        // At the exact boundary (valid_after + lifespan == floor) the
        // window is closed — the same boundary the merge window rule and
        // selection expiry use on the floor clock.
        let mut boundary = vec![closed.clone()];
        let skipped = retain_recoverable_rejected_deploys_for_buffer(50, 50, &mut boundary);
        assert_eq!(skipped, 1);
        assert!(boundary.is_empty());
    }

    /// DR-116 (gap G6): a body envelope with the given validity window start.
    fn body_envelope(
        valid_after_block_number: i64,
        time_stamp: i64,
    ) -> models::rust::deploy_envelope::DeployEnvelope {
        use crypto::rust::private_key::PrivateKey;
        use crypto::rust::signatures::signed::Cosigned;
        let body = models::rust::cost_deploy_data::DeployData {
            parameters: Vec::new(),
            term: "Nil".to_string(),
            language: "rholang".to_string(),
            time_stamp,
            valid_after_block_number,
            shard_id: "root".to_string(),
            expiration_timestamp: None,
            authority_presentations: Vec::new(),
        };
        let signed = Cosigned::create_single_envelope(
            body,
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[2; 32]),
        )
        .expect("a body envelope signs");
        models::rust::deploy_envelope::DeployEnvelope::from_body_envelope(signed)
            .expect("a body envelope encodes")
    }

    #[test]
    fn window_open_rejected_envelopes_stay_buffered_and_window_closed_drop() {
        let open = body_envelope(60, 1);
        let closed = body_envelope(0, 2);
        let mut envelopes = vec![open.clone(), closed.clone()];
        let skipped =
            super::retain_recoverable_rejected_envelopes_for_buffer(100, 50, &mut envelopes);
        assert_eq!(skipped, 1);
        assert_eq!(envelopes, vec![open]);
        let mut boundary = vec![closed];
        assert_eq!(
            super::retain_recoverable_rejected_envelopes_for_buffer(50, 50, &mut boundary),
            1
        );
        assert!(boundary.is_empty());
    }
}
