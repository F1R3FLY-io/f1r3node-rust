//! Snapshot construction — `compute_snapshot`, `get_on_chain_state`,
//! `record_dag_cardinality_metrics`, `estimator`.
//!
//! Phase 3 Step 3 — extracted from `engine::multi_parent_casper`. Each
//! function takes the casper instance as a `&MultiParentCasperImpl`
//! reference (rather than `&self`) so the implementation can live in this
//! module while the trait method is a one-line delegate in `traits.rs`.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, Justification};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use shared::rust::blocking::in_blocking;
use shared::rust::store::key_value_store::KvStoreError;

use super::types::{CommitteeExitProof, MultiParentCasperImpl};
use crate::rust::casper::{CasperSnapshot, OnChainCasperState};
use crate::rust::errors::CasperError;
use crate::rust::finality::floor::{active_latest_messages, Floor};
use crate::rust::metrics_constants::{
    ACTIVE_VALIDATORS_CACHE_SIZE_METRIC, CASPER_METRICS_SOURCE, DAG_BLOCKS_SIZE_METRIC,
    DAG_CHILDREN_INDEX_SIZE_METRIC, DAG_FINALIZED_BLOCKS_SIZE_METRIC, DAG_HEIGHTS_SIZE_METRIC,
    DEPLOYS_IN_SCOPE_SIG_BYTES_ESTIMATE_METRIC, DEPLOYS_IN_SCOPE_SIZE_METRIC,
    SNAPSHOT_RETIRED_PARENT_SKIPPED_METRIC,
};
use crate::rust::util::proto_util;

/// C15 / Smell-1: byte-size estimate for a secp256k1 compact-encoded
/// deploy signature. ~64 bytes signature + 1 byte prefix. Used to
/// drive the `DEPLOYS_IN_SCOPE_SIG_BYTES_ESTIMATE_METRIC` gauge — the
/// gauge is operator-facing memory-pressure telemetry, NOT a
/// consensus-critical value, so a rounded estimate (rather than a
/// per-deploy actual-byte sum) is intentional.
const DEPLOY_SIG_BYTES_ESTIMATE: f64 = 65.0;

/// Drop parent candidates whose height is outside the parent-depth window
/// around the anchor (index 0 after the ghost-main-parent sort). The
/// post-coverage depth cap below would drop these anyway; running the drop
/// here keeps `prune_dag_covered_parents` from paying a full DAG-ancestry
/// walk for a candidate that cannot be kept. This fixes the #1273 case in
/// which a bonded validator's latest message sits ~25k heights below the
/// frontier and the coverage walk from every recent tip crosses the whole
/// gap before the depth cap discards the candidate anyway.
///
/// Anchor is the first candidate (ghost main parent after the sort, or the
/// lone approved-block fallback), matching the post-coverage depth cap's
/// `anchor_index = 0`. When `own_latest_message` is one of the dropped
/// candidates, emit the same warning the depth cap would have emitted so
/// the proposer still learns that its own tip left the window.
fn prefilter_candidates_by_depth(
    dag: &KeyValueDagRepresentation,
    parents: Vec<BlockMessage>,
    max_parent_depth: i32,
    own_latest_message: Option<&BlockHash>,
) -> Result<Vec<BlockMessage>, CasperError> {
    if max_parent_depth == i32::MAX || parents.len() <= 1 {
        return Ok(parents);
    }
    let depth = max_parent_depth as i64;
    let anchor_number = dag.block_number_unsafe(&parents[0].block_hash)?;
    let mut kept = Vec::with_capacity(parents.len());
    for (idx, candidate) in parents.into_iter().enumerate() {
        if idx == 0 {
            kept.push(candidate);
            continue;
        }
        let number = dag.block_number_unsafe(&candidate.block_hash)?;
        if (number - anchor_number).abs() <= depth {
            kept.push(candidate);
        } else if own_latest_message == Some(&candidate.block_hash) {
            tracing::warn!(
                target: "f1r3fly.casper.recovery",
                own_latest = %PrettyPrinter::build_string_bytes(&candidate.block_hash),
                own_number = number,
                head_number = anchor_number,
                max_parent_depth = depth,
                "this validator's own latest message is outside the parent-depth window \
                 around fork choice's head and cannot be cited: its own work leaves its \
                 own cone and can only return by re-proposal from the pool"
            );
        } else {
            tracing::debug!(
                target: "f1r3fly.casper.parent_selection",
                candidate = %PrettyPrinter::build_string_bytes(&candidate.block_hash),
                candidate_number = number,
                anchor_number,
                max_parent_depth = depth,
                "pre-coverage depth filter dropped candidate outside the parent-depth window"
            );
        }
    }
    Ok(kept)
}

/// Collapse the parent set to a single deploy-free parent that DAG-covers
/// every other candidate. No tip content is lost: covering means every other
/// parent is already in the candidate's ancestry, so their effects are in its
/// post-state and "merging" them would be the degenerate ancestor-merge case.
/// Sibling tips that do not cover each other are always kept (`covers_all`
/// fails), so genuine multi-parent merges are unaffected.
fn prune_dag_covered_parents(
    dag: &KeyValueDagRepresentation,
    parents: Vec<BlockMessage>,
) -> Result<Vec<BlockMessage>, CasperError> {
    if parents.len() <= 1 {
        return Ok(parents);
    }

    for (idx, candidate) in parents.iter().enumerate() {
        if !candidate.body.deploys.is_empty() {
            continue;
        }
        let mut covers_all = true;
        for (other_idx, other) in parents.iter().enumerate() {
            if idx == other_idx {
                continue;
            }
            // Collapsing is an optimisation, so coverage must be PROVEN: a walk
            // that runs out of held history has not proven it and must not fail
            // the snapshot.
            let covers = match dag.is_dag_ancestor(&other.block_hash, &candidate.block_hash) {
                Ok(covers) => covers,
                Err(KvStoreError::MissingBlock { .. }) => false,
                Err(error) => return Err(error.into()),
            };
            if !covers {
                covers_all = false;
                break;
            }
        }
        if covers_all {
            tracing::info!(
                target: "f1r3fly.casper.parent_selection",
                original_parents = parents.len(),
                pruned_parents = 1,
                "Parent selection collapsed to DAG-covering parent"
            );
            return Ok(vec![candidate.clone()]);
        }
    }
    Ok(parents)
}

fn deploy_scope_cache_key_matches(
    cached_generation: u64,
    cached_lfb: &BlockHash,
    cached_parents: &[BlockHash],
    current_generation: u64,
    current_lfb: &BlockHash,
    current_parents: &[BlockHash],
) -> bool {
    cached_generation == current_generation
        && cached_lfb == current_lfb
        && cached_parents == current_parents
}

