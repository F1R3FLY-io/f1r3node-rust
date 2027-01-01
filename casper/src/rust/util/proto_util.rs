// See casper/src/main/scala/coop/rchain/casper/util/ProtoUtil.scala

use std::collections::{HashSet, VecDeque};

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use crypto::rust::hash::blake2b256::Blake2b256;
use crypto::rust::signatures::signed::Signed;
use models::casper::{BondInfo, JustificationInfo};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{
    BlockCommitment, BlockMessage, Body, Bond, DeployData, EquivocationEvidence, EvidenceLink,
    HandoffRecord, Header, Justification, JustificationEntry, ProcessedDeploy,
    ProcessedSystemDeploy, RejectedDeploy, SlashEvidence, Statement, StatementKind, StatementProof,
    SystemDeployData, UnheardProof,
};
use models::rust::validator::Validator;
use num_bigint::BigInt;
use rholang::rust::interpreter::deploy_parameters::DeployParameters;
use shared::rust::dag::observation_work::{NoopWork, WorkMeter};
use shared::rust::store::key_value_store::{KvStoreError, MissingBlockContext};
use shared::rust::token_amount::TokenAmount;
use shared::rust::ByteString;

use crate::rust::errors::CasperError;

pub fn get_main_chain_until_depth(
    block_store: &KeyValueBlockStore,
    dag: &KeyValueDagRepresentation,
    mut current: BlockMessage,
    depth: i32,
) -> Result<Vec<BlockMessage>, KvStoreError> {
    let min_height = block_number(&current).saturating_sub(i64::from(depth) - 1);
    let mut chain = Vec::new();
    while block_number(&current) > min_height {
        let parents = &current.header.parents_hash_list;
        let Some(main_parent) = parents.first() else {
            break;
        };
        if parents.len() > 1
            && dag
                .block_number(main_parent)?
                .is_some_and(|h| h < min_height)
        {
            break;
        }
        let parent = block_store
            .get(main_parent)?
            .ok_or_else(|| KvStoreError::MissingBlock {
                hash: main_parent.clone(),
                context: MissingBlockContext::new("get_main_chain_until_depth"),
            })?;
        if !(min_height..block_number(&current)).contains(&block_number(&parent)) {
            break;
        }
        chain.push(current);
        current = parent;
    }
    chain.push(current);
    Ok(chain)
}

pub fn creator_justification_block_message(block: &BlockMessage) -> Option<Justification> {
    block
        .justifications
        .iter()
        .find(|j| j.validator == block.sender)
        .cloned()
}

pub fn creator_justification_block_metadata(block: &BlockMetadata) -> Option<Justification> {
    block
        .justifications
        .iter()
        .find(|j| j.validator == block.sender)
        .cloned()
}

/// Get creator justification as list until goal in memory
/// Since the creator justification is unique, we don't need to return a list.
/// However, the bfTraverseF requires a list to be returned.
/// When we reach the goalFunc, we return an empty list.
pub fn get_creator_justification_as_list_until_goal_in_memory(
    dag: &KeyValueDagRepresentation,
    block_hash: &BlockHash,
    goal_func: impl Fn(&BlockHash) -> bool,
) -> Result<Vec<BlockHash>, KvStoreError> {
    match dag.lookup(block_hash)? {
        Some(block) => {
            // Find creator justification hash
            let creator_justification = block
                .justifications
                .iter()
                .find(|j| j.validator == block.sender)
                .map(|j| &j.latest_block_hash);

            match creator_justification {
                Some(creator_justification_hash) => {
                    // Look up creator justification metadata
                    match dag.lookup(creator_justification_hash)? {
                        Some(creator_justification) => {
                            // Check if goal is reached
                            if goal_func(&creator_justification.block_hash) {
                                Ok(Vec::new())
                            } else {
                                Ok(vec![creator_justification.block_hash.clone()])
                            }
                        }
                        None => Ok(Vec::new()),
                    }
                }
                None => Ok(Vec::new()),
            }
        }
        None => Ok(Vec::new()),
    }
}

/// Get weight map from a block message
pub fn weight_map(
    block_message: &BlockMessage,
) -> std::collections::HashMap<prost::bytes::Bytes, BigInt> {
    weight_map_from_state(&block_message.body.state)
}

/// Get weight map from a state
fn weight_map_from_state(
    state: &models::rust::casper::protocol::casper_message::F1r3flyState,
) -> std::collections::HashMap<prost::bytes::Bytes, BigInt> {
    state
        .bonds
        .iter()
        .map(|bond| (bond.validator.clone(), bond.stake.to_bigint()))
        .collect()
}

/// Get total weight from a weight map
pub fn weight_map_total(weights: &std::collections::HashMap<ByteString, BigInt>) -> BigInt {
    weights.values().sum()
}

/// Get minimum total validator weight
pub fn min_total_validator_weight(
    dag: &mut KeyValueDagRepresentation,
    block_hash: &BlockHash,
    max_clique_min_size: i32,
) -> Result<BigInt, KvStoreError> {
    dag.lookup(block_hash).map(|block_metadata_opt| {
        let block_metadata = block_metadata_opt.expect("Block metadata should exist");
        let mut sorted_weights: Vec<BigInt> = block_metadata
            .weight_map
            .values()
            .map(TokenAmount::to_bigint)
            .collect();
        sorted_weights.sort();
        sorted_weights
            .iter()
            .take(max_clique_min_size as usize)
            .sum()
    })
}

/// Get main parent of a block
pub fn main_parent(
    block_store: &KeyValueBlockStore,
    block_message: &BlockMessage,
) -> Result<Option<BlockMessage>, KvStoreError> {
    match block_message.header.parents_hash_list.first() {
        Some(parent_hash) => block_store.get(parent_hash),
        None => Ok(None),
    }
}

/// Get weight from validator by dag
pub fn weight_from_validator_by_dag(
    dag: &mut KeyValueDagRepresentation,
    block_hash: &BlockHash,
    validator: &Validator,
) -> Result<BigInt, KvStoreError> {
    weight_from_validator_by_dag_metered(&NoopWork, dag, block_hash, validator)
}

pub fn weight_from_validator_by_dag_metered<W: WorkMeter>(
    meter: &W,
    dag: &mut KeyValueDagRepresentation,
    block_hash: &BlockHash,
    validator: &Validator,
) -> Result<BigInt, KvStoreError> {
    // On the fork-choice BFS a traversed block — or its main parent, read for
    // the weight map — can be absent from the metadata index: a sync/prune
    // window, or, on an LFS-restored node, a parent below the restore horizon
    // (held as a hash only, never indexed). Absence is a statement about THIS
    // node's history, never about the block being judged: `MissingBlock`
    // collapses to `BlockNotHeld` and the pipeline defers the block for
    // fetch-and-retry, where a `KeyNotFound` hard-failed admission (the #306
    // storm on restored joiners and observers). No backtrace in the context —
    // this is a hot path with exactly one caller (`estimator::build_scores_map`).
    meter.lookup()?;
    let block_metadata = dag
        .lookup(block_hash)?
        .ok_or_else(|| KvStoreError::MissingBlock {
            hash: block_hash.clone(),
            context: MissingBlockContext::new("weight_from_validator_by_dag: traversed block"),
        })?;

    // Try to get parent's weight for this validator
    match block_metadata.parents.first() {
        Some(parent_hash) => {
            // Look up parent
            meter.lookup()?;
            let parent_metadata =
                dag.lookup(parent_hash)?
                    .ok_or_else(|| KvStoreError::MissingBlock {
                        hash: parent_hash.clone(),
                        context: MissingBlockContext::new(
                            "weight_from_validator_by_dag: main parent",
                        ),
                    })?;
            // Return validator's weight from parent or 0 if not found
            Ok(parent_metadata
                .weight_map
                .get(validator)
                .map(TokenAmount::to_bigint)
                .unwrap_or_default())
        }
        None => {
            // No parents (genesis) - use current block's weight map
            Ok(block_metadata
                .weight_map
                .get(validator)
                .map(TokenAmount::to_bigint)
                .unwrap_or_default())
        }
    }
}

/// Get weight from validator
pub fn weight_from_validator(
    block_store: &KeyValueBlockStore,
    b: &BlockMessage,
    validator: &prost::bytes::Bytes,
) -> Result<BigInt, KvStoreError> {
    // A block's own bonds are written by its sender, so they never decide its
    // weight: a parentless block carries none here (`Validate::
    // block_sender_has_weight` judges it against the genesis). A main parent this
    // node does not hold leaves the weight unknown, never self-asserted.
    let Some(parent_hash) = b.header.parents_hash_list.first() else {
        return Ok(BigInt::from(0));
    };
    let parent = block_store
        .get(parent_hash)?
        .ok_or_else(|| KvStoreError::MissingBlock {
            hash: parent_hash.clone(),
            context: MissingBlockContext::new("weight_from_validator: main parent"),
        })?;

    Ok(weight_map(&parent)
        .get(validator)
        .cloned()
        .unwrap_or_default())
}

/// Get weight from sender
pub fn weight_from_sender(
    block_store: &KeyValueBlockStore,
    b: &BlockMessage,
) -> Result<BigInt, KvStoreError> {
    weight_from_validator(block_store, b, &b.sender)
}

pub fn parent_hashes(block: &BlockMessage) -> Vec<prost::bytes::Bytes> {
    block.header.parents_hash_list.to_vec()
}

pub fn get_parents(block_store: &KeyValueBlockStore, block: &BlockMessage) -> Vec<BlockMessage> {
    parent_hashes(block)
        .iter()
        .map(|bytes| block_store.get_unsafe(bytes))
        .collect()
}

/// The metadata of every parent, or [`CasperError::BlockNotHeld`] naming the
/// first parent this node does not have.
///
/// A node restored from a sync anchor holds no history below it, so the walks
/// that call this can legitimately reach a parent it will never have. That is a
/// fact about the node, not about the block being validated, and it must stay
/// distinguishable from a storage fault: the caller turns the latter into a
/// slashable verdict against the block's proposer.
pub fn get_parents_metadata(
    dag: &KeyValueDagRepresentation,
    block: &BlockMetadata,
) -> Result<Vec<BlockMetadata>, CasperError> {
    block
        .parents
        .iter()
        .map(|parent| {
            dag.lookup(parent)
                .map_err(CasperError::from)?
                .ok_or_else(|| {
                    CasperError::BlockNotHeld(
                        parent.clone(),
                        MissingBlockContext::new("get_parents_metadata"),
                    )
                })
        })
        .collect()
}

/// How a walk treats a parent this node does not hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnheldParent {
    /// Verdict walks: surfaced as `BlockNotHeld` — a swallowed gap admits a
    /// repeated deploy.
    Surface,
    /// Live-decision walks: settled ancestry below the restore horizon,
    /// skipped with a warn. Under an undersized block floor the skip
    /// under-fills the proposer's dedup window — self-harm, not a safety
    /// hole.
    SkipSettled,
}

/// Breadth-first walk from `start` down the parent edges, over the blocks at
/// or above `block_number`. The start blocks are always visited. `visit` sees
/// each block once, in breadth-first order, and stops the walk by returning
/// `true`; that block is the result.
///
/// A parent is resolved when the walk first reaches it: one metadata row per
/// block, read only for a parent that is not yet queued and whose height in
/// the in-memory index is inside the window (#776). Reading every parent of
/// every visited block made one walk cost ~window·n² rows of size O(n).
/// A parent without a metadata row meets the unheld policy at that point and
/// is never queued, so `visit` only sees held blocks, and a `Surface` walk
/// fails before any later block can match.
pub fn walk_blocks_in_scope<F>(
    dag: &KeyValueDagRepresentation,
    start: impl IntoIterator<Item = BlockMetadata>,
    block_number: i64,
    on_unheld: UnheldParent,
    mut visit: F,
) -> Result<Option<BlockHash>, CasperError>
where
    F: FnMut(&BlockHash) -> Result<bool, CasperError>,
{
    let mut visited: HashSet<BlockHash> = HashSet::new();
    let mut queue: VecDeque<(BlockHash, Vec<BlockHash>)> = VecDeque::new();
    for meta in start {
        if visited.insert(meta.block_hash.clone()) {
            queue.push_back((meta.block_hash, meta.parents));
        }
    }
    while let Some((current, parents)) = queue.pop_front() {
        if visit(&current)? {
            return Ok(Some(current));
        }
        for parent in parents {
            if visited.contains(&parent) {
                continue;
            }
            match dag.block_number(&parent)? {
                Some(number) if number < block_number => {}
                Some(_) => match dag.lookup(&parent).map_err(CasperError::from)? {
                    Some(meta) => {
                        visited.insert(parent.clone());
                        queue.push_back((parent, meta.parents));
                    }
                    None => unheld_in_scope(&parent, &current, block_number, on_unheld)?,
                },
                None => unheld_in_scope(&parent, &current, block_number, on_unheld)?,
            }
        }
    }
    Ok(None)
}

/// The name seeds among `deploys` (seed, sig) that the seed carrier index
/// cannot clear: some carrier of another sig with that seed is indexed, so
/// only an ancestor scan from `scan_start` can tell whether it is on the
/// scanned lineage. `None` when the index does not cover a window starting at
/// `scan_start` (below its watermark or prune cutoff), so every seed must be
/// scanned.
pub fn seeds_needing_scan<'a>(
    dag: &KeyValueDagRepresentation,
    deploys: impl IntoIterator<Item = (&'a Vec<u8>, &'a [u8])>,
    scan_start: i64,
) -> Result<Option<HashSet<Vec<u8>>>, CasperError> {
    let start = scan_start.max(0);
    let covers = |bound: Option<i64>| bound.is_none_or(|b| b <= start);
    let watermark_covers = dag
        .carrier_index_seed_watermark()?
        .is_some_and(|w| w <= start);
    if !watermark_covers || !covers(dag.carrier_index_prune_cutoff()?) {
        return Ok(None);
    }
    let mut needing = HashSet::new();
    for (seed, sig) in deploys {
        if !dag.carrier_index_seed_proves_unshared(seed, sig)? {
            needing.insert(seed.clone());
        }
    }
    // A prune walk runs concurrently and records its cutoff before removing
    // rows; a cutoff that moved past the window voids the absences read.
    if !covers(dag.carrier_index_prune_cutoff()?) {
        return Ok(None);
    }
    Ok(Some(needing))
}

