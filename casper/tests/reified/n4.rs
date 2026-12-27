//! N4: Reified RSpaces under the proposal, the validation and the merge of Casper (plan phase M6,
//! step 7, and section "Verification", item 1).
//!
//! The tests of this module run protocol 1, the version of the test genesis. The tests of
//! `n4_v6.rs` run protocol 7, the default protocol of a `ca-canary` node.
//!
//! Each test runs a network of the test genesis, and each node keeps its own RSpace. So a node
//! holds only the state roots that it computed itself. A validator replays each block that it
//! receives with rigged replay. It accepts the block only when its replay gives the failure
//! status, the cost and the post-state hash that the block records.
//!
//! Each space block holds one user deploy, which creates or touches the space of one family. A
//! validator replays a space block with `support::replay`, which also asserts that the validator
//! held no post-state of the block before the replay. The empty block and the merge blocks hold no
//! user deploy, and each node accepts them with `support::accept`.
//!
//! | Test | Property |
//! |---|---|
//! | `n4_space_chain_propose_validate` | Node 0 proposes sixteen space blocks. The first eight create the space of each family, with records and a waiter. The next eight touch each space. Node 1 replays and accepts each block. At the last block, both nodes read the same deliveries of each family: the config of the handle, a take and a fired waiter. |
//! | `n4_space_merge_with_empty_sibling` | Node 0 proposes eight space blocks, one creation of each family. Node 1 proposes an empty block on genesis. Node 2 proposes the merge block, with the empty block as its main parent and no rejected deploy. Node 0 then touches each space on the merge. Each other node replays and accepts each space block, and every node accepts the empty block and the merge block. At the last touch, every node reads the config, a take and a fired waiter of each family. |
//! | `n4_concurrent_space_blocks_agree` | Node 0 creates a queue space and node 1 creates a set space, in sibling blocks on genesis. A different genesis vault key pays each sibling. Each other node replays and accepts each sibling. Node 2 proposes the merge block, which has both siblings as parents and rejects no deploy. Nodes 0 and 1 accept the merge block. |
//! | `n4_tampered_space_block_rejected` | Node 0 creates a block with the queue creation and signs two forgeries of it. The first forgery has a changed post-state hash. The second forgery lacks the first COMM of its user log that reads the config record of a space. Node 1 rejects each forgery as `InvalidTransaction`, does not add it to its DAG and keeps its DAG heads. Node 1 then accepts the true block. A time limit stops a validation that hangs. |
//! | `n4_report_capture_replays_space_blocks` | Node 0 proposes the sixteen space blocks of the first test. The replay of each block with report capture, which runs on `ReportingRspace`, and its replay without report capture both give the post-state hash of the block. Each replay checks the failure status and the cost that the block records. Both replays refuse the last block without one COMM of a space row. |
//!
//! The eight families of `support::FAMILIES` cover every collection kind: the seven disciplines
//! on the HashMap store, and the bag on the PathMap store. The deploys of a test alternate between
//! two genesis vault keys. Each deploy has a fixed time stamp and the phlo limit `support::PHLO`.

use std::collections::BTreeSet;

use casper::rust::block_status::{BlockError, InvalidBlock};
use casper::rust::casper::MultiParentCasper;
use casper::rust::errors::CasperError;
use casper::rust::reporting_casper::ReportCaptureBuffer;
use casper::rust::util::proto_util;
use crypto::rust::signatures::signed::Signed;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use rholang::rust::interpreter::system_processes::BlockData;

use super::support::{
    accept, create, network, payer, propose, reads_config_record, rejection, replay, space_deploy,
    tags_at_root, FAMILIES, VALIDATION_TIMEOUT,
};
use crate::helper::block_util::resign_block;
use crate::helper::test_node::TestNode;

/// The tags of the deliveries `[tag, …]` on the public channel `channel` at the post-state of
/// `block`, as `node` reads them.
async fn tags_at(node: &TestNode, block: &BlockMessage, channel: &str) -> BTreeSet<String> {
    tags_at_root(
        &node.runtime_manager,
        &block.body.state.post_state_hash,
        channel,
    )
    .await
}