pub(crate) fn record_dag_cardinality_metrics(dag: &KeyValueDagRepresentation) {
    let resident = dag.resident_counts();
    metrics::gauge!(DAG_BLOCKS_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(resident.blocks as f64);
    metrics::gauge!(DAG_CHILDREN_INDEX_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(resident.child_keys as f64);
    metrics::gauge!(DAG_HEIGHTS_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(resident.heights as f64);
    metrics::gauge!(DAG_FINALIZED_BLOCKS_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(dag.resident_counts().finalized as f64);
}

fn load_parent_bodies<'a>(
    store: &KeyValueBlockStore,
    latest: &'a HashMap<Validator, BlockMetadata>,
) -> Result<(Vec<BlockMessage>, Vec<&'a BlockMetadata>), KvStoreError> {
    let mut parents = Vec::with_capacity(latest.len());
    let mut missing = Vec::new();
    for meta in latest.values() {
        match store.get(&meta.block_hash)? {
            Some(block) => parents.push(block),
            None => missing.push(meta),
        }
    }
    Ok((parents, missing))
}

fn missing_parent(meta: &BlockMetadata) -> KvStoreError {
    KvStoreError::KeyNotFound(format!(
        "parent block referenced by latest_messages missing from block_store: {}",
        hex::encode(&meta.block_hash)
    ))
}

fn is_retirable_candidate(meta: &BlockMetadata, floor: &Floor) -> bool {
    meta.finalized && meta.block_number < floor.block_number
}

async fn exclude_missing_retired_parents(
    this: &MultiParentCasperImpl,
    dag: &KeyValueDagRepresentation,
    missing: &[&BlockMetadata],
    candidates: &mut HashMap<Validator, BlockHash>,
) -> Result<(), CasperError> {
    if missing.is_empty() {
        return Ok(());
    }
    let lfb = dag.last_finalized_block();
    let hash = dag.get_cached_floor(&lfb)?.ok_or_else(|| {
        CasperError::RuntimeError(format!(
            "snapshot parent filter: finalized floor cache missing for LFB {}",
            hex::encode(&lfb)
        ))
    })?;
    let floor = Floor {
        block_number: dag.block_number_unsafe(&hash)?,
        hash,
    };
    if let Some(meta) = missing
        .iter()
        .find(|meta| !is_retirable_candidate(meta, &floor))
    {
        return Err(missing_parent(meta).into());
    }

    // Reuse a proof for an unchanged latest message before recomputing the
    // active committee. Finality is monotone: a floor that proved the exit
    // remains finalized while later floors descend from it. If that invariant
    // is ever lost, `is_finalized` rejects the proof and the history walk
    // re-derives it from the current floor.
    let mut unresolved: Vec<&BlockMetadata> = Vec::with_capacity(missing.len());
    for meta in missing {
        if let Some(proof) = this
            .committee_exit_proofs
            .get(&meta.sender)
            .map(|proof| proof.clone())
        {
            if committee_exit_proof_matches(&proof, meta, &floor)
                && dag.is_finalized(&proof.floor_hash)?
            {
                candidates.remove(&meta.sender);
                tracing::debug!(
                    target: "f1r3fly.casper.snapshot",
                    validator = %hex::encode(&meta.sender),
                    height = meta.block_number,
                    reason = "left_and_returned",
                    cached = true,
                    "Skipping missing retired parent body"
                );
                metrics::counter!(
                    SNAPSHOT_RETIRED_PARENT_SKIPPED_METRIC,
                    "source" => CASPER_METRICS_SOURCE,
                    "reason" => "left_and_returned"
                )
                .increment(1);
                continue;
            }
            this.committee_exit_proofs.remove(&meta.sender);
        }
        unresolved.push(*meta);
    }
    if unresolved.is_empty() {
        return Ok(());
    }

    let active =
        active_latest_messages(dag, &this.block_store, &this.runtime_manager, &floor).await?;
    for meta in unresolved {
        let reason = if !active.contains_key(&meta.sender) {
            "retired"
        } else if left_committee_after(dag, &floor.hash, meta)? {
            this.committee_exit_proofs
                .insert(meta.sender.clone(), CommitteeExitProof {
                    latest_hash: meta.block_hash.clone(),
                    floor_hash: floor.hash.clone(),
                    floor_number: floor.block_number,
                });
            "left_and_returned"
        } else {
            return Err(missing_parent(meta).into());
        };
        candidates.remove(&meta.sender);
        tracing::debug!(
            target: "f1r3fly.casper.snapshot",
            validator = %hex::encode(&meta.sender),
            height = meta.block_number,
            reason,
            cached = false,
            "Skipping missing retired parent body"
        );
        metrics::counter!(SNAPSHOT_RETIRED_PARENT_SKIPPED_METRIC, "source" => CASPER_METRICS_SOURCE, "reason" => reason).increment(1);
    }
    Ok(())
}

fn committee_exit_proof_matches(
    proof: &CommitteeExitProof,
    latest: &BlockMetadata,
    floor: &Floor,
) -> bool {
    proof.latest_hash == latest.block_hash && proof.floor_number <= floor.block_number
}

fn left_committee_after(
    dag: &KeyValueDagRepresentation,
    finalized_floor: &BlockHash,
    latest: &BlockMetadata,
) -> Result<bool, KvStoreError> {
    let mut cursor = Some(finalized_floor.clone());
    while let Some(hash) = cursor {
        let Some(block) = dag.lookup(&hash)? else {
            break;
        };
        if block.block_number <= latest.block_number {
            break;
        }
        if !block.weight_map.contains_key(&latest.sender) {
            if let Some(floor) = dag.get_cached_floor(&hash)? {
                if dag.block_number_unsafe(&floor)? > latest.block_number {
                    return Ok(true);
                }
            }
        }
        cursor = block.parents.first().cloned();
    }
    Ok(false)
}

/// Lean snapshot for validating a received block. Reads only what the
/// validator consumes — the DAG, the LFB, the chain id, and the shard
/// conf — so an unavailable local proposal candidate does not prevent
/// validation setup for an incoming block whose declared dependencies
/// are held. The proposer-only fields (parents, justifications,
/// deploys-in-scope, max_block_num, max_seq_nums, invalid_blocks, and
/// the on-chain bonds/active-validators) are left empty: validation
/// does not read them (checked against `validate.rs`,
/// `interpreter_util::compute_parents_post_state`,
/// `equivocation_detector`, and `bonds_cache_from_floor`).
pub(crate) async fn compute_validation_snapshot(
    this: &MultiParentCasperImpl,
) -> Result<CasperSnapshot, CasperError> {
    let dag = this.block_dag_storage.get_representation()?;
    let last_finalized_block = dag.last_finalized_block();
    record_dag_cardinality_metrics(&dag);
    let chain_id = this.block_dag_storage.genesis_hash()?.ok_or_else(|| {
        CasperError::RuntimeError(
            "the genesis hash is unknown, so the node's chain identity is unknown".to_string(),
        )
    })?;
    let on_chain_state = OnChainCasperState {
        shard_conf: this.casper_shard_conf.clone(),
        bonds_map: HashMap::new(),
        active_validators: Vec::new(),
    };
    Ok(CasperSnapshot {
        chain_id,
        dag,
        last_finalized_block,
        parents: Vec::new(),
        justifications: HashSet::new(),
        invalid_blocks: HashMap::new(),
        deploys_in_scope: Arc::new(dashmap::DashSet::new()),
        rejected_in_scope: Arc::new(dashmap::DashSet::new()),
        seeds_in_scope: Arc::new(dashmap::DashMap::new()),
        max_block_num: 0,
        max_seq_nums: HashMap::new(),
        on_chain_state,
    })
}

pub(crate) async fn compute_snapshot(
    this: &MultiParentCasperImpl,
) -> Result<CasperSnapshot, CasperError> {
    let mut dag = this.block_dag_storage.get_representation()?;

    // Parent selection: Use latest block from EACH bonded validator.
    // Phase 12 (PERF-5): `latest_message_hashes()` returns an owned
    // `imbl::HashMap` already (refcount-bump clone). Use `into_iter` to
    // collect by ownership rather than re-cloning every key/value.
    let latest_msgs_hashes: HashMap<Validator, BlockHash> =
        dag.latest_message_hashes().into_iter().collect();
    let validator_capacity = latest_msgs_hashes.len();
    let invalid_latest_msgs = dag.invalid_latest_messages_from_hashes(&latest_msgs_hashes)?;
    // Phase 12 (PERF-7): each subsequent collection is bounded by the
    // current validator-set cardinality. Preallocating avoids
    // power-of-two HashMap/HashSet/Vec growth and the rehashes that come
    // with it on every snapshot.
    let mut valid_latest_msgs: HashMap<Validator, BlockHash> =
        HashMap::with_capacity(validator_capacity);
    for (validator, hash) in latest_msgs_hashes.iter() {
        if invalid_latest_msgs.contains_key(validator) {
            continue;
        }
        valid_latest_msgs.insert(validator.clone(), hash.clone());
    }
    // Storage errors during snapshot construction must propagate: a
    // silent empty `valid_latest_metas` would feed wrong fork-choice on
    // the consensus hot path.
    let mut valid_latest_metas: HashMap<Validator, BlockMetadata> =
        HashMap::with_capacity(valid_latest_msgs.len());
    // A slot that is unheld, or whose held target the validator never signed,
    // cannot be cited as a parent; abstain the validator instead of failing
    // every snapshot. Parent and LCA reads below inherit held provenance from
    // this filter.
    let mut unheld_validators: Vec<Validator> = Vec::new();
    for (validator, hash) in valid_latest_msgs.iter() {
        let Some(meta) = dag.own_testimony(validator, hash)? else {
            tracing::debug!(
                target: "f1r3fly.casper.snapshot",
                "abstaining validator whose latest message is unheld or unsigned {:?}",
                hash
            );
            unheld_validators.push(validator.clone());
            continue;
        };
        valid_latest_metas.insert(validator.clone(), meta);
    }
    for validator in unheld_validators {
        valid_latest_msgs.remove(&validator);
    }
    let (parent_blocks_list, missing) = load_parent_bodies(&this.block_store, &valid_latest_metas)?;
    exclude_missing_retired_parents(this, &dag, &missing, &mut valid_latest_msgs).await?;

    // Sealed-floor: LMD-GHOST main-parent selection. Compute the ghost
    // main-parent from the fork-choice tips over this block's justification
    // snapshot, then order parents so the ghost main-parent sorts first
    // (then by block hash for determinism).
    //
    // The bonded-set ("most-slashed" intersection) parent filter that
    // previously occupied the else-arm below was removed. Committee/bonds
    // are now validated against the finalized floor
    // (`Validate::bonds_cache_from_floor`), validator-side and
    // finalization-anchored. A proposer-side parent filter cannot be a consensus-safety
    // mechanism (validators replay declared parents, not fork-choice), so it
    // was redundant. See docs/sealed-floor-merge-v2-status.md.
    let fork_choice_floor = crate::rust::finality::floor::fork_choice_floor(
        &dag,
        &this.block_store,
        valid_latest_msgs.values(),
        BlockMetadata::from_block(&this.approved_block, None, None, None),
        crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
            this.casper_shard_conf.fault_tolerance_threshold_ppm,
        ),
    )
    .await?;
    let fork_choice = this
        .estimator
        .tips_with_latest_messages(
            &mut dag,
            &fork_choice_floor,
            valid_latest_msgs.clone(),
            this.casper_shard_conf.max_number_of_parents,
            Some(this.casper_shard_conf.max_parent_depth),
        )
        .await?;
    // Fork choice's head is where its descent stops, which need not be anyone's
    // latest message, so the main parent is the best-ranked tip that is a
    // candidate.
    let ghost_main_parent = fork_choice
        .tips
        .iter()
        .find(|tip| parent_blocks_list.iter().any(|b| b.block_hash == **tip))
        .cloned();
    if ghost_main_parent.is_none() && !parent_blocks_list.is_empty() {
        tracing::warn!(
            target: "f1r3fly.casper.parent_selection",
            ranked_tips = fork_choice.tips.len(),
            candidates = parent_blocks_list.len(),
            "fork choice ranked none of the candidate parents; the main parent falls back to block-hash order"
        );
    }
    let mut sorted_parents_list = parent_blocks_list;
    sorted_parents_list.sort_by(|a, b| {
        let a_main = ghost_main_parent.as_ref() == Some(&a.block_hash);
        let b_main = ghost_main_parent.as_ref() == Some(&b.block_hash);
        b_main
            .cmp(&a_main)
            .then_with(|| a.block_hash.cmp(&b.block_hash))
    });
    // The candidate set IS the latest-message frontier. Parent selection
    // only ORDERS it (the ghost-first sort above) and never drops tips: a
    // block that merges every tip keeps every branch's state in its cone,
    // and a dropped tip's writes and deploys come back only through a later
    // merge. Fork choice weighs main parents only and the oracle reads main
    // chains and justifications only, so the main parent must be the GHOST
    // head; the other parents carry state, not finality testimony. The block
    // creator's witness block, built only above the floor-distance cap where
    // no merge can be built at all, is the one block that lists fewer.
    let unfiltered_parents = if sorted_parents_list.is_empty() {
        vec![this.approved_block.clone()]
    } else {
        sorted_parents_list
    };

    let unfiltered_parents_count = unfiltered_parents.len();

    // The proposer's OWN latest message, so the caps below can protect it or
    // report dropping it. Dropping it is self-orphaning: this validator's own
    // work leaves its own cone, and nothing else will put it back. Computed
    // ahead of `prefilter_candidates_by_depth` so the pre-filter can mirror
    // the depth cap's own-tip warning for drops that happen before the
    // coverage walk.
    let own_latest_message: Option<BlockHash> = this.validator_id.as_ref().and_then(|id| {
        valid_latest_msgs
            .get(&Bytes::from(id.public_key.bytes.clone()))
            .cloned()
    });

    // #1273: drop candidates the depth cap below would drop anyway before
    // calling `prune_dag_covered_parents`. A latest message far below the
    // frontier is outside the parent-depth window and cannot be kept, but the
    // coverage walk from a recent tip up through the whole gap can still cost
    // hundreds of milliseconds and ~80k metadata reads per snapshot.
    let unfiltered_parents = prefilter_candidates_by_depth(
        &dag,
        unfiltered_parents,
        this.casper_shard_conf.max_parent_depth,
        own_latest_message.as_ref(),
    )?;
    let compacted_parents = prune_dag_covered_parents(&dag, unfiltered_parents)?;

    // C15 / Smell-3: shared wire-convention constant — see
    // `crate::rust::casper::UNLIMITED_PARENTS`.
    // COUNT CAP. Truncation drops tips, so the proposer's own latest message
    // is pulled in right behind the main parent first: losing your own tip to
    // a cap is self-orphaning, and unlike the depth cap below there is no
    // protocol reason to allow it — the block is perfectly valid with your own
    // tip among its parents. The main parent keeps index 0. Only binds on a
    // validator set larger than the cap.
    let mut parents_after_count_limit = compacted_parents;
    if this.casper_shard_conf.max_number_of_parents != crate::rust::casper::UNLIMITED_PARENTS {
        let cap = this.casper_shard_conf.max_number_of_parents as usize;
        if parents_after_count_limit.len() > cap {
            if let Some(own) = &own_latest_message {
                if let Some(idx) = parents_after_count_limit
                    .iter()
                    .position(|b| b.block_hash == *own)
                {
                    if idx >= cap {
                        let own_block = parents_after_count_limit.remove(idx);
                        parents_after_count_limit.insert(1, own_block);
                    }
                }
            }
        }
        parents_after_count_limit.truncate(cap);
    }

    let parents = if this.casper_shard_conf.max_parent_depth != i32::MAX
        && parents_after_count_limit.len() > 1
    {
        let mut parents_with_meta: Vec<(BlockMessage, BlockMetadata)> =
            Vec::with_capacity(parents_after_count_limit.len());
        for b in parents_after_count_limit {
            let meta = dag.lookup_unsafe(&b.block_hash)?;
            parents_with_meta.push((b, meta));
        }

        let depth = this.casper_shard_conf.max_parent_depth as i64;
        // DEPTH CAP. The kept parents may span at most `max_parent_depth`
        // heights; wider is InvalidParents. The window is anchored on fork
        // choice's head, never on the highest parent: a proposer whose own tip
        // ran far ahead of its view of the others would otherwise drop the
        // head, extend its own tip alone, and part its main chain from
        // everyone else's. The parent the window cannot hold is then the
        // proposer's own, and its deploys return only by re-proposal from the
        // pool. Index 0 is the main parent: the sort puts it first and the
        // count cap keeps it there.
        let anchor_index = 0;
        let anchor_number = parents_with_meta[anchor_index].1.block_number;
        let mut nearest_first: Vec<usize> = (0..parents_with_meta.len())
            .filter(|&i| i != anchor_index)
            .collect();
        nearest_first.sort_by(|&a, &b| {
            let distance = |i: usize| (parents_with_meta[i].1.block_number - anchor_number).abs();
            distance(a).cmp(&distance(b)).then_with(|| {
                parents_with_meta[a]
                    .0
                    .block_hash
                    .cmp(&parents_with_meta[b].0.block_hash)
            })
        });
        let mut keep = vec![false; parents_with_meta.len()];
        keep[anchor_index] = true;
        let (mut low, mut high) = (anchor_number, anchor_number);
        for i in nearest_first {
            let number = parents_with_meta[i].1.block_number;
            if high.max(number) - low.min(number) <= depth {
                keep[i] = true;
                low = low.min(number);
                high = high.max(number);
            }
        }

        if let Some(own) = &own_latest_message {
            if let Some(i) = parents_with_meta
                .iter()
                .position(|(b, _)| b.block_hash == *own)
            {
                if !keep[i] {
                    tracing::warn!(
                        target: "f1r3fly.casper.recovery",
                        own_latest = %PrettyPrinter::build_string_bytes(own),
                        own_number = parents_with_meta[i].1.block_number,
                        head_number = anchor_number,
                        max_parent_depth = depth,
                        "this validator's own latest message is outside the parent-depth \
                         window around fork choice's head and cannot be cited: its own work \
                         leaves its own cone and can only return by re-proposal from the pool"
                    );
                }
            }
        }
        let mut kept: Vec<BlockMessage> = Vec::with_capacity(parents_with_meta.len());
        let mut rest: Vec<BlockMessage> = Vec::with_capacity(parents_with_meta.len());
        for (i, (b, _)) in parents_with_meta.into_iter().enumerate() {
            if i == anchor_index {
                kept.push(b);
            } else if keep[i] {
                rest.push(b);
            }
        }
        kept.extend(rest);
        kept
    } else {
        parents_after_count_limit
    };

    let parent_hashes: Vec<BlockHash> = parents.iter().map(|b| b.block_hash.clone()).collect();
    let parent_metas = dag.lookups_unsafe(parent_hashes.clone())?;

    tracing::debug!(
        "Parent selection: {} validators, {} invalid, {} valid, {} unfiltered, {} parents",
        latest_msgs_hashes.len(),
        invalid_latest_msgs.len(),
        valid_latest_msgs.len(),
        unfiltered_parents_count,
        parents.len()
    );

    let on_chain_state = get_on_chain_state(
        this,
        parents
            .first()
            .expect("parents should never be empty after approved block"),
    )
    .await?;

    let justifications = {
        let bonded_validators = &on_chain_state.bonds_map;

        // Include justifications for ALL bonded validators based on their
        // *unfiltered* latest_messages, valid OR invalid. The proposer must
        // satisfy `justification_follows` (T-9.7), which requires every
        // bonded validator to appear in the block's justifications.
        // Filtering to only `valid_latest_metas` here would drop the
        // equivocator's slot from the snapshot, so the proposer's resulting
        // block would lack the equivocator's justification and be flagged
        // `InvalidFollows` downstream — even though parent-selection /
        // fork-choice correctly use `valid_latest_metas` only.
        //
        // This pairs with the LMM-for-invalid-blocks invariant documented
        // at `block-storage/src/rust/dag/block_dag_key_value_storage.rs`'s
        // `new_latest_messages` closure: invalid blocks advance LMM
        // precisely so the equivocator's slot is reachable here, and
        // `justification_follows` (validator-side) plus
        // `check_neglected_equivocations_with_update` (T-9.7 detection)
        // can both work.
        //
        // Two equivocating blocks with the same sender and the same seq num
        // can reach nodes in a different order. LMM advances on
        // `seq_num >= sequence_number`, so the block that arrives second
        // wins, and two nodes can hold different blocks in the
        // equivocator's slot. `justification_follows` checks the set of
        // validators and fork choice uses only valid latest messages, so
        // either block may be cited: `cite_no_twins` cites the one this node
        // did not store as the twin.
        latest_msgs_hashes
            .iter()
            .filter(|(validator, _)| bonded_validators.contains_key(*validator))
            .map(|(validator, hash)| Justification {
                validator: validator.clone(),
                latest_block_hash: hash.clone(),
            })
            .collect::<HashSet<_>>()
    };

    let max_block_num = proto_util::max_block_number_metadata(&parent_metas);

    let max_seq_nums = valid_latest_metas
        .iter()
        .map(
            |(validator, block_metadata): (&Validator, &BlockMetadata)| {
                (validator.clone(), block_metadata.sequence_number as u64)
            },
        )
        .collect::<HashMap<_, _>>();

    let (deploys_in_scope, rejected_in_scope, seeds_in_scope) = {
        let current_dag_generation = this.block_dag_storage.current_generation();
        let snapshot_lfb_hash = dag.last_finalized_block();

        type ScopeSets = (
            Arc<dashmap::DashSet<Bytes>>,
            Arc<dashmap::DashSet<Bytes>>,
            Arc<dashmap::DashMap<Vec<u8>, Vec<Bytes>>>,
        );
        let cached: Option<ScopeSets> = {
            // C16: `deploys_in_scope_cache` is a `parking_lot::Mutex` —
            // no poison propagation, `.lock()` returns the guard
            // directly. The prior `std::sync::Mutex` migration's
            // poison-handling branch has been removed.
            //
            // Merge of dev: cache tuple now carries both the deploys-in-scope
            // and the rejected-in-scope companion set so both can be served
            // out of one cache hit.
            let cache_guard = this.deploys_in_scope_cache.lock();
            cache_guard.as_ref().and_then(
                |(gen, cached_lfb, cached_parents, deploys_set, rejected_set, seeds)| {
                    if deploy_scope_cache_key_matches(
                        *gen,
                        cached_lfb,
                        cached_parents,
                        current_dag_generation,
                        &snapshot_lfb_hash,
                        &parent_hashes,
                    ) {
                        Some((deploys_set.clone(), rejected_set.clone(), seeds.clone()))
                    } else {
                        None
                    }
                },
            )
        };

        if let Some(sets) = cached {
            sets
        } else {
            // P2-9: checked arithmetic — alignment with T-9.14.
            let current_block_number = max_block_num.checked_add(1).ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "max_block_num overflow: {} + 1 wraps i64",
                    max_block_num
                ))
            })?;
            let earliest_block_number =
                current_block_number - on_chain_state.shard_conf.deploy_lifespan;

            // Propagate storage errors out of the walk. Silent
            // `.unwrap_or_default()` here is a correctness bug: a
            // transient storage failure on a single parent would shrink
            // `deploys_in_scope`, which could then admit a
            // duplicate-signature deploy past `InvalidRepeatDeploy`
            // detection.
            let all_deploys = Arc::new(dashmap::DashSet::new());
            let all_rejected = Arc::new(dashmap::DashSet::new());
            let all_seeds = Arc::new(dashmap::DashMap::new());
            in_blocking(|| -> Result<(), CasperError> {
                let mut traversal_result: Vec<BlockHash> = Vec::new();
                proto_util::walk_blocks_in_scope(
                    &dag,
                    parent_metas,
                    earliest_block_number,
                    proto_util::UnheldParent::SkipSettled,
                    |hash| {
                        traversal_result.push(hash.clone());
                        Ok(false)
                    },
                )?;

                for block_hash in traversal_result {
                    let scope = this
                        .block_store
                        .deploys_for_scope(&block_hash)?
                        .ok_or_else(|| {
                            CasperError::RuntimeError(format!(
                                "Missing block {} during deploys_in_scope traversal",
                                PrettyPrinter::build_string_bytes(&block_hash)
                            ))
                        })?;
                    for identity in scope.identities.iter() {
                        let deploy_sig: Bytes = identity.sig.clone().into();
                        let mut holders = all_seeds
                            .entry(identity.seed.clone())
                            .or_insert_with(Vec::new);
                        if !holders.contains(&deploy_sig) {
                            holders.push(deploy_sig.clone());
                        }
                        drop(holders);
                        all_deploys.insert(deploy_sig);
                    }
                    // Merge of dev: a deploy that was executed in this block
                    // and rejected by a descendant merge contributes to the
                    // rejected_in_scope set. The block creator and validator
                    // intersect this with deploys_in_scope to decide
                    // re-inclusion eligibility for merge-rejected deploys.
                    if let Some(rejected) = scope.rejected {
                        for sig in rejected.iter() {
                            all_rejected.insert(sig.clone().into());
                        }
                    }
                }
                Ok(())
            })?;

            // C16: parking_lot::Mutex — no poison propagation.
            let mut cache_guard = this.deploys_in_scope_cache.lock();
            *cache_guard = Some((
                current_dag_generation,
                snapshot_lfb_hash,
                parent_hashes.clone(),
                all_deploys.clone(),
                all_rejected.clone(),
                all_seeds.clone(),
            ));
            (all_deploys, all_rejected, all_seeds)
        }
    };
    let deploys_in_scope_len = deploys_in_scope.len();
    let deploys_in_scope_sig_bytes_estimate =
        (deploys_in_scope_len as f64) * DEPLOY_SIG_BYTES_ESTIMATE;
    metrics::gauge!(DEPLOYS_IN_SCOPE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
        .set(deploys_in_scope_len as f64);
    metrics::gauge!(
        DEPLOYS_IN_SCOPE_SIG_BYTES_ESTIMATE_METRIC,
        "source" => CASPER_METRICS_SOURCE
    )
    .set(deploys_in_scope_sig_bytes_estimate);

    let mut invalid_blocks = HashMap::new();
    for justification in &justifications {
        if let Some(metadata) = dag.lookup(&justification.latest_block_hash)? {
            if metadata.is_invalid() {
                invalid_blocks.insert(metadata.block_hash, metadata.sender);
            }
        }
    }
    let last_finalized_block = dag.last_finalized_block();
    record_dag_cardinality_metrics(&dag);
    let chain_id = this.block_dag_storage.genesis_hash()?.ok_or_else(|| {
        CasperError::RuntimeError(
            "the genesis hash is unknown, so the node's chain identity is unknown".to_string(),
        )
    })?;

    let mut snapshot = CasperSnapshot {
        chain_id,
        dag,
        last_finalized_block,
        parents,
        justifications,
        invalid_blocks,
        deploys_in_scope,
        rejected_in_scope,
        seeds_in_scope,
        max_block_num,
        max_seq_nums,
        on_chain_state,
    };
    cite_no_twins(&mut snapshot)?;
    Ok(snapshot)
}

