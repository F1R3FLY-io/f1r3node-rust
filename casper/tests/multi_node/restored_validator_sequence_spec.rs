use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use casper::rust::block_status::ValidBlock;
use casper::rust::blocks::proposer::propose_result::NotReadyReason;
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

const VALIDATOR: usize = 0;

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

/// Proposes as `node`'s validator, keeping its signing record at `record`.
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
    );
    proposer
        .propose(node.casper.clone(), true)
        .await
        .expect("propose")
}

async fn signed_by_validator(node: &TestNode, record: &Path) -> BlockMessage {
    propose(node, record)
        .await
        .block_message_opt
        .expect("the validator proposes")
}

/// Four validators of equal stake; the validator's node and a node restored
/// with the same key and the same signing record, which receives every block
/// except the validator's last.
async fn restored_after_losing_the_latest_block(
    record: &Path,
) -> (Vec<TestNode>, TestNode, BlockMessage) {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let mut restored = TestNode::create_network(genesis, 1, Some(0.0), None, None, None)
        .await
        .expect("restored node")
        .remove(0);
    restored.allow_empty_blocks = true;

    for _ in 0..2 {
        for proposer in 0..4 {
            let block = if proposer == VALIDATOR {
                signed_by_validator(&nodes[VALIDATOR], record).await
            } else {
                nodes[proposer]
                    .create_block_unsafe(&[])
                    .await
                    .expect("block creation")
            };
            for (index, node) in nodes.iter_mut().enumerate() {
                if !(index == VALIDATOR && proposer == VALIDATOR) {
                    admit(node, &block).await;
                }
            }
            admit(&mut restored, &block).await;
        }
    }

    let lost = signed_by_validator(&nodes[VALIDATOR], record).await;
    for node in nodes.iter_mut().skip(1) {
        admit(node, &lost).await;
    }
    (nodes, restored, lost)
}

/// A restore that lost the validator's latest block and its signing record
/// too: nothing local says which sequence numbers the key used, so the
/// validator waits for its peers instead of signing one again.
#[tokio::test]
async fn a_validator_restored_without_its_record_waits_for_its_peers() {
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_nodes, restored, lost) = restored_after_losing_the_latest_block(&record).await;
    restored
        .block_store
        .put_recovery_state(&RecoveryState {
            recovery_id: vec![7; 32].into(),
            anchor_hash: restored.genesis.block_hash.clone(),
        })
        .expect("recovery state");

    let lost_record = directory.path().join("record-of-a-new-volume");
    let held = propose(&restored, &lost_record).await;
    if let Some(block) = &held.block_message_opt {
        panic!(
            "the restored validator signed sequence number {} with no record of its block at \
             sequence number {}",
            block.seq_num, lost.seq_num
        );
    }
    assert_eq!(
        held.propose_result.not_ready_reason(),
        Some(NotReadyReason::Recovering),
        "got {}",
        held.propose_result.propose_status
    );
}

/// A peer keeps a recovery intent only when it is signed for this chain by a
/// validator bonded at its last finalized block.
#[tokio::test]
async fn a_peer_keeps_only_a_recovery_intent_its_bonded_validator_signed_for_this_chain() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use casper::rust::validator_identity::ValidatorIdentity;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (nodes, _restored, _lost) = restored_after_losing_the_latest_block(&record).await;
    let peer = &nodes[1];
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: peer.genesis.block_hash.clone(),
    };
    let chain = peer.genesis.block_hash.clone();
    let bonded = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let (stranger_key, _) = Secp256k1.new_key_pair();

    assert!(peer
        .casper
        .note_recovery_intent(sign_intent(&bonded, &state, &chain))
        .expect("intent"));
    assert!(
        !peer
            .casper
            .note_recovery_intent(sign_intent(
                &ValidatorIdentity::new(&stranger_key),
                &state,
                &chain
            ))
            .expect("intent"),
        "a validator not bonded is ignored"
    );
    assert!(
        !peer
            .casper
            .note_recovery_intent(sign_intent(&bonded, &state, &vec![9; 32].into()))
            .expect("intent"),
        "an intent for another chain is ignored"
    );
}