fn unheld_in_scope(
    parent: &BlockHash,
    child: &BlockHash,
    block_number: i64,
    on_unheld: UnheldParent,
) -> Result<(), CasperError> {
    match on_unheld {
        UnheldParent::Surface => Err(CasperError::BlockNotHeld(
            parent.clone(),
            MissingBlockContext::new("walk_blocks_in_scope"),
        )),
        UnheldParent::SkipSettled => {
            tracing::warn!(
                parent = %PrettyPrinter::build_string_bytes(parent),
                child = %PrettyPrinter::build_string_bytes(child),
                earliest_wanted = block_number,
                "in-scope walk skipped an unheld parent: settled ancestry below \
                 a restore horizon, or an undersized block floor"
            );
            Ok(())
        }
    }
}

pub fn deploys(block: &BlockMessage) -> Vec<ProcessedDeploy> { block.body.deploys.clone() }

pub fn system_deploys(block: &BlockMessage) -> Vec<ProcessedSystemDeploy> {
    block.body.system_deploys.clone()
}

pub fn post_state_hash(block: &BlockMessage) -> prost::bytes::Bytes {
    block.body.state.post_state_hash.clone()
}

pub fn pre_state_hash(block: &BlockMessage) -> prost::bytes::Bytes {
    block.body.state.pre_state_hash.clone()
}

pub fn bonds(block: &BlockMessage) -> Vec<Bond> { block.body.state.bonds.clone() }

pub fn block_number(block: &BlockMessage) -> i64 { block.body.state.block_number }

pub fn bond_to_bond_info(bond: &Bond) -> BondInfo {
    BondInfo {
        validator: PrettyPrinter::build_string_no_limit(&bond.validator),
        stake: bond.stake.to_string(),
    }
}

pub fn max_block_number_metadata(blocks: &Vec<BlockMetadata>) -> i64 {
    blocks
        .iter()
        .fold(-1, |acc, block| std::cmp::max(acc, block.block_number))
}

pub fn justifications_to_justification_infos(justification: &Justification) -> JustificationInfo {
    JustificationInfo {
        validator: PrettyPrinter::build_string_no_limit(&justification.validator),
        latest_block_hash: PrettyPrinter::build_string_no_limit(&justification.latest_block_hash),
    }
}

pub fn to_justification(
    latest_messages: std::collections::HashMap<Validator, BlockMetadata>,
) -> Vec<Justification> {
    latest_messages
        .into_iter()
        .map(|(validator, block_metadata)| Justification {
            validator,
            latest_block_hash: block_metadata.block_hash,
        })
        .collect()
}

/// Project a list of justifications into a per-validator latest-message
/// map. Returns `BTreeMap` (not `HashMap`) so iteration is deterministic
/// across nodes — consensus-critical for the operator-visible audit trail
/// emitted by `validate.rs::justification_regressions`, whose "first
/// regression detected" log line is logged at the moment of early return;
/// HashMap entropy would make different nodes report different regressors
/// for the same offending block, fragmenting the audit trail.
pub fn to_latest_message_hashes(
    justifications: &[Justification],
) -> std::collections::BTreeMap<Validator, BlockHash> {
    justifications
        .iter()
        .map(|justification| {
            (
                justification.validator.clone(),
                justification.latest_block_hash.clone(),
            )
        })
        .collect()
}

pub fn to_latest_message(
    justifications: &Vec<Justification>,
    dag: &KeyValueDagRepresentation,
) -> Result<std::collections::HashMap<Validator, BlockMetadata>, KvStoreError> {
    let mut latest_messages = std::collections::HashMap::new();
    for justification in justifications {
        let block_metadata = dag.lookup(&justification.latest_block_hash)?;
        match block_metadata {
            Some(block_metadata) => {
                latest_messages.insert(justification.validator.clone(), block_metadata);
            }
            None => {
                return Err(KvStoreError::KeyNotFound(format!(
                    "Could not find a block for {} in the DAG storage",
                    PrettyPrinter::build_string_bytes(&justification.latest_block_hash)
                )));
            }
        }
    }
    Ok(latest_messages)
}

pub fn block_header(parent_hashes: Vec<ByteString>, version: i64, timestamp: i64) -> Header {
    Header {
        parents_hash_list: parent_hashes.into_iter().map(Into::into).collect(),
        timestamp,
        version,
        extra_bytes: prost::bytes::Bytes::new(),
        chain_id: prost::bytes::Bytes::new(),
    }
}

pub fn unsigned_block_proto(
    body: Body,
    header: Header,
    justifications: Vec<Justification>,
    shard_id: String,
    seq_num: Option<i32>,
) -> BlockMessage {
    let seq_num = seq_num.unwrap_or(0);
    let mut block = BlockMessage {
        block_hash: prost::bytes::Bytes::new(),
        header,
        body,
        justifications,
        sender: prost::bytes::Bytes::new(),
        seq_num,
        sig: prost::bytes::Bytes::new(),
        sig_algorithm: "".to_string(),
        shard_id,
        extra_bytes: prost::bytes::Bytes::new(),
    };

    let hash = hash_block(&block);
    block.block_hash = hash.into();
    block
}

/// Fast-path variant of `unsigned_block_proto` that reuses per-deploy
/// Merkle leaves computed earlier on the propose path.  See
/// `hash_block_with_leaves` for the contract on `leaves` ordering.
pub fn unsigned_block_proto_with_leaves(
    body: Body,
    header: Header,
    justifications: Vec<Justification>,
    shard_id: String,
    seq_num: Option<i32>,
    leaves: &[[u8; 32]],
) -> BlockMessage {
    let seq_num = seq_num.unwrap_or(0);
    let mut block = BlockMessage {
        block_hash: prost::bytes::Bytes::new(),
        header,
        body,
        justifications,
        sender: prost::bytes::Bytes::new(),
        seq_num,
        sig: prost::bytes::Bytes::new(),
        sig_algorithm: "".to_string(),
        shard_id,
        extra_bytes: prost::bytes::Bytes::new(),
    };

    let hash = hash_block_with_leaves(&block, leaves);
    block.block_hash = hash.into();
    block
}

// =========================================================================
// Block hash — Merkle scheme v4
// =========================================================================
//
// Shape:
//   block_hash = hash_top(hash_leaf(LEAF_HEADER, header_preimage),
//                         deploys_root)
//
// where `deploys_root` is a Merkle root over per-deploy leaves (user
// deploys first, then system deploys, in commit order) and
// `header_preimage` concatenates header + body-state + metadata fields,
// each variable-length field preceded by its u32 little-endian length,
// together with Merkle roots of the bonds, justifications (in the order
// signing gives them, with their count), rejected-deploy,
// applied-from-scope and statement lists and the committed finalized floor;
// `header_preimage` gives the field order.
// Hard-fork surface: the domain-byte constants below
// pin the shape — any change flips every block hash on-network.
//
// This is a per-release hard fork for each shard.  Shards running an
// older release keep the previous flat Blake2b hash; shards cut from
// this release use the Merkle scheme.
//
// Benefits:
//   * per-deploy inclusion proofs (log_2(n) sibling hashes + one top
//     sibling against the signed `block_hash`);
//   * leaves can be computed on the hot path during replay, so the
//     end-of-block hash check collapses the already-computed leaves
//     into a root instead of serial-encoding header+body;
//   * fail-fast: a bad deploy is detected the moment its leaf is
//     computed, not at end of block.

/// Scheme-version byte prepended to the header preimage.  Bumping this
/// constant is a hard fork — see the file-level docstring.
pub const BLOCK_HASH_SCHEME_VERSION: u8 = 0x04;

/// Interior-node domain byte used by `MERKLE_PARAMS`.
const INTERIOR_DOMAIN: u8 = 0x01;

/// Top-node domain byte: `hash_top(h_header, deploys_root)` =
/// `Blake2b256(TOP_DOMAIN || h_header || deploys_root)`.  Disjoint from
/// `INTERIOR_DOMAIN` so a top node cannot be confused with an interior
/// node of a sub-tree.
const TOP_DOMAIN: u8 = 0x02;

const LEAF_PROCESSED_DEPLOY: u8 = 0x10;
const LEAF_PROCESSED_SYSTEM_DEPLOY: u8 = 0x11;
const LEAF_HEADER: u8 = 0x12;
const LEAF_REJECTED_DEPLOY: u8 = 0x13;
const LEAF_APPLIED_FROM_SCOPE_SIG: u8 = 0x14;
const LEAF_BOND: u8 = 0x15;
const LEAF_JUSTIFICATION: u8 = 0x16;
const LEAF_STATEMENT: u8 = 0x17;
const LEAF_JUSTIFICATION_COUNT: u8 = 0x18;
const LEAF_STATEMENT_KINDS: u8 = 0x19;

const MERKLE_PARAMS: crypto::rust::hash::merkle::MerkleParams =
    crypto::rust::hash::merkle::MerkleParams::new(INTERIOR_DOMAIN);

/// Compute a `ProcessedDeploy` leaf hash:
/// `Blake2b256(LEAF_PROCESSED_DEPLOY || prost(pd))`.
pub fn hash_processed_deploy_leaf(pd: &ProcessedDeploy) -> [u8; 32] {
    use prost::Message;
    let proto_bytes = pd.clone().to_proto().encode_to_vec();
    crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_PROCESSED_DEPLOY, &proto_bytes)
}

/// Compute a `ProcessedSystemDeploy` leaf hash:
/// `Blake2b256(LEAF_PROCESSED_SYSTEM_DEPLOY || prost(psd))`.
pub fn hash_processed_system_deploy_leaf(psd: &ProcessedSystemDeploy) -> [u8; 32] {
    use prost::Message;
    let proto_bytes = psd.clone().to_proto().encode_to_vec();
    crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_PROCESSED_SYSTEM_DEPLOY, &proto_bytes)
}

/// Minimum combined (user + system) deploy count at which
/// `deploys_root_leaves` switches from a sequential to a Rayon-parallel
/// hashing pass.  Below the threshold, the sequential version avoids
/// Rayon's per-call thread-pool wake-up overhead (tens of microseconds
/// on cold pools) and the small per-task bookkeeping; at and above it,
/// the embarrassingly-parallel work (`prost(pd)` + Blake2b per leaf)
/// amortises those costs across cores.
///
/// Rationale (see `merkle_block_hash_tests::hash_block_timing`):
/// sequential cost scales linearly with leaves, measured at ~1 us per
/// user deploy on a developer laptop (release).  Rayon's cold-pool
/// start-up overhead is in the same ballpark as the sequential cost at
/// 16 leaves — the two curves cross somewhere in the 16-32 range.  32
/// is a comfortable choice: below it the serial path is at worst a
/// constant 32 us; above it the parallel path wins immediately and the
/// margin widens.
const PARALLEL_LEAF_THRESHOLD: usize = 32;

/// Build the deploys-root leaf vector from a `BlockMessage` body in
/// commit order: all user deploys first, then all system deploys.  This
/// is the recomputation path used by validators that are not replaying
/// the block (e.g., validating a stored block).  The hot path accepts
/// pre-computed leaves via `hash_block_with_leaves`.
///
/// Parallelises leaf hashing with Rayon when the combined (user +
/// system) deploy count reaches `PARALLEL_LEAF_THRESHOLD`.  Below the
/// threshold the sequential path avoids thread-pool wake-up overhead.
/// The output order is preserved either way — user leaves first (in
/// `body.deploys` order), then system leaves (in `body.system_deploys`
/// order) — which is the invariant the Merkle recipe depends on.
fn deploys_root_leaves(block: &BlockMessage) -> Vec<[u8; 32]> {
    let n_user = block.body.deploys.len();
    let n_system = block.body.system_deploys.len();
    let total = n_user + n_system;

    if total < PARALLEL_LEAF_THRESHOLD {
        // Sequential path for small blocks.
        let mut leaves = Vec::with_capacity(total);
        for pd in &block.body.deploys {
            leaves.push(hash_processed_deploy_leaf(pd));
        }
        for psd in &block.body.system_deploys {
            leaves.push(hash_processed_system_deploy_leaf(psd));
        }
        return leaves;
    }

    // Parallel path for larger blocks.  `par_iter().collect()` preserves
    // the input order, so the concatenation of (user leaves, system
    // leaves) matches the sequential path's output byte-for-byte.
    use rayon::prelude::*;
    let mut leaves: Vec<[u8; 32]> = block
        .body
        .deploys
        .par_iter()
        .map(hash_processed_deploy_leaf)
        .collect();
    leaves.reserve(n_system);
    let sys_leaves: Vec<[u8; 32]> = block
        .body
        .system_deploys
        .par_iter()
        .map(hash_processed_system_deploy_leaf)
        .collect();
    leaves.extend(sys_leaves);
    leaves
}

/// Merkle root over the rejected-deploy sub-tree.  Rejected deploys are
/// sorted by signature bytes before leaf-hashing so the root is
/// independent of insertion order.
fn rejected_root(block: &BlockMessage) -> [u8; 32] {
    use prost::Message;
    let mut sorted: Vec<&RejectedDeploy> = block.body.rejected_deploys.iter().collect();
    sorted.sort_by(|a, b| a.sig.as_ref().cmp(b.sig.as_ref()));
    let leaves: Vec<[u8; 32]> = sorted
        .iter()
        .map(|r| {
            let proto_bytes = (*r).clone().to_proto().encode_to_vec();
            crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_REJECTED_DEPLOY, &proto_bytes)
        })
        .collect();
    crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves)
}

