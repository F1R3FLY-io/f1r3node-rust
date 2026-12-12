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
    let (_, nodes, restored, lost) = restored_on_a_kept_genesis(record, 4).await;
    (nodes, restored, lost)
}

/// [`restored_after_losing_the_latest_block`] on a shard of `validators`
/// equal validators, with the genesis the nodes were built from, to restart
/// a node.
async fn restored_on_a_kept_genesis(
    record: &Path,
    validators: usize,
) -> (
    crate::util::genesis_builder::GenesisContext,
    Vec<TestNode>,
    TestNode,
    BlockMessage,
) {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(
                Some(equal_stakes),
                Some(validators),
            ),
        ))
        .await
        .expect("genesis");
    let mut nodes =
        TestNode::create_network(genesis.clone(), validators, Some(0.0), None, None, None)
            .await
            .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let mut restored = TestNode::create_network(genesis.clone(), 1, Some(0.0), None, None, None)
        .await
        .expect("restored node")
        .remove(0);
    restored.allow_empty_blocks = true;

    for _ in 0..2 {
        for proposer in 0..validators {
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
    (genesis, nodes, restored, lost)
}

/// The restored validator's node restarts while it recovers, one peer having
/// committed. It comes back still held, with the same recovery, and that
/// peer's commitment still counts: with one more after the restart, the two
/// hold a quorum and the validator recovers above its lost block.
#[tokio::test]
async fn a_validator_that_restarts_while_recovering_keeps_its_recovery() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (genesis, mut nodes, mut restored, lost) = restored_on_a_kept_genesis(&record, 4).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let intent = sign_intent(
        &nodes[VALIDATOR]
            .validator_id_opt
            .clone()
            .expect("validator"),
        &state,
        &chain,
    );
    let new_record = directory.path().join("record-of-a-new-volume");

    assert!(nodes[1]
        .casper
        .note_recovery_intent(intent.clone())
        .expect("intent"));
    let committing = nodes[1].create_block_unsafe(&[]).await.expect("block");
    for node in nodes.iter_mut().skip(1).chain([&mut restored]) {
        admit(node, &committing).await;
    }
    assert_eq!(
        propose(&restored, &new_record)
            .await
            .propose_result
            .not_ready_reason(),
        Some(NotReadyReason::Recovering),
        "one commitment is no quorum"
    );

    let mut restored = restored.reopen(&genesis).await;
    assert_eq!(
        restored.block_store.get_recovery_state().expect("store"),
        Some(state),
        "the restart keeps the recovery"
    );
    assert_eq!(
        propose(&restored, &new_record)
            .await
            .propose_result
            .not_ready_reason(),
        Some(NotReadyReason::Recovering),
        "the restarted validator is still held"
    );

    assert!(nodes[2]
        .casper
        .note_recovery_intent(intent.clone())
        .expect("intent"));
    let committing = nodes[2].create_block_unsafe(&[]).await.expect("block");
    for node in nodes.iter_mut().skip(1).chain([&mut restored]) {
        admit(node, &committing).await;
    }
    let recovery = propose(&restored, &new_record)
        .await
        .block_message_opt
        .expect("the commitments from before and after the restart hold a quorum");
    assert_eq!(recovery.seq_num, lost.seq_num + 1);
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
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
            Statement::CommitteeHandoff { .. } | Statement::Recovery { .. } => None,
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

/// The recovery block of the record-lost restore and its sequence number.
fn recovery_of(block: &BlockMessage) -> Option<Bytes> {
    use models::rust::casper::protocol::casper_message::Statement;
    block
        .body
        .statements
        .iter()
        .find_map(|statement| match statement {
            Statement::Recovery { recovered_to, .. } => Some(recovered_to.clone()),
            _ => None,
        })
}

/// A validator restored without its latest block or its signing record,
/// once a quorum of its peers has committed to the last block of it they
/// hold, signs its recovery above that block: the sequence number after it,
/// never one it used. Every peer accepts it, and the committers stop
/// restating their promise and cite the recovery. Before the quorum, the
/// validator waits; a recovery naming another block is invalid.
#[tokio::test]
async fn a_validator_restored_without_its_record_recovers_above_its_lost_block() {
    use casper::rust::block_status::{BlockError, InvalidBlock};
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::{RecoveryState, Statement};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let intent = sign_intent(&recovering, &state, &chain);
    let lost_record = directory.path().join("record-of-a-new-volume");

    admit(&mut restored, &lost).await;
    for peer in 1..4 {
        assert!(nodes[peer]
            .casper
            .note_recovery_intent(intent.clone())
            .expect("intent"));
        let committing = nodes[peer].create_block_unsafe(&[]).await.expect("block");
        for node in nodes.iter_mut().skip(1) {
            admit(node, &committing).await;
        }
        admit(&mut restored, &committing).await;
        if peer == 1 {
            assert_eq!(
                propose(&restored, &lost_record)
                    .await
                    .propose_result
                    .not_ready_reason(),
                Some(NotReadyReason::Recovering),
                "one committer is no quorum"
            );
        }
    }

    let recovery = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("the restored validator signs its recovery once a quorum committed");
    assert_eq!(recovery.seq_num, lost.seq_num + 1);
    assert_eq!(recovery_of(&recovery), Some(lost.block_hash.clone()));

    let mut misdirected = recovery.clone();
    for statement in misdirected.body.statements.iter_mut() {
        if let Statement::Recovery { recovered_to, .. } = statement {
            *recovered_to = Bytes::new();
        }
    }
    let misdirected = recovering.sign_block(&misdirected);
    assert_eq!(
        nodes[2].add_block(misdirected).await.expect("process"),
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement)),
        "a recovery naming another block than the highest committed is invalid"
    );

    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
    let after = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(
        commitments(&after),
        vec![],
        "the kept promise is not restated"
    );
    assert!(after
        .justifications
        .iter()
        .any(|j| j.validator == lost.sender && j.latest_block_hash == recovery.block_hash));
    for node in nodes.iter_mut().skip(2) {
        admit(node, &after).await;
    }
}

/// The restored validator's recovery once `committers` have committed to
/// `lost`, the last block of it they hold; every peer and the restored node
/// hold their commitments.
async fn recover(
    nodes: &mut [TestNode],
    restored: &mut TestNode,
    lost: &BlockMessage,
    committers: &[usize],
    record: &Path,
) -> BlockMessage {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let chain = nodes[1].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let intent = sign_intent(&recovering, &state, &chain);
    admit(restored, lost).await;
    for &peer in committers {
        assert!(nodes[peer]
            .casper
            .note_recovery_intent(intent.clone())
            .expect("intent"));
        let committing = nodes[peer].create_block_unsafe(&[]).await.expect("block");
        for node in nodes.iter_mut().skip(1) {
            admit(node, &committing).await;
        }
        admit(restored, &committing).await;
    }
    propose(restored, record)
        .await
        .block_message_opt
        .expect("the restored validator signs its recovery")
}

fn latest_of(node: &TestNode, validator: &Bytes) -> Option<Bytes> {
    node.block_dag_storage
        .get_representation()
        .expect("dag")
        .latest_message_hash(validator)
}