/// The recovery commitments a peer's block carries.
fn commitments(block: &BlockMessage) -> Vec<(Bytes, Bytes, i32)> {
    use models::rust::casper::protocol::casper_message::Statement;
    block
        .body
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::RecoveryCommitment {
                target,
                latest_hash,
                latest_seq,
                ..
            } => Some((target.clone(), latest_hash.clone(), *latest_seq)),
            Statement::CommitteeHandoff { .. } => None,
        })
        .collect()
}

/// A peer that keeps the recovering validator's intent commits, in its next
/// block, to the last block of the validator it holds, and restates it in
/// each block after. Once committed, it never cites a later block of the
/// validator, and every node refuses a block of it that drops the promise or
/// breaks it.
#[tokio::test]
async fn a_peer_commits_to_the_last_block_it_holds_and_keeps_its_promise() {
    use casper::rust::block_status::{BlockError, InvalidBlock};
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::{Justification, RecoveryState};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, _restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let target = lost.sender.clone();
    let chain = nodes[1].genesis.block_hash.clone();
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let peer_identity = nodes[1].validator_id_opt.clone().expect("validator");
    let intent = sign_intent(
        &recovering,
        &RecoveryState {
            recovery_id: vec![7; 32].into(),
            anchor_hash: chain.clone(),
        },
        &chain,
    );
    assert!(nodes[1]
        .casper
        .note_recovery_intent(intent)
        .expect("intent"));

    let committing = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(
        commitments(&committing),
        vec![(target.clone(), lost.block_hash.clone(), lost.seq_num)],
        "the peer commits to the last block of the validator it holds"
    );
    for node in nodes.iter_mut().skip(1) {
        admit(node, &committing).await;
    }

    let restating = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(commitments(&restating), commitments(&committing));
    let mut dropped = restating.clone();
    dropped.body.statements.clear();
    let dropped = peer_identity.sign_block(&dropped);
    assert_eq!(
        nodes[2].add_block(dropped).await.expect("process"),
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement)),
        "a block that drops a live promise is invalid"
    );
    for node in nodes.iter_mut().skip(1) {
        admit(node, &restating).await;
    }

    let later = signed_by_validator(&nodes[VALIDATOR], &record).await;
    for node in nodes.iter_mut().skip(1) {
        admit(node, &later).await;
    }
    let kept = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert!(
        kept.justifications
            .iter()
            .any(|j| j.validator == target && j.latest_block_hash == lost.block_hash),
        "the peer still cites the block it committed to"
    );
    assert!(!kept.header.parents_hash_list.contains(&later.block_hash));
    let mut broken = kept.clone();
    broken.justifications.retain(|j| j.validator != target);
    broken.justifications.push(Justification {
        validator: target.clone(),
        latest_block_hash: later.block_hash.clone(),
    });
    let broken = peer_identity.sign_block(&broken);
    assert_eq!(
        nodes[2].add_block(broken).await.expect("process"),
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement)),
        "a block citing the validator above its promise is invalid"
    );
    admit(&mut nodes[2], &kept).await;
}

/// A node that holds the committing block only as settled history, as a
/// restore holds the blocks below its anchor, judges the promise as every
/// node does: the committer's next block must still restate it.
#[tokio::test]
async fn a_promise_held_only_as_settled_history_still_binds() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use casper::rust::block_status::{BlockError, InvalidBlock};
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut settled, lost) = restored_after_losing_the_latest_block(&record).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let peer_identity = nodes[1].validator_id_opt.clone().expect("validator");
    let intent = sign_intent(
        &recovering,
        &RecoveryState {
            recovery_id: vec![7; 32].into(),
            anchor_hash: chain.clone(),
        },
        &chain,
    );
    assert!(nodes[1]
        .casper
        .note_recovery_intent(intent)
        .expect("intent"));
    let committing = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(commitments(&committing).len(), 1);
    admit(&mut nodes[1], &committing).await;

    for block in [&lost, &committing] {
        settled.block_store.put_block_message(block).expect("store");
        settled
            .block_dag_storage
            .insert(block, InsertMode::SettledHistory)
            .expect("settled insert");
    }

    let restating = nodes[1].create_block_unsafe(&[]).await.expect("block");
    let mut dropped = restating.clone();
    dropped.body.statements.clear();
    let dropped = peer_identity.sign_block(&dropped);
    assert_eq!(
        settled.add_block(dropped).await.expect("process"),
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement)),
        "the promise binds on a node holding it only as settled history"
    );
}

