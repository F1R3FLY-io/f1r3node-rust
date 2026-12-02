// Shared helpers for the Track 2 production-path integration
// tests and Track 3 triple-bisimilarity proptests.
//
// Reference: docs/casper/theory/slashing/design/14-test-plan.md §14.3.5
// (production-path integration), §14.5 (cross-tier bisim).
// Plan-agent design from session ending at commit 030336a.

#![allow(dead_code)]

use std::collections::HashMap;

// Changed by DR-134 (DR-66 item 1): the builders take offered deploys.
// use crypto::rust::signatures::signed::Signed;
// use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the imports
// of `PendingDeployCandidate` and `Casper`, which only the retired checkpoint builders used.
// Restore:
// git show 14b867d52:casper/tests/slashing/integration_helpers.rs | sed -n '15,16p'
use casper::rust::errors::CasperError;
use casper::rust::util::proto_util;
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the imports
// of the close-block system deploy and of `interpreter_util`, which only the retired checkpoint
// builders used. Restore:
// git show 14b867d52:casper/tests/slashing/integration_helpers.rs | sed -n '19,21p'
use models::rust::casper::protocol::casper_message::BlockMessage;
use num_traits::ToPrimitive;
use prost::bytes::Bytes;

// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the import
// of `BlockData`, which only the retired checkpoint builders used. Restore:
// git show 14b867d52:casper/tests/slashing/integration_helpers.rs | sed -n '25,25p'
use super::production_adapter::SlashingProductionAdapter;
use crate::helper::offered_deploy::OfferedDeploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisContext;

/// Capture a production-tier snapshot at the post-state hash of
/// `block`. Reads bonds and active set from the node's
/// `RuntimeManager`, projects equivocation records from the node's
/// `BlockDagKeyValueStorage`, and computes `coop_vault` via the
/// stake-conservation formula.
///
/// `validators` is the canonical "v0", "v1", ... mapping established
/// by `canonical_validator_order(genesis)`.
pub async fn production_snapshot_at(
    node: &TestNode,
    block: &BlockMessage,
    genesis_block: &BlockMessage,
    validators: Vec<Bytes>,
) -> Result<SlashingProductionAdapter, CasperError> {
    let post_state_hash = proto_util::post_state_hash(block);

    let bonds = node.runtime_manager.compute_bonds(&post_state_hash).await?;
    let active_set = node
        .runtime_manager
        .get_active_validators(&post_state_hash)
        .await?;

    // Convert Bond { validator: ByteString, stake: i64 } to the
    // adapter's expected `&[(Bytes, i64)]`.
    let bonds_table: Vec<(Bytes, i64)> = bonds
        .iter()
        .map(|b| {
            (
                b.validator.clone(),
                b.stake
                    .as_bigint()
                    .to_i64()
                    .expect("finite slashing fixture stake"),
            )
        })
        .collect();
    let active_table: Vec<Bytes> = active_set.to_vec();

    // Coop-vault formula per design §14.6 stake-conservation
    // invariant: genesis_total_stake = sum(current_bonds) + coop_vault
    // (modulo bond-floor residue from already-slashed validators).
    let genesis_total: i64 = genesis_block
        .body
        .state
        .bonds
        .iter()
        .map(|b| {
            b.stake
                .as_bigint()
                .to_i64()
                .expect("finite slashing fixture stake")
        })
        .sum();
    let current_total: i64 = bonds
        .iter()
        .map(|b| {
            b.stake
                .as_bigint()
                .to_i64()
                .expect("finite slashing fixture stake")
        })
        .sum();
    // Bond-floor residue: bonds at the test-mode floor (typically 1)
    // are validators that have been slashed but still hold the floor
    // amount. `coop_vault = genesis_total - current_total - residue`.
    let bond_floor: i64 = 1;
    let residue: i64 = bonds
        .iter()
        .filter(|b| b.stake == (bond_floor as u64).into())
        .count() as i64
        * bond_floor;
    let coop_vault = genesis_total - current_total - residue;

    SlashingProductionAdapter::snapshot(
        validators,
        &bonds_table,
        &active_table,
        &node.block_dag_storage,
        coop_vault.max(0),
    )
    .map_err(CasperError::RuntimeError)
}

/// Build the canonical "v0", "v1", ... validator-label mapping
/// from a genesis block's bond list. The order is determined by
/// the genesis bond entries' iteration order, which mirrors the
/// `validator_key_pairs` order in `GenesisContext`.
pub fn canonical_validator_order(genesis: &GenesisContext) -> Vec<Bytes> {
    genesis
        .validator_pks()
        .into_iter()
        .map(|pk| pk.bytes)
        .collect()
}

/// Map a validator's public-key bytes back to its harness label.
/// `None` if the validator is not in the canonical order.
pub fn label_for(validator_bytes: &Bytes, validators: &[Bytes]) -> Option<String> {
    validators
        .iter()
        .position(|v| v.as_ref() == validator_bytes.as_ref())
        .map(|i| format!("v{}", i))
}