/// A block the validator signed before it crashed, which no committer held,
/// reaches the network after the recovery that reuses its sequence number.
/// Whichever of the two a node receives first, it keeps both as valid blocks
/// and holds no equivocation; the recovery's line is the validator's latest,
/// and the recovered validator goes on proposing while it holds the old
/// block. A block carrying a recovery that does not hold is no equivocation of
/// the old block either, but invalid, and no node keeps it.
#[tokio::test]
async fn a_block_from_before_the_crash_is_kept_beside_the_recovery_without_an_equivocation() {
    use casper::rust::block_status::{BlockError, InvalidBlock};
    use models::rust::casper::protocol::casper_message::Statement;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let stale = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let lost_record = directory.path().join("record-of-a-new-volume");
    let recovery = recover(&mut nodes, &mut restored, &lost, &[1, 2, 3], &lost_record).await;
    assert_eq!(recovery.seq_num, stale.seq_num);

    admit(&mut nodes[1], &recovery).await;
    admit(&mut nodes[1], &stale).await;
    admit(&mut nodes[2], &stale).await;
    admit(&mut nodes[2], &recovery).await;
    for node in &nodes[1..3] {
        assert_eq!(
            latest_of(node, &lost.sender),
            Some(recovery.block_hash.clone())
        );
        assert_eq!(
            node.block_dag_storage
                .get_representation()
                .expect("dag")
                .equivocations_of(&lost.sender)
                .expect("equivocations"),
            vec![]
        );
    }

    let mut misdirected = recovery.clone();
    for statement in misdirected.body.statements.iter_mut() {
        if let Statement::Recovery { recovered_to, .. } = statement {
            *recovered_to = Bytes::new();
        }
    }
    let misdirected = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator")
        .sign_block(&misdirected);
    admit(&mut nodes[3], &stale).await;
    assert_eq!(
        nodes[3]
            .add_block(misdirected.clone())
            .await
            .expect("process"),
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement))
    );
    assert!(!nodes[3].contains(&misdirected.block_hash));

    admit(&mut restored, &stale).await;
    let next = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("the recovered validator proposes while it holds its old block");
    assert_eq!(next.seq_num, recovery.seq_num + 1);
}

/// The validator signs two chains, a1 <- a2 and b1 <- b2. A peer holding both
/// stores an equivocation at each height, and its slash cites a1 and b1,
/// where the chains part; another peer holding both chains accepts it.
#[tokio::test]
async fn a_slash_cites_the_blocks_where_the_validator_s_chains_part() {
    use casper::rust::util::proto_util;
    use models::rust::casper::protocol::casper_message::{
        ProcessedSystemDeploy, SlashEvidence, SystemDeployData,
    };

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    let mut second = TestNode::create_network(genesis, 1, Some(0.0), None, None, None)
        .await
        .expect("second signer")
        .remove(0);
    for node in nodes.iter_mut().chain(std::iter::once(&mut second)) {
        node.allow_empty_blocks = true;
    }
    let a1 = nodes[0].create_block_unsafe(&[]).await.expect("a1");
    admit(&mut nodes[0], &a1).await;
    let a2 = nodes[0].create_block_unsafe(&[]).await.expect("a2");
    let b1 = second.create_block_unsafe(&[]).await.expect("b1");
    admit(&mut second, &b1).await;
    let b2 = second.create_block_unsafe(&[]).await.expect("b2");
    for peer in [1, 2] {
        for block in [&a1, &a2] {
            admit(&mut nodes[peer], block).await;
        }
        for block in [&b1, &b2] {
            assert_eq!(
                nodes[peer].add_block(block.clone()).await.expect("process"),
                Either::Left(casper::rust::block_status::BlockError::Invalid(
                    casper::rust::block_status::InvalidBlock::IgnorableEquivocation
                ))
            );
        }
    }
    assert_eq!(
        nodes[1]
            .block_dag_storage
            .get_representation()
            .expect("dag")
            .equivocations_of(&a1.sender)
            .expect("equivocations")
            .len(),
        2
    );

    let slashing = nodes[1].create_block_unsafe(&[]).await.expect("block");
    let cited: Vec<_> = slashing
        .body
        .system_deploys
        .iter()
        .filter_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::Slash { evidence, .. },
                ..
            } => match evidence.as_ref() {
                SlashEvidence::Equivocation(evidence) => Some(
                    [
                        proto_util::commitment_hash(&evidence.first),
                        proto_util::commitment_hash(&evidence.second),
                    ]
                    .into_iter()
                    .collect::<std::collections::HashSet<_>>(),
                ),
                SlashEvidence::LyingCommitment(_) => None,
            },
            _ => None,
        })
        .collect();
    assert_eq!(cited, vec![[a1.block_hash.clone(), b1.block_hash.clone()]
        .into_iter()
        .collect()]);
    admit(&mut nodes[2], &slashing).await;
}

/// Block-store GC can prune the blocks where an equivocating validator's
/// chains part before a node slashes it. That node issues no slash of it and
/// still proposes; a node that holds the blocks slashes it.
#[tokio::test]
async fn a_node_that_no_longer_holds_an_equivocations_blocks_still_proposes() {
    use models::rust::casper::protocol::casper_message::{ProcessedSystemDeploy, SystemDeployData};

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    let mut twin = TestNode::create_network(genesis, 1, Some(0.0), None, None, None)
        .await
        .expect("twin")
        .remove(0);
    for node in nodes.iter_mut().chain(std::iter::once(&mut twin)) {
        node.allow_empty_blocks = true;
    }
    let a1 = nodes[0].create_block_unsafe(&[]).await.expect("a1");
    let b1 = twin.create_block_unsafe(&[]).await.expect("b1");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &a1).await;
        let _ = node.add_block(b1.clone()).await;
    }
    let slashes = |block: &BlockMessage| {
        block
            .body
            .system_deploys
            .iter()
            .filter(|deploy| {
                matches!(deploy, ProcessedSystemDeploy::Succeeded {
                    system_deploy: SystemDeployData::Slash { .. },
                    ..
                })
            })
            .count()
    };

    let holding = nodes[2].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(slashes(&holding), 1, "a node holding the blocks slashes");
    assert!(nodes[1].block_store.remove_if_matches(&a1).expect("remove"));
    let pruned = nodes[1]
        .create_block_unsafe(&[])
        .await
        .expect("a node without the blocks still proposes");
    assert_eq!(slashes(&pruned), 0);
}

/// The validator signs two recoveries at one sequence number, which two
/// nodes receive in opposite orders, so each holds a different one as the
/// equivocation. They still agree on what follows: the validator's older
/// block twins neither recovery, and the recovery line's next block is valid
/// on both, beside an older block at its height.
#[tokio::test]
async fn nodes_holding_twin_recoveries_in_either_order_judge_what_follows_alike() {
    use casper::rust::block_status::{BlockError, InvalidBlock};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let stale = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let stale_above = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let lost_record = directory.path().join("record-of-a-new-volume");
    let recovery = recover(&mut nodes, &mut restored, &lost, &[1, 2, 3], &lost_record).await;
    let mut twin = recovery.clone();
    twin.extra_bytes = Bytes::from_static(b"twin recovery");
    let twin = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator")
        .sign_block(&twin);

    for (node, first, second) in [(1, &recovery, &twin), (2, &twin, &recovery)] {
        admit(&mut nodes[node], first).await;
        assert_eq!(
            nodes[node]
                .add_block(second.clone())
                .await
                .expect("process"),
            Either::Left(BlockError::Invalid(InvalidBlock::IgnorableEquivocation))
        );
        admit(&mut nodes[node], &stale).await;
        admit(&mut nodes[node], &stale_above).await;
    }
    let next = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("the recovered validator's next block");
    assert_eq!(next.seq_num, stale_above.seq_num);
    for node in [1, 2] {
        admit(&mut nodes[node], &next).await;
    }
}

