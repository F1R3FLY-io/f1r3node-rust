use std::collections::HashMap;

use casper::rust::block_status::ValidBlock;
use casper::rust::blocks::proposer::propose_result::{
    CheckProposeConstraintsFailure, ProposeFailure, ProposeStatus,
};
use casper::rust::blocks::proposer::proposer::{new_proposer, ProposeReturnType};
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::BlockMessage;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::token_amount::TokenAmount;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const MAX_PARENT_DEPTH: i32 = 5;

/// Validator 1 holds 1 of 31 stake, below the test shard's fault-tolerance
/// threshold of 0.1; validators 2 and 3 hold 10 of 31 each, above it.
const STAKES: [u64; 4] = [10, 1, 10, 10];

fn stakes(validators: Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount> {
    validators
        .into_iter()
        .zip(STAKES)
        .map(|(validator, stake)| (validator, stake.into()))
        .collect()
}

async fn admit(node: &mut TestNode, block: &BlockMessage) {
    let verdict = node.add_block(block.clone()).await.expect("process");
    assert!(
        matches!(verdict, Either::Right(ValidBlock::Valid)),
        "block #{} refused: {verdict:?}",
        block.body.state.block_number
    );
}

async fn propose_everywhere(nodes: &mut [TestNode], proposer: usize) -> BlockMessage {
    let block = nodes[proposer]
        .create_block_unsafe(&[])
        .await
        .expect("block creation");
    for node in nodes.iter_mut() {
        admit(node, &block).await;
    }
    block
}

async fn propose(node: &TestNode) -> ProposeReturnType {
    let identity = node.validator_id_opt.clone().expect("validator");
    let mut proposer = new_proposer(
        identity,
        None,
        node.runtime_manager.clone(),
        node.block_store.clone(),
        node.deploy_storage.clone(),
        node.rejected_deploy_buffer.clone(),
        node.tle.clone(),
        node.connections_cell.clone(),
        node.rp_conf.clone(),
        F1r3flyEvents::new(),
        true,
    );
    proposer
        .propose(node.casper.clone(), true)
        .await
        .expect("propose")
}

fn tip(node: &TestNode) -> i64 {
    node.block_dag_storage
        .get_representation()
        .expect("dag representation")
        .get_max_height()
}

/// Four validators and a fifth node restored with validator 0's key. The
/// restored node holds every block up to the first round, its own included;
/// validators 1 to 3 then advance three rounds without it. Returns the
/// network, the restored node, and every block the restored node lacks with
/// its proposer, in the order they were produced.
async fn restored_validator_behind_three_rounds(
) -> (Vec<TestNode>, TestNode, Vec<(usize, BlockMessage)>) {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(
        genesis.clone(),
        4,
        Some(0.0),
        None,
        Some(MAX_PARENT_DEPTH),
        None,
    )
    .await
    .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let mut restored =
        TestNode::create_network(genesis, 1, Some(0.0), None, Some(MAX_PARENT_DEPTH), None)
            .await
            .expect("restored node")
            .remove(0);

    for proposer in 0..4 {
        let block = propose_everywhere(&mut nodes, proposer).await;
        admit(&mut restored, &block).await;
    }
    let mut missed = Vec::new();
    for _ in 0..3 {
        for peer in 1..4 {
            missed.push((peer, propose_everywhere(&mut nodes, peer).await));
        }
    }
    (nodes, restored, missed)
}

async fn deliver_latest(
    restored: &mut TestNode,
    nodes: &[TestNode],
    missed: &[(usize, BlockMessage)],
    from: &[usize],
) {
    for &peer in from {
        let latest = missed
            .iter()
            .rev()
            .find(|(proposer, _)| *proposer == peer)
            .map(|(_, block)| block.clone())
            .expect("the peer advanced");
        let _ = restored
            .receive_block(latest.clone(), nodes[peer].local.clone())
            .await
            .expect("delivery");
        assert!(
            !restored.contains(&latest.block_hash) && restored.knows_about(&latest.block_hash),
            "the restored node knows validator {peer}'s latest block but cannot process it yet"
        );
    }
}

fn assert_held_behind_network(outcome: ProposeReturnType, restored_tip: i64) {
    if let Some(block) = outcome.block_message_opt {
        panic!(
            "a validator whose DAG ends at height {restored_tip} proposed block #{} while \
             validators above the fault-tolerance threshold had signed blocks more than \
             {MAX_PARENT_DEPTH} heights above it",
            block.body.state.block_number
        );
    }
    assert!(
        matches!(
            outcome.propose_result.propose_status,
            ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                CheckProposeConstraintsFailure::BehindNetwork { local_tip, .. }
            )) if local_tip == restored_tip
        ),
        "the proposal is held as behind the network, got {}",
        outcome.propose_result.propose_status
    );
}

#[tokio::test]
async fn a_restored_validator_behind_the_network_tip_does_not_propose_until_it_catches_up() {
    let (nodes, mut restored, missed) = restored_validator_behind_three_rounds().await;
    deliver_latest(&mut restored, &nodes, &missed, &[1, 2, 3]).await;
    let restored_tip = tip(&restored);

    assert_held_behind_network(propose(&restored).await, restored_tip);

    for (_, block) in &missed {
        if !restored.contains(&block.block_hash) {
            admit(&mut restored, block).await;
        }
    }
    let outcome = propose(&restored).await;
    assert!(
        outcome.block_message_opt.is_some(),
        "the restored validator proposes once it has caught up, got {}",
        outcome.propose_result.propose_status
    );
}

#[tokio::test]
async fn one_validator_above_the_fault_tolerance_threshold_signing_far_ahead_holds_proposals() {
    let (nodes, mut restored, missed) = restored_validator_behind_three_rounds().await;
    deliver_latest(&mut restored, &nodes, &missed, &[3]).await;
    let restored_tip = tip(&restored);

    assert_held_behind_network(propose(&restored).await, restored_tip);
}

#[tokio::test]
async fn one_validator_below_the_fault_tolerance_threshold_signing_far_ahead_does_not_hold_proposals(
) {
    let (nodes, mut restored, missed) = restored_validator_behind_three_rounds().await;
    deliver_latest(&mut restored, &nodes, &missed, &[1]).await;

    let outcome = propose(&restored).await;
    assert!(
        outcome.block_message_opt.is_some(),
        "validator 1 holds less stake than the shard tolerates being Byzantine, so its \
         signature alone proves nothing about the network, got {}",
        outcome.propose_result.propose_status
    );
}
