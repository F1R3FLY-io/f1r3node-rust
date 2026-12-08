use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use casper::rust::block_status::ValidBlock;
use casper::rust::blocks::proposer::propose_result::{
    CheckProposeConstraintsFailure, ProposeFailure, ProposeStatus,
};
use casper::rust::blocks::proposer::proposer::{new_proposer, ProposeReturnType};
use casper::rust::signing_record::SigningRecord;
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::BlockMessage;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::token_amount::TokenAmount;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const MAX_PARENT_DEPTH: i32 = 5;

/// Every validator holds a quarter of the stake, more than the test shard's
/// fault-tolerance threshold of 0.1 and less than a finality quorum.
fn equal_stakes(validators: Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount> {
    validators
        .into_iter()
        .map(|validator| (validator, 10u64.into()))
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

async fn propose(node: &TestNode, record: &Path) -> ProposeReturnType {
    let identity = node.validator_id_opt.clone().expect("validator");
    let signing_record =
        Arc::new(SigningRecord::open(record, &identity.public_key.bytes).expect("signing record"));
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
        signing_record,
    )
    .expect("proposer");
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

async fn deliver(node: &mut TestNode, block: &BlockMessage, from: &TestNode) {
    let _ = node
        .receive_block(block.clone(), from.local.clone())
        .await
        .expect("delivery");
    assert!(
        !node.contains(&block.block_hash) && node.knows_about(&block.block_hash),
        "the node knows block #{} but cannot process it yet",
        block.body.state.block_number
    );
}

/// Four validators of equal stake that have each proposed once.
async fn network() -> (Vec<TestNode>, TestNode) {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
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
    (nodes, restored)
}

#[tokio::test]
async fn a_restored_validator_behind_the_network_tip_does_not_propose_until_it_catches_up() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored) = network().await;
    let mut missed = Vec::new();
    for _ in 0..4 {
        for peer in 1..4 {
            missed.push((peer, propose_everywhere(&mut nodes, peer).await));
        }
    }
    for (peer, node) in nodes.iter().enumerate().skip(1) {
        let latest = missed
            .iter()
            .rev()
            .find(|(proposer, _)| *proposer == peer)
            .map(|(_, block)| block.clone())
            .expect("the peer advanced");
        deliver(&mut restored, &latest, node).await;
    }
    let restored_tip = tip(&restored);

    let outcome = propose(&restored, &record).await;
    if let Some(block) = outcome.block_message_opt {
        panic!(
            "a validator whose DAG ends at height {restored_tip} proposed block #{} while a \
             finality quorum had signed blocks more than {MAX_PARENT_DEPTH} heights above it",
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

    for (_, block) in &missed {
        if !restored.contains(&block.block_hash) {
            admit(&mut restored, block).await;
        }
    }
    let outcome = propose(&restored, &record).await;
    assert!(
        outcome.block_message_opt.is_some(),
        "the restored validator proposes once it has caught up, got {}",
        outcome.propose_result.propose_status
    );
}

#[tokio::test]
async fn one_validator_forging_a_far_height_does_not_stop_a_caught_up_peer_proposing() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, _) = network().await;
    let mut forged = nodes[3]
        .create_block_unsafe(&[])
        .await
        .expect("block creation");
    forged.body.state.block_number = 1_000;
    forged.header.parents_hash_list = vec![Bytes::from(vec![0xAB; 32])];
    let forged = nodes[3]
        .validator_id_opt
        .as_ref()
        .expect("validator")
        .sign_block(&forged);
    let (caught_up, forger) = nodes.split_at_mut(3);
    deliver(&mut caught_up[0], &forged, &forger[0]).await;

    for _ in 0..3 {
        let outcome = propose(&nodes[0], &record).await;
        let block = outcome.block_message_opt.unwrap_or_else(|| {
            panic!(
                "a caught-up validator at tip {} stopped proposing after one validator signed \
                 a block declaring height 1000, got {}",
                tip(&nodes[0]),
                outcome.propose_result.propose_status
            )
        });
        for node in nodes.iter_mut().skip(1) {
            admit(node, &block).await;
        }
        for peer in 1..3 {
            propose_everywhere(&mut nodes, peer).await;
        }
    }
}