/// Merkle root over the applied-from-scope sub-tree.  Signatures are
/// sorted lexicographically before leaf-hashing.
fn applied_from_scope_root(block: &BlockMessage) -> [u8; 32] {
    let mut sorted: Vec<&prost::bytes::Bytes> = block.body.applied_from_scope.iter().collect();
    sorted.sort_by(|a, b| a.as_ref().cmp(b.as_ref()));
    let leaves: Vec<[u8; 32]> = sorted
        .iter()
        .map(|sig| {
            crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_APPLIED_FROM_SCOPE_SIG, sig.as_ref())
        })
        .collect();
    crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves)
}

/// Merkle root over the bonds, sorted by validator. Each leaf is
/// `Blake2b256(LEAF_BOND || BondProto encoding)`, whose stake is 32 bytes.
/// A committee handoff names its committee by this root.
pub fn bonds_root(bonds: &[Bond]) -> [u8; 32] {
    let mut sorted: Vec<&Bond> = bonds.iter().collect();
    sorted.sort_by(|a, b| a.validator.as_ref().cmp(b.validator.as_ref()));
    let leaves: Vec<[u8; 32]> = sorted
        .iter()
        .map(|b| {
            use prost::Message;
            let buf = (*b).clone().to_proto().encode_to_vec();
            crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_BOND, &buf)
        })
        .collect();
    crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves)
}

fn justification_leaf(j: &Justification) -> [u8; 32] {
    let mut buf = Vec::with_capacity(4 + j.validator.len() + j.latest_block_hash.len());
    buf.extend_from_slice(&(j.validator.len() as u32).to_le_bytes());
    buf.extend_from_slice(j.validator.as_ref());
    buf.extend_from_slice(j.latest_block_hash.as_ref());
    crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_JUSTIFICATION, &buf)
}

fn justification_count(justifications: &[Justification]) -> u32 {
    u32::try_from(justifications.len()).expect("a block justifies fewer than 2^32 validators")
}

/// Commits the number of justifications with their tree, so that a proof can
/// show an entry is the last.
fn justifications_root_of(count: u32, tree: &[u8; 32]) -> [u8; 32] {
    let mut buf = Vec::with_capacity(4 + 32);
    buf.extend_from_slice(&count.to_le_bytes());
    buf.extend_from_slice(tree);
    crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_JUSTIFICATION_COUNT, &buf)
}

fn justifications_root(justifications: &[Justification]) -> [u8; 32] {
    let leaves: Vec<[u8; 32]> = justifications.iter().map(justification_leaf).collect();
    justifications_root_of(
        justification_count(justifications),
        &crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves),
    )
}

/// The proof from `block`'s justifications that it has not heard from
/// `validator`, or `None` when it has: it justifies the validator with a
/// block other than `genesis`.
pub(crate) fn unheard_proof(
    block: &BlockMessage,
    validator: &[u8],
    genesis: &BlockHash,
) -> Option<UnheardProof> {
    // Signing sorts a block's justifications by validator, and validation
    // refuses any other order.
    let sorted = &block.justifications;
    let leaves: Vec<[u8; 32]> = sorted.iter().map(justification_leaf).collect();
    let entry = |index: usize| JustificationEntry {
        justification: sorted[index].clone(),
        proof: crypto::rust::hash::merkle::build_proof(
            &MERKLE_PARAMS,
            &leaves,
            u32::try_from(index).expect("an index below the justification count"),
        )
        .expect("an index below the justification count has a proof"),
    };
    let proof = |below, above| UnheardProof {
        justification_count: justification_count(&block.justifications),
        justifications_tree: crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves),
        below,
        above,
    };
    match sorted.binary_search_by(|j| j.validator.as_ref().cmp(validator)) {
        Ok(index) => {
            (sorted[index].latest_block_hash == *genesis).then(|| proof(Some(entry(index)), None))
        }
        Err(index) => Some(proof(
            index.checked_sub(1).map(entry),
            (index < sorted.len()).then(|| entry(index)),
        )),
    }
}

/// Whether `proof` shows that the block `commitment` commits had not heard
/// from `validator`.
pub(crate) fn proves_unheard(
    proof: &UnheardProof,
    commitment: &BlockCommitment,
    validator: &[u8],
    genesis: &BlockHash,
) -> bool {
    if justifications_root_of(proof.justification_count, &proof.justifications_tree)
        != commitment.justifications_root
    {
        return false;
    }
    let proven = |entry: &JustificationEntry| {
        crypto::rust::hash::merkle::verify_proof_at(
            &MERKLE_PARAMS,
            &proof.justifications_tree,
            &justification_leaf(&entry.justification),
            &entry.proof,
            proof.justification_count,
        )
    };
    match (&proof.below, &proof.above) {
        (Some(own), None) if own.justification.validator.as_ref() == validator => {
            own.justification.latest_block_hash == *genesis && proven(own)
        }
        (below, above) => {
            let below_holds = below.as_ref().is_none_or(|entry| {
                entry.justification.validator.as_ref() < validator && proven(entry)
            });
            let above_holds = above.as_ref().is_none_or(|entry| {
                entry.justification.validator.as_ref() > validator && proven(entry)
            });
            let adjacent = match (below, above) {
                (Some(below), Some(above)) => {
                    below.proof.index.checked_add(1) == Some(above.proof.index)
                }
                (None, Some(above)) => above.proof.index == 0,
                (Some(below), None) => {
                    below.proof.index.checked_add(1) == Some(proof.justification_count)
                }
                (None, None) => proof.justification_count == 0,
            };
            below_holds && above_holds && adjacent
        }
    }
}

/// The proof, from `block`'s justifications and body, of the previous block
/// its sender names and of the statements of the kinds slash evidence reads;
/// `None` for a block that does not name its sender.
pub fn evidence_link(block: &BlockMessage) -> Option<EvidenceLink> {
    let previous = justification_entry(block, &block.sender)?;
    let leaves: Vec<[u8; 32]> = block
        .justifications
        .iter()
        .map(justification_leaf)
        .collect();
    let statements = &block.body.statements;
    Some(EvidenceLink {
        justification_count: justification_count(&block.justifications),
        justifications_tree: crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves),
        previous,
        statements: statements
            .iter()
            .filter(|statement| statement.kind().read_by_evidence())
            .cloned()
            .collect(),
        withheld_roots: StatementKind::ALL
            .into_iter()
            .filter(|kind| !kind.read_by_evidence())
            .map(|kind| kind_root(statements, kind))
            .collect(),
    })
}

/// The previous block `link` shows the block `commitment` commits names for
/// its sender, when the link holds for that commitment: the entry is the
/// sender's and in its justifications root, and the statements it carries,
/// with the roots it withholds, rebuild the commitment's statements root.
pub fn linked_previous<'a>(
    link: &'a EvidenceLink,
    commitment: &BlockCommitment,
) -> Option<&'a BlockHash> {
    let entry = &link.previous;
    let holds = justifications_root_of(link.justification_count, &link.justifications_tree)
        == commitment.justifications_root
        && entry.justification.validator == commitment.sender
        && crypto::rust::hash::merkle::verify_proof_at(
            &MERKLE_PARAMS,
            &link.justifications_tree,
            &justification_leaf(&entry.justification),
            &entry.proof,
            link.justification_count,
        )
        && linked_statements_root(link) == Some(commitment.statements_root);
    holds.then_some(&entry.justification.latest_block_hash)
}

/// The statements root `link` rebuilds: the root of each kind it carries from
/// its statements, and of each other kind from its withheld roots, in kind
/// order. `None` when it carries a statement of a withheld kind or withholds
/// a root for other than every such kind.
fn linked_statements_root(link: &EvidenceLink) -> Option<[u8; 32]> {
    if link
        .statements
        .iter()
        .any(|statement| !statement.kind().read_by_evidence())
    {
        return None;
    }
    let mut withheld = link.withheld_roots.iter();
    let kind_roots: Vec<[u8; 32]> = StatementKind::ALL
        .into_iter()
        .map(|kind| match kind.read_by_evidence() {
            true => Some(kind_root(&link.statements, kind)),
            false => withheld.next().copied(),
        })
        .collect::<Option<_>>()?;
    withheld
        .next()
        .is_none()
        .then(|| combined_root(&kind_roots))
}

/// The block `entry` names, when `entry` is among the justifications of the
/// block `commitment` commits, under the tree `link` shows for it.
pub fn linked_justification<'a>(
    link: &EvidenceLink,
    commitment: &BlockCommitment,
    entry: &'a JustificationEntry,
) -> Option<&'a BlockHash> {
    let holds = justifications_root_of(link.justification_count, &link.justifications_tree)
        == commitment.justifications_root
        && crypto::rust::hash::merkle::verify_proof_at(
            &MERKLE_PARAMS,
            &link.justifications_tree,
            &justification_leaf(&entry.justification),
            &entry.proof,
            link.justification_count,
        );
    holds.then_some(&entry.justification.latest_block_hash)
}

/// The entry of `block`'s justifications for `validator`, with its proof.
pub fn justification_entry(block: &BlockMessage, validator: &[u8]) -> Option<JustificationEntry> {
    let justifications = &block.justifications;
    let index = justifications
        .iter()
        .position(|justification| justification.validator.as_ref() == validator)?;
    let leaves: Vec<[u8; 32]> = justifications.iter().map(justification_leaf).collect();
    Some(JustificationEntry {
        justification: justifications[index].clone(),
        proof: crypto::rust::hash::merkle::build_proof(
            &MERKLE_PARAMS,
            &leaves,
            u32::try_from(index).expect("an index below the justification count"),
        )
        .expect("an index below the justification count has a proof"),
    })
}

/// The evidence that `a` and `b`, two blocks of one sender at one sequence
/// number, equivocate: ordered by hash, each with its link.
pub fn equivocation_evidence(a: &BlockMessage, b: &BlockMessage) -> Option<EquivocationEvidence> {
    let (first, second) =
        match commitment_hash(&block_commitment(a)) < commitment_hash(&block_commitment(b)) {
            true => (a, b),
            false => (b, a),
        };
    Some(EquivocationEvidence {
        first: block_commitment(first),
        second: block_commitment(second),
        first_link: evidence_link(first)?,
        second_link: evidence_link(second)?,
    })
}

/// The committee handoff record a block's close-block deploy carries.
pub fn handoff_record(block: &BlockMessage) -> Option<&HandoffRecord> {
    block
        .body
        .system_deploys
        .iter()
        .find_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy:
                    SystemDeployData::CloseBlockSystemDeployData {
                        handoff_record: Some(record),
                    },
                ..
            } => Some(record),
            _ => None,
        })
}

fn statement_leaf(statement: &Statement) -> [u8; 32] {
    use prost::Message;
    crypto::rust::hash::merkle::hash_leaf_tagged(
        LEAF_STATEMENT,
        &statement.to_proto().encode_to_vec(),
    )
}

fn leaves_of_kind(statements: &[Statement], kind: StatementKind) -> Vec<[u8; 32]> {
    statements
        .iter()
        .filter(|statement| statement.kind() == kind)
        .map(statement_leaf)
        .collect()
}

/// Merkle root over the statements of `kind`, in body order.
fn kind_root(statements: &[Statement], kind: StatementKind) -> [u8; 32] {
    crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves_of_kind(statements, kind))
}

/// The statements root over the root of every kind, in kind order.
fn combined_root(kind_roots: &[[u8; 32]]) -> [u8; 32] {
    crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_STATEMENT_KINDS, &kind_roots.concat())
}

/// The root of each kind of statement, so evidence can carry the kinds it
/// reads and only the root of the rest.
pub(crate) fn statements_root(statements: &[Statement]) -> [u8; 32] {
    let kind_roots: Vec<[u8; 32]> = StatementKind::ALL
        .into_iter()
        .map(|kind| kind_root(statements, kind))
        .collect();
    combined_root(&kind_roots)
}

/// The proof that the statements root of `statements` commits `statement`;
/// `None` when it is not among them.
pub fn statement_proof(statements: &[Statement], statement: &Statement) -> Option<StatementProof> {
    let leaves = leaves_of_kind(statements, statement.kind());
    let index = leaves
        .iter()
        .position(|leaf| *leaf == statement_leaf(statement))?;
    Some(StatementProof {
        within: crypto::rust::hash::merkle::build_proof(
            &MERKLE_PARAMS,
            &leaves,
            u32::try_from(index).expect("a block carries fewer than 2^32 statements"),
        )?,
        kind_roots: StatementKind::ALL
            .into_iter()
            .map(|kind| kind_root(statements, kind))
            .collect(),
    })
}

/// Whether `proof` shows `statement` among the statements `root` commits.
pub(crate) fn proves_statement(
    root: &[u8; 32],
    statement: &Statement,
    proof: &StatementProof,
) -> bool {
    let Some(kind_root) = StatementKind::ALL
        .iter()
        .position(|kind| *kind == statement.kind())
        .and_then(|position| proof.kind_roots.get(position))
    else {
        return false;
    };
    proof.kind_roots.len() == StatementKind::ALL.len()
        && combined_root(&proof.kind_roots) == *root
        && crypto::rust::hash::merkle::verify_proof(
            &MERKLE_PARAMS,
            kind_root,
            &statement_leaf(statement),
            &proof.within,
        )
}