/// A validator that did not commit cites the recovering validator's old
/// blocks, above the block the recovery continues from. Once it holds the
/// recovery it cites the recovery, a lower sequence number, and its block is
/// valid; citing the old line again after that is a regression.
#[tokio::test]
async fn a_peer_that_cited_the_old_line_follows_the_recovery_and_may_not_return() {
    use casper::rust::block_status::{BlockError, InvalidBlock};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let stale = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let stale_above = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let lost_record = directory.path().join("record-of-a-new-volume");
    let recovery = recover(&mut nodes, &mut restored, &lost, &[1, 2], &lost_record).await;

    for block in [&stale, &stale_above] {
        admit(&mut nodes[3], block).await;
        admit(&mut nodes[1], block).await;
    }
    let citing = nodes[3].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(
        latest_of(&nodes[3], &lost.sender),
        Some(stale_above.block_hash.clone())
    );
    admit(&mut nodes[3], &citing).await;
    admit(&mut nodes[1], &citing).await;

    admit(&mut nodes[3], &recovery).await;
    admit(&mut nodes[1], &recovery).await;
    let following = nodes[3].create_block_unsafe(&[]).await.expect("block");
    assert!(following
        .justifications
        .iter()
        .any(|j| j.validator == lost.sender && j.latest_block_hash == recovery.block_hash));
    admit(&mut nodes[3], &following).await;
    admit(&mut nodes[1], &following).await;

    let mut returning = nodes[3].create_block_unsafe(&[]).await.expect("block");
    for justification in returning.justifications.iter_mut() {
        if justification.validator == lost.sender {
            justification.latest_block_hash = stale_above.block_hash.clone();
        }
    }
    let returning = nodes[3]
        .validator_id_opt
        .clone()
        .expect("validator")
        .sign_block(&returning);
    assert_eq!(
        nodes[1].add_block(returning).await.expect("process"),
        Either::Left(BlockError::Invalid(InvalidBlock::JustificationRegression))
    );
}

/// The validator's old block and its recovery are no equivocation: a slash
/// of the pair is refused from its evidence alone, while a slash of the old
/// block and a twin the validator signed before it crashed stands.
#[tokio::test]
async fn a_slash_of_a_block_and_the_recovery_that_left_it_behind_is_refused() {
    use casper::rust::slashing_authorization::{equivocator_proven_by, SlashAuthError};
    use casper::rust::util::proto_util::equivocation_evidence;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let stale = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let lost_record = directory.path().join("record-of-a-new-volume");
    let recovery = recover(&mut nodes, &mut restored, &lost, &[1, 2, 3], &lost_record).await;
    let mut twin = stale.clone();
    twin.extra_bytes = Bytes::from_static(b"twin");
    let twin = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator")
        .sign_block(&twin);

    let judge = |a: &BlockMessage, b: &BlockMessage| {
        equivocator_proven_by(
            &equivocation_evidence(a, b).expect("both blocks name their sender"),
            &stale.shard_id,
            &stale.header.chain_id,
        )
    };
    assert_eq!(
        judge(&stale, &recovery),
        Err(SlashAuthError::NotAnEquivocation {
            reason: "a recovery separates the blocks"
        })
    );
    assert_eq!(judge(&stale, &twin), Ok(lost.sender.clone()));
}

/// Proposes in turn as each of `proposers`, the validator through its
/// signing record at `record`, and has each node of `to` admit every block.
async fn rounds(
    nodes: &mut [TestNode],
    proposers: &[usize],
    to: &[usize],
    record: &Path,
) -> Vec<BlockMessage> {
    let mut made = Vec::new();
    for &proposer in proposers {
        let block = if proposer == VALIDATOR {
            signed_by_validator(&nodes[VALIDATOR], record).await
        } else {
            nodes[proposer]
                .create_block_unsafe(&[])
                .await
                .expect("block")
        };
        for &index in to {
            if !(index == VALIDATOR && proposer == VALIDATOR) {
                admit(&mut nodes[index], &block).await;
            }
        }
        made.push(block);
    }
    made
}

fn finalized_at(node: &TestNode, block: &BlockMessage) -> bool {
    node.block_dag_storage
        .get_representation()
        .expect("dag")
        .is_finalized(&block.block_hash)
        .expect("finalized")
}

/// Five validators of equal stake. The validator's third block is finalized
/// while node 4 stays silent. Asked to commit then, node 4 refuses to name
/// a block below the finalized one, and a block of it that does is invalid.
#[tokio::test]
async fn a_new_commitment_below_a_block_its_floor_finalizes_is_invalid() {
    use casper::rust::blocks::proposer::block_creator;
    use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
    use casper::rust::blocks::proposer::proposer::DeploySelection;
    use casper::rust::casper::{Casper, MultiParentCasper};
    use casper::rust::committee_handoff::FloorCommittees;
    use casper::rust::recovery::{commitments_fault, sign_intent};
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::casper::protocol::casper_message::{Justification, RecoveryState, Statement};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let mut keys = crate::util::genesis_builder::DEFAULT_VALIDATOR_KEY_PAIRS.to_vec();
    keys.push(Secp256k1.new_key_pair());
    let bonds: HashMap<PublicKey, TokenAmount> = keys
        .iter()
        .map(|(_, public)| (public.clone(), 10u64.into()))
        .collect();
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(GenesisBuilder::build_genesis_parameters(keys, &bonds)))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis, 5, Some(0.0), None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let everyone = [0, 1, 2, 3, 4];
    rounds(
        &mut nodes,
        &[0, 1, 2, 3, 4, 0, 1, 2, 3, 4],
        &everyone,
        &record,
    )
    .await;
    let v: Bytes = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator")
        .public_key
        .bytes
        .clone();
    let second = latest_of(&nodes[4], &v).expect("the validator's second block");
    let lost = signed_by_validator(&nodes[VALIDATOR], &record).await;
    for node in nodes.iter_mut().skip(1) {
        admit(node, &lost).await;
    }
    for _ in 0..8 {
        if finalized_at(&nodes[4], &lost) {
            break;
        }
        rounds(&mut nodes, &[1, 2, 3], &[1, 2, 3, 4], &record).await;
    }
    assert!(finalized_at(&nodes[4], &lost));

    let chain = nodes[1].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    let intent = sign_intent(
        &nodes[VALIDATOR]
            .validator_id_opt
            .clone()
            .expect("validator"),
        &state,
        &chain,
    );
    assert!(nodes[4]
        .casper
        .note_recovery_intent(intent)
        .expect("intent"));
    let mut snapshot = nodes[4].casper.get_snapshot().await.expect("snapshot");
    let cited = snapshot
        .justifications
        .iter()
        .find(|justification| justification.validator == v)
        .cloned()
        .expect("the validator is cited");
    snapshot.justifications.remove(&cited);
    snapshot.justifications.insert(Justification {
        validator: v.clone(),
        latest_block_hash: second.clone(),
    });
    let validator = nodes[4].casper.get_validator().expect("validator");
    let epoch_length = snapshot.on_chain_state.shard_conf.epoch_length;
    let block = match block_creator::create(
        &snapshot,
        &validator,
        None,
        nodes[4].deploy_storage.clone(),
        nodes[4].rejected_deploy_buffer.clone(),
        &nodes[4].runtime_manager.clone(),
        &mut nodes[4].block_store.clone(),
        DeploySelection::StandardAllowEmpty,
    )
    .await
    .expect("create")
    {
        BlockCreatorResult::Created(block, ..) => block,
        other => panic!("no block: {other:?}"),
    };
    assert_eq!(commitments(&block), vec![], "the creator does not lie");

    let mut lie = block.clone();
    lie.body.statements.push(Statement::RecoveryCommitment {
        target: v.clone(),
        recovery_id: state.recovery_id.clone(),
        latest_hash: second.clone(),
        latest_seq: lost.seq_num - 1,
        since_epoch: FloorCommittees::epoch_of(lie.body.state.block_number, epoch_length)
            .expect("epoch"),
    });
    let dag = nodes[1]
        .block_dag_storage
        .get_representation()
        .expect("dag");
    assert_eq!(
        commitments_fault(&block, &dag, epoch_length).expect("judged"),
        None
    );
    assert_eq!(
        commitments_fault(&lie, &dag, epoch_length).expect("judged"),
        Some("its new recovery commitment names a block below one its floor finalizes")
    );
}

