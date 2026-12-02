use std::sync::Arc;
use std::time::Duration;

use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::DeploySelection;
use casper::rust::casper::{Casper, MultiParentCasper};
// Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P1): the record
// readers below take the executed entry and the post-state root of a record. It was
// `use casper::rust::v6::block_record::BlockRecord;`.
use casper::rust::v6::block_record::{BlockRecord, ExecutedEnvelope};
use casper::rust::v6::body::V6Records;
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use casper::rust::v6::V6Engine;
// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P1): the channel of an
// unforgeable name and the state root type of the record readers.
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, Par};
use models::rust::block::state_hash::StateHash;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the network tests submit
// offered v6.1 envelopes. The replaced lines were
// `use crypto::rust::signatures::signed::Signed;` and
// `use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};`.
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::offered_deploy::OfferedDeploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

pub fn engine(node: &TestNode) -> Arc<V6Engine> {
    node.casper
        .v6
        .clone()
        .expect("a v6 test node has an engine")
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): a shard admits only
// offered v6.1 envelopes (DR-134), so a test deploy is an offered deploy, and `TestNode::deploy`
// submits it under the node's adopted policy. The replaced lines were:
// pub async fn propose(node: &TestNode, deploys: &[Signed<DeployData>]) -> BlockMessage {
//     for deploy in deploys {
//         let admitted = node
//             .casper
//             .deploy(deploy.clone())
//             .expect("deploy admission");
pub async fn propose(node: &TestNode, deploys: &[OfferedDeploy]) -> BlockMessage {
    for deploy in deploys {
        let admitted = node.deploy(deploy.clone()).expect("deploy admission");
        assert!(
            matches!(admitted, Either::Right(_)),
            "deploy refused: {:?}",
            admitted
        );
    }
    let snapshot = node.casper.get_snapshot().await.expect("a snapshot");
    let validator = node.casper.get_validator().expect("a validator");
    match engine(node)
        .create_block(&snapshot, &validator, DeploySelection::StandardAllowEmpty)
        .await
        .expect("v6 block creation")
    {
        BlockCreatorResult::Created(block, ..) => block,
        other => panic!("expected a block, got {:?}", other),
    }
}

pub async fn broadcast(nodes: &mut [TestNode], block: &BlockMessage) {
    for node in nodes.iter_mut() {
        let status = node
            .process_block(block.clone())
            .await
            .expect("block processing");
        assert!(
            matches!(status, Either::Right(_)),
            "block rejected: {:?}",
            status
        );
    }
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1). The replaced line was
// `deploys: &[Signed<DeployData>],`.
pub async fn propose_and_broadcast(
    nodes: &mut [TestNode],
    proposer: usize,
    deploys: &[OfferedDeploy],
) -> BlockMessage {
    let block = propose(&nodes[proposer], deploys).await;
    broadcast(nodes, &block).await;
    block
}