/// Build the header-side preimage.  Any change here is a hard fork —
/// pinned by the `hash_block` golden-hex tests.
fn header_preimage(commitment: &BlockCommitment) -> Vec<u8> {
    use prost::Message;
    let header_bytes = commitment.header.to_proto().encode_to_vec();

    let mut buf = Vec::with_capacity(
        1 + 9 * 4 // length prefixes
            + header_bytes.len()
            + commitment.pre_state_hash.len()
            + commitment.post_state_hash.len()
            + 32  // bonds_root
            + 32  // justifications_root
            + 8   // block_number
            + 32  // rejected_root
            + 32  // applied_from_scope_root
            + 32  // statements_root
            + 1 + 2 * (4 + 32 + 8) // floor
            + commitment.merge_base.len()
            + commitment.body_extra_bytes.len()
            + commitment.sender.len()
            + commitment.sig_algorithm.len()
            + 4   // seq_num
            + commitment.shard_id.len()
            + commitment.extra_bytes.len(),
    );
    // Every variable-length field carries its length, so no byte can move
    // from one field to its neighbour without changing the preimage.
    let push_field = |buf: &mut Vec<u8>, field: &[u8]| {
        buf.extend_from_slice(&(field.len() as u32).to_le_bytes());
        buf.extend_from_slice(field);
    };
    buf.push(BLOCK_HASH_SCHEME_VERSION);
    push_field(&mut buf, &header_bytes);
    push_field(&mut buf, commitment.pre_state_hash.as_ref());
    push_field(&mut buf, commitment.post_state_hash.as_ref());
    buf.extend_from_slice(&commitment.bonds_root);
    buf.extend_from_slice(&commitment.justifications_root);
    buf.extend_from_slice(&commitment.block_number.to_le_bytes());
    buf.extend_from_slice(&commitment.rejected_root);
    buf.extend_from_slice(&commitment.applied_from_scope_root);
    buf.extend_from_slice(&commitment.statements_root);
    match &commitment.floor {
        Some(floor) => {
            buf.push(1);
            push_field(&mut buf, floor.floor_hash.as_ref());
            buf.extend_from_slice(&floor.floor_number.to_le_bytes());
            push_field(&mut buf, floor.frontier_hash.as_ref());
            buf.extend_from_slice(&floor.frontier_number.to_le_bytes());
        }
        None => buf.push(0),
    }
    push_field(&mut buf, commitment.merge_base.as_ref());
    push_field(&mut buf, commitment.body_extra_bytes.as_ref());
    push_field(&mut buf, commitment.sender.as_ref());
    push_field(&mut buf, commitment.sig_algorithm.as_bytes());
    buf.extend_from_slice(&commitment.seq_num.to_le_bytes());
    push_field(&mut buf, commitment.shard_id.as_bytes());
    push_field(&mut buf, commitment.extra_bytes.as_ref());
    buf
}

/// Combine the header-leaf hash and the deploys root under the TOP
/// domain byte to produce the final 32-byte block hash.
fn hash_top(h_header: &[u8; 32], deploys_root: &[u8; 32]) -> [u8; 32] {
    let mut input = [0u8; 1 + 32 + 32];
    input[0] = TOP_DOMAIN;
    input[1..33].copy_from_slice(h_header);
    input[33..].copy_from_slice(deploys_root);
    let h = Blake2b256::hash(input.to_vec());
    let mut out = [0u8; 32];
    out.copy_from_slice(&h);
    out
}

/// The commitment of `block`, given its deploy leaves in commit order (all
/// user-deploy leaves, then all system-deploy leaves).
pub fn block_commitment_with_leaves(
    block: &BlockMessage,
    deploys_leaves: &[[u8; 32]],
) -> BlockCommitment {
    let state = &block.body.state;
    BlockCommitment {
        header: block.header.clone(),
        pre_state_hash: state.pre_state_hash.clone(),
        post_state_hash: state.post_state_hash.clone(),
        bonds_root: bonds_root(&state.bonds),
        justifications_root: justifications_root(&block.justifications),
        block_number: state.block_number,
        rejected_root: rejected_root(block),
        applied_from_scope_root: applied_from_scope_root(block),
        statements_root: statements_root(&block.body.statements),
        floor: state.floor.clone(),
        merge_base: block.body.merge_base.clone(),
        body_extra_bytes: block.body.extra_bytes.clone(),
        sender: block.sender.clone(),
        sig_algorithm: block.sig_algorithm.clone(),
        seq_num: block.seq_num,
        shard_id: block.shard_id.clone(),
        extra_bytes: block.extra_bytes.clone(),
        deploys_root: crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, deploys_leaves),
        sig: block.sig.clone(),
    }
}

pub fn block_commitment(block: &BlockMessage) -> BlockCommitment {
    block_commitment_with_leaves(block, &deploys_root_leaves(block))
}

/// The block hash `commitment` commits to.
pub fn commitment_hash(commitment: &BlockCommitment) -> BlockHash {
    let h_header =
        crypto::rust::hash::merkle::hash_leaf_tagged(LEAF_HEADER, &header_preimage(commitment));
    hash_top(&h_header, &commitment.deploys_root)
        .to_vec()
        .into()
}

/// Compute the block hash from a `BlockMessage` alone — recomputes
/// per-deploy leaves from the body.  Used by validators that are not
/// replaying (e.g., stored-block hash check) and anywhere a hash is
/// needed without pre-computed leaves on hand.
pub fn hash_block(block: &BlockMessage) -> BlockHash {
    let leaves = deploys_root_leaves(block);
    hash_block_with_leaves(block, &leaves)
}

/// Fast-path block hash: skips leaf recomputation by trusting the
/// caller-supplied leaves.  Used on the propose / replay hot path
/// where each deploy's leaf was hashed as that deploy finished.
///
/// `deploys_leaves` must be in commit order: all user-deploy leaves
/// first, then all system-deploy leaves.  A caller that supplies the
/// wrong leaves produces a wrong hash (mismatch surfaces at
/// `Validate::block_hash` on another node).
pub fn hash_block_with_leaves(block: &BlockMessage, deploys_leaves: &[[u8; 32]]) -> BlockHash {
    commitment_hash(&block_commitment_with_leaves(block, deploys_leaves))
}

pub fn hash_string(b: &BlockMessage) -> BlockHash {
    use prost::Message;
    hex::encode(b.block_hash.encode_to_vec()).into()
}

pub fn compute_code_hash(dd: &DeployData) -> Par {
    let term = dd.term.as_bytes();
    let hash = Blake2b256::hash(term.to_vec());
    Par {
        exprs: vec![Expr {
            expr_instance: Some(ExprInstance::GByteArray(hash)),
        }],
        ..Default::default()
    }
}

pub fn get_rholang_deploy_params(dd: &Signed<DeployData>) -> DeployParameters {
    let user_id: Par = Par {
        exprs: vec![Expr {
            expr_instance: Some(ExprInstance::GByteArray(dd.pk.bytes.to_vec())),
        }],
        ..Default::default()
    };

    DeployParameters { user_id }
}

/// The blocks a node holds before it judges `b`: its parents, its
/// justifications, and the vote block of each dishonest-vote slash it
/// carries, which judging that slash reads.
pub fn dependencies_hashes_of(b: &BlockMessage) -> Vec<BlockHash> {
    let mut dependencies: HashSet<BlockHash> = parent_hashes(b).into_iter().collect();
    dependencies.extend(b.justifications.iter().map(|j| j.latest_block_hash.clone()));
    dependencies.extend(slash_evidence(b).filter_map(|evidence| match evidence {
        SlashEvidence::DishonestVote(vote) => Some(commitment_hash(&vote.vote_block)),
        SlashEvidence::Equivocation(_) | SlashEvidence::LyingCommitment(_) => None,
    }));
    dependencies.into_iter().collect()
}

/// The invalid-blocks map (cited block hash -> offender) the PoS slash deploys
/// of a set of slashes read through `rho:casper:invalidBlocks`. Taken from the
/// slashes' own evidence, so creation and replay on any node produce the same
/// map without consulting a DAG.
pub fn slash_evidence_senders<'a>(
    evidence: impl IntoIterator<Item = &'a SlashEvidence>,
) -> std::collections::HashMap<BlockHash, Validator> {
    evidence
        .into_iter()
        .map(|evidence| {
            (
                commitment_hash(evidence.cited()),
                evidence.cited().sender.clone(),
            )
        })
        .collect()
}

/// The evidence of every slash `block` carries.
pub fn slash_evidence(block: &BlockMessage) -> impl Iterator<Item = &SlashEvidence> {
    block
        .body
        .system_deploys
        .iter()
        .filter_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::Slash { evidence, .. },
                ..
            } => Some(evidence.as_ref()),
            _ => None,
        })
}

pub fn justification_to_justification_info(justification: &Justification) -> JustificationInfo {
    JustificationInfo {
        validator: PrettyPrinter::build_string_no_limit(&justification.validator),
        latest_block_hash: PrettyPrinter::build_string_no_limit(&justification.latest_block_hash),
    }
}

// ---------------------------------------------------------------------------
// Fork-choice FV — B1, refined by the restore-horizon walk (#306).
//
// `weight_from_validator_by_dag` (above) reads the traversed block's MAIN
// PARENT weight map on the fork-choice BFS hot path (`estimator::build_scores_map`).
// B1 (FIXED): a traversed block whose main parent is momentarily absent from the
// metadata index — a sync / prune window — previously panicked via
// `.expect("Parent metadata should exist")`. The typed error is now
// `KvStoreError::MissingBlock`, which collapses to `CasperError::BlockNotHeld`
// so admission DEFERS the block (fetch-and-retry) instead of hard-failing —
// on an LFS-restored node a main parent below the restore horizon is the
// normal condition, not a fault.
// See docs/casper/theory/fork-choice/fork-choice-verification.md (B1).
// ---------------------------------------------------------------------------
#[cfg(test)]
mod fork_choice_b1_repro_tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
    use parking_lot::RwLock as PlRwLock;
    use prost::bytes::Bytes;
    use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
    use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

    use super::*;

    fn h(n: u8) -> Bytes { Bytes::from(vec![n; 32]) }

    fn md(hash: Bytes, parents: Vec<Bytes>, num: i64, v: &Bytes) -> BlockMetadata {
        let mut wm = BTreeMap::new();
        wm.insert(v.clone(), 7u64.into());
        BlockMetadata {
            block_hash: hash,
            parents,
            sender: v.clone(),
            justifications: vec![],
            weight_map: wm,
            block_number: num,
            sequence_number: num as i32,
            equivocates: None,
            settled_history: false,
            directly_finalized: false,
            finalized: false,
            fault_tolerance_value: 0.0,
            merge_base: Bytes::new(),
        }
    }

    fn dag_with(blocks: Vec<BlockMetadata>) -> KeyValueDagRepresentation {
        let store = KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new()));
        let mut bms = BlockMetadataStore::new(store);
        let mut dag_set = imbl::HashSet::new();
        let mut bnum = imbl::HashMap::new();
        let mut mp = imbl::HashMap::new();
        for b in &blocks {
            dag_set.insert(b.block_hash.clone());
            bnum.insert(b.block_hash.clone(), b.block_number);
            if let Some(p) = b.parents.first() {
                mp.insert(b.block_hash.clone(), p.clone());
            }
        }
        for b in blocks {
            assert!(bms.add(b).is_ok(), "test DAG metadata insert failed");
        }
        block_storage::rust::dag::block_dag_key_value_storage::DagFixture {
            history: None,
            view_sequence: u64::MAX,
            pruning_cutoff: 0,
            view_max_height: None,
            dag_set,
            latest_messages_map: imbl::HashMap::new(),
            child_map: imbl::HashMap::new(),
            height_map: imbl::OrdMap::new(),
            block_number_map: bnum,
            main_parent_map: mp,
            self_justification_map: imbl::HashMap::new(),
            last_finalized_block_hash: Bytes::new(),
            finalized_blocks_set: imbl::HashSet::new(),
            block_metadata_index: Arc::new(PlRwLock::new(bms)),
            floor_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            frontier_index: KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new())),
            lifecycle: Arc::new(parking_lot::RwLock::new(
                block_storage::rust::dag::deploy_lifecycle_types::DeployLifecycleTables::in_memory(
                ),
            )),
            carrier_index: Arc::new(parking_lot::RwLock::new(
                block_storage::rust::dag::carrier_index::CarrierIndex::in_memory(),
            )),
            committee_handoffs:
                block_storage::rust::dag::committee_handoff_index::CommitteeHandoffIndex::in_memory(
                ),
        }
        .build()
    }

    /// The sixth restore-horizon walk (#306). On an LFS-restored node a held
    /// block's main parent can sit below the horizon — hash-only, never
    /// indexed. That absence is a statement about THIS node's sync, so it
    /// must surface as `MissingBlock` (which collapses to `BlockNotHeld` and
    /// defers the block for fetch-and-retry), never as a `KeyNotFound`
    /// processing failure that hard-fails admission.
    #[test]
    fn a_main_parent_below_the_restore_horizon_is_a_missing_block() {
        let v = h(9);
        let child = h(1);
        let missing = h(2); // below the horizon: referenced, never indexed
        let mut dag = dag_with(vec![md(child.clone(), vec![missing.clone()], 1, &v)]);
        let result = weight_from_validator_by_dag(&mut dag, &child, &v);
        let Err(err) = result else {
            panic!("unheld main parent must error, got {result:?}");
        };
        assert!(
            matches!(&err, KvStoreError::MissingBlock { hash, .. } if *hash == missing),
            "unheld main parent must be MissingBlock naming the parent, got {err:?}"
        );
        // The deferral collapse the block pipeline routes on: the typed
        // absence becomes BlockNotHeld with the accessor tag riding along.
        match crate::rust::errors::CasperError::from(err) {
            crate::rust::errors::CasperError::BlockNotHeld(hash, site) => {
                assert_eq!(hash, missing);
                assert!(
                    !site.accessor().is_empty(),
                    "the accessor tag must survive the collapse, got {site:?}"
                );
            }
            other => panic!("MissingBlock must collapse to BlockNotHeld, got {other:?}"),
        }
    }

    /// The live-decision policy skips a sub-horizon parent instead of
    /// erroring; the held sibling and the number filter are unaffected.
    #[test]
    fn in_scope_walk_skips_an_unheld_parent_and_keeps_the_held_window() {
        let v = h(9);
        let held_parent = h(4);
        let missing_parent = h(2); // below the horizon: referenced, never indexed
        let child = h(1);
        let held_meta = md(held_parent.clone(), vec![], 5, &v);
        let child_meta = md(
            child.clone(),
            vec![held_parent.clone(), missing_parent.clone()],
            6,
            &v,
        );
        let dag = dag_with(vec![held_meta, child_meta.clone()]);
        let walk = |block_number: i64, on_unheld: UnheldParent| {
            let mut visited = Vec::new();
            walk_blocks_in_scope(
                &dag,
                [child_meta.clone()],
                block_number,
                on_unheld,
                |hash| {
                    visited.push(hash.clone());
                    Ok(false)
                },
            )
            .map(|_| visited)
        };

        assert_eq!(
            walk(3, UnheldParent::SkipSettled)
                .expect("unheld parent must be skipped, not an error"),
            vec![child.clone(), held_parent.clone()],
            "the held parent survives; the unheld one is silently settled"
        );
        assert_eq!(
            walk(6, UnheldParent::SkipSettled)
                .expect("unheld parent must be skipped, not an error"),
            vec![child.clone()],
            "the number filter still bounds the held parent"
        );

        // The verdict policy refuses the same DAG.
        assert!(
            matches!(
                walk(3, UnheldParent::Surface),
                Err(crate::rust::errors::CasperError::BlockNotHeld(ref h, _)) if *h == missing_parent
            ),
            "the verdict walk must surface the unheld parent"
        );
    }

    /// Breadth-first order, each block once, and the walk stops at the first
    /// block `visit` accepts.
    #[test]
    fn in_scope_walk_visits_each_block_once_and_stops_at_a_match() {
        let v = h(9);
        let (root, left, right, top) = (h(10), h(11), h(12), h(13));
        let top_meta = md(top.clone(), vec![left.clone(), right.clone()], 2, &v);
        let dag = dag_with(vec![
            md(root.clone(), vec![], 0, &v),
            md(left.clone(), vec![root.clone()], 1, &v),
            md(right.clone(), vec![root.clone()], 1, &v),
            top_meta.clone(),
        ]);

        let mut visited = Vec::new();
        let found =
            walk_blocks_in_scope(&dag, [top_meta.clone()], 0, UnheldParent::Surface, |hash| {
                visited.push(hash.clone());
                Ok(false)
            })
            .expect("held walk");
        assert_eq!(found, None);
        assert_eq!(visited, vec![
            top.clone(),
            left.clone(),
            right.clone(),
            root.clone()
        ]);

        let found = walk_blocks_in_scope(&dag, [top_meta], 0, UnheldParent::Surface, |hash| {
            Ok(*hash == right)
        })
        .expect("held walk");
        assert_eq!(found, Some(right));
    }

    /// The BFS twin of the case above: the traversed block itself is unheld
    /// (its hash was queued from a held child's parent list). Same contract.
    #[test]
    fn an_unheld_traversed_block_is_a_missing_block() {
        let v = h(9);
        let missing = h(3); // never added to the index
        let mut dag = dag_with(vec![]);
        let result = weight_from_validator_by_dag(&mut dag, &missing, &v);
        assert!(
            matches!(&result, Err(KvStoreError::MissingBlock { hash, .. }) if *hash == missing),
            "unheld traversed block must be MissingBlock naming it, got {result:?}"
        );
    }
}