/// A committer that promised before the validator's later block reached it
/// restates its promise after that block is finalized: honest, and valid.
#[tokio::test]
async fn a_committer_restating_its_promise_after_a_later_block_is_finalized_stays_valid() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis, 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let everyone = [0, 1, 2, 3];
    rounds(&mut nodes, &[0, 1, 2, 3, 0, 1, 2, 3], &everyone, &record).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    let intent = sign_intent(
        &nodes[VALIDATOR]
            .validator_id_opt
            .clone()
            .expect("validator"),
        &state,
        &chain,
    );
    assert!(nodes[1]
        .casper
        .note_recovery_intent(intent)
        .expect("intent"));
    let promised = rounds(&mut nodes, &[1], &everyone, &record).await;
    let lost = signed_by_validator(&nodes[VALIDATOR], &record).await;
    for node in nodes.iter_mut().skip(1) {
        admit(node, &lost).await;
    }
    for _ in 0..8 {
        if finalized_at(&nodes[1], &lost) {
            break;
        }
        rounds(&mut nodes, &[0, 2, 3], &everyone, &record).await;
    }
    let floor_finalizes = |node: &TestNode, block: &BlockMessage| {
        let floor = block
            .body
            .state
            .floor
            .as_ref()
            .expect("floor")
            .floor_hash
            .clone();
        node.block_dag_storage
            .get_representation()
            .expect("dag")
            .is_dag_ancestor(&lost.block_hash, &floor)
            .expect("ancestry")
    };
    let mut restating = nodes[1].create_block_unsafe(&[]).await.expect("block");
    for _ in 0..8 {
        if floor_finalizes(&nodes[1], &restating) {
            break;
        }
        for node in nodes.iter_mut() {
            admit(node, &restating).await;
        }
        rounds(&mut nodes, &[0, 2, 3], &everyone, &record).await;
        restating = nodes[1].create_block_unsafe(&[]).await.expect("block");
    }
    assert!(floor_finalizes(&nodes[1], &restating));
    assert_eq!(commitments(&restating), commitments(&promised[0]));
    admit(&mut nodes[2], &restating).await;
}

/// A block of `identity` building on `parent`, carrying `statements`, held
/// by `node` as settled history.
fn settled_block_of(
    node: &TestNode,
    identity: &casper::rust::validator_identity::ValidatorIdentity,
    parent: &BlockMessage,
    justifications: Vec<models::rust::casper::protocol::casper_message::Justification>,
    statements: Vec<models::rust::casper::protocol::casper_message::Statement>,
    seq_num: i32,
) -> BlockMessage {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use models::rust::block_implicits::get_random_block_default;

    let mut block = get_random_block_default();
    block.header.parents_hash_list = vec![parent.block_hash.clone()];
    block.header.chain_id = node.genesis.block_hash.clone();
    block.shard_id = node.genesis.shard_id.clone();
    block.body.state.block_number = parent.body.state.block_number + 1;
    block.body.state.bonds = node.genesis.body.state.bonds.clone();
    block.body.statements = statements;
    block.justifications = justifications;
    block.seq_num = seq_num;
    let block = identity.sign_block(&block);
    node.block_store.put_block_message(&block).expect("store");
    node.block_dag_storage
        .insert(&block, InsertMode::SettledHistory)
        .expect("settled insert");
    block
}

/// Each peer commits to the block of the recovering validator `committed`
/// names for it; `recovered_to` is the recovery's claim. Returns why the
/// recovery is invalid, if it is.
async fn judge_recovery(
    nodes: &[TestNode],
    held: &TestNode,
    own_previous: Option<&BlockMessage>,
    committed: [Option<&BlockMessage>; 3],
    recovered_to: Bytes,
) -> Option<&'static str> {
    use casper::rust::committee_handoff::Genesis;
    use casper::rust::recovery::recovery_fault;
    use casper::rust::safety::clique_oracle::FtThreshold;
    use models::rust::casper::protocol::casper_message::{Justification, Statement};

    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let target: Bytes = recovering.public_key.bytes.clone();
    let recovery_id: Bytes = vec![7; 32].into();
    let parent = own_previous.unwrap_or(&held.genesis);
    let mut justifications = Vec::new();
    for (peer, latest) in committed.into_iter().enumerate() {
        let identity = nodes[peer + 1].validator_id_opt.clone().expect("validator");
        let commitment = Statement::RecoveryCommitment {
            target: target.clone(),
            recovery_id: recovery_id.clone(),
            latest_hash: latest.map_or_else(Bytes::new, |b| b.block_hash.clone()),
            latest_seq: latest.map_or(0, |b| b.seq_num),
            since_epoch: 0,
        };
        let block = settled_block_of(held, &identity, parent, Vec::new(), vec![commitment], 1);
        justifications.push(Justification {
            validator: block.sender.clone(),
            latest_block_hash: block.block_hash.clone(),
        });
    }
    if let Some(previous) = own_previous {
        justifications.push(Justification {
            validator: target.clone(),
            latest_block_hash: previous.block_hash.clone(),
        });
    }
    let mut recovery = models::rust::block_implicits::get_random_block_default();
    recovery.header.chain_id = held.genesis.block_hash.clone();
    recovery.body.state.block_number = parent.body.state.block_number + 2;
    recovery.body.state.bonds = held.genesis.body.state.bonds.clone();
    recovery.justifications = justifications;
    recovery.body.statements = vec![Statement::Recovery {
        recovery_id,
        recovered_to,
        unheard: Vec::new(),
    }];
    let recovery = recovering.sign_block(&recovery);
    let dag = held.block_dag_storage.get_representation().expect("dag");
    recovery_fault(
        &recovery,
        &dag,
        &held.block_store,
        &Genesis::of(&held.genesis),
        FtThreshold::from_ppm(100_000),
        1000,
    )
    .expect("judged")
}

/// The validator signed two blocks at one sequence number before it lost
/// them, and its peers committed to different ones: no recovery can continue
/// above either, so the validator stays held and its equivocation stands.
#[tokio::test]
async fn committers_naming_two_blocks_at_one_sequence_number_admit_no_recovery() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (nodes, mut held, lost) = restored_after_losing_the_latest_block(&record).await;
    admit(&mut held, &lost).await;
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let mut twin = lost.clone();
    twin.extra_bytes = Bytes::from_static(b"the other block at this sequence number");
    let twin = recovering.sign_block(&twin);
    held.block_store.put_block_message(&twin).expect("store");
    held.block_dag_storage
        .insert(&twin, InsertMode::SettledHistory)
        .expect("settled insert");

    assert_eq!(
        judge_recovery(
            &nodes,
            &held,
            Some(&lost),
            [Some(&lost), Some(&lost), Some(&lost)],
            lost.block_hash.clone()
        )
        .await,
        None,
        "committers naming one block admit a recovery above it"
    );
    assert_eq!(
        judge_recovery(
            &nodes,
            &held,
            Some(&lost),
            [Some(&lost), Some(&lost), Some(&twin)],
            lost.block_hash.clone()
        )
        .await,
        Some("its committers name two blocks of the validator at one sequence number")
    );
}