pub async fn wake_until<F>(nodes: &[TestNode], rounds: usize, done: F) -> bool
where F: Fn(&TestNode) -> bool {
    for _ in 0..rounds {
        if nodes.iter().all(&done) {
            return true;
        }
        for node in nodes {
            engine(node).wake();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    nodes.iter().all(done)
}

pub async fn tick_until_idle(node: &TestNode, max_steps: usize) -> usize {
    let engine = engine(node);
    for step in 0..max_steps {
        if !engine.tick().await.expect("an engine step") {
            return step;
        }
    }
    max_steps
}

pub fn cited_records(node: &TestNode, block: &BlockHash) -> Vec<BlockRecord> {
    let message = node
        .block_store
        .get(block)
        .expect("block store read")
        .expect("a stored block");
    message
        .body
        .v6
        .as_ref()
        .map(|body| {
            body.decode_records::<BlockRecord>()
                .expect("readable records")
        })
        .unwrap_or_default()
}

pub async fn wait_for_finality(nodes: &[TestNode], rounds: usize) -> bool {
    for _ in 0..rounds {
        let finalized = nodes.iter().all(|node| {
            node.block_dag_storage
                .get_representation()
                .map(|dag| dag.last_finalized_block() != node.genesis.block_hash)
                .unwrap_or(false)
        });
        if finalized {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

pub async fn wait_for_order(nodes: &[TestNode], rounds: usize) -> bool {
    for _ in 0..rounds {
        let ordered = nodes.iter().all(|node| {
            node.block_dag_storage
                .order_floor()
                .map(|order| order != node.genesis.block_hash)
                .unwrap_or(false)
        });
        if ordered {
            return true;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    false
}

pub async fn v6_genesis() -> GenesisContext { v6_genesis_with(None).await }

pub async fn v6_genesis_with(validators: Option<usize>) -> GenesisContext {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, validators);
    parameters.2.version = PROTOCOL_V6;
    GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("a protocol-6 genesis")
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; plan section 8.1, risk R3): a block's
// record exists only after the linearizer orders the block and the engine executes it. The nodes
// propose empty blocks in turn until every engine holds the record of `block`, as
// v6_order_then_execute.rs does, and the records return in node order.
pub async fn records_of(nodes: &mut [TestNode], block: &BlockHash) -> Vec<BlockRecord> {
    let retained = |node: &TestNode| engine(node).record(block).is_some();
    let mut round = 0;
    while !wake_until(nodes, 5, retained).await {
        assert!(round < 120, "the block was never fixed with a record");
        round += 1;
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F12): the
        // node that proposed least recently proposes the next empty block. The block's parents
        // then hold a block that the proposer's own last block does not reach, so validate.rs's
        // progress rule accepts it, also after an earlier call ended with the node that
        // `round % nodes.len()` names first. It was
        // `propose_and_broadcast(nodes, round % nodes.len(), &[]).await;`.
        let proposer = least_recent_proposer(nodes);
        propose_and_broadcast(nodes, proposer, &[]).await;
    }
    nodes
        .iter()
        .map(|node| engine(node).record(block).expect("the record is retained"))
        .collect()
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P1): the post-state root
// of the record that the engine fixes for `block`. The body of a protocol-6 block holds the root
// that the block attests, the state before its own deploys (v6/validity.rs: both state hashes equal
// the attested root), so the effects of the block's deploys are at the post-state root of the
// block's record. Every node holds the same record (`records_of`).
pub async fn record_post_root(nodes: &mut [TestNode], block: &BlockHash) -> StateHash {
    let record = records_of(nodes, block)
        .await
        .into_iter()
        .next()
        .expect("a network has a node");
    ExecutionRecord::post_root(&record).clone()
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P1): the executed entry
// of the offer with lookup identity `deploy_id` in the record of `block`. The body entry of an offer
// is always ordered, with cost 0, an empty log and no failure (OfferedProcessedDeploy::ordered), and
// the record entry holds the outcome and the COMM and stored-byte phlo of the run.
pub async fn executed_entry(
    nodes: &mut [TestNode],
    block: &BlockHash,
    deploy_id: &[u8],
) -> ExecutedEnvelope {
    records_of(nodes, block)
        .await
        .into_iter()
        .next()
        .expect("a network has a node")
        .entries()
        .iter()
        .find(|entry| entry.executed.envelope_id.as_ref() == deploy_id)
        .map(|entry| entry.executed.clone())
        .expect("the record of the block holds the offer")
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P1): the channel of the
// unforgeable name with the hex id `name_hex`, as rspace_util::get_data_at_private_channel builds it
// from a block. A record reader passes the channel to rspace_util::get_data_at with a record root.
pub fn private_channel(name_hex: &str) -> Par {
    Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
                id: hex::decode(name_hex).expect("the name is hex"),
            })),
        }],
        ..Default::default()
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19): the highest block
// number in the DAG of node 0, the valid-after block of a fresh offer. The DAG's
// `latest_block_number` is the next block number, the highest height plus one
// (block_dag_key_value_storage.rs `get_max_height`). After `broadcast` every node holds the same
// DAG, and the next block of a node builds on the block of the highest number, so the offer is in
// the window of that block (v6/propose.rs `select_envelopes`: valid after a block below the next
// one). Each record takes several empty blocks, so an offer valid after block 0 expires after the
// deploy lifespan.
pub fn highest_block_number(nodes: &[TestNode]) -> i64 {
    nodes[0]
        .block_dag_storage
        .get_representation()
        .expect("the DAG representation reads")
        .latest_block_number()
        - 1
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F12): the index of the
// node whose latest block is the lowest in the DAG of node 0. A node without a block comes first,
// and a tie goes to the lower index. Every node holds the same DAG after `broadcast`.
// Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P14): the TestNode
// round-robin drivers of the protocol-6 specs choose their proposer with it too. It was
// `fn least_recent_proposer(nodes: &[TestNode]) -> usize {`.
// Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P18): the choice is
// among the nodes whose validator the genesis bonds. A validator that bonds later enters the
// committee of a block only after an epoch boundary (PoS close block), so before that its block is
// not valid, and the bonding specs run its node beside the bonded ones. It was:
// (0..nodes.len())
//     .min_by_key(|&index| (height(&nodes[index]), index))
//     .expect("a network has a node")
pub fn least_recent_proposer(nodes: &[TestNode]) -> usize {
    let dag = nodes[0]
        .block_dag_storage
        .get_representation()
        .expect("the DAG representation reads");
    let height = |node: &TestNode| -> i64 {
        let validator = node.casper.get_validator().expect("a validator");
        match dag.latest_message_hash(&validator.public_key.bytes) {
            Some(latest) => dag
                .block_number(&latest)
                .expect("the DAG reads a block number")
                .expect("the latest block of a validator is in the DAG"),
            None => -1,
        }
    };
    let bonded_at_genesis = |node: &TestNode| -> bool {
        let validator = node.casper.get_validator().expect("a validator");
        node.genesis
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == validator.public_key.bytes)
    };
    (0..nodes.len())
        .filter(|&index| bonded_at_genesis(&nodes[index]))
        .min_by_key(|&index| (height(&nodes[index]), index))
        .expect("a network has a node that the genesis bonds")
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P18): the protocol-6
// pipeline after a round of blocks. A finalizer cycle on each node commits the order floor (finalization_runner.rs
// `adopt_derived`), and the node's engine then takes every step that it can (engine.rs `tick`): it
// orders the blocks below the order floor, executes them, and fixes each block whose record a later
// ordered block carries (v6/core.rs `next_action`). The next block of each validator carries the
// records of its executions and attests its last fixed block (v6/core.rs `records_to_cite`,
// `attestation`). A second cycle then commits the state floor, which counts only attested execution
// (v6/core.rs `attested_position`, finalization_runner.rs `commit_state_floor`).
// Changed in round 3 (fix P18): round 2 waited until each engine had fixed its order floor, which
// cannot happen while the order floor is above the genesis, because the blocks that carry the
// record of the order floor are above it (store.rs `executed` reads only fixed blocks). The ten
// tests that called this helper stopped at that wait. It was:
// for node in nodes {
//     node.casper.finalize().await.expect("a finalizer cycle");
// }
// let executed_to_order_floor = |node: &TestNode| {
//     let order_floor = node
//         .block_dag_storage
//         .order_floor()
//         .expect("the order floor reads");
//     engine(node).executed(&order_floor).is_some()
// };
// assert!(
//     wake_until(nodes, 100, executed_to_order_floor).await,
//     "every engine executes the blocks below its order floor"
// );
pub async fn settle_round(nodes: &[TestNode]) {
    for node in nodes {
        node.casper.finalize().await.expect("a finalizer cycle");
        tick_until_idle(node, 1_000).await;
        node.casper.finalize().await.expect("a finalizer cycle");
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P18): one round of the
// protocol-6 pipeline. The node that proposed least recently proposes an empty block to every node,
// and the network settles (`settle_round`).
pub async fn pipeline_round(nodes: &mut [TestNode]) -> BlockMessage {
    let proposer = least_recent_proposer(nodes);
    let block = propose_and_broadcast(nodes, proposer, &[]).await;
    settle_round(nodes).await;
    block
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P18): the number of the
// block that `block` attests, the last block that its proposer had executed when it proposed it. The
// state hashes of a protocol-6 block are the root of that execution (v6/validity.rs). The genesis
// attests nothing, and its state hashes are its own state.
pub fn attested_block_number(node: &TestNode, block: &BlockMessage) -> i64 {
    match block
        .body
        .v6
        .as_ref()
        .and_then(|body| body.attestation.as_ref())
    {
        Some(attestation) => node
            .block_dag_storage
            .get_representation()
            .expect("the DAG representation reads")
            .block_number(&attestation.block_hash)
            .expect("the DAG reads a block number")
            .expect("the attested block is in the DAG"),
        None => block.body.state.block_number,
    }
}