/// Build a label → bond mapping from the production tier's bonds
/// list, indexed by the canonical order.
pub fn bonds_by_label(bonds: &[(Bytes, i64)], validators: &[Bytes]) -> HashMap<String, i64> {
    let mut out = HashMap::new();
    for (b, stake) in bonds {
        if let Some(label) = label_for(b, validators) {
            out.insert(label, *stake);
        }
    }
    out
}

// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-30): the offered
// checkpoint that built the sibling (`interpreter_util::compute_deploys_checkpoint_envelopes`)
// retires, and every node of the network runs protocol 6, whose block orders its envelopes without
// a result and carries no system deploy (engine.rs create_block; v6/validity.rs check_structure).
// The sibling keeps b1's protocol-6 body and orders the given envelopes in place of b1's, as the
// engine orders a selected envelope. It was:
// sed -n '148,312p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__slashing__integration_helpers.rs
/// A Byzantine-equivocation sibling of `b1`, signed by `producing_node`'s validator: `b1` with the
/// envelopes `alt_deploys` ordered in place of its own, so the same sender, sequence number,
/// parents, justifications, timestamp and protocol-6 extension, with other content. `alt_deploys`
/// must be disjoint from `b1.body.deploys`. Use distinct deploy nonces.
pub async fn equivocate_block(
    producing_node: &mut TestNode,
    b1: &BlockMessage,
    alt_deploys: Vec<OfferedDeploy>,
) -> Result<BlockMessage, CasperError> {
    let validator_identity = producing_node
        .validator_id_opt
        .as_ref()
        .ok_or_else(|| {
            CasperError::RuntimeError("producing_node has no validator identity".to_string())
        })?
        .clone();
    let mut sibling = b1.clone();
    sibling.body.deploys = Vec::with_capacity(alt_deploys.len());
    for deploy in alt_deploys {
        let ordered =
            models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy::ordered(
                deploy.envelope,
            )
            .map_err(CasperError::RuntimeError)?;
        sibling.body.deploys.push(
            models::rust::casper::protocol::casper_message::ProcessedUserDeploy::Offered(ordered),
        );
    }
    Ok(validator_identity.sign_block(&sibling))
}

// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
// `propose_with_explicit_justifications` has no caller, here or at 3c5d4fe4c, and its checkpoint
// (`interpreter_util::compute_deploys_checkpoint_envelopes`) retires. Restore:
// sed -n '314,470p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__slashing__integration_helpers.rs

/// Process a block past intake's of-interest filter (shard, version, age).
/// Used for UC-32 InvalidShardId, which that filter would otherwise reject
/// as `NotOfInterest` before `Validate::shard_identifier` inside
/// `block_summary` sees it. The deeper check is defence in depth, and the
/// dispatcher's catch-all routes it through `is_slashable()`, so the test
/// verifies the catch-all minted a record when it fires.
pub async fn process_block_bypassing_of_interest_filter(
    node: &mut TestNode,
    block: models::rust::casper::protocol::casper_message::BlockMessage,
) -> Result<casper::rust::ValidBlockProcessing, CasperError> {
    node.ingest
        .lock()
        .await
        .validate_past_interest_filter(node.casper.clone(), block)
        .await
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the offered checkpoint of the runtime manager refuses offers (compute_state_with_bonds_envelopes:
// "offered envelopes execute in the v6 executor"), and every node of the network runs protocol 6,
// so the block comes from the engine of the producing node. The engine selects no envelope that is
// not yet valid (propose.rs select_envelopes), so the helper orders the given envelopes in the
// engine's block itself, as the engine orders a selected envelope (engine.rs create_block). The
// mutation applies before the block is signed again, and the verdicts of `block_summary` come
// before the protocol-6 structural check (validation_dispatcher.rs). It was:
// sed -n '489,641p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__slashing__integration_helpers.rs
pub async fn propose_with_block_mutation(
    producing_node: &mut TestNode,
    alt_deploys: Vec<OfferedDeploy>,
    mutator: impl FnOnce(&mut models::rust::casper::protocol::casper_message::BlockMessage),
) -> Result<BlockMessage, CasperError> {
    let validator_identity = producing_node
        .validator_id_opt
        .as_ref()
        .ok_or_else(|| {
            CasperError::RuntimeError("producing_node has no validator identity".to_string())
        })?
        .clone();

    let allow_empty_blocks = producing_node.allow_empty_blocks;
    producing_node.allow_empty_blocks = true;
    let created = producing_node
        .create_block_unsafe(&Vec::<OfferedDeploy>::new())
        .await;
    producing_node.allow_empty_blocks = allow_empty_blocks;
    let mut block = created?;
    for deploy in alt_deploys {
        let ordered =
            models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy::ordered(
                deploy.envelope,
            )
            .map_err(CasperError::RuntimeError)?;
        block.body.deploys.push(
            models::rust::casper::protocol::casper_message::ProcessedUserDeploy::Offered(ordered),
        );
    }

    mutator(&mut block);

    Ok(validator_identity.sign_block(&block))
}

// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
// `propose_neglecting_block` has no caller, here or at 3c5d4fe4c, and its checkpoint
// (`interpreter_util::compute_deploys_checkpoint_envelopes`) retires. Restore:
// sed -n '643,782p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__slashing__integration_helpers.rs