#[tokio::test]
async fn a_restored_validator_never_signs_a_sequence_number_it_already_signed() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_nodes, restored, lost) = restored_after_losing_the_latest_block(&record).await;

    let held = propose(&restored, &record).await;
    if let Some(block) = &held.block_message_opt {
        panic!(
            "the restored validator signed sequence number {} while its signing record holds \
             sequence number {} (block {})",
            block.seq_num,
            lost.seq_num,
            hex::encode(&block.block_hash)
        );
    }
    assert_eq!(
        held.propose_result.not_ready_reason(),
        Some(NotReadyReason::OwnBlockPending),
        "got {}",
        held.propose_result.propose_status
    );
    let brought_in = tokio::time::timeout(std::time::Duration::from_secs(30), async {
        while !restored.contains(&lost.block_hash) {
            restored.handle_receive().await.expect("block ingest");
            tokio::time::sleep(std::time::Duration::from_millis(50)).await;
        }
    })
    .await;
    assert!(
        brought_in.is_ok(),
        "block ingest takes the recorded block into the DAG from the block store"
    );

    let next = propose(&restored, &record)
        .await
        .block_message_opt
        .expect("the restored validator proposes once it holds its own block");
    assert_eq!(next.seq_num, lost.seq_num + 1);
    assert!(next
        .justifications
        .iter()
        .any(|j| j.validator == lost.sender && j.latest_block_hash == lost.block_hash));
}

#[tokio::test]
async fn a_record_from_another_chain_neither_holds_proposals_nor_enters_the_block_store() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut node = TestNode::create_network(genesis, 1, Some(0.0), None, None, None)
        .await
        .expect("network")
        .remove(0);
    node.allow_empty_blocks = true;
    let identity = node.validator_id_opt.clone().expect("validator");
    let mut other_chain = models::rust::block_implicits::get_random_block_default();
    other_chain.seq_num = 7;
    other_chain.header.chain_id = prost::bytes::Bytes::from_static(b"another chain");
    let other_chain = identity.sign_block(&other_chain);
    SigningRecord::open(&record, &identity.public_key.bytes)
        .expect("signing record")
        .record(&other_chain)
        .expect("record");

    let block = signed_by_validator(&node, &record).await;

    assert_eq!(block.seq_num, 1);
    assert_eq!(
        node.block_store
            .get(&other_chain.block_hash)
            .expect("block store"),
        None
    );
}

#[tokio::test]
async fn a_block_of_this_key_the_record_does_not_hold_stops_proposing() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (nodes, _restored, lost) = restored_after_losing_the_latest_block(&record).await;

    let rolled_back = directory.path().join("rolled-back-record");
    let first = nodes[1]
        .block_store
        .get(
            &nodes[1]
                .block_dag_storage
                .get_representation()
                .expect("dag representation")
                .blocks_at(&lost.sender, 1)
                .expect("blocks at sequence number 1")[0],
        )
        .expect("block store")
        .expect("the validator's first block");
    SigningRecord::open(&rolled_back, &lost.sender)
        .expect("signing record")
        .record(&first)
        .expect("record");

    let outcome = propose(&nodes[VALIDATOR], &rolled_back).await;
    assert!(outcome.block_message_opt.is_none());
    assert_eq!(
        outcome.propose_result.not_ready_reason(),
        Some(NotReadyReason::ForeignSigner),
        "got {}",
        outcome.propose_result.propose_status
    );
}