/// Asserts that `block` holds the one user deploy `deploy`, that the deploy succeeds, and that its
/// user log holds events.
fn assert_space_deploy(block: &BlockMessage, deploy: &Signed<DeployData>, label: &str) {
    match block.body.deploys.as_slice() {
        [processed] => {
            assert_eq!(
                processed.deploy.sig, deploy.sig,
                "{label}: the block holds the deploy"
            );
            assert!(
                !processed.is_failed,
                "{label}: the deploy succeeds, cost {}, system deploy error {:?}",
                processed.cost.cost, processed.system_deploy_error
            );
            assert!(
                !processed.user_log.is_empty(),
                "{label}: the user log holds the events of the deploy"
            );
        }
        deploys => panic!(
            "{label}: the block holds {} deploys, not one",
            deploys.len()
        ),
    }
}

/// N4: node 0 proposes a chain of space blocks, and node 1 replays each block.
#[serial_test::serial]
#[tokio::test]
async fn n4_space_chain_propose_validate() {
    let (genesis, mut nodes) = network(2).await;
    let creations = FAMILIES
        .iter()
        .map(|family| (family, family.creation("chain")));
    let touches = FAMILIES
        .iter()
        .map(|family| (family, family.touching("chain")));
    let mut last = None;
    for (index, (stamp, (family, term))) in (1i64..).zip(creations.chain(touches)).enumerate() {
        let label = format!("block {stamp} {}", family.label);
        let deploy = space_deploy(&genesis, payer(&genesis, index), &term, stamp);
        let block = propose(&mut nodes, 0, std::slice::from_ref(&deploy)).await;
        assert_space_deploy(&block, &deploy, &label);
        replay(&mut nodes[1], &block).await;
        last = Some(block);
    }
    let last = last.expect("the chain has blocks");
    for family in &FAMILIES {
        let channel = family.deliveries("chain");
        let producer = tags_at(&nodes[0], &last, &channel).await;
        assert_eq!(
            producer,
            BTreeSet::from(["config", "fired", "take"].map(String::from)),
            "{}: the deliveries of the chain",
            family.label
        );
        assert_eq!(
            tags_at(&nodes[1], &last, &channel).await,
            producer,
            "{}: the validator reads the deliveries of the producer",
            family.label
        );
    }
}

/// N4: an empty sibling is the main parent of the merge block, and the merge keeps the space
/// blocks of the other branch. The branch creates every family, so the merge spans every
/// collection kind.
#[serial_test::serial]
#[tokio::test]
async fn n4_space_merge_with_empty_sibling() {
    let (genesis, mut nodes) = network(3).await;
    let mut branch = Vec::with_capacity(FAMILIES.len());
    for (index, (stamp, family)) in (1i64..).zip(FAMILIES.iter()).enumerate() {
        let deploy = space_deploy(
            &genesis,
            payer(&genesis, index),
            &family.creation("merge"),
            stamp,
        );
        let block = propose(&mut nodes, 0, std::slice::from_ref(&deploy)).await;
        assert_space_deploy(&block, &deploy, &format!("the {} block", family.label));
        branch.push(block);
    }
    let last = branch.last().expect("the branch has blocks");
    nodes[1].allow_empty_blocks = true;
    let empty = propose(&mut nodes, 1, &[]).await;
    assert!(empty.body.deploys.is_empty(), "the sibling is empty");
    for block in &branch {
        replay(&mut nodes[2], block).await;
    }
    accept(&mut nodes[2], &empty).await;
    nodes[2].allow_empty_blocks = true;
    let merge = propose(&mut nodes, 2, &[]).await;
    assert_eq!(
        merge.header.parents_hash_list.first(),
        Some(&empty.block_hash),
        "the empty sibling is the main parent of the merge block"
    );
    assert!(
        merge.header.parents_hash_list.contains(&last.block_hash),
        "the merge block has the space branch as a parent"
    );
    assert!(
        merge.body.rejected_deploys.is_empty(),
        "the merge rejects no deploy"
    );
    accept(&mut nodes[0], &empty).await;
    accept(&mut nodes[0], &merge).await;
    for block in &branch {
        replay(&mut nodes[1], block).await;
    }
    accept(&mut nodes[1], &merge).await;
    let first_touch = FAMILIES.len() as i64 + 1;
    let mut touch = None;
    for (index, (stamp, family)) in (first_touch..).zip(FAMILIES.iter()).enumerate() {
        let deploy = space_deploy(
            &genesis,
            payer(&genesis, index),
            &family.touching("merge"),
            stamp,
        );
        let block = propose(&mut nodes, 0, std::slice::from_ref(&deploy)).await;
        assert_space_deploy(
            &block,
            &deploy,
            &format!("the touch of the {} space", family.label),
        );
        if index == 0 {
            assert!(
                block.header.parents_hash_list.contains(&merge.block_hash),
                "the first touch block has the merge block as a parent"
            );
        }
        replay(&mut nodes[1], &block).await;
        replay(&mut nodes[2], &block).await;
        touch = Some(block);
    }
    let touch = touch.expect("the touches have blocks");
    for family in &FAMILIES {
        let channel = family.deliveries("merge");
        let merger = tags_at(&nodes[2], &touch, &channel).await;
        assert_eq!(
            merger,
            BTreeSet::from(["config", "fired", "take"].map(String::from)),
            "{}: the touch reads the space of the branch through the merge",
            family.label
        );
        for node in &nodes[..2] {
            assert_eq!(
                tags_at(node, &touch, &channel).await,
                merger,
                "{}: every node reads the deliveries of the merger",
                family.label
            );
        }
    }
}