/// A twin's contents are unjudged, and a node that received an invalid twin
/// first refused it and can never hold it, so a block citing one may be a
/// block that node can never add. An equivocator's slot therefore cites the
/// sender's block at the twin's sequence number that is no twin: this node
/// validated it, or holds it as settled history.
fn cite_no_twins(snapshot: &mut CasperSnapshot) -> Result<(), CasperError> {
    let cited_twins: Vec<Justification> = snapshot
        .justifications
        .iter()
        .filter(|justification| {
            snapshot
                .invalid_blocks
                .contains_key(&justification.latest_block_hash)
        })
        .cloned()
        .collect();
    for twin in cited_twins {
        let twin_meta = snapshot.dag.lookup_unsafe(&twin.latest_block_hash)?;
        let mut untwinned = Vec::new();
        for hash in snapshot
            .dag
            .blocks_at(&twin_meta.sender, twin_meta.sequence_number)?
        {
            if !snapshot.dag.lookup_unsafe(&hash)?.is_invalid() {
                untwinned.push(hash);
            }
        }
        let honest = untwinned.into_iter().min().ok_or_else(|| {
            CasperError::RuntimeError(format!(
                "equivocation {} is held without a block of its sender at its sequence \
                 number that is no equivocation",
                PrettyPrinter::build_string_bytes(&twin.latest_block_hash)
            ))
        })?;
        snapshot.invalid_blocks.remove(&twin.latest_block_hash);
        snapshot.justifications.remove(&twin);
        snapshot.justifications.insert(Justification {
            validator: twin.validator,
            latest_block_hash: honest,
        });
    }
    Ok(())
}