/// A key no peer has seen sign recovers to nothing: its recovery is its
/// first block, and claiming a block no committer named is invalid.
#[tokio::test]
async fn a_never_used_key_recovers_at_its_first_sequence_number() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (nodes, mut held, lost) = restored_after_losing_the_latest_block(&record).await;
    admit(&mut held, &lost).await;

    assert_eq!(
        judge_recovery(&nodes, &held, None, [None, None, None], Bytes::new()).await,
        None,
        "committers holding no block of the validator admit its first block"
    );
    assert_eq!(
        judge_recovery(
            &nodes,
            &held,
            None,
            [None, None, None],
            lost.block_hash.clone()
        )
        .await,
        Some("it does not continue above the highest committed block")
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

/// The validator loses its volume and its record twice. Its first recovery
/// reaches only a peer that then falls silent; once the committers' first
/// commitments lapse, they commit again, and the second recovery reuses the
/// first one's sequence number. The silent peer, holding both, keeps them as
/// two lines of the validator, the later one its latest, and slashes nothing.
#[tokio::test]
async fn a_recovery_only_a_silent_peer_held_is_left_behind_by_the_next_one() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::{
        ProcessedSystemDeploy, RecoveryState, SystemDeployData,
    };

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let mut parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4));
    parameters.2.proof_of_stake.epoch_length = 4;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    let restored = || async {
        let mut node = TestNode::create_network(genesis.clone(), 1, Some(0.0), None, None, None)
            .await
            .expect("restored node")
            .remove(0);
        node.allow_empty_blocks = true;
        node
    };
    let mut first = restored().await;
    let mut second = restored().await;
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    for _ in 0..2 {
        for proposer in 0..4 {
            let block = if proposer == VALIDATOR {
                signed_by_validator(&nodes[VALIDATOR], &record).await
            } else {
                nodes[proposer]
                    .create_block_unsafe(&[])
                    .await
                    .expect("block")
            };
            for (index, node) in nodes.iter_mut().enumerate() {
                if !(index == VALIDATOR && proposer == VALIDATOR) {
                    admit(node, &block).await;
                }
            }
            admit(&mut first, &block).await;
            admit(&mut second, &block).await;
        }
    }
    let lost = signed_by_validator(&nodes[VALIDATOR], &record).await;
    for node in nodes.iter_mut().skip(1).chain([&mut first, &mut second]) {
        admit(node, &lost).await;
    }

    let chain = nodes[1].genesis.block_hash.clone();
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let state_of = |id: u8| RecoveryState {
        recovery_id: vec![id; 32].into(),
        anchor_hash: chain.clone(),
    };
    first
        .block_store
        .put_recovery_state(&state_of(7))
        .expect("state");
    for peer in [1, 2] {
        assert!(nodes[peer]
            .casper
            .note_recovery_intent(sign_intent(&recovering, &state_of(7), &chain))
            .expect("intent"));
        let committing = nodes[peer].create_block_unsafe(&[]).await.expect("block");
        for node in nodes.iter_mut().skip(1).chain([&mut first, &mut second]) {
            admit(node, &committing).await;
        }
    }
    let first_recovery = propose(&first, &directory.path().join("record-one"))
        .await
        .block_message_opt
        .expect("the first recovery");
    admit(&mut nodes[3], &first_recovery).await;

    second
        .block_store
        .put_recovery_state(&state_of(8))
        .expect("state");
    let intent = sign_intent(&recovering, &state_of(8), &chain);
    let record_two = directory.path().join("record-two");
    let mut made = Vec::new();
    let mut second_recovery = None;
    for round in 0..60 {
        let peer = 1 + round % 2;
        nodes[peer]
            .casper
            .note_recovery_intent(intent.clone())
            .expect("intent");
        let block = nodes[peer].create_block_unsafe(&[]).await.expect("block");
        for node in nodes[1..3].iter_mut().chain([&mut second]) {
            admit(node, &block).await;
        }
        made.push(block);
        if let Some(block) = propose(&second, &record_two).await.block_message_opt {
            second_recovery = Some(block);
            break;
        }
    }
    let second_recovery =
        second_recovery.expect("a second recovery once the first commitments lapse");
    assert_eq!(second_recovery.seq_num, first_recovery.seq_num);
    for node in nodes[1..3].iter_mut() {
        admit(node, &second_recovery).await;
    }

    for block in &made {
        admit(&mut nodes[3], block).await;
    }
    admit(&mut nodes[3], &second_recovery).await;
    assert_eq!(
        nodes[3]
            .block_dag_storage
            .get_representation()
            .expect("dag")
            .equivocations_of(&lost.sender)
            .expect("equivocations"),
        vec![]
    );
    assert_eq!(
        latest_of(&nodes[3], &lost.sender),
        Some(second_recovery.block_hash.clone())
    );
    let next = nodes[3].create_block_unsafe(&[]).await.expect("block");
    assert!(
        !next.body.system_deploys.iter().any(|deploy| matches!(
            deploy,
            ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::Slash { .. },
                ..
            }
        )),
        "the silent peer issues no slash of the twice-restored validator"
    );
}