#[cfg(test)]
mod merkle_block_hash_tests {
    //! Tests for the Merkle-tree block hash scheme introduced per the
    //! `tidy-honey` plan.  See the file-level docstring above `hash_block`
    //! for the scheme.
    use crypto::rust::hash::merkle;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rhoapi::PCost;
    use models::rust::casper::protocol::casper_message::{
        BlockMessage, Body, Bond, DeployData, F1r3flyState, Header, ProcessedDeploy,
        ProcessedSystemDeploy, RejectedDeploy, SystemDeployData,
    };
    use prost::bytes::Bytes;

    use super::*;

    /// Build a `ProcessedDeploy` with a deterministic term string.  Uses
    /// a shared secp256k1 key so repeated calls produce identical
    /// `ProcessedDeploy` structures (identical signatures) when `nonce`
    /// is identical — which is exactly what we want for the reordering
    /// test (change position, not content).
    fn processed_deploy(nonce: i64) -> ProcessedDeploy {
        let (sk, _pk) = Secp256k1.new_key_pair();
        let data = DeployData {
            term: format!("@{nonce}!({nonce})"),
            time_stamp: nonce,
            phlo_price: (1).into(),
            phlo_limit: 100_000,
            valid_after_block_number: 0,
            shard_id: "test-shard".to_string(),
            expiration_timestamp: None,
            parameters: vec![],
        };
        let signed = Signed::create(data, Secp256k1.box_clone(), sk).expect("sign deploy");
        ProcessedDeploy {
            deploy: signed,
            cost: PCost { cost: 0 },
            deploy_log: vec![],
            user_log: 0..0,
            is_failed: false,
            system_deploy_error: None,
        }
    }

    fn processed_system_deploy_close() -> ProcessedSystemDeploy {
        ProcessedSystemDeploy::Succeeded {
            event_list: vec![],
            system_deploy: SystemDeployData::create_close(None),
        }
    }

    /// A block of `sender` naming its previous block, as every block does.
    fn linked_block(sender: Bytes) -> BlockMessage {
        let mut block = empty_block();
        block.justifications = vec![Justification {
            validator: sender.clone(),
            latest_block_hash: Bytes::from(vec![0u8; 32]),
        }];
        block.sender = sender;
        block
    }

    fn evidence_in_order(first: &BlockMessage, second: &BlockMessage) -> EquivocationEvidence {
        EquivocationEvidence {
            first: block_commitment(first),
            second: block_commitment(second),
            first_link: evidence_link(first).expect("a linked block"),
            second_link: evidence_link(second).expect("a linked block"),
        }
    }

    fn slash_evidence_pair(seed: u8) -> EquivocationEvidence {
        let block = |nonce: u8| {
            let mut b = linked_block(Bytes::new());
            b.seq_num = i32::from(seed);
            b.extra_bytes = Bytes::from(vec![nonce]);
            b
        };
        evidence_in_order(&block(0), &block(1))
    }

    fn processed_system_deploy_slash(seed: u8) -> ProcessedSystemDeploy {
        ProcessedSystemDeploy::Succeeded {
            event_list: vec![],
            system_deploy: SystemDeployData::create_slash(
                SlashEvidence::Equivocation(slash_evidence_pair(seed)),
                crypto::rust::public_key::PublicKey::from_bytes(&[seed; 33]),
            ),
        }
    }

    fn processed_system_deploy_failed(msg: &str) -> ProcessedSystemDeploy {
        ProcessedSystemDeploy::Failed {
            event_list: vec![],
            error_msg: msg.to_string(),
        }
    }

    fn empty_block() -> BlockMessage {
        BlockMessage {
            block_hash: Bytes::new(),
            header: Header {
                parents_hash_list: vec![],
                timestamp: 1_700_000_000_000,
                version: 1,
                extra_bytes: Bytes::new(),
                chain_id: Bytes::new(),
            },
            body: Body {
                state: F1r3flyState {
                    pre_state_hash: Bytes::from(vec![0u8; 32]),
                    post_state_hash: Bytes::from(vec![0u8; 32]),
                    bonds: vec![],
                    block_number: 0,
                    floor: None,
                },
                deploys: vec![],
                rejected_deploys: vec![],
                system_deploys: vec![],
                extra_bytes: Bytes::new(),
                applied_from_scope: vec![],
                merge_base: Bytes::new(),
                statements: Vec::new(),
            },
            justifications: vec![],
            sender: Bytes::from(vec![0u8; 33]),
            seq_num: 0,
            sig: Bytes::new(),
            sig_algorithm: "secp256k1".to_string(),
            shard_id: "test-shard".to_string(),
            extra_bytes: Bytes::new(),
        }
    }

    #[test]
    fn hash_block_is_deterministic() {
        let b = empty_block();
        let h1 = hash_block(&b);
        let h2 = hash_block(&b);
        assert_eq!(h1, h2);
        assert_eq!(h1.len(), 32, "block hash must be 32 bytes");
    }

