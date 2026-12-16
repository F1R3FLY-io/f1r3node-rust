use std::collections::HashSet;
use std::sync::Arc;

use casper::rust::blocks::proposer::block_creator;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::DeploySelection;
use casper::rust::casper::{Casper, MultiParentCasper};
use casper::rust::economics::bucket_view::{LeakyBucketDecision, LeakyBucketProposal};
use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::construct_deploy;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ClaimFamily, ClaimId, OverflowTestimony, Statement,
};
use models::rust::validator::Validator;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::block_util::resign_block;
use crate::helper::test_node::TestNode;

/// Funds every genesis validator's vault, which the default genesis leaves
/// empty, so validators can pay for their own deploys.
pub fn fund_validators(genesis: &mut Genesis) {
    let validator_vaults: Vec<rholang::rust::interpreter::util::vault_address::VaultAddress> =
        genesis
            .proof_of_stake
            .validators
            .iter()
            .map(|validator| {
                rholang::rust::interpreter::util::vault_address::VaultAddress::from_public_key(
                    &validator.pk,
                )
                .expect("vault address")
            })
            .collect();
    for vault in genesis.vaults.iter_mut() {
        if validator_vaults.contains(&vault.vault_address) {
            vault.initial_balance = 1_000_000.into();
        }
    }
}

pub fn identity(node: &TestNode) -> Validator {
    prost::bytes::Bytes::copy_from_slice(
        &node
            .validator_id_opt
            .as_ref()
            .expect("validator")
            .public_key
            .bytes,
    )
}

/// Every node that does not hold `block` admits it as valid, then runs a
/// finalizer cycle.
pub async fn admit_everywhere(nodes: &mut [TestNode], block: &BlockMessage) {
    for node in nodes.iter_mut() {
        if !node.contains(&block.block_hash) {
            let verdict = node
                .add_block(block.clone())
                .await
                .expect("block processing");
            assert!(
                matches!(verdict, Either::Right(_)),
                "block #{} is valid, got {verdict:?}",
                block.body.state.block_number
            );
        }
        node.casper.finalize().await.expect("finalization");
    }
}

/// `block` re-signed by `node`'s key after its contents were changed.
pub fn resigned(node: &TestNode, block: &BlockMessage) -> BlockMessage {
    resign_block(
        block,
        &node
            .validator_id_opt
            .as_ref()
            .expect("validator")
            .private_key,
    )
}

/// A block from `node`, carrying no deploys, whose votes `decision` decides.
pub async fn create(node: &mut TestNode, decision: LeakyBucketDecision) -> BlockMessage {
    let snapshot = node.casper.get_snapshot().await.expect("snapshot");
    let validator = node.casper.get_validator().expect("validator");
    match block_creator::create(
        &snapshot,
        &validator,
        None,
        node.deploy_storage.clone(),
        node.rejected_deploy_buffer.clone(),
        &node.runtime_manager,
        &mut node.block_store,
        DeploySelection::StandardAllowEmpty,
        decision,
    )
    .await
    .expect("block creation")
    {
        BlockCreatorResult::Created(block, ..) => block,
        other => panic!("expected a created block, got {other:?}"),
    }
}

/// A block from `node`, carrying no deploys, that votes by its own view.
pub async fn create_by_own_view(node: &mut TestNode) -> BlockMessage {
    let decision = own_view(node);
    create(node, decision).await
}

/// `node`'s own view, as its proposer decides.
pub fn own_view(node: &TestNode) -> LeakyBucketDecision {
    node.casper.bucket_view.decision(identity(node))
}

/// `node`'s own view, except that it finds `drained` drained, so it votes yea
/// on ejecting each of them.
pub fn finding_drained(node: &TestNode, drained: &[Validator]) -> LeakyBucketDecision {
    let own = own_view(node);
    let drained: HashSet<Validator> = drained.iter().cloned().collect();
    Arc::new(move |knowledge| LeakyBucketProposal {
        drained: drained.clone(),
        ..own(knowledge)
    })
}

/// A block from `opener`, admitted everywhere, whose deploy opens ejection
/// proceedings against `target`, and the claim it opens.
pub async fn open_ejection(
    nodes: &mut [TestNode],
    opener: usize,
    targets: &[Validator],
) -> (BlockMessage, Vec<ClaimId>) {
    let shard_id = nodes[opener].genesis.shard_id.clone();
    let key = nodes[opener]
        .validator_id_opt
        .as_ref()
        .expect("validator")
        .private_key
        .clone();
    let deploys: Vec<_> = targets
        .iter()
        .enumerate()
        .map(|(index, target)| {
            construct_deploy::source_deploy(
                format!(
                    r#"new rl(`rho:registry:lookup`), posCh, deployerId(`rho:system:deployerId`), ret in {{
                         rl!(`rho:system:pos`, *posCh) |
                         for (@(_, pos) <- posCh) {{
                           @pos!("ejectValidator", *deployerId, "{}".hexToBytes(), *ret)
                         }}
                       }}"#,
                    hex::encode(target)
                ),
                1 + index as i64,
                Some(500_000),
                None,
                Some(key.clone()),
                None,
                Some(shard_id.clone()),
            )
            .expect("ejection deploy")
        })
        .collect();
    let block = nodes[opener]
        .create_block_unsafe(&deploys)
        .await
        .expect("block creation");
    admit_everywhere(nodes, &block).await;
    let opened = nodes[opener]
        .runtime_manager
        .floor_state(&block.body.state.post_state_hash)
        .await
        .expect("post-state");
    let claims: Vec<ClaimId> = targets
        .iter()
        .map(|target| ClaimId {
            family: ClaimFamily::Eject,
            target: target.clone(),
            opened_at: block.body.state.block_number,
            proposer: identity(&nodes[opener]),
        })
        .collect();
    for claim in &claims {
        assert!(
            opened.claims.iter().any(|record| record.claim == *claim),
            "the block opens {claim:?}"
        );
    }
    (block, claims)
}

/// The votes `block` carries, in order.
pub fn votes(block: &BlockMessage) -> Vec<(ClaimId, bool, Option<OverflowTestimony>)> {
    block
        .body
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::Vote {
                claim,
                yea,
                testimony,
            } => Some((claim.clone(), *yea, testimony.clone())),
            _ => None,
        })
        .collect()
}

/// `block` with `votes` in place of the votes it carries.
pub fn with_votes(block: &BlockMessage, votes: Vec<(ClaimId, bool)>) -> BlockMessage {
    let mut changed = block.clone();
    changed
        .body
        .statements
        .retain(|statement| !matches!(statement, Statement::Vote { .. }));
    changed
        .body
        .statements
        .extend(votes.into_iter().map(|(claim, yea)| Statement::Vote {
            claim,
            yea,
            testimony: None,
        }));
    changed
}