/// Stakes 1, 45, 45 and 9 for the four default validator keys in order.
fn skewed_stakes(validators: Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount> {
    use crate::util::genesis_builder::DEFAULT_VALIDATOR_KEY_PAIRS;
    validators
        .into_iter()
        .map(|validator| {
            let index = DEFAULT_VALIDATOR_KEY_PAIRS
                .iter()
                .position(|(_, pk)| *pk == validator)
                .expect("a default key");
            (validator, [1u64, 45, 45, 9][index].into())
        })
        .collect()
}

/// The validator signs three blocks after the one its peers hold, then loses
/// its volume and record; only the smallest peer holds those blocks and
/// builds on them. The validator recovers through the others, which then
/// merge the old line, and the floor finalizes it by ancestry. When the
/// validator loses its volume again, its peers still commit to its recovery,
/// its latest block: the old line above it is history the shard ignores, not
/// a later block of its chain.
#[tokio::test]
async fn an_abandoned_line_the_floor_merged_does_not_bar_the_next_recovery() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use casper::rust::slashing_authorization::{liar_proven_by, SlashAuthError};
    use casper::rust::util::proto_util;
    use models::rust::casper::protocol::casper_message::{
        Contradiction, LinkedBlock, LyingCommitmentEvidence, RecoveryState,
    };

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let mut parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(skewed_stakes), Some(4));
    parameters.2.proof_of_stake.epoch_length = 4;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    let restored = || async {
        let mut node = TestNode::create_network(genesis.clone(), 1, Some(0.0), None, None, None)
            .await
            .expect("restored node")
            .remove(0);
        node.allow_empty_blocks = true;
        node
    };
    let mut first = restored().await;
    let mut second = restored().await;
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    for _ in 0..2 {
        for proposer in 0..4 {
            let block = if proposer == VALIDATOR {
                signed_by_validator(&nodes[VALIDATOR], &record).await
            } else {
                nodes[proposer]
                    .create_block_unsafe(&[])
                    .await
                    .expect("block")
            };
            for (index, node) in nodes.iter_mut().enumerate() {
                if !(index == VALIDATOR && proposer == VALIDATOR) {
                    admit(node, &block).await;
                }
            }
            admit(&mut first, &block).await;
            admit(&mut second, &block).await;
        }
    }
    let lost = signed_by_validator(&nodes[VALIDATOR], &record).await;
    for node in nodes.iter_mut().skip(1).chain([&mut first, &mut second]) {
        admit(node, &lost).await;
    }
    let mut stale = Vec::new();
    for _ in 0..3 {
        stale.push(signed_by_validator(&nodes[VALIDATOR], &record).await);
    }
    for x in &stale {
        admit(&mut nodes[3], x).await;
    }
    let merging = nodes[3].create_block_unsafe(&[]).await.expect("block");
    admit(&mut nodes[3], &merging).await;

    let chain = nodes[1].genesis.block_hash.clone();
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let state_of = |id: u8| RecoveryState {
        recovery_id: vec![id; 32].into(),
        anchor_hash: chain.clone(),
    };
    first
        .block_store
        .put_recovery_state(&state_of(7))
        .expect("state");
    for peer in [1, 2] {
        assert!(nodes[peer]
            .casper
            .note_recovery_intent(sign_intent(&recovering, &state_of(7), &chain))
            .expect("intent"));
        let committing = nodes[peer].create_block_unsafe(&[]).await.expect("block");
        for node in nodes.iter_mut().skip(1).chain([&mut first, &mut second]) {
            admit(node, &committing).await;
        }
    }
    let recovery = propose(&first, &directory.path().join("record-one"))
        .await
        .block_message_opt
        .expect("the first recovery");
    for node in nodes.iter_mut().skip(1).chain([&mut second]) {
        admit(node, &recovery).await;
    }
    for node in [1, 2] {
        for x in &stale {
            admit(&mut nodes[node], x).await;
        }
        admit(&mut nodes[node], &merging).await;
    }
    for x in &stale {
        admit(&mut second, x).await;
    }
    admit(&mut second, &merging).await;

    let stale_top = stale.last().expect("stale blocks").clone();
    let mut merged = false;
    for round in 0..18 {
        let proposer = 1 + round % 3;
        let block = nodes[proposer]
            .create_block_unsafe(&[])
            .await
            .expect("block");
        for node in nodes.iter_mut().skip(1).chain([&mut second]) {
            admit(node, &block).await;
        }
        let floor = &block.body.state.floor.as_ref().expect("a floor").floor_hash;
        merged = nodes[1]
            .block_dag_storage
            .get_representation()
            .expect("dag")
            .is_dag_ancestor(&stale_top.block_hash, floor)
            .expect("ancestry");
        if merged && round >= 12 {
            break;
        }
    }
    assert!(merged, "the floor merges the stale line");
    assert!(stale_top.seq_num > recovery.seq_num);

    second
        .block_store
        .put_recovery_state(&state_of(8))
        .expect("state");
    let intent = sign_intent(&recovering, &state_of(8), &chain);
    let mut honest = None;
    for peer in [1, 2] {
        assert!(nodes[peer]
            .casper
            .note_recovery_intent(intent.clone())
            .expect("intent"));
        let committing = nodes[peer].create_block_unsafe(&[]).await.expect("block");
        assert_eq!(
            commitments(&committing),
            vec![(
                lost.sender.clone(),
                recovery.block_hash.clone(),
                recovery.seq_num
            )],
            "the peer commits to the recovery, its latest block of the validator"
        );
        for node in nodes.iter_mut().skip(1).chain([&mut second]) {
            admit(node, &committing).await;
        }
        honest = Some(committing);
    }
    let next = propose(&second, &directory.path().join("record-two"))
        .await
        .block_message_opt
        .expect("the validator recovers again");
    assert_eq!(next.seq_num, recovery.seq_num + 1);

    // A proof that the last committer lied, built from its floor's merge of
    // the old line, proves nothing: that line is one the recovery left behind.
    let honest = honest.expect("a committing block");
    let store = &nodes[2].block_store;
    let held = |hash: &Bytes| store.get(hash).expect("store").expect("held");
    let linked = |block: &BlockMessage| LinkedBlock {
        block: proto_util::block_commitment(block),
        link: proto_util::evidence_link(block).expect("a linked block"),
    };
    let previous_hash = honest
        .justifications
        .iter()
        .find(|justification| justification.validator == honest.sender)
        .expect("a previous block")
        .latest_block_hash
        .clone();
    let floor = &honest
        .body
        .state
        .floor
        .as_ref()
        .expect("a floor")
        .floor_hash;
    let path = casper::rust::committee_handoff::parent_path(
        floor,
        &stale_top.block_hash,
        stale_top.body.state.block_number,
        store,
    )
    .expect("store")
    .expect("the floor builds on the old line");
    let forged = LyingCommitmentEvidence {
        block: linked(&honest),
        previous: Some(linked(&held(&previous_hash))),
        contradiction: Contradiction::Finalized(
            path.iter().map(proto_util::block_commitment).collect(),
        ),
        above: stale.iter().rev().map(linked).collect(),
        named: vec![linked(&recovery)],
    };
    assert_eq!(
        liar_proven_by(&forged, &honest.shard_id, &honest.header.chain_id),
        Err(SlashAuthError::NotALie {
            reason: "the later block is on a line its validator left behind"
        })
    );
}

/// `block` with a new commitment to `target`'s block `named` at `seq`, signed
/// again by `node`'s validator.
async fn with_commitment(
    node: &TestNode,
    block: &BlockMessage,
    target: &Bytes,
    named: &Bytes,
    seq: i32,
) -> BlockMessage {
    use casper::rust::casper::Casper;
    use casper::rust::committee_handoff::FloorCommittees;
    use models::rust::casper::protocol::casper_message::Statement;

    let epoch_length = node
        .casper
        .get_snapshot()
        .await
        .expect("snapshot")
        .on_chain_state
        .shard_conf
        .epoch_length;
    let mut forged = block.clone();
    forged.body.statements.push(Statement::RecoveryCommitment {
        target: target.clone(),
        recovery_id: Bytes::from_static(&[7; 32]),
        latest_hash: named.clone(),
        latest_seq: seq,
        since_epoch: FloorCommittees::epoch_of(block.body.state.block_number, epoch_length)
            .expect("epoch"),
    });
    node.validator_id_opt
        .as_ref()
        .expect("validator")
        .sign_block(&forged)
}

/// The slashes `block` carries with evidence of a false commitment.
fn lie_slashes(
    block: &BlockMessage,
) -> Vec<models::rust::casper::protocol::casper_message::LyingCommitmentEvidence> {
    use models::rust::casper::protocol::casper_message::{
        ProcessedSystemDeploy, SlashEvidence, SystemDeployData,
    };
    block
        .body
        .system_deploys
        .iter()
        .filter_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::Slash { evidence, .. },
                ..
            } => match evidence.as_ref() {
                SlashEvidence::LyingCommitment(lie) => Some((**lie).clone()),
                SlashEvidence::Equivocation(_) => None,
            },
            _ => None,
        })
        .collect()
}

/// `node` refuses `lying`, keeps the evidence against its sender, and slashes
/// it in its next block, which `judge` accepts; the slash leaves the offender
/// no bond. Returns the evidence.
async fn refused_and_slashed(
    node: &mut TestNode,
    judge: &mut TestNode,
    lying: &BlockMessage,
) -> models::rust::casper::protocol::casper_message::LyingCommitmentEvidence {
    use casper::rust::block_status::{BlockError, InvalidBlock};
    use casper::rust::slashing_authorization::liar_proven_by;

    let verdict = node.add_block(lying.clone()).await.expect("process");
    assert!(
        matches!(verdict, Either::Left(BlockError::Invalid(_))),
        "the lying block is refused, got {verdict:?}"
    );
    assert_ne!(
        verdict,
        Either::Left(BlockError::Invalid(InvalidBlock::IgnorableEquivocation))
    );
    let evidence = node
        .block_store
        .lie_of(&lying.sender)
        .expect("store")
        .expect("the refusing node keeps the evidence");
    assert_eq!(
        liar_proven_by(&evidence, &lying.shard_id, &lying.header.chain_id),
        Ok(lying.sender.clone())
    );

    let slashing = node.create_block_unsafe(&[]).await.expect("block");
    assert_eq!(lie_slashes(&slashing), vec![evidence.clone()]);
    admit(judge, &slashing).await;
    let bonds = judge
        .runtime_manager
        .compute_bonds(&slashing.body.state.post_state_hash)
        .await
        .expect("bonds");
    assert!(
        bonds
            .iter()
            .filter(|bond| bond.validator == lying.sender)
            .all(|bond| bond.stake == 0.into()),
        "the slash takes the offender's bond: {bonds:?}"
    );
    evidence
}