/// N4: two nodes create spaces in sibling blocks on genesis, and a third node merges the
/// siblings. A different genesis vault key pays each sibling.
#[serial_test::serial]
#[tokio::test]
async fn n4_concurrent_space_blocks_agree() {
    let (genesis, mut nodes) = network(3).await;
    let [queue, set, ..] = &FAMILIES;
    let first = space_deploy(&genesis, payer(&genesis, 0), &queue.creation("x"), 1);
    let x = create(&mut nodes[0], std::slice::from_ref(&first)).await;
    let second = space_deploy(&genesis, payer(&genesis, 1), &set.creation("y"), 2);
    let y = create(&mut nodes[1], std::slice::from_ref(&second)).await;
    assert_space_deploy(&x, &first, "the first sibling");
    assert_space_deploy(&y, &second, "the second sibling");
    accept(&mut nodes[0], &x).await;
    replay(&mut nodes[0], &y).await;
    replay(&mut nodes[1], &x).await;
    accept(&mut nodes[1], &y).await;
    replay(&mut nodes[2], &x).await;
    replay(&mut nodes[2], &y).await;
    nodes[2].allow_empty_blocks = true;
    let merge = propose(&mut nodes, 2, &[]).await;
    assert!(
        merge.header.parents_hash_list.contains(&x.block_hash)
            && merge.header.parents_hash_list.contains(&y.block_hash),
        "the merge block has both siblings as parents"
    );
    assert!(
        merge.body.rejected_deploys.is_empty(),
        "the merge rejects no deploy"
    );
    accept(&mut nodes[0], &merge).await;
    accept(&mut nodes[1], &merge).await;
}

/// `block` without the first COMM of its user log that reads the config record of a space
/// ([`reads_config_record`]). The forgery keeps the `Consume` event of the row and every other
/// event. So the user log ends one event earlier.
fn without_space_comm(block: &BlockMessage) -> BlockMessage {
    let mut altered = block.clone();
    let processed = altered
        .body
        .deploys
        .first_mut()
        .expect("the block holds a deploy");
    let row = processed
        .user_log
        .clone()
        .find(|&index| reads_config_record(&processed.deploy_log[index]))
        .expect("the user log holds a COMM that reads the config record of a space");
    processed.deploy_log.remove(row);
    processed.user_log.end -= 1;
    altered
}

/// Validates `altered` on `node` within [`VALIDATION_TIMEOUT`]. Asserts that `node` rejects it as
/// an invalid transaction, does not add it to its DAG and keeps its DAG heads.
async fn assert_rejected(node: &mut TestNode, altered: &BlockMessage, label: &str) {
    let heads = node
        .casper
        .block_dag()
        .await
        .expect("the node reads its DAG")
        .latest_message_hashes();
    let error = tokio::time::timeout(VALIDATION_TIMEOUT, rejection(node, altered))
        .await
        .unwrap_or_else(|_| panic!("{label}: the validation completes"));
    assert!(
        matches!(error, BlockError::Invalid(InvalidBlock::InvalidTransaction)),
        "{label}: the rejection reason: {error:?}"
    );
    assert!(
        !node.contains(&altered.block_hash),
        "{label}: the DAG does not hold the block"
    );
    assert_eq!(
        node.casper
            .block_dag()
            .await
            .expect("the node reads its DAG")
            .latest_message_hashes(),
        heads,
        "{label}: the DAG heads do not change"
    );
}