pub(crate) async fn estimator(
    this: &MultiParentCasperImpl,
    dag: &mut KeyValueDagRepresentation,
) -> Result<Vec<BlockHash>, CasperError> {
    // Phase 12 (PERF-5): use `into_iter` to consume the already-owned
    // `imbl::HashMap` rather than re-cloning every pair.
    let latest_message_hashes: HashMap<Validator, BlockHash> =
        dag.latest_message_hashes().into_iter().collect();
    let invalid_latest_messages =
        dag.invalid_latest_messages_from_hashes(&latest_message_hashes)?;

    // A slot the validator never signed is the genesis placeholder: a tip here
    // makes `show_main_chain` return a chain rooted at height 0.
    let mut valid_latest: HashMap<Validator, BlockHash> =
        HashMap::with_capacity(latest_message_hashes.len());
    for (validator, hash) in latest_message_hashes.iter() {
        if invalid_latest_messages.contains_key(validator) {
            continue;
        }
        if dag.own_testimony(validator, hash)?.is_none() {
            continue;
        }
        valid_latest.insert(validator.clone(), hash.clone());
    }

    if valid_latest.is_empty() {
        Ok(vec![this.approved_block.block_hash.clone()])
    } else {
        let unique_hashes: HashSet<BlockHash> = valid_latest.values().cloned().collect();
        Ok(unique_hashes.into_iter().collect())
    }
}