    #[test]
    fn empty_block_deploys_root_equals_empty_sentinel() {
        let b = empty_block();
        let leaves = deploys_root_leaves(&b);
        assert!(leaves.is_empty());
        assert_eq!(
            crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &leaves),
            merkle::EMPTY_ROOT,
        );
    }

    #[test]
    fn hash_block_with_leaves_matches_hash_block() {
        // The fast path (leaves provided from replay) and the recompute
        // path (hash_block alone) must agree byte-for-byte.
        let mut b = empty_block();
        b.body.deploys = vec![processed_deploy(1), processed_deploy(2)];
        b.body.system_deploys = vec![processed_system_deploy_close()];
        let leaves = deploys_root_leaves(&b);
        let h_fast = hash_block_with_leaves(&b, &leaves);
        let h_slow = hash_block(&b);
        assert_eq!(h_fast, h_slow);
    }

    #[test]
    fn a_commitment_off_the_wire_hashes_to_its_block() {
        use prost::Message;
        let mut b = empty_block();
        b.body.deploys = vec![processed_deploy(1), processed_deploy(2)];
        b.body.system_deploys = vec![processed_system_deploy_close()];
        b.sender = Bytes::from(vec![0x04; 65]);
        b.sig_algorithm = "secp256k1".to_string();
        b.sig = Bytes::from(vec![0x30; 70]);
        b.seq_num = 7;
        let commitment = block_commitment(&b);

        let wire = commitment.to_proto().encode_to_vec();
        let decoded = BlockCommitment::from_proto(
            models::casper::BlockCommitmentProto::decode(wire.as_slice()).expect("decode"),
        )
        .expect("from_proto");

        assert_eq!(decoded, commitment);
        assert_eq!(commitment_hash(&decoded), hash_block(&b));
        assert_eq!(
            (decoded.sender, decoded.seq_num, decoded.sig),
            (b.sender, 7, b.sig)
        );
    }

    #[test]
    fn a_slash_cites_its_first_commitment_and_its_sender() {
        let mut a = linked_block(Bytes::from(vec![0x04; 65]));
        a.seq_num = 3;
        let mut b = a.clone();
        b.body.deploys = vec![processed_deploy(1)];
        let evidence = SlashEvidence::Equivocation(evidence_in_order(&a, &b));

        let senders = slash_evidence_senders([&evidence]);

        assert_eq!(
            senders,
            std::collections::HashMap::from([(hash_block(&a), a.sender.clone())])
        );
    }

    #[test]
    fn a_commitment_binds_its_sender_and_sequence_number() {
        let mut b = empty_block();
        b.sender = Bytes::from(vec![0x04; 65]);
        b.seq_num = 7;
        let commitment = block_commitment(&b);
        let hash = commitment_hash(&commitment);

        let mut other_seq = commitment.clone();
        other_seq.seq_num = 8;
        let mut other_sender = commitment.clone();
        other_sender.sender = Bytes::from(vec![0x05; 65]);
        assert_ne!(commitment_hash(&other_seq), hash);
        assert_ne!(commitment_hash(&other_sender), hash);
    }

    #[test]
    fn reordering_deploys_changes_block_hash() {
        let d1 = processed_deploy(1);
        let d2 = processed_deploy(2);
        let mut a = empty_block();
        a.body.deploys = vec![d1.clone(), d2.clone()];
        let mut b = empty_block();
        b.body.deploys = vec![d2, d1];
        assert_ne!(hash_block(&a), hash_block(&b));
    }

    #[test]
    fn flipping_any_metadata_field_changes_hash() {
        let base = {
            let mut b = empty_block();
            b.body.deploys = vec![processed_deploy(1)];
            b
        };
        let h0 = hash_block(&base);

        // sender
        let mut b = base.clone();
        b.sender = Bytes::from(vec![1u8; 33]);
        assert_ne!(hash_block(&b), h0, "sender must affect hash");

        // seq_num
        let mut b = base.clone();
        b.seq_num = 1;
        assert_ne!(hash_block(&b), h0, "seq_num must affect hash");

        // shard_id
        let mut b = base.clone();
        b.shard_id = "other-shard".to_string();
        assert_ne!(hash_block(&b), h0, "shard_id must affect hash");

        // sig_algorithm
        let mut b = base.clone();
        b.sig_algorithm = "ed25519".to_string();
        assert_ne!(hash_block(&b), h0, "sig_algorithm must affect hash");

        // extra_bytes (block level)
        let mut b = base.clone();
        b.extra_bytes = Bytes::from(vec![0xFF]);
        assert_ne!(hash_block(&b), h0, "block.extra_bytes must affect hash");
    }

    #[test]
    fn flipping_any_header_field_changes_hash() {
        let base = empty_block();
        let h0 = hash_block(&base);

        let mut b = base.clone();
        b.header.timestamp += 1;
        assert_ne!(hash_block(&b), h0, "header.timestamp must affect hash");

        let mut b = base.clone();
        b.header.version += 1;
        assert_ne!(hash_block(&b), h0, "header.version must affect hash");

        let mut b = base.clone();
        b.header.parents_hash_list = vec![Bytes::from(vec![0xAA; 32])];
        assert_ne!(
            hash_block(&b),
            h0,
            "header.parents_hash_list must affect hash"
        );

        let mut b = base.clone();
        b.header.extra_bytes = Bytes::from(vec![0xCC]);
        assert_ne!(hash_block(&b), h0, "header.extra_bytes must affect hash");
    }

    #[test]
    fn flipping_any_body_field_changes_hash() {
        let base = empty_block();
        let h0 = hash_block(&base);

        let mut b = base.clone();
        b.body.state.pre_state_hash = Bytes::from(vec![0xA1; 32]);
        assert_ne!(hash_block(&b), h0, "pre_state_hash must affect hash");

        let mut b = base.clone();
        b.body.state.post_state_hash = Bytes::from(vec![0xA2; 32]);
        assert_ne!(hash_block(&b), h0, "post_state_hash must affect hash");

        let mut b = base.clone();
        b.body.state.block_number = 42;
        assert_ne!(hash_block(&b), h0, "block_number must affect hash");

        let mut b = base.clone();
        b.body.state.bonds = vec![Bond {
            validator: Bytes::from(vec![0xBB; 33]),
            stake: 1.into(),
        }];
        assert_ne!(hash_block(&b), h0, "bonds must affect hash");

        let mut b = base.clone();
        b.body.extra_bytes = Bytes::from(vec![0xDD]);
        assert_ne!(hash_block(&b), h0, "body.extra_bytes must affect hash");

        let mut b = base.clone();
        b.body.merge_base = Bytes::from(vec![0xEE; 32]);
        assert_ne!(hash_block(&b), h0, "merge_base must affect hash");

        let mut b = base.clone();
        b.body.deploys = vec![processed_deploy(1)];
        assert_ne!(hash_block(&b), h0, "deploys must affect hash");

        let mut b = base.clone();
        b.body.system_deploys = vec![processed_system_deploy_close()];
        assert_ne!(hash_block(&b), h0, "system_deploys must affect hash");

        let mut b = base.clone();
        b.body.rejected_deploys = vec![RejectedDeploy {
            sig: Bytes::from(vec![0xF1; 64]),
            duplicate: false,
            carrier: Bytes::from(vec![0xF2; 32]),
        }];
        assert_ne!(hash_block(&b), h0, "rejected_deploys must affect hash");

        let mut b = base.clone();
        b.body.applied_from_scope = vec![Bytes::from(vec![0xF3; 64])];
        assert_ne!(hash_block(&b), h0, "applied_from_scope must affect hash");
    }

    #[test]
    fn rejected_deploys_root_is_order_independent() {
        let r_a = RejectedDeploy {
            sig: Bytes::from(vec![0x01; 64]),
            duplicate: false,
            carrier: Bytes::new(),
        };
        let r_b = RejectedDeploy {
            sig: Bytes::from(vec![0x02; 64]),
            duplicate: false,
            carrier: Bytes::new(),
        };
        let mut a = empty_block();
        a.body.rejected_deploys = vec![r_a.clone(), r_b.clone()];
        let mut b = empty_block();
        b.body.rejected_deploys = vec![r_b, r_a];
        assert_eq!(
            hash_block(&a),
            hash_block(&b),
            "rejected_deploys root must be invariant under in-memory ordering"
        );
    }

    #[test]
    fn applied_from_scope_root_is_order_independent() {
        let s1 = Bytes::from(vec![0x11; 64]);
        let s2 = Bytes::from(vec![0x22; 64]);
        let mut a = empty_block();
        a.body.applied_from_scope = vec![s1.clone(), s2.clone()];
        let mut b = empty_block();
        b.body.applied_from_scope = vec![s2, s1];
        assert_eq!(
            hash_block(&a),
            hash_block(&b),
            "applied_from_scope root must be invariant under in-memory ordering"
        );
    }

    #[test]
    fn bigint_bonds_root_uses_canonical_amounts() {
        use prost::Message;
        let first = Bond {
            validator: Bytes::from_static(b"v"),
            stake: TokenAmount::max(),
        };
        let second = Bond {
            validator: Bytes::from_static(b"v\x01"),
            stake: TokenAmount::new(BigInt::from(1) << 248).unwrap(),
        };
        let leaf = crypto::rust::hash::merkle::hash_leaf_tagged(
            LEAF_BOND,
            &first.clone().to_proto().encode_to_vec(),
        );
        assert_eq!(
            bonds_root(&[first.clone()]),
            crypto::rust::hash::merkle::merkle_root(&MERKLE_PARAMS, &[leaf])
        );
        assert_ne!(bonds_root(&[first.clone()]), bonds_root(&[second.clone()]));
        assert_eq!(
            bonds_root(&[first.clone(), second.clone()]),
            bonds_root(&[second, first])
        );
    }

    #[test]
    fn bonds_root_is_order_independent() {
        let v1 = Bytes::from(vec![0x11; 33]);
        let v2 = Bytes::from(vec![0x22; 33]);
        let mut a = empty_block();
        a.body.state.bonds = vec![
            Bond {
                validator: v1.clone(),
                stake: 100.into(),
            },
            Bond {
                validator: v2.clone(),
                stake: 200.into(),
            },
        ];
        let mut b = empty_block();
        b.body.state.bonds = vec![
            Bond {
                validator: v2,
                stake: 200.into(),
            },
            Bond {
                validator: v1,
                stake: 100.into(),
            },
        ];
        assert_eq!(
            hash_block(&a),
            hash_block(&b),
            "bonds root must be invariant under in-memory ordering"
        );
    }

    #[test]
    fn deploy_inclusion_proof_verifies_against_block_hash() {
        // Given a block, a validator with the signed block_hash and
        // h_header + the deploy's Merkle path can verify that a
        // specific deploy appears in the block without the whole body.
        let mut b = empty_block();
        b.body.deploys = (0..5).map(processed_deploy).collect();
        b.body.system_deploys = vec![processed_system_deploy_close()];
        let block_hash = hash_block(&b);

        let leaves = deploys_root_leaves(&b);
        // Pick a middle leaf — tests the general proof path.
        let target_index = 3u32;
        let target_leaf = leaves[target_index as usize];

        // Deploys-root sibling path.
        let deploys_proof = merkle::build_proof(&MERKLE_PARAMS, &leaves, target_index)
            .expect("proof for valid index");
        let d_root = merkle::merkle_root(&MERKLE_PARAMS, &leaves);
        assert!(
            merkle::verify_proof(&MERKLE_PARAMS, &d_root, &target_leaf, &deploys_proof),
            "deploys-tree inclusion proof must verify",
        );

        // Top-level: combine recomputed d_root with recomputed h_header.
        let header_preimage_bytes = header_preimage(&block_commitment(&b));
        let h_header = merkle::hash_leaf_tagged(LEAF_HEADER, &header_preimage_bytes);
        let recomputed_top = hash_top(&h_header, &d_root);
        assert_eq!(
            recomputed_top.to_vec(),
            block_hash.to_vec(),
            "recomputed top node must equal block_hash",
        );
    }

    /// Determinism guard: a `ProcessedDeploy` built twice with the same
    /// data must prost-encode to byte-identical output.  The Merkle
    /// leaf hash is `Blake2b256(LEAF_DOMAIN || prost(pd))`, so any
    /// nondeterminism in prost's encoding of these messages (e.g. a
    /// future proto edit that adds a `map<_,_>` field) would silently
    /// desync validators' block hashes.  This test guards against that
    /// drift at the lowest cost: byte stability of two independent
    /// encodings.
    #[test]
    fn processed_deploy_encodes_deterministically() {
        let a = processed_deploy(42);
        let b = processed_deploy(42);
        // `processed_deploy` uses a fresh keypair each call, so the
        // signatures differ — strip the signature-related fields and
        // compare the remainder for byte-stability of the proto
        // encoding ITSELF (not the random key).
        let bytes_of = |pd: &ProcessedDeploy| -> Vec<u8> {
            use prost::Message as _;
            // Zero out non-content fields that vary with the random
            // keypair.
            let mut normalized = pd.clone();
            normalized.deploy.sig = Bytes::new();
            normalized.deploy.pk = crypto::rust::public_key::PublicKey::from_bytes(&[]);
            normalized.to_proto().encode_to_vec()
        };
        assert_eq!(
            bytes_of(&a),
            bytes_of(&b),
            "ProcessedDeploy prost encoding must be byte-deterministic for identical content"
        );
        // Encode twice: same bytes.
        assert_eq!(bytes_of(&a), bytes_of(&a));
    }

    #[test]
    fn processed_system_deploy_encodes_deterministically() {
        use prost::Message as _;
        let a = processed_system_deploy_close();
        let b = processed_system_deploy_close();
        let ea = a.clone().to_proto().encode_to_vec();
        let eb = b.to_proto().encode_to_vec();
        assert_eq!(ea, eb);
        // Encode twice: same bytes.
        assert_eq!(
            a.clone().to_proto().encode_to_vec(),
            a.to_proto().encode_to_vec()
        );
    }

    // ---------------------------------------------------------------
    // Gap-closing tests from the coverage review (tests 1–5).
    // ---------------------------------------------------------------

    /// Test 1 — end-to-end sign → verify round-trip through
    /// `sign_block_with_leaves`.  The paper's hot path is: compute
    /// leaves during replay, pass them to `sign_block_with_leaves`,
    /// gossip the signed block, every other node recomputes the hash
    /// via `hash_block(stored_block)`.  If the leaves are ever threaded
    /// in the wrong order, the signed `block_hash` and the recomputed
    /// hash diverge and the block is rejected by every validator.
    /// This test pins the contract: for any valid (block, leaves)
    /// pair where leaves == `deploys_root_leaves(block)` in commit
    /// order, `sign_block_with_leaves(block, leaves)` produces a
    /// signed block whose `block_hash` equals `hash_block(signed)`.
    #[test]
    fn sign_block_with_leaves_roundtrips_to_hash_block() {
        use crypto::rust::private_key::PrivateKey;

        use crate::rust::validator_identity::ValidatorIdentity;

        let mut unsigned = empty_block();
        unsigned.body.deploys = vec![
            processed_deploy(1),
            processed_deploy(2),
            processed_deploy(3),
        ];
        unsigned.body.system_deploys = vec![
            processed_system_deploy_close(),
            processed_system_deploy_slash(0x42),
        ];
        // Also give the block some rejected deploys and applied-from-scope
        // so the header preimage is non-trivial.
        unsigned.body.rejected_deploys = vec![RejectedDeploy {
            sig: Bytes::from(vec![0x77; 64]),
            duplicate: false,
            carrier: Bytes::from(vec![0x88; 32]),
        }];
        unsigned.body.applied_from_scope = vec![Bytes::from(vec![0x99; 64])];

        // Compute leaves the way the propose path would: from the body
        // in commit order (user deploys first, then system).  This is
        // the same vector `replay_deploys` streams out.
        let leaves = deploys_root_leaves(&unsigned);

        // Sign.  `sign_block_with_leaves` sets sender + sig_algorithm +
        // computes `block_hash` from the leaves + signs that hash.
        let sk = PrivateKey::from_bytes(&[0x11; 32]);
        let vi = ValidatorIdentity::new(&sk);
        let signed = vi.sign_block_with_leaves(&unsigned, &leaves);

        // The signed block_hash must equal what a receiver computes
        // via Validate::block_hash → hash_block.
        let recomputed = hash_block(&signed);
        assert_eq!(
            signed.block_hash.to_vec(),
            recomputed.to_vec(),
            "sign_block_with_leaves produced a hash that hash_block disagrees with — \
             every validator would reject this block"
        );

        // And the slow-path sign (which recomputes leaves itself) must
        // agree with the fast path.
        let signed_slow = vi.sign_block(&unsigned);
        assert_eq!(
            signed.block_hash.to_vec(),
            signed_slow.block_hash.to_vec(),
            "sign_block and sign_block_with_leaves disagree on block_hash"
        );
    }

    /// Test 2 — the per-deploy leaf stream from `replay_deploys` is
    /// identical to what `deploys_root_leaves` recomputes from the
    /// block body.  This is the propose/validate agreement contract:
    /// propose hashes leaves on the fly, validate recomputes them from
    /// the stored body, and the two sequences MUST match element-wise.
    /// A silent reordering in the replay loop would ship bad blocks.
    #[test]
    fn replay_order_leaves_equal_body_order_leaves() {
        // Simulate the replay loop: user deploys first (in commit
        // order), then system deploys.  Each leaf is hashed with the
        // same per-item hash the stored-body recomputation uses.
        let user: Vec<ProcessedDeploy> = (0..5).map(processed_deploy).collect();
        let system: Vec<ProcessedSystemDeploy> = vec![
            processed_system_deploy_close(),
            processed_system_deploy_slash(0x11),
            processed_system_deploy_failed("replay-error"),
        ];
        let streamed: Vec<[u8; 32]> = user
            .iter()
            .map(hash_processed_deploy_leaf)
            .chain(system.iter().map(hash_processed_system_deploy_leaf))
            .collect();

        let mut b = empty_block();
        b.body.deploys = user;
        b.body.system_deploys = system;
        let recomputed = deploys_root_leaves(&b);

        assert_eq!(
            streamed, recomputed,
            "replay-time leaf stream must equal body-recompute leaf stream — \
             a mismatch means propose and validate would disagree on block_hash"
        );
    }

    /// Test 3a — all three `ProcessedSystemDeploy` variants
    /// (Close/Slash/Failed) encode deterministically and change the
    /// block hash when inserted.  CloseBlockSystemDeploy was already
    /// covered; this fills in Slash and Failed.
    #[test]
    fn all_system_deploy_variants_affect_hash_and_encode_deterministically() {
        use prost::Message as _;

        let variants: Vec<(&str, ProcessedSystemDeploy)> = vec![
            ("close", processed_system_deploy_close()),
            ("slash", processed_system_deploy_slash(0x33)),
            ("failed", processed_system_deploy_failed("insufficient gas")),
        ];

        // Each variant must prost-encode byte-stably.
        for (name, v) in &variants {
            let a = v.clone().to_proto().encode_to_vec();
            let b = v.clone().to_proto().encode_to_vec();
            assert_eq!(a, b, "{name} must prost-encode deterministically");
        }

        // Each variant must produce a distinct block hash when it's the
        // sole system deploy — guards against the proto encoding
        // accidentally emitting identical bytes across variants.
        let mut hashes = std::collections::HashSet::new();
        let empty_hash = hash_block(&empty_block());
        hashes.insert(empty_hash.to_vec());
        for (name, v) in variants {
            let mut b = empty_block();
            b.body.system_deploys = vec![v];
            let h = hash_block(&b);
            assert!(
                hashes.insert(h.to_vec()),
                "{name} variant did not change block_hash — hash collision across variants",
            );
        }
    }

    /// Test 3b — Slash with different field values produces different
    /// hashes.  Guards against the oneof encoding dropping a field.
    #[test]
    fn slash_system_deploy_field_mutations_change_hash() {
        let mut b = empty_block();
        b.body.system_deploys = vec![processed_system_deploy_slash(0x01)];
        let h0 = hash_block(&b);

        let mut b2 = empty_block();
        b2.body.system_deploys = vec![processed_system_deploy_slash(0x02)];
        assert_ne!(
            hash_block(&b2),
            h0,
            "Slash with different seed must produce different hash"
        );

        let mut evidence = slash_evidence_pair(0x01);
        evidence.second.sig = Bytes::from(vec![0x55; 70]);
        let mut b3 = empty_block();
        b3.body.system_deploys = vec![ProcessedSystemDeploy::Succeeded {
            event_list: vec![],
            system_deploy: SystemDeployData::create_slash(
                SlashEvidence::Equivocation(evidence),
                crypto::rust::public_key::PublicKey::from_bytes(&[0x01; 33]),
            ),
        }];
        assert_ne!(hash_block(&b3), h0, "the slash's evidence must affect hash",);
    }

    /// Test 4 — strong determinism guard: no `map<_,_>` field exists
    /// on any protobuf message transitively reachable from
    /// `ProcessedDeployProto` or `ProcessedSystemDeployProto`.  A
    /// `map<>` field under proto3 encodes map entries in
    /// implementation-dependent order, which would silently desync
    /// block hashes across validators.  This static check runs at
    /// test time against the committed .proto files.
    ///
    /// If this test fails: either (a) a new reachable message was
    /// added — list it in `REACHABLE` below after confirming it has
    /// no `map<>` field, or (b) a `map<>` field was added to an
    /// existing message — redesign the leaf-hash construction to
    /// canonicalize the map before hashing, or remove the map field.
    #[test]
    fn processed_deploy_subtree_has_no_proto_map_fields() {
        const CASPER_PROTO: &str =
            include_str!("../../../../models/src/main/protobuf/CasperMessage.proto");
        const RHOTYPES_PROTO: &str =
            include_str!("../../../../models/src/main/protobuf/RhoTypes.proto");

        // Transitive closure of messages reachable from
        // ProcessedDeployProto and ProcessedSystemDeployProto.  Review
        // when adding any new field to any of these messages.
        const REACHABLE_IN_CASPER: &[&str] = &[
            "ProcessedDeployProto",
            "ProcessedSystemDeployProto",
            "DeployDataProto",
            "DeployParameter",
            "RholangValue",
            "RholangSequence",
            "RholangMap",
            "RholangMapEntry",
            "RholangNil",
            "SystemDeployDataProto",
            "SlashSystemDeployDataProto",
            "BlockCommitmentProto",
            "HeaderProto",
            "CloseBlockSystemDeployDataProto",
            "EventProto",
            "ProduceEventProto",
            "ConsumeEventProto",
            "CommEventProto",
            "PeekProto",
        ];
        const REACHABLE_IN_RHOTYPES: &[&str] = &["PCost"];

        for name in REACHABLE_IN_CASPER {
            let body = extract_message_body(CASPER_PROTO, name)
                .unwrap_or_else(|| panic!("message `{name}` not found in CasperMessage.proto"));
            let stripped = strip_proto_line_comments(&body);
            assert!(
                !stripped.contains("map<"),
                "message `{name}` contains a proto `map<>` field.  Maps are nondeterministically \
                 encoded by prost under proto3, which would desync block hashes across \
                 validators.  Either (a) replace the map with a repeated-of-entries message \
                 and sort before hashing, or (b) canonicalize the map in the leaf-hash input."
            );
        }
        for name in REACHABLE_IN_RHOTYPES {
            let body = extract_message_body(RHOTYPES_PROTO, name)
                .unwrap_or_else(|| panic!("message `{name}` not found in RhoTypes.proto"));
            let stripped = strip_proto_line_comments(&body);
            assert!(
                !stripped.contains("map<"),
                "message `{name}` (RhoTypes.proto) contains a proto `map<>` field — see \
                 processed_deploy_subtree_has_no_proto_map_fields docs for the fix path."
            );
        }
    }

    /// Extract the body (text between the message's opening `{` and its
    /// matching `}`) for the named message in a .proto file.  Handles
    /// nested braces (none expected in our schemas but defensive).
    fn extract_message_body(proto: &str, msg_name: &str) -> Option<String> {
        // Match either `message Foo {` or `message Foo{` (no space).
        let needle_a = format!("message {msg_name} {{");
        let needle_b = format!("message {msg_name}{{");
        let start = proto.find(&needle_a).or_else(|| proto.find(&needle_b))?;
        let body_start = proto[start..].find('{')? + start + 1;
        let bytes = proto.as_bytes();
        let mut depth: i32 = 1;
        let mut i = body_start;
        while i < bytes.len() {
            match bytes[i] {
                b'{' => depth += 1,
                b'}' => {
                    depth -= 1;
                    if depth == 0 {
                        return Some(proto[body_start..i].to_string());
                    }
                }
                _ => {}
            }
            i += 1;
        }
        None
    }

    /// Strip `//` line comments.  The .proto files use `//` for comments
    /// that may contain the text `map<` incidentally; the brace parser
    /// doesn't care about these but the `map<` substring check would
    /// false-positive without stripping.
    fn strip_proto_line_comments(s: &str) -> String {
        s.lines()
            .map(|l| l.split("//").next().unwrap_or(""))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Test 5a — `hash_block_with_leaves` pins its own contract:
    /// given leaves that DO match the body (commit-order deploys),
    /// output equals the slow-path `hash_block`.  Given leaves that
    /// don't match, output is different.  This catches a bug where
    /// the fast path silently normalizes / sorts / dedupes leaves
    /// internally — which would mask propose/validate desync.
    #[test]
    fn hash_block_with_leaves_respects_the_leaves_argument() {
        let mut b = empty_block();
        b.body.deploys = vec![processed_deploy(1), processed_deploy(2)];
        b.body.system_deploys = vec![processed_system_deploy_close()];

        let correct_leaves = deploys_root_leaves(&b);
        let h_correct = hash_block_with_leaves(&b, &correct_leaves);
        assert_eq!(
            h_correct.to_vec(),
            hash_block(&b).to_vec(),
            "correct leaves must agree with recompute path",
        );

        // All-zero leaves of correct length: must differ.
        let zero_leaves = vec![[0u8; 32]; correct_leaves.len()];
        assert_ne!(
            hash_block_with_leaves(&b, &zero_leaves).to_vec(),
            h_correct.to_vec(),
            "zeroed leaves must produce a different hash — fast path must not ignore its input",
        );

        // Reordered leaves: must differ.
        let mut reversed = correct_leaves.clone();
        reversed.reverse();
        assert_ne!(
            hash_block_with_leaves(&b, &reversed).to_vec(),
            h_correct.to_vec(),
            "reversed leaves must produce a different hash — fast path must not sort internally",
        );
    }

    /// Test 5b — wrong leaf count (too few / too many) produces a
    /// different hash.  Catches a bug where the fast path silently
    /// pads or truncates to match the body length.
    #[test]
    fn hash_block_with_leaves_rejects_wrong_cardinality() {
        let mut b = empty_block();
        b.body.deploys = vec![processed_deploy(1), processed_deploy(2)];
        let correct_leaves = deploys_root_leaves(&b);
        let h_correct = hash_block_with_leaves(&b, &correct_leaves);

        // Truncated: 1 leaf instead of 2.
        let truncated = &correct_leaves[..1];
        assert_ne!(
            hash_block_with_leaves(&b, truncated).to_vec(),
            h_correct.to_vec(),
            "truncated leaves must produce a different hash",
        );

        // Padded: 3 leaves instead of 2.
        let mut padded = correct_leaves.clone();
        padded.push([0xAA; 32]);
        assert_ne!(
            hash_block_with_leaves(&b, &padded).to_vec(),
            h_correct.to_vec(),
            "padded leaves must produce a different hash",
        );

        // Empty leaves on non-empty body: must differ.
        assert_ne!(
            hash_block_with_leaves(&b, &[]).to_vec(),
            h_correct.to_vec(),
            "empty leaves on non-empty body must produce a different hash",
        );
    }

    /// Correctness pin for the Rayon-parallel branch of
    /// `deploys_root_leaves` (triggered at or above
    /// `PARALLEL_LEAF_THRESHOLD`): the parallel pass must produce a
    /// byte-identical leaf vector to a serial recomputation.  Rayon's
    /// `par_iter().collect()` preserves input order, so this test
    /// exercises both (a) that invariant and (b) that leaf hashing is a
    /// pure function of each deploy — no shared state leaked between
    /// threads.
    #[test]
    fn parallel_deploys_root_leaves_matches_serial() {
        // Pick a user-deploy count well above the threshold so the
        // parallel branch is taken for sure.
        let n_user = (PARALLEL_LEAF_THRESHOLD * 4).max(64);
        let n_system = 3;
        let mut b = empty_block();
        b.body.deploys = (0..n_user as i64).map(processed_deploy).collect();
        b.body.system_deploys = (0..n_system)
            .map(|i| {
                if i % 2 == 0 {
                    processed_system_deploy_close()
                } else {
                    processed_system_deploy_slash((i as u8).wrapping_add(7))
                }
            })
            .collect();

        // Parallel path (via the real function).
        let parallel_leaves = deploys_root_leaves(&b);
        assert_eq!(parallel_leaves.len(), n_user + n_system);

        // Serial recomputation inline — mirrors the sequential-branch
        // body of `deploys_root_leaves` so this test fails if either
        // path mutates its input or returns leaves in the wrong order.
        let mut serial_leaves: Vec<[u8; 32]> =
            Vec::with_capacity(b.body.deploys.len() + b.body.system_deploys.len());
        for pd in &b.body.deploys {
            serial_leaves.push(hash_processed_deploy_leaf(pd));
        }
        for psd in &b.body.system_deploys {
            serial_leaves.push(hash_processed_system_deploy_leaf(psd));
        }

        assert_eq!(
            parallel_leaves, serial_leaves,
            "parallel deploys_root_leaves diverged from serial recomputation",
        );

        // And the block hash itself must come out identical on both paths.
        let h_parallel = hash_block(&b);
        let h_fast = hash_block_with_leaves(&b, &serial_leaves);
        assert_eq!(
            h_parallel.to_vec(),
            h_fast.to_vec(),
            "hash_block (parallel internal path) disagrees with \
             hash_block_with_leaves (serial-recomputed leaves) — \
             a mismatch means propose and validate would disagree",
        );
    }

    /// Golden hex for the empty block fixture.  Pins the whole hash
    /// recipe (header-preimage field order, domain bytes, scheme
    /// version, top-combiner).  Any accidental change to the Merkle
    /// scheme trips this test visibly in CI.  Regenerate ONLY when
    /// intentionally hard-forking the shard's block-hash scheme.
    #[test]
    fn hash_block_empty_golden_hex() {
        let b = empty_block();
        let h = hash_block(&b);
        let hex = h.iter().fold(String::with_capacity(64), |mut acc, byte| {
            use std::fmt::Write;
            let _ = write!(acc, "{byte:02x}");
            acc
        });
        // Regenerate via:
        //   cargo test -p casper merkle_block_hash_tests::hash_block_empty_golden_hex -- --nocapture
        // ONLY when intentionally hard-forking the Merkle scheme.  The
        // empty-block fixture is defined by `empty_block()` above:
        // zero deploys, zero system deploys, zero bonds, 32-byte zero
        // pre/post state hashes, sender = 33 zero bytes, timestamp =
        // 1_700_000_000_000, version = 1, shard_id = "test-shard",
        // sig_algorithm = "secp256k1".
        const EXPECTED: &str = "0ab9ef838084011aea085623f944d03c1f9114fb8deb8365b652e08a0adcdffe";
        assert_eq!(hex, EXPECTED, "block-hash recipe changed");
    }

    /// A block with every field the hash commits to set.
    fn populated_block() -> BlockMessage {
        let mut b = empty_block();
        b.header.parents_hash_list = vec![Bytes::from(vec![1; 32]), Bytes::from(vec![2; 32])];
        b.header.extra_bytes = Bytes::from(vec![3; 4]);
        b.header.chain_id = Bytes::from(vec![4; 32]);
        b.body.state.pre_state_hash = Bytes::from(vec![5; 32]);
        b.body.state.post_state_hash = Bytes::from(vec![6; 32]);
        b.body.state.bonds = vec![Bond {
            validator: Bytes::from(vec![7; 65]),
            stake: 100.into(),
        }];
        b.body.state.block_number = 42;
        b.body.rejected_deploys = vec![RejectedDeploy {
            sig: Bytes::from(vec![8; 64]),
            duplicate: true,
            carrier: Bytes::from(vec![9; 32]),
        }];
        b.body.applied_from_scope = vec![Bytes::from(vec![10; 64])];
        b.body.merge_base = Bytes::from(vec![11; 32]);
        b.body.extra_bytes = Bytes::from(vec![12; 4]);
        b.body.system_deploys = vec![processed_system_deploy_slash(13)];
        b.sender = Bytes::from(vec![14; 65]);
        b.seq_num = 7;
        b.extra_bytes = Bytes::from(vec![15; 4]);
        b.justifications = vec![Justification {
            validator: Bytes::from(vec![16; 65]),
            latest_block_hash: Bytes::from(vec![17; 32]),
        }];
        b.body.statements = vec![Statement::CommitteeHandoff {
            epoch: 18,
            committee_root: Bytes::from(vec![19; 32]),
        }];
        b.body.state.floor = Some(
            models::rust::casper::protocol::casper_message::FinalizedFloor {
                floor_hash: Bytes::from(vec![21; 32]),
                floor_number: 40,
                frontier_hash: Bytes::from(vec![22; 32]),
                frontier_number: 39,
            },
        );
        b
    }

    #[test]
    fn the_block_hash_commits_to_its_floor_and_its_statements() {
        let block = populated_block();
        let mut other_frontier = block.clone();
        if let Some(floor) = other_frontier.body.state.floor.as_mut() {
            floor.frontier_number = 40;
        }
        let mut no_floor = block.clone();
        no_floor.body.state.floor = None;
        let mut other_root = block.clone();
        other_root.body.statements = vec![Statement::CommitteeHandoff {
            epoch: 18,
            committee_root: Bytes::from(vec![20; 32]),
        }];
        let mut no_statements = block.clone();
        no_statements.body.statements.clear();

        for changed in [other_frontier, no_floor, other_root, no_statements] {
            assert_ne!(hash_block(&block), hash_block(&changed));
        }
        assert_eq!(
            commitment_hash(&block_commitment(&block)),
            hash_block(&block)
        );
    }

    /// Slash evidence reads a linked block's recovery and its recovery
    /// commitments, and nothing else of its statements: a link proves the
    /// block's statements root while carrying only those, however many
    /// statements of other kinds the block makes. A link that leaves one of
    /// them out proves nothing.
    #[test]
    fn an_evidence_link_carries_only_the_statements_evidence_reads() {
        let commitment = Statement::RecoveryCommitment {
            target: Bytes::from(vec![8; 65]),
            recovery_id: Bytes::from(vec![9; 32]),
            latest_hash: Bytes::from(vec![10; 32]),
            latest_seq: 3,
            since_epoch: 1,
        };
        let recovery = Statement::Recovery {
            recovery_id: Bytes::from(vec![11; 32]),
            recovered_to: Bytes::new(),
            unheard: vec![],
        };
        let handoff = Statement::CommitteeHandoff {
            epoch: 2,
            committee_root: Bytes::from(vec![12; 32]),
        };
        let vote = Statement::Vote {
            claim: models::rust::casper::protocol::casper_message::ClaimId {
                family: models::rust::casper::protocol::casper_message::ClaimFamily::Eject,
                target: Bytes::from(vec![13; 65]),
                opened_at: 4,
                proposer: Bytes::from(vec![14; 65]),
            },
            yea: true,
            testimony: None,
        };
        let mut block = linked_block(Bytes::from(vec![7; 65]));
        block.body.statements = vec![handoff, commitment.clone(), vote, recovery.clone()];
        let committed = block_commitment(&block);

        let link = evidence_link(&block).expect("a linked block");
        assert_eq!(link.statements, vec![commitment, recovery]);
        assert!(
            linked_previous(&link, &committed).is_some(),
            "the link proves the block's statements root"
        );

        let mut hidden = link.clone();
        hidden
            .statements
            .retain(|statement| !matches!(statement, Statement::RecoveryCommitment { .. }));
        assert!(
            linked_previous(&hidden, &committed).is_none(),
            "a link hiding a commitment proves nothing"
        );
    }

    /// Pins the hash of a block with every committed field set, so a field
    /// dropped from or reordered in the preimage changes it.
    #[test]
    fn hash_block_populated_golden_hex() {
        const EXPECTED: &str = "9a1f87b5fa2f4a3b705a5c52b555ba2014baa98ec86f3bf0273b96d17d57c096";
        assert_eq!(
            hex::encode(hash_block(&populated_block())),
            EXPECTED,
            "block-hash recipe changed"
        );
    }

    // ---------------------------------------------------------------
    // Performance guard: micro-bench of hash_block / hash_block_with_leaves
    // across representative block shapes.  Marked #[ignore] so it only
    // runs on explicit invocation (prints wall-clock timings to stdout):
    //
    //   cargo test --release -p casper -- --ignored --nocapture \
    //       merkle_block_hash_tests::hash_block_timing
    //
    // The paper's targets (capnp-vs-protobuf.pdf §6 Table 7, 2 vCPU Xeon
    // 2.8 GHz baseline): end-of-block hash check on a 32-deploy block
    // falls from ~463 us (old serial scheme) to ~7 us (new scheme, when
    // the leaves were computed during replay).  We don't try to match
    // those absolute numbers on arbitrary developer hardware; instead
    // this test enforces a *loose* ceiling that regressions in the hash
    // path would blow past.  Tighten the thresholds if the implementation
    // gets noticeably faster.
    // ---------------------------------------------------------------

    fn bench_block(n_user: usize, n_system: usize) -> BlockMessage {
        let mut b = empty_block();
        b.body.deploys = (0..n_user as i64).map(processed_deploy).collect();
        b.body.system_deploys = (0..n_system)
            .map(|i| {
                if i % 2 == 0 {
                    processed_system_deploy_close()
                } else {
                    processed_system_deploy_slash((i as u8).wrapping_add(1))
                }
            })
            .collect();
        b
    }

    fn time_us<F: FnMut()>(iters: u32, mut f: F) -> u128 {
        let t0 = std::time::Instant::now();
        for _ in 0..iters {
            f();
        }
        t0.elapsed().as_micros() / iters as u128
    }

    #[test]
    #[ignore]
    fn hash_block_timing() {
        // Warm up prost allocator paths once so the first measurement
        // isn't dominated by first-call setup noise.
        let warmup = bench_block(4, 1);
        for _ in 0..100 {
            std::hint::black_box(hash_block(&warmup));
        }

        let shapes = [(0usize, 0usize), (1, 0), (8, 1), (32, 1), (200, 1)];
        println!();
        println!(
            "{:>8} {:>8}  {:>10}  {:>12}  {:>12}",
            "n_user", "n_system", "recompute", "fast_path", "ratio"
        );
        println!(
            "{:>8} {:>8}  {:>10}  {:>12}  {:>12}",
            "------", "--------", "---------", "---------", "-----"
        );
        for (n_user, n_system) in shapes {
            let b = bench_block(n_user, n_system);
            let leaves = deploys_root_leaves(&b);
            let iters: u32 = if n_user >= 32 { 50 } else { 500 };

            let recompute_us = time_us(iters, || {
                std::hint::black_box(hash_block(&b));
            });
            let fast_us = time_us(iters, || {
                std::hint::black_box(hash_block_with_leaves(&b, &leaves));
            });
            let ratio = if fast_us > 0 {
                recompute_us as f64 / fast_us as f64
            } else {
                f64::INFINITY
            };
            println!(
                "{:>8} {:>8}  {:>8} us  {:>10} us  {:>12.1}x",
                n_user, n_system, recompute_us, fast_us, ratio
            );
        }

        // Loose regression ceiling.  The paper reports a 32-deploy
        // end-of-block check at 7 us when leaves are pre-computed (the
        // fast path).  Even on a slow laptop with a 10x slowdown
        // allowance, this should stay well under 1 ms.  If this trips,
        // either (a) something regressed on the hot path, or (b) the
        // test is running on contended CI hardware with less headroom
        // than the 100x slack suggests — in which case loosen deliberately
        // rather than papering over a real slowdown.
        const CEILING_US: u128 = 1_000;
        let b32 = bench_block(32, 1);
        let leaves32 = deploys_root_leaves(&b32);
        let fast_32_us = time_us(100, || {
            std::hint::black_box(hash_block_with_leaves(&b32, &leaves32));
        });
        assert!(
            fast_32_us <= CEILING_US,
            "hash_block_with_leaves on 32-user+1-system block took {fast_32_us} us, \
             exceeds regression ceiling {CEILING_US} us (paper target ~7 us)"
        );
    }
}