/// N4: node 1 rejects each forgery of a space block and then accepts the true block.
#[serial_test::serial]
#[tokio::test]
async fn n4_tampered_space_block_rejected() {
    let (genesis, mut nodes) = network(2).await;
    let [queue, ..] = &FAMILIES;
    let deploy = space_deploy(&genesis, payer(&genesis, 0), &queue.creation("tamper"), 1);
    let block = create(&mut nodes[0], std::slice::from_ref(&deploy)).await;
    assert_space_deploy(&block, &deploy, "the space block");
    let key = nodes[0]
        .validator_id_opt
        .as_ref()
        .expect("node 0 is a validator")
        .private_key
        .clone();

    let mut changed_root = block.clone();
    let mut post_state = changed_root.body.state.post_state_hash.to_vec();
    post_state[0] ^= 0x01;
    changed_root.body.state.post_state_hash = post_state.into();
    let changed_root = resign_block(&changed_root, &key);
    assert_rejected(&mut nodes[1], &changed_root, "a changed post-state hash").await;

    let forged = resign_block(&without_space_comm(&block), &key);
    assert_rejected(&mut nodes[1], &forged, "a removed COMM of a space row").await;

    accept(&mut nodes[0], &block).await;
    accept(&mut nodes[1], &block).await;
}

/// The post-state hashes that `node` computes for `block`: the replay without report capture, and
/// then the replay with it. A replay with report capture also gives a report of each deploy.
async fn replays_of(node: &TestNode, block: &BlockMessage) -> [Result<StateHash, CasperError>; 2] {
    let pre_state = proto_util::pre_state_hash(block);
    let deploys = block.body.deploys.clone();
    let system_deploys = block.body.system_deploys.clone();
    let block_data = BlockData::from_block(block);
    let plain = node
        .runtime_manager
        .replay_compute_state(
            &pre_state,
            deploys.clone(),
            system_deploys.clone(),
            &block_data,
            Some(Default::default()),
            false,
        )
        .await;
    let captured = node
        .runtime_manager
        .replay_compute_state_capturing_report(
            &ReportCaptureBuffer::new(1, 1 << 30),
            &pre_state,
            deploys,
            system_deploys,
            &block_data,
            Some(Default::default()),
            false,
        )
        .await
        .map(|(post_state, captured)| {
            let report = captured
                .expect("the replay with report capture gives a report")
                .report;
            assert_eq!(report.deploy_report_result.len(), block.body.deploys.len());
            post_state
        });
    [plain, captured]
}

/// N4: the validation of a space block gives one verdict with report capture and without it.
#[serial_test::serial]
#[tokio::test]
async fn n4_report_capture_replays_space_blocks() {
    let (genesis, mut nodes) = network(1).await;
    nodes[0].runtime_manager.replay_cache = None;
    let creations = FAMILIES
        .iter()
        .map(|family| (family, family.creation("capture")));
    let touches = FAMILIES
        .iter()
        .map(|family| (family, family.touching("capture")));
    let mut last = None;
    for (index, (stamp, (family, term))) in (1i64..).zip(creations.chain(touches)).enumerate() {
        let label = format!("block {stamp} {}", family.label);
        let deploy = space_deploy(&genesis, payer(&genesis, index), &term, stamp);
        let block = propose(&mut nodes, 0, std::slice::from_ref(&deploy)).await;
        assert_space_deploy(&block, &deploy, &label);
        for replayed in replays_of(&nodes[0], &block).await {
            assert_eq!(
                replayed.unwrap_or_else(|error| panic!("{label}: the block replays: {error:?}")),
                proto_util::post_state_hash(&block),
                "{label}: the replay gives the post-state hash of the block"
            );
        }
        last = Some(block);
    }
    let altered = without_space_comm(&last.expect("the chain has blocks"));
    let replayed = tokio::time::timeout(VALIDATION_TIMEOUT, replays_of(&nodes[0], &altered))
        .await
        .expect("the replays of the altered block complete");
    for (mode, replayed) in ["without capture", "with capture"].iter().zip(replayed) {
        assert!(
            replayed.is_err(),
            "{mode}: the altered block replays to {replayed:?}"
        );
    }
}