/// Four validators propose 24 rounds, so a committer's floor finalizes the
/// validator's later blocks. The committer then makes a new commitment to the
/// validator's first block: its own floor shows it had a later one. Every
/// node refuses the block; one keeps the proof, slashes the committer in its
/// next block, and another node accepts the slash. A proof changed in any part
/// it rests on proves nothing.
#[tokio::test]
async fn a_committer_whose_floor_finalized_a_later_block_is_slashed_for_committing_below_it() {
    use casper::rust::slashing_authorization::{liar_proven_by, SlashAuthError};
    use models::rust::casper::protocol::casper_message::{Contradiction, Statement};

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis, 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    for round in 0..24 {
        let block = nodes[round % 4]
            .create_block_unsafe(&[])
            .await
            .expect("block");
        for node in nodes.iter_mut() {
            admit(node, &block).await;
        }
    }
    let target = nodes[VALIDATOR]
        .validator_id_opt
        .as_ref()
        .expect("validator")
        .public_key
        .bytes
        .clone();
    let dag = nodes[1]
        .block_dag_storage
        .get_representation()
        .expect("dag");
    let first = dag.blocks_at(&target, 1).expect("blocks")[0].clone();
    let honest = nodes[1].create_block_unsafe(&[]).await.expect("block");
    let floor = &honest
        .body
        .state
        .floor
        .as_ref()
        .expect("a floor")
        .floor_hash;
    let second = dag.blocks_at(&target, 2).expect("blocks")[0].clone();
    assert!(
        dag.is_dag_ancestor(&second, floor).expect("ancestry"),
        "the committer's floor finalizes the validator's second block"
    );

    let lying = with_commitment(&nodes[1], &honest, &target, &first, 1).await;
    let (node, judge) = {
        let (left, right) = nodes.split_at_mut(3);
        (&mut left[2], &mut right[0])
    };
    let evidence = refused_and_slashed(node, judge, &lying).await;
    assert!(matches!(
        evidence.contradiction,
        Contradiction::Finalized(_)
    ));

    let (shard, chain) = (&lying.shard_id, &lying.header.chain_id);
    let refused =
        |evidence: &models::rust::casper::protocol::casper_message::LyingCommitmentEvidence| {
            matches!(
                liar_proven_by(evidence, shard, chain),
                Err(SlashAuthError::NotALie { .. })
            )
        };
    let mut broken_path = evidence.clone();
    if let Contradiction::Finalized(path) = &mut broken_path.contradiction {
        path.pop();
    }
    assert!(refused(&broken_path), "a floor path missing a step");
    let mut not_above = evidence.clone();
    not_above.above = evidence.named.clone();
    assert!(refused(&not_above), "no later block");
    let mut restated = evidence.clone();
    if let Some(previous) = restated.previous.as_mut() {
        previous.link.statements.extend(
            lying
                .body
                .statements
                .iter()
                .filter(|statement| matches!(statement, Statement::RecoveryCommitment { .. }))
                .cloned(),
        );
    }
    assert!(refused(&restated), "a previous block not as signed");

    let identity = nodes[1].validator_id_opt.clone().expect("validator");
    let previous_hash = lying
        .justifications
        .iter()
        .find(|justification| justification.validator == lying.sender)
        .expect("a previous block")
        .latest_block_hash
        .clone();
    let mut promising = nodes[1]
        .block_store
        .get(&previous_hash)
        .expect("store")
        .expect("the previous block");
    promising.body.statements.extend(
        lying
            .body
            .statements
            .iter()
            .filter(|statement| matches!(statement, Statement::RecoveryCommitment { .. }))
            .cloned(),
    );
    let promising = identity.sign_block(&promising);
    let mut restating = lying.clone();
    for justification in restating.justifications.iter_mut() {
        if justification.validator == lying.sender {
            justification.latest_block_hash = promising.block_hash.clone();
        }
    }
    let restating = identity.sign_block(&restating);
    let linked =
        |block: &BlockMessage| models::rust::casper::protocol::casper_message::LinkedBlock {
            block: casper::rust::util::proto_util::block_commitment(block),
            link: casper::rust::util::proto_util::evidence_link(block).expect("a linked block"),
        };
    let mut restated = evidence.clone();
    restated.block = linked(&restating);
    restated.previous = Some(linked(&promising));
    assert_eq!(
        liar_proven_by(&restated, shard, chain),
        Err(SlashAuthError::NotALie {
            reason: "the commitment is restated from the previous block, not made"
        }),
        "a commitment its previous block already made"
    );
}

/// The committer's previous block cites the validator's second block; its
/// next block makes a new commitment to the validator's first. The proof is
/// the committer's own citation, and the committer is slashed.
#[tokio::test]
async fn a_committer_whose_previous_block_cited_a_later_block_is_slashed_for_committing_below_it() {
    use models::rust::casper::protocol::casper_message::Contradiction;

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis, 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let mut validator_blocks = Vec::new();
    for _ in 0..2 {
        let block = nodes[VALIDATOR]
            .create_block_unsafe(&[])
            .await
            .expect("block");
        for node in nodes.iter_mut() {
            admit(node, &block).await;
        }
        validator_blocks.push(block);
    }
    let previous = nodes[1].create_block_unsafe(&[]).await.expect("block");
    for node in nodes.iter_mut() {
        admit(node, &previous).await;
    }
    let honest = nodes[1].create_block_unsafe(&[]).await.expect("block");
    let lying = with_commitment(
        &nodes[1],
        &honest,
        &validator_blocks[0].sender,
        &validator_blocks[0].block_hash,
        validator_blocks[0].seq_num,
    )
    .await;
    let (node, judge) = {
        let (left, right) = nodes.split_at_mut(3);
        (&mut left[2], &mut right[0])
    };
    let evidence = refused_and_slashed(node, judge, &lying).await;
    assert!(matches!(evidence.contradiction, Contradiction::Cited(_)));

    let mut elsewhere = evidence.clone();
    let other = nodes[2]
        .validator_id_opt
        .as_ref()
        .expect("validator")
        .public_key
        .bytes
        .clone();
    elsewhere.contradiction = Contradiction::Cited(
        casper::rust::util::proto_util::justification_entry(&previous, &other)
            .expect("the previous block justifies every validator"),
    );
    assert!(
        matches!(
            casper::rust::slashing_authorization::liar_proven_by(
                &elsewhere,
                &lying.shard_id,
                &lying.header.chain_id
            ),
            Err(casper::rust::slashing_authorization::SlashAuthError::NotALie { .. })
        ),
        "the previous block's entry for another validator shows nothing"
    );
}

/// The metric `name`'s value in `snapshotter`, counter or gauge, summed over
/// the labels `label` matches.
fn metric(
    snapshotter: &metrics_util::debugging::Snapshotter,
    name: &str,
    label: Option<(&str, &str)>,
) -> f64 {
    use metrics_util::debugging::DebugValue;
    snapshotter
        .snapshot()
        .into_vec()
        .into_iter()
        .filter(|(key, ..)| {
            key.key().name() == name
                && label.is_none_or(|(k, v)| {
                    key.key()
                        .labels()
                        .any(|label| label.key() == k && label.value() == v)
                })
        })
        .map(|(_, _, _, value)| match value {
            DebugValue::Counter(count) => count as f64,
            DebugValue::Gauge(gauge) => gauge.into_inner(),
            DebugValue::Histogram(_) => 0.0,
        })
        .sum()
}