pub(crate) async fn get_on_chain_state(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
) -> Result<OnChainCasperState, CasperError> {
    let cache_key = block.body.state.post_state_hash.to_vec();
    let (cached_hit, cache_len) = {
        let cache = this.active_validators_cache.lock().await;
        (cache.get(&cache_key).cloned(), cache.len())
    };
    if let Some(cached) = cached_hit {
        metrics::gauge!(ACTIVE_VALIDATORS_CACHE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(cache_len as f64);
        let bm = &block.body.state.bonds;
        return Ok(OnChainCasperState {
            shard_conf: this.casper_shard_conf.clone(),
            bonds_map: bm
                .iter()
                .map(|v| (v.validator.clone(), v.stake.to_bigint()))
                .collect::<HashMap<_, _>>(),
            active_validators: cached,
        });
    }

    let root_held = this.v6.is_none()
        || this.runtime_manager.has_root(
            &rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash::from_bytes_prost(
                &block.body.state.post_state_hash,
            ),
        )?;
    let fetched = if root_held {
        this.runtime_manager
            .get_active_validators(&block.body.state.post_state_hash)
            .await?
    } else {
        block
            .body
            .state
            .bonds
            .iter()
            .map(|b| b.validator.clone())
            .collect()
    };

    let av = {
        let mut cache = this.active_validators_cache.lock().await;
        if cache.len() >= this.casper_shard_conf.active_validators_cache_max_entries {
            if let Some(first_key) = cache.keys().next().cloned() {
                cache.remove(&first_key);
            }
        }
        let entry = cache
            .entry(cache_key)
            .or_insert_with(|| fetched.clone())
            .clone();
        let cache_len = cache.len();
        metrics::gauge!(ACTIVE_VALIDATORS_CACHE_SIZE_METRIC, "source" => CASPER_METRICS_SOURCE)
            .set(cache_len as f64);
        entry
    };

    let bm = &block.body.state.bonds;

    Ok(OnChainCasperState {
        shard_conf: this.casper_shard_conf.clone(),
        bonds_map: bm
            .iter()
            .map(|v| (v.validator.clone(), v.stake.to_bigint()))
            .collect::<HashMap<_, _>>(),
        active_validators: av,
    })
}

#[cfg(test)]
mod tests {
    use block_storage::rust::dag::block_dag_key_value_storage::{
        BlockDagKeyValueStorage, InsertMode,
    };
    use models::rust::block_implicits;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    use super::{
        committee_exit_proof_matches, deploy_scope_cache_key_matches,
        prefilter_candidates_by_depth, prune_dag_covered_parents, CommitteeExitProof,
    };

    #[test]
    fn deploy_scope_cache_key_includes_selected_parents() {
        let lfb = prost::bytes::Bytes::from_static(b"lfb");
        let parent_a = prost::bytes::Bytes::from_static(b"a");
        let parent_b = prost::bytes::Bytes::from_static(b"b");

        assert!(deploy_scope_cache_key_matches(
            7,
            &lfb,
            std::slice::from_ref(&parent_a),
            7,
            &lfb,
            std::slice::from_ref(&parent_a)
        ));
        assert!(!deploy_scope_cache_key_matches(
            7,
            &lfb,
            std::slice::from_ref(&parent_a),
            7,
            &lfb,
            std::slice::from_ref(&parent_b)
        ));
        assert!(!deploy_scope_cache_key_matches(
            7,
            &lfb,
            &[parent_a.clone(), parent_b.clone()],
            7,
            &lfb,
            &[parent_b, parent_a]
        ));
    }

    #[test]
    fn snapshot_parent_candidates_only_retire_finalized_blocks_below_the_floor() {
        use super::{is_retirable_candidate, BlockMetadata, Floor};
        let block = block_implicits::get_random_block_default();
        let mut meta = BlockMetadata::from_block(&block, None, None, Some(true));
        let floor = Floor {
            hash: block.block_hash.clone(),
            block_number: 10,
        };
        meta.block_number = 10;
        assert!(!is_retirable_candidate(&meta, &floor));
        meta.block_hash = prost::bytes::Bytes::from_static(b"sibling");
        assert!(!is_retirable_candidate(&meta, &floor));
        meta.block_number = 11;
        assert!(!is_retirable_candidate(&meta, &floor));
        meta.block_number = 9;
        assert!(is_retirable_candidate(&meta, &floor));
        meta.finalized = false;
        assert!(!is_retirable_candidate(&meta, &floor));
    }

    #[test]
    fn cached_committee_exit_proof_requires_same_latest_and_a_floor_at_or_above_proof() {
        use super::{BlockMetadata, Floor};

        let block = block_implicits::get_random_block_default();
        let meta = BlockMetadata::from_block(&block, None, None, Some(true));
        let floor = Floor {
            hash: block.block_hash.clone(),
            block_number: 10,
        };
        let mut proof = CommitteeExitProof {
            latest_hash: meta.block_hash.clone(),
            floor_hash: block.block_hash.clone(),
            floor_number: 9,
        };
        assert!(committee_exit_proof_matches(&proof, &meta, &floor));
        proof.floor_number = 10;
        assert!(committee_exit_proof_matches(&proof, &meta, &floor));
        proof.floor_number = 11;
        assert!(!committee_exit_proof_matches(&proof, &meta, &floor));
        proof.floor_number = 9;
        proof.latest_hash = prost::bytes::Bytes::from_static(b"other");
        assert!(!committee_exit_proof_matches(&proof, &meta, &floor));
    }

    #[tokio::test]
    async fn snapshot_parent_candidates_require_exit_evidence_when_history_is_missing() {
        let mut kvm = InMemoryStoreManager::new();
        let storage = BlockDagKeyValueStorage::new(&mut kvm).await.unwrap();
        let mut genesis = block_implicits::get_random_block_default();
        genesis.body.state.block_number = 0;
        genesis.header.parents_hash_list.clear();
        storage.insert(&genesis, InsertMode::Approved).unwrap();
        let dag = storage.get_representation().unwrap();
        let latest = super::BlockMetadata::from_block(&genesis, None, None, Some(true));
        let missing = prost::bytes::Bytes::from_static(b"missing history");
        assert!(dag.lookup(&missing).unwrap().is_none());
        assert!(!super::left_committee_after(&dag, &missing, &latest).unwrap());
    }

    #[tokio::test]
    async fn snapshot_parent_candidates_keep_a_finalized_body_until_it_is_missing() {
        use block_storage::rust::key_value_block_store::KeyValueBlockStore;
        use models::rust::block_metadata::BlockMetadata;

        let mut kvm = InMemoryStoreManager::new();
        let store = KeyValueBlockStore::create_from_kvm(&mut kvm).await.unwrap();
        let block = block_implicits::get_random_block(
            Some(1),
            Some(1),
            None,
            None,
            None,
            None,
            None,
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            None,
        );
        let meta = BlockMetadata::from_block(&block, None, None, Some(true));
        let latest = [(meta.sender.clone(), meta)].into_iter().collect();
        store.put_block_message(&block).unwrap();

        let (parents, missing) = super::load_parent_bodies(&store, &latest).unwrap();
        assert_eq!(parents.len(), 1);
        assert_eq!(parents[0].block_hash, block.block_hash);
        assert!(missing.is_empty());

        assert!(store.discard_stored(&block.block_hash).unwrap());
        let (parents, missing) = super::load_parent_bodies(&store, &latest).unwrap();
        assert!(parents.is_empty());
        assert_eq!(missing.len(), 1);
        assert_eq!(missing[0].block_hash, block.block_hash);
    }

    #[tokio::test]
    async fn parent_selection_prunes_dag_covered_parents() {
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
            .await
            .expect("dag storage");

        let genesis = block_implicits::get_random_block(
            Some(0),
            Some(0),
            None,
            None,
            None,
            None,
            Some(0),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );
        let left = block_implicits::get_random_block(
            Some(1),
            Some(1),
            None,
            None,
            None,
            None,
            Some(1),
            Some(vec![genesis.block_hash.clone()]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );
        let right = block_implicits::get_random_block(
            Some(1),
            Some(2),
            None,
            None,
            None,
            None,
            Some(1),
            Some(vec![genesis.block_hash.clone()]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );
        let seal = block_implicits::get_random_block(
            Some(2),
            Some(3),
            None,
            None,
            None,
            None,
            Some(2),
            Some(vec![left.block_hash.clone(), right.block_hash.clone()]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );
        let left_child = block_implicits::get_random_block(
            Some(3),
            Some(4),
            None,
            None,
            None,
            None,
            Some(3),
            Some(vec![seal.block_hash.clone()]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );
        let right_child = block_implicits::get_random_block(
            Some(3),
            Some(5),
            None,
            None,
            None,
            None,
            Some(3),
            Some(vec![seal.block_hash.clone()]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );

        dag_storage
            .insert(&genesis, InsertMode::Approved)
            .expect("insert genesis");
        for block in [&left, &right, &seal, &left_child, &right_child] {
            dag_storage
                .insert(block, InsertMode::Normal)
                .expect("insert block");
        }

        let dag = dag_storage.get_representation().expect("dag");
        let pruned =
            prune_dag_covered_parents(&dag, vec![left.clone(), seal.clone(), right.clone()])
                .expect("prune parents");
        assert_eq!(pruned.len(), 1);
        assert_eq!(pruned[0].block_hash, seal.block_hash);

        let siblings = prune_dag_covered_parents(&dag, vec![left.clone(), right.clone()])
            .expect("keep siblings");
        assert_eq!(
            siblings
                .iter()
                .map(|block| block.block_hash.clone())
                .collect::<Vec<_>>(),
            vec![left.block_hash.clone(), right.block_hash.clone()]
        );

        let diverged_from_seal =
            prune_dag_covered_parents(&dag, vec![left_child.clone(), right_child.clone(), seal])
                .expect("keep common anchor without single covering parent");
        assert_eq!(diverged_from_seal.len(), 3);
        assert_eq!(diverged_from_seal[0].block_hash, left_child.block_hash);
        assert_eq!(diverged_from_seal[1].block_hash, right_child.block_hash);

        // A coverage walk that leaves the held blocks proves nothing: keep the
        // parent set whole rather than collapsing or failing.
        let unheld = block_implicits::get_random_block(
            Some(1),
            Some(9),
            None,
            None,
            None,
            None,
            Some(1),
            Some(vec![
                prost::bytes::Bytes::from_static(b"never-downloaded").into()
            ]),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );
        dag_storage
            .insert(&unheld, InsertMode::Normal)
            .expect("insert block whose parent is not held");
        let dag = dag_storage.get_representation().expect("dag");

        let unprovable = prune_dag_covered_parents(&dag, vec![unheld.clone(), left.clone()])
            .expect("an unprovable coverage walk must not fail the snapshot");
        assert_eq!(
            unprovable.len(),
            2,
            "neither parent proves coverage, so the set is kept whole"
        );
    }

    // #1273 regression: a candidate whose height is outside the parent-depth
    // window must be dropped before `prune_dag_covered_parents` runs, so the
    // coverage walk does not traverse the whole gap for a candidate the depth
    // cap would drop anyway.
    #[tokio::test]
    async fn prefilter_drops_stale_candidate_outside_depth_window() {
        let mut kvm = InMemoryStoreManager::new();
        let dag_storage = BlockDagKeyValueStorage::new(&mut kvm)
            .await
            .expect("dag storage");

        let genesis = block_implicits::get_random_block(
            Some(0),
            Some(0),
            None,
            None,
            None,
            None,
            Some(0),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            Some(Vec::new()),
            None,
            Some("test".to_string()),
            None,
        );
        dag_storage
            .insert(&genesis, InsertMode::Approved)
            .expect("insert genesis");

        // A single-chain spine from genesis up to height 20. Each block
        // descends from the one before. The stale candidate sits at height 5,
        // the fork-choice head at height 20.
        let mut spine = vec![genesis.clone()];
        for h in 1..=20_i64 {
            let prev = spine.last().unwrap().block_hash.clone();
            let block = block_implicits::get_random_block(
                Some(h),
                Some(h as i32),
                None,
                None,
                None,
                None,
                Some(h),
                Some(vec![prev]),
                Some(Vec::new()),
                Some(Vec::new()),
                Some(Vec::new()),
                None,
                Some("test".to_string()),
                None,
            );
            dag_storage
                .insert(&block, InsertMode::Normal)
                .expect("insert spine block");
            spine.push(block);
        }
        let stale = spine[5].clone();
        let head = spine[20].clone();
        let dag = dag_storage.get_representation().expect("dag");

        // max_parent_depth = 5; |20 - 5| = 15 > 5, so the stale candidate is
        // outside the window around the head and must be dropped.
        let kept = prefilter_candidates_by_depth(&dag, vec![head.clone(), stale.clone()], 5, None)
            .expect("prefilter");
        assert_eq!(kept.len(), 1, "stale candidate must be pre-filtered");
        assert_eq!(kept[0].block_hash, head.block_hash, "head is kept");

        // max_parent_depth = i32::MAX is the "no cap" sentinel; nothing is
        // filtered, matching the depth cap's own passthrough.
        let uncapped =
            prefilter_candidates_by_depth(&dag, vec![head.clone(), stale.clone()], i32::MAX, None)
                .expect("prefilter uncapped");
        assert_eq!(uncapped.len(), 2, "uncapped depth preserves all candidates");

        // A candidate inside the window stays. head at 20, mid at 18, depth 5
        // → |20 - 18| = 2 <= 5.
        let mid = spine[18].clone();
        let in_window =
            prefilter_candidates_by_depth(&dag, vec![head.clone(), mid.clone()], 5, None)
                .expect("prefilter in-window");
        assert_eq!(in_window.len(), 2);
        assert_eq!(in_window[0].block_hash, head.block_hash);
        assert_eq!(in_window[1].block_hash, mid.block_hash);

        // Single-candidate input is a passthrough; guards against regressing
        // the invariant that the main parent never drops out of its own slot.
        let anchor_preserved = prefilter_candidates_by_depth(&dag, vec![head.clone()], 5, None)
            .expect("prefilter single candidate");
        assert_eq!(anchor_preserved.len(), 1);
        assert_eq!(anchor_preserved[0].block_hash, head.block_hash);

        // When the dropped candidate is the proposer's own latest message,
        // the pre-filter still drops it (own-tip protection lives in the
        // count cap, not here) but mirrors the depth cap's warning. We
        // cannot easily assert the tracing output here, so we just confirm
        // the drop still happens with `own_latest_message` pointing at it.
        let own = stale.block_hash.clone();
        let kept_with_own =
            prefilter_candidates_by_depth(&dag, vec![head.clone(), stale.clone()], 5, Some(&own))
                .expect("prefilter with own-latest");
        assert_eq!(
            kept_with_own.len(),
            1,
            "stale is dropped even when it is the proposer's own tip"
        );
        assert_eq!(kept_with_own[0].block_hash, head.block_hash);
    }
}