#[cfg(test)]
mod hash_block_tests {
    use models::rust::block_implicits::get_random_block_default;

    use super::*;

    fn justification(validator: u8, block: u8) -> Justification {
        Justification {
            validator: vec![validator; 65].into(),
            latest_block_hash: vec![block; 32].into(),
        }
    }

    #[test]
    fn hash_block_commits_to_justifications() {
        let mut block = get_random_block_default();
        block.justifications = vec![justification(1, 1), justification(2, 2)];
        let original = hash_block(&block);

        let mut changed = block.clone();
        changed.justifications[1].latest_block_hash = vec![3; 32].into();
        let mut removed = block.clone();
        removed.justifications.pop();
        let mut added = block.clone();
        added.justifications.push(justification(3, 3));
        let mut moved_to_extra_bytes = removed.clone();
        moved_to_extra_bytes.extra_bytes = [vec![2; 65], vec![2; 32]].concat().into();

        for mutated in [changed, removed, added, moved_to_extra_bytes] {
            assert_ne!(hash_block(&mutated), original);
        }
    }

    #[test]
    fn moving_bytes_between_adjacent_fields_changes_the_hash() {
        use prost::bytes::Bytes;

        let mut block = get_random_block_default();
        block.body.merge_base = vec![7; 32].into();
        block.body.extra_bytes = vec![8; 4].into();
        block.extra_bytes = vec![9; 4].into();
        block.sig_algorithm = "secp256k1".to_string();
        block.shard_id = "root".to_string();
        let original = hash_block(&block);
        let join = |a: &[u8], b: &[u8]| -> Bytes { [a, b].concat().into() };

        let mut pre_into_post = block.clone();
        let pre = block.body.state.pre_state_hash.clone();
        pre_into_post.body.state.pre_state_hash = pre.slice(..pre.len() - 1);
        pre_into_post.body.state.post_state_hash =
            join(&pre[pre.len() - 1..], &block.body.state.post_state_hash);

        let mut merge_base_into_body_extra = block.clone();
        merge_base_into_body_extra.body.merge_base = Bytes::new();
        merge_base_into_body_extra.body.extra_bytes =
            join(&block.body.merge_base, &block.body.extra_bytes);

        let mut body_extra_into_sender = block.clone();
        body_extra_into_sender.body.extra_bytes = Bytes::new();
        body_extra_into_sender.sender = join(&block.body.extra_bytes, &block.sender);

        let mut sig_algorithm_into_sender = block.clone();
        sig_algorithm_into_sender.sender = join(&block.sender, b"s");
        sig_algorithm_into_sender.sig_algorithm = "ecp256k1".to_string();

        let mut shard_id_into_extra = block.clone();
        shard_id_into_extra.shard_id = String::new();
        shard_id_into_extra.extra_bytes = join(b"root", &block.extra_bytes);

        for mutated in [
            pre_into_post,
            merge_base_into_body_extra,
            body_extra_into_sender,
            sig_algorithm_into_sender,
            shard_id_into_extra,
        ] {
            assert_ne!(hash_block(&mutated), original);
        }
    }