/// While the validator recovers, its node reports how far: no committer, one
/// short of a quorum, then a quorum, when it signs its recovery. The recovery
/// metrics follow the same steps.
#[tokio::test]
async fn a_recovering_validator_reports_its_progress_and_counts_its_steps() {
    use casper::rust::casper::{Casper, MultiParentCasper};
    use casper::rust::metrics_constants::*;
    use casper::rust::recovery::{sign_intent, snapshot_progress};
    use metrics_util::debugging::DebuggingRecorder;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let recorder = DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    let _guard = metrics::set_default_local_recorder(&recorder);

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let stale = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let own = lost.sender.clone();
    let progress = |node: &TestNode| {
        let node_store = node.block_store.clone();
        let casper = node.casper.clone();
        let id = state.recovery_id.clone();
        let own = own.clone();
        async move {
            let snapshot = casper.get_snapshot().await.expect("snapshot");
            snapshot_progress(&snapshot, &own, &id, &node_store).expect("progress")
        }
    };
    let intent = sign_intent(
        &nodes[VALIDATOR]
            .validator_id_opt
            .clone()
            .expect("validator"),
        &state,
        &chain,
    );
    let new_record = directory.path().join("record-of-a-new-volume");

    let none = progress(&restored).await;
    assert_eq!((none.committers, none.quorum), (0, false));
    assert_eq!(
        propose(&restored, &new_record)
            .await
            .propose_result
            .not_ready_reason(),
        Some(NotReadyReason::Recovering)
    );
    assert_eq!(metric(&snapshotter, RECOVERY_RECOVERING_METRIC, None), 1.0);

    assert!(!nodes[1]
        .casper
        .note_recovery_intent(sign_intent(
            &nodes[VALIDATOR]
                .validator_id_opt
                .clone()
                .expect("validator"),
            &state,
            &vec![9; 32].into(),
        ))
        .expect("intent"));
    for (peer, expected_committers, quorum) in [(1, 1, false), (2, 2, true)] {
        assert!(nodes[peer]
            .casper
            .note_recovery_intent(intent.clone())
            .expect("intent"));
        let peer_record = directory.path().join(format!("peer-{peer}"));
        let committing = propose(&nodes[peer], &peer_record)
            .await
            .block_message_opt
            .expect("the peer proposes");
        for node in nodes.iter_mut().skip(1).chain([&mut restored]) {
            if !node.contains(&committing.block_hash) {
                admit(node, &committing).await;
            }
        }
        let now = progress(&restored).await;
        assert_eq!(
            (now.committers, now.quorum),
            (expected_committers, quorum),
            "after peer {peer}"
        );
        assert_eq!(now.committed_stake, (10 * expected_committers).into());
        assert_eq!(now.committee_stake, 30.into());
        if !quorum {
            assert_eq!(
                propose(&restored, &new_record)
                    .await
                    .propose_result
                    .not_ready_reason(),
                Some(NotReadyReason::Recovering)
            );
            // The nodes share one recorder: read the gauges right after the
            // recovering node's own attempt.
            assert_eq!(metric(&snapshotter, RECOVERY_RECOVERING_METRIC, None), 1.0);
            assert_eq!(
                metric(&snapshotter, RECOVERY_COMMITTED_STAKE_METRIC, None),
                10.0
            );
        }
    }
    let restating = propose(&nodes[1], &directory.path().join("peer-1"))
        .await
        .block_message_opt
        .expect("the first peer proposes again, restating its commitment");
    assert_eq!(commitments(&restating).len(), 1);
    for node in nodes.iter_mut().skip(2).chain([&mut restored]) {
        admit(node, &restating).await;
    }
    let recovery = propose(&restored, &new_record)
        .await
        .block_message_opt
        .expect("a quorum lets the validator recover");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
        admit(node, &stale).await;
    }
    propose(&restored, &new_record)
        .await
        .block_message_opt
        .expect("the recovered validator proposes");

    assert_eq!(
        metric(
            &snapshotter,
            RECOVERY_INTENTS_RECEIVED_METRIC,
            Some(("outcome", "kept"))
        ),
        2.0
    );
    assert_eq!(
        metric(
            &snapshotter,
            RECOVERY_INTENTS_RECEIVED_METRIC,
            Some(("outcome", "refused"))
        ),
        1.0
    );
    assert_eq!(
        metric(&snapshotter, RECOVERY_COMMITMENTS_MADE_METRIC, None),
        2.0
    );
    assert_eq!(metric(&snapshotter, RECOVERY_COMPLETED_METRIC, None), 1.0);
    assert_eq!(metric(&snapshotter, RECOVERY_RECOVERING_METRIC, None), 0.0);
    assert_eq!(
        metric(&snapshotter, RECOVERY_SEPARATED_LINES_METRIC, None),
        3.0,
        "the old block meets the recovery on each of three peers"
    );
}

/// On three equal validators, the shape #1062 was reported on, the restored
/// validator needs both of its peers: one commitment holds half the others'
/// stake, which is no quorum, and the second lets it recover above its lost
/// block.
#[tokio::test]
async fn a_validator_of_three_recovers_once_both_peers_commit() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, mut restored, lost) = restored_on_a_kept_genesis(&record, 3).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let intent = sign_intent(
        &nodes[VALIDATOR]
            .validator_id_opt
            .clone()
            .expect("validator"),
        &state,
        &chain,
    );
    let new_record = directory.path().join("record-of-a-new-volume");

    for peer in [1, 2] {
        assert!(nodes[peer]
            .casper
            .note_recovery_intent(intent.clone())
            .expect("intent"));
        let committing = nodes[peer].create_block_unsafe(&[]).await.expect("block");
        for node in nodes.iter_mut().skip(1).chain([&mut restored]) {
            admit(node, &committing).await;
        }
        if peer == 1 {
            assert_eq!(
                propose(&restored, &new_record)
                    .await
                    .propose_result
                    .not_ready_reason(),
                Some(NotReadyReason::Recovering),
                "one peer of two is no quorum"
            );
        }
    }
    let recovery = propose(&restored, &new_record)
        .await
        .block_message_opt
        .expect("both peers are a quorum");
    assert_eq!(recovery.seq_num, lost.seq_num + 1);
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
}

/// A peer's block answering a recovery intent is discarded, as the proposer
/// discards one its own validation finds the view has moved past: the peer
/// still holds the intent, and its next block commits. Once a block making
/// the commitment is stored, the intent is answered and the peer drops it.
#[tokio::test]
async fn an_intent_is_answered_by_a_stored_block_not_a_discarded_one() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, _restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let recovering = nodes[VALIDATOR]
        .validator_id_opt
        .clone()
        .expect("validator");
    let state = RecoveryState {
        recovery_id: vec![7; 32].into(),
        anchor_hash: chain.clone(),
    };
    assert!(nodes[1]
        .casper
        .note_recovery_intent(sign_intent(&recovering, &state, &chain))
        .expect("intent"));
    let expected = vec![(lost.sender.clone(), lost.block_hash.clone(), lost.seq_num)];

    let discarded = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(commitments(&discarded), expected);
    assert_eq!(
        nodes[1]
            .block_store
            .recovery_intents()
            .expect("intents")
            .len(),
        1,
        "a block not yet stored answers nothing"
    );

    let stored = propose(&nodes[1], &directory.path().join("peer-record"))
        .await
        .block_message_opt
        .expect("the peer proposes");
    assert_eq!(commitments(&stored), expected, "the next block commits");
    assert_eq!(
        nodes[1].block_store.recovery_intents().expect("intents"),
        vec![],
        "the stored block answered the intent"
    );
}

/// A node that holds its own validator's recovery intent commits nothing for
/// it: a commitment would hold its next block to an older one of its blocks.
#[tokio::test]
async fn a_validator_never_commits_to_its_own_recovery() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, _restored, _lost) = restored_after_losing_the_latest_block(&record).await;
    let chain = nodes[1].genesis.block_hash.clone();
    let own = nodes[1].validator_id_opt.clone().expect("validator");
    assert!(nodes[1]
        .casper
        .note_recovery_intent(sign_intent(
            &own,
            &RecoveryState {
                recovery_id: vec![7; 32].into(),
                anchor_hash: chain.clone(),
            },
            &chain,
        ))
        .expect("intent"));

    let block = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(commitments(&block), vec![]);
}