    /// A block justified by `justifications`, listed as signing lists them.
    fn justified_by(mut justifications: Vec<Justification>) -> BlockMessage {
        justifications.sort_by(|a, b| a.validator.cmp(&b.validator));
        let mut block = get_random_block_default();
        block.justifications = justifications;
        block
    }

    #[test]
    fn an_unheard_proof_holds_wherever_the_validator_would_sit() {
        let genesis: BlockHash = vec![0; 32].into();
        let heard = justified_by(vec![
            justification(5, 9),
            justification(1, 9),
            justification(3, 0),
        ]);
        let empty = justified_by(Vec::new());
        let cases = [
            (&heard, 3u8, "its own entry names genesis"),
            (&heard, 0, "before the first entry"),
            (&heard, 2, "between two entries"),
            (&heard, 4, "between two entries"),
            (&heard, 6, "after the last entry"),
            (&empty, 2, "no entries at all"),
        ];
        for (block, validator, case) in cases {
            let validator = vec![validator; 65];
            let proof = unheard_proof(block, &validator, &genesis).expect(case);
            assert!(
                proves_unheard(&proof, &block_commitment(block), &validator, &genesis),
                "{case}"
            );
        }
        for validator in [1u8, 5] {
            assert_eq!(unheard_proof(&heard, &[validator; 65], &genesis), None);
        }
    }

    #[test]
    fn an_unheard_proof_cannot_be_forged() {
        let genesis: BlockHash = vec![0; 32].into();
        let block = justified_by(vec![
            justification(1, 9),
            justification(3, 9),
            justification(5, 9),
            justification(7, 9),
        ]);
        let commitment = block_commitment(&block);
        let absent = vec![4; 65];
        let honest = unheard_proof(&block, &absent, &genesis).expect("4 is not justified");
        assert!(proves_unheard(&honest, &commitment, &absent, &genesis));

        let first = unheard_proof(&block, &[0; 65], &genesis)
            .and_then(|p| p.above)
            .expect("entry of 1");
        let skipped = UnheardProof {
            below: Some(first),
            ..honest.clone()
        };
        assert!(
            !proves_unheard(&skipped, &commitment, &[3; 65], &genesis),
            "entries 1 and 5 are not neighbours, so 3 may sit between them"
        );

        let mut claimed_at_genesis = honest.clone();
        let mut own = honest.below.clone().expect("entry of 3");
        own.justification.latest_block_hash = genesis.clone();
        claimed_at_genesis.below = Some(own);
        claimed_at_genesis.above = None;
        assert!(
            !proves_unheard(&claimed_at_genesis, &commitment, &[3; 65], &genesis),
            "3 is justified with a block other than genesis"
        );

        let shortened = UnheardProof {
            justification_count: 3,
            above: None,
            ..honest.clone()
        };
        assert!(
            !proves_unheard(&shortened, &commitment, &absent, &genesis),
            "the root commits four entries, so the entry of 3 is not the last"
        );

        let other = block_commitment(&justified_by(vec![justification(1, 9)]));
        assert!(!proves_unheard(&honest, &other, &absent, &genesis));
    }
}
