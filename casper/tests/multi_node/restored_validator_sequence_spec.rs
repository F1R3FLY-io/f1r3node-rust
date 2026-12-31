use std::collections::HashMap;
use std::path::Path;

use casper::rust::blocks::proposer::propose_result::NotReadyReason;
use casper::rust::casper::MultiParentCasper;
use casper::rust::recovery::{sign_answer, sign_intent, StartCheck};
use casper::rust::signing_record::SigningRecord;
use casper::rust::validator_identity::ValidatorIdentity;
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ProcessedSystemDeploy, RecoveryIntent, RecoveryState, SlashEvidence,
    SystemDeployData,
};
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::token_amount::TokenAmount;

use super::restore_kit::{admit, equal_stakes, propose};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext, GenesisParameters};

const VALIDATOR: usize = 0;

fn equal(validators: usize) -> GenesisParameters {
    GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(validators))
}

/// A shard of `validators` nodes built from `parameters`, and `restored` more
/// nodes holding the first validator's key; every node makes empty blocks.
async fn shard(
    parameters: GenesisParameters,
    validators: usize,
    restored: usize,
) -> (GenesisContext, Vec<TestNode>, Vec<TestNode>) {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes =
        TestNode::create_network(genesis.clone(), validators, Some(0.0), None, None, None)
            .await
            .expect("network");
    let mut others = Vec::new();
    for _ in 0..restored {
        others.push(
            TestNode::create_network(genesis.clone(), 1, Some(0.0), None, None, None)
                .await
                .expect("restored node")
                .remove(0),
        );
    }
    for node in nodes.iter_mut().chain(others.iter_mut()) {
        node.allow_empty_blocks = true;
    }
    (genesis, nodes, others)
}

fn identity(node: &TestNode) -> ValidatorIdentity {
    node.validator_id_opt.clone().expect("validator")
}

async fn signed_by_validator(node: &TestNode, record: &Path) -> BlockMessage {
    propose(node, record)
        .await
        .block_message_opt
        .expect("the validator proposes")
}

/// A shard of `validators` built from `parameters` and `restored` nodes
/// restored with the validator's key and signing record. Every node receives
/// two rounds of blocks; the validator's next block, the one its restores
/// lost, reaches only its peers.
async fn restored_with(
    record: &Path,
    parameters: GenesisParameters,
    validators: usize,
    restored: usize,
) -> (GenesisContext, Vec<TestNode>, Vec<TestNode>, BlockMessage) {
    let (genesis, mut nodes, mut restored) = shard(parameters, validators, restored).await;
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
            for node in restored.iter_mut() {
                admit(node, &block).await;
            }
        }
    }
    let lost = signed_by_validator(&nodes[VALIDATOR], record).await;
    for node in nodes.iter_mut().skip(1) {
        admit(node, &lost).await;
    }
    (genesis, nodes, restored, lost)
}

/// [`restored_with`] on four equal validators and one restored node.
async fn restored_after_losing_the_latest_block(
    record: &Path,
) -> (Vec<TestNode>, TestNode, BlockMessage) {
    let (_, nodes, mut restored, lost) = restored_with(record, equal(4), 4, 1).await;
    (nodes, restored.remove(0), lost)
}

/// The validator's recovery `id` on the shard's chain, and its intent.
fn intent_for(nodes: &[TestNode], id: u8) -> (RecoveryState, RecoveryIntent) {
    let chain = nodes[VALIDATOR].genesis.block_hash.clone();
    let state = RecoveryState {
        recovery_id: vec![id; 32].into(),
        anchor_hash: chain.clone(),
    };
    let intent = sign_intent(&identity(&nodes[VALIDATOR]), &state, &chain);
    (state, intent)
}

/// `peer` keeps `intent` and commits in its next block, which every peer and
/// each of `also` admit.
async fn commit(
    nodes: &mut [TestNode],
    peer: usize,
    intent: &RecoveryIntent,
    also: &mut [&mut TestNode],
) -> BlockMessage {
    assert!(nodes[peer]
        .casper
        .note_recovery_intent(intent.clone())
        .expect("intent"));
    let committing = nodes[peer].create_block_unsafe(&[]).await.expect("block");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &committing).await;
    }
    for node in also.iter_mut() {
        admit(node, &committing).await;
    }
    committing
}

/// The evidence of each slash `block` issues.
fn slash_evidence(block: &BlockMessage) -> Vec<SlashEvidence> {
    block
        .body
        .system_deploys
        .iter()
        .filter_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::Slash { evidence, .. },
                ..
            } => Some(evidence.as_ref().clone()),
            _ => None,
        })
        .collect()
}

/// `node` starts with its signing record at `record`: its validator asks its
/// peers for the last block of its they hold before it signs.
fn start(node: &TestNode, record: &Path) {
    let recorded = SigningRecord::open(record, &identity(node).public_key.bytes)
        .expect("record")
        .last_signed_on(&node.genesis.block_hash)
        .is_some();
    *node.casper.start_check.lock() = Some(StartCheck::new(recorded));
}

fn question(node: &TestNode) -> RecoveryIntent {
    node.casper
        .recovery_intent()
        .expect("intent")
        .expect("a starting validator asks")
}

/// `peer` answers what `node` asks at its start.
fn answer(node: &TestNode, peer: &TestNode) {
    let answer = peer
        .casper
        .answer_start_check(&question(node))
        .expect("judged")
        .expect("a peer answers a bonded validator");
    node.casper.note_start_answer(answer).expect("noted");
}

async fn held(node: &TestNode, record: &Path) -> Option<NotReadyReason> {
    let outcome = propose(node, record).await;
    assert!(outcome.block_message_opt.is_none(), "it signs nothing");
    outcome.propose_result.not_ready_reason()
}

/// A validator's data is rolled back, missing its last block, and its signing
/// record is lost. It signs nothing until its peers have answered and it
/// holds the block they name; that block shows the record was lost, so it
/// recovers above it. A peer that hides the block changes nothing.
#[tokio::test]
async fn a_rolled_back_validator_without_its_record_recovers_above_the_block_its_peers_name() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, mut restored, lost) = restored_with(&record, equal(4), 4, 1).await;
    let mut rolled_back = restored.remove(0);
    let lost_record = directory.path().join("lost-record");
    let chain = rolled_back.genesis.block_hash.clone();
    let history = Some(NotReadyReason::HistoryIncomplete);

    start(&rolled_back, &lost_record);
    let hiding = sign_answer(&identity(&nodes[1]), &question(&rolled_back), None, &chain);
    rolled_back.casper.note_start_answer(hiding).expect("noted");
    assert_eq!(held(&rolled_back, &lost_record).await, history);
    answer(&rolled_back, &nodes[2]);
    assert_eq!(
        held(&rolled_back, &lost_record).await,
        history,
        "a quorum answered, but it does not hold the block one of them names"
    );
    admit(&mut rolled_back, &lost).await;
    assert_eq!(
        held(&rolled_back, &lost_record).await,
        Some(NotReadyReason::Recovering)
    );

    let state = rolled_back
        .block_store
        .get_recovery_state()
        .expect("store")
        .expect("a recovery");
    let intent = sign_intent(&identity(&nodes[VALIDATOR]), &state, &chain);
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut rolled_back]).await;
    }
    let recovery = propose(&rolled_back, &lost_record)
        .await
        .block_message_opt
        .expect("the recovery");
    assert_eq!(recovery.seq_num, lost.seq_num + 1);
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
}

/// A validator's data and its signing record are rolled back to one moment,
/// so they agree. Its peers name a later block, and it signs nothing.
#[tokio::test]
async fn a_validator_rolled_back_with_its_signing_record_signs_nothing() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, nodes, mut restored, lost) = restored_with(&record, equal(4), 4, 1).await;
    let mut rolled_back = restored.remove(0);
    let last_kept = latest_of(&rolled_back, &lost.sender).expect("its latest block");
    let last_kept = rolled_back
        .block_store
        .get(&last_kept)
        .expect("store")
        .expect("held");
    let old_record = directory.path().join("rolled-back-record");
    SigningRecord::open(&old_record, &lost.sender)
        .expect("record")
        .record(&last_kept)
        .expect("record");

    start(&rolled_back, &old_record);
    for peer in [1, 2] {
        answer(&rolled_back, &nodes[peer]);
    }
    assert_eq!(
        held(&rolled_back, &old_record).await,
        Some(NotReadyReason::HistoryIncomplete)
    );
    admit(&mut rolled_back, &lost).await;
    assert_eq!(
        held(&rolled_back, &old_record).await,
        Some(NotReadyReason::ForeignSigner)
    );
}

/// Every node of a shard restarts at once, when none, one or all of its
/// validators have signed. Each answers while it waits itself, and each signs
/// the sequence number after its last.
#[tokio::test]
async fn a_shard_whose_nodes_all_restart_signs_on_whoever_had_signed() {
    for signers in [vec![], vec![1], vec![0, 1, 2, 3]] {
        let directory = tempfile::tempdir().expect("temporary directory");
        let record = |index: usize| directory.path().join(format!("record-{index}"));
        let (genesis, mut nodes, _) = shard(equal(4), 4, 0).await;
        for &signer in &signers {
            let block = signed_by_validator(&nodes[signer], &record(signer)).await;
            for (index, node) in nodes.iter_mut().enumerate() {
                if index != signer {
                    admit(node, &block).await;
                }
            }
        }
        let mut restarted = Vec::new();
        for (index, node) in nodes.into_iter().enumerate() {
            let node = node.reopen(&genesis).await;
            start(&node, &record(index));
            restarted.push(node);
        }
        for node in &restarted {
            for peer in &restarted {
                answer(node, peer);
            }
        }
        for index in 0..restarted.len() {
            let block = signed_by_validator(&restarted[index], &record(index)).await;
            assert_eq!(
                block.seq_num,
                1 + i32::from(signers.contains(&index)),
                "validator {index} after {signers:?} signed"
            );
            for (other, node) in restarted.iter_mut().enumerate() {
                if other != index {
                    admit(node, &block).await;
                }
            }
        }
    }
}

/// Four running nodes. The first restarts with its data and record intact and
/// asks its peers over the network. Two of the requests are lost, so the one
/// answer holds no quorum with it. When another peer asks for tips, as a node
/// does when it starts running, it is asked again, and its answer lets the
/// validator sign. The quorum is that of the committee when it signs.
#[tokio::test]
async fn a_start_check_travels_between_nodes_and_asks_again_what_was_lost() {
    use casper::rust::casper::Casper;
    use casper::rust::engine::running::send_recovery_intent;
    use comm::rust::transport::transport_layer::TransportLayer;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, _) = shard(equal(4), 4, 0).await;
    let everyone = [0, 1, 2, 3];
    rounds(&mut nodes, &everyone, &everyone, &record).await;
    for node in &nodes {
        node.shutoff().expect("queue");
    }

    start(&nodes[0], &record);
    send_recovery_intent(
        nodes[0].tle.as_ref(),
        &nodes[0].connections_cell,
        &nodes[0].rp_conf,
        question(&nodes[0]),
    )
    .await
    .expect("sent");
    for lost in [2, 3] {
        nodes[lost].shutoff().expect("queue");
    }
    nodes[1].handle_receive().await.expect("asked");
    nodes[0].handle_receive().await.expect("answered");
    assert_eq!(
        held(&nodes[0], &record).await,
        Some(NotReadyReason::HistoryIncomplete),
        "one peer of three is no quorum with it"
    );

    nodes[2]
        .tle
        .send_fork_choice_tip_request(&nodes[2].connections_cell, &nodes[2].rp_conf)
        .await
        .expect("sent");
    nodes[0].handle_receive().await.expect("tip request");
    nodes[2].handle_receive().await.expect("asked");
    nodes[0].handle_receive().await.expect("answered");

    let own = identity(&nodes[0]).public_key.bytes;
    let check = nodes[0].casper.start_check.lock().clone().expect("open");
    let mut snapshot = nodes[0].casper.get_snapshot().await.expect("snapshot");
    assert!(check.quorum(&own, &snapshot).expect("weighed"));
    let bonds = &mut snapshot.on_chain_state.bonds_map;
    for left in [1, 2] {
        bonds.remove(&identity(&nodes[left]).public_key.bytes);
    }
    assert!(
        !check.quorum(&own, &snapshot).expect("weighed"),
        "answers of validators that left the committee count for nothing"
    );

    let next = signed_by_validator(&nodes[0], &record).await;
    assert_eq!(next.seq_num, 2);
}

/// A crash after the signing record took the recovery and before the pending
/// recovery was cleared leaves both. After the restart the validator proposes
/// on its recovered line: the record shows the recovery signed, so it is no
/// longer pending.
#[tokio::test]
async fn a_recovery_the_record_holds_is_not_pending_after_a_crash() {
    use models::rust::casper::protocol::casper_message::Statement;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (genesis, mut nodes, mut restored, lost) = restored_with(&record, equal(4), 4, 1).await;
    let mut restored = restored.remove(0);
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let new_record = directory.path().join("record-of-a-new-volume");
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut restored]).await;
    }
    let recovery = propose(&restored, &new_record)
        .await
        .block_message_opt
        .expect("the recovery");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("the pending recovery a crash leaves");

    let restored = restored.reopen(&genesis).await;
    let next = propose(&restored, &new_record)
        .await
        .block_message_opt
        .expect("the validator proposes on its recovered line");
    assert_eq!(next.seq_num, recovery.seq_num + 1);
    assert!(!next
        .body
        .statements
        .iter()
        .any(|statement| matches!(statement, Statement::Recovery { .. })));
    assert_eq!(
        restored.block_store.get_recovery_state().expect("store"),
        None
    );
    for node in nodes.iter_mut().skip(1) {
        admit(node, &next).await;
    }
}

/// The restored validator's node restarts while it recovers, one peer having
/// committed. It comes back still held, with the same recovery, and that
/// peer's commitment still counts: with one more after the restart, the two
/// hold a quorum and the validator recovers above its lost block.
#[tokio::test]
async fn a_validator_that_restarts_while_recovering_keeps_its_recovery() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (genesis, mut nodes, mut restored, lost) = restored_with(&record, equal(4), 4, 1).await;
    let mut restored = restored.remove(0);
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let new_record = directory.path().join("record-of-a-new-volume");

    commit(&mut nodes, 1, &intent, &mut [&mut restored]).await;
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

    commit(&mut nodes, 2, &intent, &mut [&mut restored]).await;
    let recovery = propose(&restored, &new_record)
        .await
        .block_message_opt
        .expect("the commitments from before and after the restart hold a quorum");
    assert_eq!(recovery.seq_num, lost.seq_num + 1);
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
}

/// A peer keeps a recovery intent only when it is signed for this chain by a
/// validator bonded at its last finalized block or in the latest block of
/// some validator: one just activated, whose stake finality may need, is
/// heard before any block bonding it is finalized.
#[tokio::test]
async fn a_peer_keeps_only_a_recovery_intent_its_bonded_validator_signed_for_this_chain() {
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::casper::protocol::casper_message::{Bond, Justification};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (nodes, _restored, _lost) = restored_after_losing_the_latest_block(&record).await;
    let peer = &nodes[1];
    let (state, intent) = intent_for(&nodes, 7);
    let chain = peer.genesis.block_hash.clone();
    let (stranger_key, _) = Secp256k1.new_key_pair();
    let stranger = ValidatorIdentity::new(&stranger_key);

    assert!(peer.casper.note_recovery_intent(intent).expect("intent"));
    assert!(
        !peer
            .casper
            .note_recovery_intent(sign_intent(&stranger, &state, &chain))
            .expect("intent"),
        "a validator not bonded is ignored"
    );

    let activating = identity(&nodes[2]);
    let previous = latest_of(peer, &activating.public_key.bytes).expect("a latest block");
    let parent = peer
        .block_store
        .get(&previous)
        .expect("store")
        .expect("the latest block");
    let mut latest = models::rust::block_implicits::get_random_block_default();
    latest.header.parents_hash_list = vec![parent.block_hash.clone()];
    latest.header.chain_id = chain.clone();
    latest.shard_id = peer.genesis.shard_id.clone();
    latest.body.state.block_number = parent.body.state.block_number + 1;
    latest.body.state.bonds = peer.genesis.body.state.bonds.clone();
    latest.body.state.bonds.push(Bond {
        validator: stranger.public_key.bytes.clone(),
        stake: 10u64.into(),
    });
    latest.justifications = vec![Justification {
        validator: activating.public_key.bytes.clone(),
        latest_block_hash: previous,
    }];
    latest.seq_num = parent.seq_num + 1;
    let latest = activating.sign_block(&latest);
    peer.block_store.put_block_message(&latest).expect("store");
    peer.block_dag_storage
        .insert(
            &latest,
            block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
        )
        .expect("insert");
    assert!(
        peer.casper
            .note_recovery_intent(sign_intent(&stranger, &state, &chain))
            .expect("intent"),
        "a validator bonded in the latest block of another is heard"
    );
    assert!(
        !peer
            .casper
            .note_recovery_intent(sign_intent(
                &identity(&nodes[VALIDATOR]),
                &state,
                &vec![9; 32].into()
            ))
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
            Statement::CommitteeHandoff { .. }
            | Statement::Recovery { .. }
            | Statement::Vote { .. } => None,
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
    use models::rust::casper::protocol::casper_message::Justification;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, _restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let target = lost.sender.clone();
    let peer_identity = identity(&nodes[1]);
    let (_, intent) = intent_for(&nodes, 7);

    let committing = commit(&mut nodes, 1, &intent, &mut []).await;
    assert_eq!(
        commitments(&committing),
        vec![(target.clone(), lost.block_hash.clone(), lost.seq_num)],
        "the peer commits to the last block of the validator it holds"
    );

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

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut settled, lost) = restored_after_losing_the_latest_block(&record).await;
    let peer_identity = identity(&nodes[1]);
    let (_, intent) = intent_for(&nodes, 7);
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

/// Three equal validators, one restored without its latest block or its
/// signing record. One peer's commitment holds half the others' stake, no
/// quorum, so the validator waits; once both peers have committed to the
/// last block of it they hold, it signs its recovery above that block: the
/// sequence number after it, never one it used. Every peer accepts it, and
/// the committers stop restating their promise and cite the recovery.
#[tokio::test]
async fn a_validator_restored_without_its_record_recovers_above_its_lost_block() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, mut restored, lost) = restored_with(&record, equal(3), 3, 1).await;
    let mut restored = restored.remove(0);
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let lost_record = directory.path().join("record-of-a-new-volume");

    commit(&mut nodes, 1, &intent, &mut [&mut restored]).await;
    assert_eq!(
        propose(&restored, &lost_record)
            .await
            .propose_result
            .not_ready_reason(),
        Some(NotReadyReason::Recovering),
        "one peer of two is no quorum"
    );
    commit(&mut nodes, 2, &intent, &mut [&mut restored]).await;

    let recovery = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("the restored validator signs its recovery once both peers committed");
    assert_eq!(recovery.seq_num, lost.seq_num + 1);
    assert_eq!(recovery_of(&recovery), Some(lost.block_hash.clone()));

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
    let (state, intent) = intent_for(nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(restored, lost).await;
    for &peer in committers {
        commit(nodes, peer, &intent, &mut [&mut *restored]).await;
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

fn recovery_records(
    node: &TestNode,
) -> block_storage::rust::dag::recovery_records::RecoveryRecords {
    node.block_dag_storage
        .get_representation()
        .expect("dag")
        .recovery_records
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
    let misdirected = identity(&nodes[VALIDATOR]).sign_block(&misdirected);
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
    use casper::rust::block_status::{BlockError, InvalidBlock};
    use casper::rust::util::proto_util::commitment_hash;

    let (_, mut nodes, mut second) = shard(equal(4), 4, 1).await;
    let second = &mut second[0];
    let a1 = nodes[0].create_block_unsafe(&[]).await.expect("a1");
    admit(&mut nodes[0], &a1).await;
    let a2 = nodes[0].create_block_unsafe(&[]).await.expect("a2");
    let b1 = second.create_block_unsafe(&[]).await.expect("b1");
    admit(second, &b1).await;
    let b2 = second.create_block_unsafe(&[]).await.expect("b2");
    for peer in [1, 2] {
        for block in [&a1, &a2] {
            admit(&mut nodes[peer], block).await;
        }
        for block in [&b1, &b2] {
            assert_eq!(
                nodes[peer].add_block(block.clone()).await.expect("process"),
                Either::Left(BlockError::Invalid(InvalidBlock::IgnorableEquivocation))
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
    let cited: Vec<[Bytes; 2]> = slash_evidence(&slashing)
        .iter()
        .filter_map(|evidence| match evidence {
            SlashEvidence::Equivocation(evidence) => Some([
                commitment_hash(&evidence.first),
                commitment_hash(&evidence.second),
            ]),
            SlashEvidence::LyingCommitment(_) | SlashEvidence::DishonestVote(_) => None,
        })
        .collect();
    let mut parting = [a1.block_hash.clone(), b1.block_hash.clone()];
    parting.sort();
    assert_eq!(cited, vec![parting]);
    admit(&mut nodes[2], &slashing).await;
}

/// Block-store GC can prune the blocks where an equivocating validator's
/// chains part before a node slashes it. That node issues no slash of it and
/// still proposes; a node that holds the blocks slashes it.
#[tokio::test]
async fn a_node_that_no_longer_holds_an_equivocations_blocks_still_proposes() {
    let (_, mut nodes, mut twin) = shard(equal(4), 4, 1).await;
    let a1 = nodes[0].create_block_unsafe(&[]).await.expect("a1");
    let b1 = twin[0].create_block_unsafe(&[]).await.expect("b1");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &a1).await;
        let _ = node.add_block(b1.clone()).await;
    }

    let holding = nodes[2].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(
        slash_evidence(&holding).len(),
        1,
        "a node holding the blocks slashes"
    );
    assert!(nodes[1].block_store.remove_if_matches(&a1).expect("remove"));
    let pruned = nodes[1]
        .create_block_unsafe(&[])
        .await
        .expect("a node without the blocks still proposes");
    assert_eq!(slash_evidence(&pruned), vec![]);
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
    let twin = identity(&nodes[VALIDATOR]).sign_block(&twin);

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
    let returning = identity(&nodes[3]).sign_block(&returning);
    assert_eq!(
        nodes[1].add_block(returning).await.expect("process"),
        Either::Left(BlockError::Invalid(InvalidBlock::JustificationRegression))
    );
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
/// A node restored above the validator's second block judges that block
/// alike, once it has fetched the blocks the judgment walks.
#[tokio::test]
async fn a_new_commitment_below_a_block_its_floor_finalizes_is_invalid() {
    use casper::rust::blocks::proposer::block_creator;
    use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
    use casper::rust::blocks::proposer::proposer::DeploySelection;
    use casper::rust::casper::Casper;
    use casper::rust::committee_handoff::FloorCommittees;
    use casper::rust::recovery::commitments_fault;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rust::casper::protocol::casper_message::{Justification, Statement};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let mut keys = crate::util::genesis_builder::DEFAULT_VALIDATOR_KEY_PAIRS.to_vec();
    keys.push(Secp256k1.new_key_pair());
    let bonds: HashMap<PublicKey, TokenAmount> = keys
        .iter()
        .map(|(_, public)| (public.clone(), 10u64.into()))
        .collect();
    let (_, mut nodes, mut extra) =
        shard(GenesisBuilder::build_genesis_parameters(keys, &bonds), 5, 1).await;
    let everyone = [0, 1, 2, 3, 4];
    rounds(
        &mut nodes,
        &[0, 1, 2, 3, 4, 0, 1, 2, 3, 4],
        &everyone,
        &record,
    )
    .await;
    let v: Bytes = identity(&nodes[VALIDATOR]).public_key.bytes.clone();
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

    let (state, intent) = intent_for(&nodes, 7);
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
    let epoch_length = snapshot.on_chain_state.chain.epoch_length;
    let block = match block_creator::create(
        &snapshot,
        &validator,
        None,
        nodes[4].deploy_storage.clone(),
        nodes[4].rejected_deploy_buffer.clone(),
        &nodes[4].runtime_manager.clone(),
        &mut nodes[4].block_store.clone(),
        DeploySelection::StandardAllowEmpty,
        casper::rust::economics::bucket_view::LeakyBucketProposal::abstaining().fixed(),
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
        commitments_fault(&block, &block.header.chain_id, &dag, epoch_length).expect("judged"),
        None
    );
    let refused =
        commitments_fault(&lie, &lie.header.chain_id, &dag, epoch_length).expect("judged");
    assert!(
        matches!(
            refused,
            Some(casper::rust::recovery::RecoveryFault::NamesBelowFinalized { .. })
        ),
        "{refused:?}"
    );

    let mut window = extra.pop().expect("restored node");
    let anchor = nodes[1]
        .block_store
        .get(&dag.last_finalized_block())
        .expect("store")
        .expect("anchor");
    let from = dag.lookup_unsafe(&second).expect("held").block_number + 1;
    land_window(&mut window, &nodes[1], &anchor, from);
    let mut fetched = Vec::new();
    let restored_verdict = loop {
        let window_dag = window.block_dag_storage.get_representation().expect("dag");
        match commitments_fault(&lie, &lie.header.chain_id, &window_dag, epoch_length) {
            Err(casper::rust::errors::CasperError::BlockNotHeld(hash, _)) => {
                assert!(
                    fetched.len() < 8,
                    "judging kept asking for blocks: {fetched:?}"
                );
                admit_settled_from(&mut window, &nodes[1], &hash);
                fetched.push(hash);
            }
            other => break other.expect("judged"),
        }
    };
    assert_eq!(restored_verdict, refused, "as the full node");
    assert_eq!(
        fetched,
        vec![second],
        "the restored node fetches the block the commitment names, below its window"
    );
}

/// A committer that promised before the validator's later block reached it
/// restates its promise after that block is finalized: honest, and valid.
#[tokio::test]
async fn a_committer_restating_its_promise_after_a_later_block_is_finalized_stays_valid() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, _) = shard(equal(4), 4, 0).await;
    let everyone = [0, 1, 2, 3];
    rounds(&mut nodes, &[0, 1, 2, 3, 0, 1, 2, 3], &everyone, &record).await;
    let (_, intent) = intent_for(&nodes, 7);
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
    identity: &ValidatorIdentity,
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
) -> Option<casper::rust::recovery::RecoveryFault> {
    judge_recovery_against(
        nodes,
        held,
        own_previous,
        committed,
        recovered_to,
        held.genesis.body.state.bonds.clone(),
    )
}

/// [`judge_recovery`] of a recovery whose bonds are `bonds`.
fn judge_recovery_against(
    nodes: &[TestNode],
    held: &TestNode,
    own_previous: Option<&BlockMessage>,
    committed: [Option<&BlockMessage>; 3],
    recovered_to: Bytes,
    bonds: Vec<models::rust::casper::protocol::casper_message::Bond>,
) -> Option<casper::rust::recovery::RecoveryFault> {
    use casper::rust::committee_handoff::Genesis;
    use casper::rust::recovery::recovery_fault;
    use casper::rust::safety::clique_oracle::FtThreshold;
    use models::rust::casper::protocol::casper_message::Statement;

    let recovering = identity(&nodes[VALIDATOR]);
    let parent = own_previous.unwrap_or(&held.genesis);
    let justifications = committed_justifications(nodes, held, own_previous, committed);
    let mut recovery = models::rust::block_implicits::get_random_block_default();
    recovery.header.chain_id = held.genesis.block_hash.clone();
    recovery.header.parents_hash_list = vec![parent.block_hash.clone()];
    recovery.body.state.block_number = parent.body.state.block_number + 2;
    recovery.body.state.bonds = bonds;
    recovery.justifications = justifications;
    recovery.body.statements = vec![Statement::Recovery {
        recovery_id: vec![7; 32].into(),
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

/// The justifications of a recovery of the validator whose own previous block
/// is `own_previous`: each of the three peers cites a settled block of its own
/// committing to the block `committed` names for it.
fn committed_justifications(
    nodes: &[TestNode],
    held: &TestNode,
    own_previous: Option<&BlockMessage>,
    committed: [Option<&BlockMessage>; 3],
) -> Vec<models::rust::casper::protocol::casper_message::Justification> {
    use models::rust::casper::protocol::casper_message::{Justification, Statement};

    let target: Bytes = identity(&nodes[VALIDATOR]).public_key.bytes.clone();
    let recovery_id: Bytes = vec![7; 32].into();
    let parent = own_previous.unwrap_or(&held.genesis);
    let mut justifications = Vec::new();
    for (peer, latest) in committed.into_iter().enumerate() {
        let commitment = Statement::RecoveryCommitment {
            target: target.clone(),
            recovery_id: recovery_id.clone(),
            latest_hash: latest.map_or_else(Bytes::new, |b| b.block_hash.clone()),
            latest_seq: latest.map_or(0, |b| b.seq_num),
            since_epoch: 0,
        };
        let block = settled_block_of(
            held,
            &identity(&nodes[peer + 1]),
            parent,
            Vec::new(),
            vec![commitment],
            1,
        );
        justifications.push(Justification {
            validator: block.sender.clone(),
            latest_block_hash: block.block_hash.clone(),
        });
    }
    if let Some(previous) = own_previous {
        justifications.push(Justification {
            validator: target,
            latest_block_hash: previous.block_hash.clone(),
        });
    }
    justifications.sort_by(|a, b| a.validator.cmp(&b.validator));
    justifications
}

/// A peer that has left the committee a recovery is weighed against adds no
/// stake to it, so the members alone hold its quorum; the block that peer
/// committed to still bounds the block the recovery continues above. The
/// recovering validator forms the recovery as validation judges it.
#[tokio::test]
async fn a_committer_outside_the_committee_adds_no_stake_but_bounds_the_recovery() {
    use casper::rust::committee_handoff::Genesis;
    use casper::rust::recovery::recovery_statement;
    use casper::rust::safety::clique_oracle::FtThreshold;
    use models::rust::casper::protocol::casper_message::Statement;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (nodes, mut held, lost) = restored_after_losing_the_latest_block(&record).await;
    admit(&mut held, &lost).await;
    let departed = identity(&nodes[3]).public_key.bytes.clone();
    let committee: Vec<_> = held
        .genesis
        .body
        .state
        .bonds
        .iter()
        .filter(|bond| bond.validator != departed)
        .cloned()
        .collect();
    let earlier = held
        .block_store
        .get(
            &held
                .block_dag_storage
                .get_representation()
                .expect("dag")
                .blocks_at(&lost.sender, lost.seq_num - 1)
                .expect("blocks at the sequence number before")[0],
        )
        .expect("block store")
        .expect("the validator's block before the lost one");
    let formed = |committed: [Option<&BlockMessage>; 3], own_previous: &BlockMessage| {
        let justifications = committed_justifications(&nodes, &held, Some(own_previous), committed);
        let dag = held.block_dag_storage.get_representation().expect("dag");
        match recovery_statement(
            &lost.sender,
            &vec![7; 32].into(),
            &justifications,
            0,
            &committee,
            &dag,
            &held.block_store,
            &Genesis::of(&held.genesis),
            FtThreshold::from_ppm(100_000),
        )
        .expect("formed")
        {
            Some(Statement::Recovery { recovered_to, .. }) => Some(recovered_to),
            _ => None,
        }
    };

    assert_eq!(
        judge_recovery_against(
            &nodes,
            &held,
            Some(&lost),
            [Some(&lost); 3],
            lost.block_hash.clone(),
            committee.clone()
        ),
        None,
        "the two members that committed hold the quorum without the departed one"
    );
    assert_eq!(
        formed([Some(&lost); 3], &lost),
        Some(lost.block_hash.clone()),
        "the validator forms the recovery the members' quorum admits"
    );

    let departed_names_the_highest = [Some(&earlier), Some(&earlier), Some(&lost)];
    assert_eq!(
        judge_recovery_against(
            &nodes,
            &held,
            Some(&earlier),
            departed_names_the_highest,
            earlier.block_hash.clone(),
            committee.clone()
        ),
        Some(
            casper::rust::recovery::RecoveryFault::NotAboveHighestCommitted {
                recovered_to: earlier.block_hash.clone(),
                highest: lost.block_hash.clone(),
            }
        ),
        "the departed committer's block bounds the recovery"
    );
    assert_eq!(
        judge_recovery_against(
            &nodes,
            &held,
            Some(&lost),
            departed_names_the_highest,
            lost.block_hash.clone(),
            committee.clone()
        ),
        None
    );
    assert_eq!(
        formed(departed_names_the_highest, &lost),
        Some(lost.block_hash.clone()),
        "the validator recovers above the departed committer's block"
    );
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
    let mut twin = lost.clone();
    twin.extra_bytes = Bytes::from_static(b"the other block at this sequence number");
    let twin = identity(&nodes[VALIDATOR]).sign_block(&twin);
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
    let refused = judge_recovery(
        &nodes,
        &held,
        Some(&lost),
        [Some(&lost), Some(&lost), Some(&twin)],
        lost.block_hash.clone(),
    )
    .await;
    assert!(
        matches!(
            &refused,
            Some(casper::rust::recovery::RecoveryFault::TwoBlocksAtOneSequence { seq, .. })
                if *seq == lost.seq_num
        ),
        "{refused:?}"
    );
}

/// Commitments made in epoch 0 count toward a recovery in epochs 0 and 1 and
/// toward none after: a committer whose commitment lapsed may cite, and help
/// finalize, the validator's blocks above the one it committed to.
#[tokio::test]
async fn a_lapsed_commitment_counts_toward_no_recovery() {
    use casper::rust::committee_handoff::{FloorCommittees, Genesis};
    use casper::rust::recovery::{recovery_fault, RecoveryFault};
    use casper::rust::safety::clique_oracle::FtThreshold;
    use models::rust::casper::protocol::casper_message::Statement;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (nodes, mut held, lost) = restored_after_losing_the_latest_block(&record).await;
    admit(&mut held, &lost).await;

    let recovering = identity(&nodes[VALIDATOR]);
    let justifications = committed_justifications(&nodes, &held, None, [None, None, None]);
    let mut recovery = models::rust::block_implicits::get_random_block_default();
    recovery.header.chain_id = held.genesis.block_hash.clone();
    recovery.header.parents_hash_list = vec![held.genesis.block_hash.clone()];
    recovery.body.state.block_number = held.genesis.body.state.block_number + 2;
    recovery.body.state.bonds = held.genesis.body.state.bonds.clone();
    recovery.justifications = justifications;
    recovery.body.statements = vec![Statement::Recovery {
        recovery_id: vec![7; 32].into(),
        recovered_to: Bytes::new(),
        unheard: Vec::new(),
    }];
    let recovery = recovering.sign_block(&recovery);
    let dag = held.block_dag_storage.get_representation().expect("dag");
    let judge = |epoch_length: i32| {
        recovery_fault(
            &recovery,
            &dag,
            &held.block_store,
            &Genesis::of(&held.genesis),
            FtThreshold::from_ppm(100_000),
            epoch_length,
        )
        .expect("judged")
    };

    for (epoch_length, expected) in [
        (1000, None),
        (2, None),
        (
            1,
            Some(RecoveryFault::NoQuorum {
                members_committed: 0,
            }),
        ),
    ] {
        let epoch = FloorCommittees::epoch_of(recovery.body.state.block_number, epoch_length)
            .expect("epoch");
        assert_eq!(
            judge(epoch_length),
            expected,
            "commitments made in epoch 0, recovery in epoch {epoch}"
        );
    }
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
        Some(
            casper::rust::recovery::RecoveryFault::NotAboveHighestCommitted {
                recovered_to: lost.block_hash.clone(),
                highest: Bytes::new(),
            }
        )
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
    let (_, nodes, _) = shard(equal(4), 1, 0).await;
    let node = &nodes[0];
    let identity = identity(node);
    let mut other_chain = models::rust::block_implicits::get_random_block_default();
    other_chain.seq_num = 7;
    other_chain.header.chain_id = Bytes::from_static(b"another chain");
    let other_chain = identity.sign_block(&other_chain);
    SigningRecord::open(&record, &identity.public_key.bytes)
        .expect("signing record")
        .record(&other_chain)
        .expect("record");

    let block = signed_by_validator(node, &record).await;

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
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let mut parameters = equal(4);
    parameters.2.proof_of_stake.epoch_length = 4;
    let (_, mut nodes, mut restored, lost) = restored_with(&record, parameters, 4, 2).await;
    let mut second = restored.pop().expect("the second restore");
    let mut first = restored.pop().expect("the first restore");
    admit(&mut first, &lost).await;
    admit(&mut second, &lost).await;

    let (state, intent) = intent_for(&nodes, 7);
    first.block_store.put_recovery_state(&state).expect("state");
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut first, &mut second]).await;
    }
    let first_recovery = propose(&first, &directory.path().join("record-one"))
        .await
        .block_message_opt
        .expect("the first recovery");
    admit(&mut nodes[3], &first_recovery).await;

    let (state, intent) = intent_for(&nodes, 8);
    second
        .block_store
        .put_recovery_state(&state)
        .expect("state");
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
    assert_eq!(
        slash_evidence(&next),
        vec![],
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
    use casper::rust::slashing_authorization::{liar_proven_by, SlashAuthError};
    use casper::rust::util::proto_util;
    use models::rust::casper::protocol::casper_message::{
        Contradiction, LinkedBlock, LyingCommitmentEvidence,
    };

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let mut parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(skewed_stakes), Some(4));
    parameters.2.proof_of_stake.epoch_length = 4;
    let (_, mut nodes, mut restored, lost) = restored_with(&record, parameters, 4, 2).await;
    let mut second = restored.pop().expect("the second restore");
    let mut first = restored.pop().expect("the first restore");
    admit(&mut first, &lost).await;
    admit(&mut second, &lost).await;
    let mut stale = Vec::new();
    for _ in 0..3 {
        stale.push(signed_by_validator(&nodes[VALIDATOR], &record).await);
    }
    for x in &stale {
        admit(&mut nodes[3], x).await;
    }
    let merging = nodes[3].create_block_unsafe(&[]).await.expect("block");
    admit(&mut nodes[3], &merging).await;

    let (state, intent) = intent_for(&nodes, 7);
    first.block_store.put_recovery_state(&state).expect("state");
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut first, &mut second]).await;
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

    let (state, intent) = intent_for(&nodes, 8);
    second
        .block_store
        .put_recovery_state(&state)
        .expect("state");
    let mut honest = None;
    for peer in [1, 2] {
        let committing = commit(&mut nodes, peer, &intent, &mut [&mut second]).await;
        assert_eq!(
            commitments(&committing),
            vec![(
                lost.sender.clone(),
                recovery.block_hash.clone(),
                recovery.seq_num
            )],
            "the peer commits to the recovery, its latest block of the validator"
        );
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
        .chain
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
    identity(node).sign_block(&forged)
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
    let evidence = recovery_records(node)
        .lie_of(&lying.sender)
        .expect("store")
        .expect("the refusing node keeps the evidence");
    assert_eq!(
        liar_proven_by(&evidence, &lying.shard_id, &lying.header.chain_id),
        Ok(lying.sender.clone())
    );

    let slashing = node.create_block_unsafe(&[]).await.expect("block");
    assert_eq!(slash_evidence(&slashing), vec![
        SlashEvidence::LyingCommitment(Box::new(evidence.clone()))
    ]);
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

    let (_, mut nodes, _) = shard(equal(4), 4, 0).await;
    for round in 0..24 {
        let block = nodes[round % 4]
            .create_block_unsafe(&[])
            .await
            .expect("block");
        for node in nodes.iter_mut() {
            admit(node, &block).await;
        }
    }
    let target = identity(&nodes[VALIDATOR]).public_key.bytes.clone();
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

    let identity = identity(&nodes[1]);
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

    let mut of_another_chain = lying.clone();
    of_another_chain.header.chain_id = Bytes::from_static(&[9; 32]);
    let mut of_another_shard = lying.clone();
    of_another_shard.shard_id = "another".to_string();
    for foreign in [of_another_chain, of_another_shard] {
        let foreign = identity.sign_block(&foreign);
        let verdict = nodes[2].add_block(foreign).await.expect("process");
        assert!(matches!(verdict, Either::Left(_)), "refused: {verdict:?}");
        assert_eq!(
            recovery_records(&nodes[2])
                .lie_of(&lying.sender)
                .expect("store")
                .as_ref(),
            Some(&evidence),
            "a block of another chain or shard leaves the evidence that slashes its sender"
        );
    }
}

/// The committer's previous block cites the validator's second block; its
/// next block makes a new commitment to the validator's first. The proof is
/// the committer's own citation, and the committer is slashed.
#[tokio::test]
async fn a_committer_whose_previous_block_cited_a_later_block_is_slashed_for_committing_below_it() {
    use casper::rust::slashing_authorization::{liar_proven_by, SlashAuthError};
    use models::rust::casper::protocol::casper_message::Contradiction;

    let (_, mut nodes, _) = shard(equal(4), 4, 0).await;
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
    let other = identity(&nodes[2]).public_key.bytes.clone();
    elsewhere.contradiction = Contradiction::Cited(
        casper::rust::util::proto_util::justification_entry(&previous, &other)
            .expect("the previous block justifies every validator"),
    );
    assert!(
        matches!(
            liar_proven_by(&elsewhere, &lying.shard_id, &lying.header.chain_id),
            Err(SlashAuthError::NotALie { .. })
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
    use casper::rust::casper::Casper;
    use casper::rust::metrics_constants::*;
    use casper::rust::recovery::snapshot_progress;
    use metrics_util::debugging::DebuggingRecorder;

    let recorder = DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    let _guard = metrics::set_default_local_recorder(&recorder);

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let stale = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let own = lost.sender.clone();
    let progress = |node: &TestNode| {
        let node_store = node.block_store.clone();
        let runtime_manager = node.runtime_manager.clone();
        let casper = node.casper.clone();
        let id = state.recovery_id.clone();
        let own = own.clone();
        async move {
            let snapshot = casper.get_snapshot().await.expect("snapshot");
            snapshot_progress(&snapshot, &own, &id, &node_store, &runtime_manager)
                .await
                .expect("progress")
        }
    };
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
            &identity(&nodes[VALIDATOR]),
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

/// A peer's block answering a recovery intent is discarded, as the proposer
/// discards one its own validation finds the view has moved past: the peer
/// still holds the intent, and its next block commits. Once a block making
/// the commitment is stored, the intent is answered and the peer drops it.
#[tokio::test]
async fn an_intent_is_answered_by_a_stored_block_not_a_discarded_one() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, _restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let (_, intent) = intent_for(&nodes, 7);
    assert!(nodes[1]
        .casper
        .note_recovery_intent(intent)
        .expect("intent"));
    let expected = vec![(lost.sender.clone(), lost.block_hash.clone(), lost.seq_num)];

    let discarded = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(commitments(&discarded), expected);
    assert_eq!(
        recovery_records(&nodes[1])
            .intents()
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
        recovery_records(&nodes[1]).intents().expect("intents"),
        vec![],
        "the stored block answered the intent"
    );
}

/// A node that holds its own validator's recovery intent commits nothing for
/// it: a commitment would hold its next block to an older one of its blocks.
#[tokio::test]
async fn a_validator_never_commits_to_its_own_recovery() {
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, _restored, _lost) = restored_after_losing_the_latest_block(&record).await;
    let chain = nodes[1].genesis.block_hash.clone();
    assert!(nodes[1]
        .casper
        .note_recovery_intent(sign_intent(
            &identity(&nodes[1]),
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

/// The block `missing` that judging asked for, if `verdict` asks for one.
fn asked_for(
    verdict: &casper::rust::ValidBlockProcessing,
) -> Option<models::rust::block_hash::BlockHash> {
    use casper::rust::block_status::BlockError;
    use casper::rust::errors::CasperError;

    match verdict {
        Either::Left(BlockError::Undecidable(hash, _)) => Some(hash.clone()),
        Either::Left(BlockError::BlockException(CasperError::BlockNotHeld(hash, _))) => {
            Some(hash.clone())
        }
        _ => None,
    }
}

/// Gives `node` the block `hash` from `source` as settled history, as block
/// ingest admits a block below a restored node's anchor.
fn admit_settled_from(
    node: &mut TestNode,
    source: &TestNode,
    hash: &models::rust::block_hash::BlockHash,
) {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;

    let block = source
        .block_store
        .get(hash)
        .expect("store")
        .expect("the full node holds every block judging asks for");
    node.block_store.put_block_message(&block).expect("store");
    node.block_dag_storage
        .insert(&block, InsertMode::SettledHistory)
        .expect("settled history");
}

/// Lands on `node`, as a restore does, the blocks `source` holds from height
/// `from` up, approved at `anchor`: their bodies, the chain, and the floors
/// they commit.
fn land_window(node: &mut TestNode, source: &TestNode, anchor: &BlockMessage, from: i64) {
    use std::collections::{BTreeMap, HashSet};

    use casper::rust::engine::initializing::{cache_committed_floors, land_restored_chain};
    use comm::rust::rp::chain_id::ChainIdCell;
    use models::rust::block_hash::BlockHash;

    let full = source.block_dag_storage.get_representation().expect("dag");
    let height_map: BTreeMap<i64, HashSet<BlockHash>> = full
        .topo_sort(from, None)
        .expect("topological sort")
        .into_iter()
        .enumerate()
        .map(|(offset, hashes)| (from + offset as i64, hashes.into_iter().collect()))
        .collect();
    for hash in height_map.values().flatten() {
        let block = source.block_store.get(hash).expect("store").expect("held");
        node.block_store.put_block_message(&block).expect("store");
    }
    let genesis = node.genesis.block_hash.clone();
    land_restored_chain(
        &node.block_dag_storage,
        &node.block_store,
        &genesis,
        &ChainIdCell::known(genesis.clone()),
        anchor,
        from,
        &height_map,
    )
    .expect("the window lands");
    cache_committed_floors(
        &node.block_dag_storage.get_representation().expect("dag"),
        &node.block_store,
        height_map.values().flatten().cloned(),
    )
    .expect("committed floors");
}

/// `node`'s verdict on `block` once it holds every block judging it asks
/// for, each fetched from `source`, and the blocks it asked for in order.
async fn judged_after_fetching(
    node: &mut TestNode,
    source: &TestNode,
    block: &BlockMessage,
) -> (
    casper::rust::ValidBlockProcessing,
    Vec<models::rust::block_hash::BlockHash>,
) {
    use casper::rust::block_status::BlockError;
    use casper::rust::casper::Casper;
    use casper::rust::util::proto_util;

    // Block ingest holds a block until its dependencies are held, then
    // validates it; validation asks for any other block it walks.
    let mut fetched = Vec::new();
    for hash in proto_util::dependencies_hashes_of(block) {
        if !node.contains(&hash) {
            admit_settled_from(node, source, &hash);
            fetched.push(hash);
        }
    }
    for _ in 0..16 {
        let verdict = match node
            .casper
            .validate(block)
            .await
            .expect("validation")
            .verdict
        {
            Ok(status) => status,
            Err(error) if error.is_availability() => {
                Either::Left(BlockError::from_validation_error(error))
            }
            Err(error) => panic!("validation failed without a verdict: {error}"),
        };
        let Some(hash) = asked_for(&verdict) else {
            return (verdict, fetched);
        };
        assert!(
            !fetched.contains(&hash),
            "judging asked for a block it was given"
        );
        admit_settled_from(node, source, &hash);
        fetched.push(hash);
    }
    panic!("judging kept asking for blocks: {fetched:?}");
}

/// A node restored above a finalized recovery holds blocks of the recovered
/// validator made after it, not the recovery. A committer that kept its
/// promise no longer restates it; the restored node fetches the recovery the
/// promise was kept by and accepts the block, as a full node does, instead of
/// refusing it for dropping the promise.
#[tokio::test]
async fn a_node_restored_above_a_finalized_recovery_fetches_it_and_accepts_the_kept_promise() {
    use casper::rust::block_status::ValidBlock;
    use casper::rust::casper::Casper;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (genesis, mut nodes, mut extra, lost) = restored_with(&record, equal(3), 3, 1).await;
    let mut restored = extra.pop().expect("restored node");
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let lost_record = directory.path().join("record-of-a-new-volume");
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut restored]).await;
    }
    let recovery = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("recovery");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }

    let mut made = Vec::new();
    for _ in 0..16 {
        if finalized_at(&nodes[2], &recovery) && made.len() >= 6 {
            break;
        }
        let ours = propose(&restored, &lost_record)
            .await
            .block_message_opt
            .expect("the recovered validator proposes");
        for node in nodes.iter_mut().skip(1) {
            admit(node, &ours).await;
        }
        made.push(ours);
        let theirs = nodes[2].create_block_unsafe(&[]).await.expect("block");
        admit(&mut nodes[1], &theirs).await;
        admit(&mut nodes[2], &theirs).await;
        admit(&mut restored, &theirs).await;
        made.push(theirs);
    }
    assert!(
        finalized_at(&nodes[2], &recovery),
        "the recovery is finalized"
    );
    let lfb_hash = nodes[2]
        .block_dag_storage
        .get_representation()
        .expect("dag")
        .last_finalized_block();
    let anchor = made
        .iter()
        .find(|block| block.block_hash == lfb_hash)
        .cloned()
        .expect("the anchor is a block made after the recovery");
    assert!(anchor.body.state.block_number > recovery.body.state.block_number);

    let mut probe = TestNode::create_network(genesis, 1, Some(0.0), None, None, None)
        .await
        .expect("probe node")
        .remove(0);
    let window_from = recovery.body.state.block_number + 1;
    land_window(&mut probe, &nodes[2], &anchor, window_from);
    probe.casper.effective_anchor_handle().store(
        anchor.body.state.block_number,
        std::sync::atomic::Ordering::Release,
    );
    assert!(!probe.contains(&recovery.block_hash));

    let after = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(
        commitments(&after),
        vec![],
        "the kept promise is not restated"
    );
    let full = nodes[2].add_block(after.clone()).await.expect("process");
    assert_eq!(full, Either::Right(ValidBlock::Valid), "full node");

    let (verdict, fetched) = judged_after_fetching(&mut probe, &nodes[2], &after).await;
    assert_eq!(
        verdict,
        Either::Right(ValidBlock::Valid),
        "as the full node"
    );
    assert!(
        fetched.contains(&recovery.block_hash),
        "the restored node fetches the recovery the promise was kept by"
    );
    // The rest is the history below the window that the block's dependencies
    // and its justifications' chains walk through.
    let below_window: Vec<i64> = fetched
        .iter()
        .map(|hash| {
            nodes[2]
                .block_store
                .get(hash)
                .expect("store")
                .expect("held")
                .body
                .state
                .block_number
        })
        .collect();
    assert!(
        below_window.iter().all(|number| *number < window_from),
        "every block fetched is below the window from #{window_from}: {below_window:?}"
    );
}

/// A node holds the committers' blocks and the recovered validator's block
/// above its recovery, but not the recovery. A committer whose promise the
/// recovery kept no longer restates it: the node asks for the recovery instead
/// of refusing the block for dropping a live promise, and once it holds the
/// recovery it judges the block as a full node does.
#[tokio::test]
async fn a_node_without_the_recovery_asks_for_it_before_judging_a_kept_promise() {
    use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
    use casper::rust::casper::Casper;
    use casper::rust::errors::CasperError;
    use casper::rust::recovery::commitments_fault;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, mut extra, lost) = restored_with(&record, equal(3), 3, 2).await;
    let mut probe = extra.pop().expect("probe node");
    let mut restored = extra.pop().expect("restored node");
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    admit(&mut probe, &lost).await;
    let lost_record = directory.path().join("record-of-a-new-volume");
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut restored, &mut probe]).await;
    }
    let recovery = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("recovery");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
    let above = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("block above the recovery");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &above).await;
    }
    probe.block_store.put_block_message(&above).expect("store");
    probe
        .block_dag_storage
        .insert(&above, InsertMode::SettledHistory)
        .expect("settled insert");
    assert!(!probe.contains(&recovery.block_hash));

    let after = nodes[1].create_block_unsafe(&[]).await.expect("block");
    assert_eq!(
        commitments(&after),
        vec![],
        "the kept promise is not restated"
    );
    let epoch_length = nodes[2]
        .casper
        .get_snapshot()
        .await
        .expect("snapshot")
        .on_chain_state
        .chain
        .epoch_length;
    let full_dag = nodes[2]
        .block_dag_storage
        .get_representation()
        .expect("dag");
    let on_full = commitments_fault(&after, &after.header.chain_id, &full_dag, epoch_length)
        .expect("full node");
    assert_eq!(on_full, None, "full node");

    let probe_dag = probe.block_dag_storage.get_representation().expect("dag");
    match commitments_fault(&after, &after.header.chain_id, &probe_dag, epoch_length) {
        Err(CasperError::BlockNotHeld(hash, _)) => assert_eq!(
            hash, recovery.block_hash,
            "the node asks for the recovery the promise was kept by"
        ),
        other => panic!("the node must ask for the recovery, not judge: {other:?}"),
    }
    admit_settled_from(&mut probe, &nodes[2], &recovery.block_hash);
    let probe_dag = probe.block_dag_storage.get_representation().expect("dag");
    assert_eq!(
        commitments_fault(&after, &after.header.chain_id, &probe_dag, epoch_length)
            .expect("judged"),
        on_full,
        "as the full node, once it holds the recovery"
    );
}

/// The validator signs three blocks only the smallest peer holds, loses them,
/// recovers through the others, and signs two more: its third block after the
/// recovery shares a sequence number with the top stale block, on another
/// line, and the two lines part below both. A restore whose window starts at
/// the top stale block cannot tell the two apart from what it downloaded, so
/// landing it refuses; the download fetches each stale block down to where the
/// lines meet, and the landed pair stands on two lines as on a full node.
#[tokio::test]
async fn a_restore_fetches_a_pair_s_lines_down_to_where_they_meet_before_landing_it() {
    use std::collections::{BTreeMap, HashSet};

    use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
    use casper::rust::engine::initializing::land_restored_chain;
    use casper::rust::engine::lfs_block_requester::{LineStep, ST};
    use casper::rust::errors::CasperError;
    use casper::rust::util::proto_util;
    use comm::rust::rp::chain_id::ChainIdCell;
    use models::rust::block_hash::BlockHash;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(skewed_stakes), Some(4));
    let (_, mut nodes, mut restored, lost) = restored_with(&record, parameters, 4, 1).await;
    let mut recovering = restored.pop().expect("the restored node");
    admit(&mut recovering, &lost).await;
    let mut stale = Vec::new();
    for _ in 0..3 {
        stale.push(signed_by_validator(&nodes[VALIDATOR], &record).await);
    }
    for x in &stale {
        admit(&mut nodes[3], x).await;
    }

    let (state, intent) = intent_for(&nodes, 7);
    recovering
        .block_store
        .put_recovery_state(&state)
        .expect("state");
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut recovering]).await;
    }
    let new_record = directory.path().join("record-of-the-restore");
    let mut line = Vec::new();
    for _ in 0..3 {
        let block = propose(&recovering, &new_record)
            .await
            .block_message_opt
            .expect("the recovered validator proposes");
        for node in nodes.iter_mut().skip(1) {
            admit(node, &block).await;
        }
        line.push(block);
    }
    for x in &stale {
        for node in [1, 2] {
            admit(&mut nodes[node], x).await;
        }
    }
    for round in 0..6 {
        let block = nodes[1 + round % 3]
            .create_block_unsafe(&[])
            .await
            .expect("block");
        for node in nodes.iter_mut().skip(1) {
            admit(node, &block).await;
        }
    }
    let (top_stale, third) = (&stale[2], &line[2]);
    assert_eq!(
        top_stale.seq_num, third.seq_num,
        "a pair at one sequence number"
    );

    let full = nodes[1]
        .block_dag_storage
        .get_representation()
        .expect("dag");
    let judged =
        |dag: &block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
         block: &BlockMessage| {
            dag.lookup_unsafe(&block.block_hash)
                .expect("landed")
                .is_invalid()
        };
    let lowest = top_stale.body.state.block_number;
    let window: BTreeMap<i64, HashSet<BlockHash>> = full
        .topo_sort(lowest, None)
        .expect("topological sort")
        .into_iter()
        .enumerate()
        .map(|(offset, hashes)| (lowest + offset as i64, hashes.into_iter().collect()))
        .collect();
    let in_window =
        |block: &BlockMessage| window.values().any(|row| row.contains(&block.block_hash));
    assert!(in_window(top_stale) && in_window(third));
    assert!(!in_window(&stale[1]) && !in_window(&stale[0]));
    let anchor_hash = full.last_finalized_block();
    let anchor = nodes[1]
        .block_store
        .get(&anchor_hash)
        .expect("store")
        .expect("anchor");
    let genesis = nodes[1].genesis.block_hash.clone();
    /// Lands `height_map` above `anchor` into a fresh DAG, as a restore does.
    async fn land(
        block_store: &block_storage::rust::key_value_block_store::KeyValueBlockStore,
        genesis: &BlockHash,
        anchor: &BlockMessage,
        lowest: i64,
        height_map: &BTreeMap<i64, HashSet<BlockHash>>,
    ) -> (BlockDagKeyValueStorage, Result<(), CasperError>) {
        let mut store = InMemoryStoreManager::new();
        let storage = BlockDagKeyValueStorage::new(&mut store).await.expect("dag");
        let landed = land_restored_chain(
            &storage,
            block_store,
            genesis,
            &ChainIdCell::known(genesis.clone()),
            anchor,
            lowest,
            height_map,
        );
        (storage, landed)
    }

    let (_, landed) = land(&nodes[1].block_store, &genesis, &anchor, lowest, &window).await;
    match landed {
        Err(CasperError::BlockNotHeld(hash, _)) => assert_eq!(
            hash, stale[1].block_hash,
            "landing asks for the stale block below the pair"
        ),
        other => panic!("landing must refuse to guess the pair's lines: {other:?}"),
    }

    let step = |block: &BlockMessage| LineStep {
        sender: block.sender.clone(),
        seq_num: block.seq_num,
        self_parent: proto_util::creator_justification_block_message(block)
            .map(|justification| justification.latest_block_hash),
    };
    let mut downloads = ST::new(HashSet::new(), None, Some(lowest));
    for hash in window.values().flatten() {
        let block = nodes[1]
            .block_store
            .get(hash)
            .expect("store")
            .expect("held");
        downloads.record_line(hash.clone(), step(&block));
    }
    let mut height_map = window.clone();
    let mut fetched = Vec::new();
    while let Some(hash) = downloads
        .d
        .keys()
        .find(|hash| !fetched.contains(*hash))
        .cloned()
    {
        let block = nodes[1]
            .block_store
            .get(&hash)
            .expect("store")
            .expect("held");
        height_map
            .entry(block.body.state.block_number)
            .or_default()
            .insert(hash.clone());
        downloads.record_line(hash.clone(), step(&block));
        fetched.push(hash);
    }
    assert_eq!(
        fetched.iter().collect::<HashSet<_>>(),
        HashSet::from([&stale[1].block_hash, &stale[0].block_hash]),
        "the download fetches the stale blocks down to where the lines meet"
    );

    let (storage, landed) = land(
        &nodes[1].block_store,
        &genesis,
        &anchor,
        lowest,
        &height_map,
    )
    .await;
    landed.expect("the restore lands");
    let restored_dag = storage.get_representation().expect("dag");
    for block in [top_stale, third] {
        assert_eq!(
            judged(&restored_dag, block),
            judged(&full, block),
            "landed as on the full node"
        );
    }
    assert!(
        !judged(&restored_dag, third),
        "the recovery's line is no equivocation"
    );
}

/// Four validators of equal stake all build on the last finalized block. Its
/// anchor proof carries the witnesses that first hold a quorum, not one per
/// member: the walk up its descendants stops there.
#[tokio::test]
async fn an_anchor_proof_stops_at_the_witnesses_that_first_hold_a_quorum() {
    use casper::rust::casper::Casper;
    use casper::rust::committee_handoff::anchor_proof;
    use casper::rust::safety::clique_oracle::FtThreshold;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, _) = shard(equal(4), 4, 0).await;
    let everyone = [0, 1, 2, 3];
    for _ in 0..6 {
        rounds(&mut nodes, &everyone, &everyone, &record).await;
    }
    let threshold = FtThreshold::from_ppm(
        nodes[1]
            .casper
            .get_snapshot()
            .await
            .expect("snapshot")
            .on_chain_state
            .chain
            .fault_tolerance_threshold_ppm,
    );
    let dag = nodes[1]
        .block_dag_storage
        .get_representation()
        .expect("dag");
    let anchor = nodes[1]
        .block_store
        .get(&dag.last_finalized_block())
        .expect("store")
        .expect("anchor");
    assert!(!anchor.header.parents_hash_list.is_empty());
    let proof = anchor_proof(
        &anchor,
        &nodes[1].genesis,
        None,
        &dag,
        &nodes[1].block_store,
        threshold,
    )
    .expect("anchor proof")
    .expect("every member built on the anchor");
    assert!(
        proof.witnesses.len() < everyone.len(),
        "the proof stops at a quorum: {} witnesses of {} members",
        proof.witnesses.len(),
        everyone.len()
    );
}

const WAITING_PEER: usize = 3;

/// Four validators, one restored: peers 1 and 2 commit, the restored
/// validator recovers, and every node holds the recovery. Peer 3 builds
/// nothing meanwhile, and keeps the intent before the recovery when
/// `noted_early`.
struct RecoveredWhileOnePeerWaits {
    _directory: tempfile::TempDir,
    nodes: Vec<TestNode>,
    restored: TestNode,
    record: std::path::PathBuf,
    intent: RecoveryIntent,
    recovery: BlockMessage,
}

async fn recovered_while_one_peer_waits(noted_early: bool) -> RecoveredWhileOnePeerWaits {
    let directory = tempfile::tempdir().expect("temporary directory");
    let (_, mut nodes, mut restored, lost) =
        restored_with(&directory.path().join("signing-record"), equal(4), 4, 1).await;
    let mut restored = restored.remove(0);
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let record = directory.path().join("record-of-a-new-volume");

    if noted_early {
        assert!(nodes[WAITING_PEER]
            .casper
            .note_recovery_intent(intent.clone())
            .expect("intent"));
    }
    for peer in 1..WAITING_PEER {
        commit(&mut nodes, peer, &intent, &mut [&mut restored]).await;
    }
    let recovery = propose(&restored, &record)
        .await
        .block_message_opt
        .expect("the restored validator signs its recovery");
    assert_eq!(recovery_of(&recovery), Some(lost.block_hash.clone()));
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
    RecoveredWhileOnePeerWaits {
        _directory: directory,
        nodes,
        restored,
        record,
        intent,
        recovery,
    }
}

/// The waiting peer builds, the recovered validator proposes again, and the
/// waiting peer builds once more: neither block commits, and each cites the
/// recovered validator at its newest block.
async fn the_waiting_peer_follows_the_recovered_validator(mut shard: RecoveredWhileOnePeerWaits) {
    let target = shard.recovery.sender.clone();
    let cited = |block: &BlockMessage| {
        block
            .justifications
            .iter()
            .find(|j| j.validator == target)
            .map(|j| j.latest_block_hash.clone())
    };
    let first = shard.nodes[WAITING_PEER]
        .create_block_unsafe(&[])
        .await
        .expect("block");
    assert_eq!(
        commitments(&first),
        vec![],
        "no commitment to a recovery the peer holds"
    );
    assert_eq!(cited(&first), Some(shard.recovery.block_hash.clone()));
    assert!(
        recovery_records(&shard.nodes[WAITING_PEER])
            .intents()
            .expect("intents")
            .is_empty(),
        "the intent of a recovery the peer holds is dropped"
    );
    for node in shard.nodes.iter_mut().skip(1) {
        admit(node, &first).await;
    }
    admit(&mut shard.restored, &first).await;

    let next = propose(&shard.restored, &shard.record)
        .await
        .block_message_opt
        .expect("the recovered validator proposes again");
    for node in shard.nodes.iter_mut().skip(1) {
        admit(node, &next).await;
    }
    let second = shard.nodes[WAITING_PEER]
        .create_block_unsafe(&[])
        .await
        .expect("block");
    assert_eq!(commitments(&second), vec![]);
    assert_eq!(
        cited(&second),
        Some(next.block_hash.clone()),
        "the waiting peer cites the recovered validator's newest block"
    );
    admit(&mut shard.nodes[1], &second).await;
}

/// A peer keeps the intent before the recovery but builds only once it
/// holds the recovery. A commitment then would name the recovery, which no
/// later block keeps, and would hold the peer's citations there.
#[tokio::test]
async fn a_peer_that_builds_after_the_recovery_makes_no_commitment_for_it() {
    let shard = recovered_while_one_peer_waits(true).await;
    assert!(
        recovery_records(&shard.nodes[WAITING_PEER])
            .intents()
            .expect("intents")
            .iter()
            .any(|kept| kept.recovery_id == shard.intent.recovery_id),
        "the peer still holds the intent when it builds"
    );
    the_waiting_peer_follows_the_recovered_validator(shard).await;
}

/// The intent reaches a peer only once the peer holds the recovery.
#[tokio::test]
async fn an_intent_for_a_recovery_already_held_is_refused() {
    let shard = recovered_while_one_peer_waits(false).await;
    assert!(
        !shard.nodes[WAITING_PEER]
            .casper
            .note_recovery_intent(shard.intent.clone())
            .expect("intent"),
        "the peer refuses the intent of a recovery it holds"
    );
    the_waiting_peer_follows_the_recovered_validator(shard).await;
}

/// A peer holds the validator's pre-crash block at the recovery's sequence
/// number, which no committer held, and builds before the recovery reaches
/// it, committing to that block. The recovery stands on another line, above
/// where it meets the committed block's chain, and keeps the commitment: the
/// peer then cites the recovered validator's newest block.
#[tokio::test]
async fn a_recovery_on_another_line_keeps_a_commitment_to_a_pre_crash_twin() {
    use casper::rust::block_status::ValidBlock;

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (mut nodes, mut restored, lost) = restored_after_losing_the_latest_block(&record).await;
    let target = lost.sender.clone();
    let late = 3;
    let stale = signed_by_validator(&nodes[VALIDATOR], &record).await;
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    let lost_record = directory.path().join("record-of-a-new-volume");

    assert!(nodes[late]
        .casper
        .note_recovery_intent(intent.clone())
        .expect("intent"));
    for peer in 1..late {
        commit(&mut nodes, peer, &intent, &mut [&mut restored]).await;
    }
    let recovery = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("the restored validator signs its recovery");
    assert_eq!(
        recovery.seq_num, stale.seq_num,
        "the recovery reuses the twin's sequence number"
    );
    for node in nodes.iter_mut().take(late).skip(1) {
        admit(node, &recovery).await;
    }

    for node in nodes.iter_mut().skip(1) {
        admit(node, &stale).await;
    }
    admit(&mut restored, &stale).await;
    let x = nodes[late].create_block_unsafe(&[]).await.expect("block");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &x).await;
    }
    admit(&mut restored, &x).await;
    admit(&mut nodes[late], &recovery).await;

    let next = propose(&restored, &lost_record)
        .await
        .block_message_opt
        .expect("the recovered validator proposes again");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &next).await;
    }

    let cited = |block: &BlockMessage| {
        block
            .justifications
            .iter()
            .find(|j| j.validator == target)
            .map(|j| j.latest_block_hash.clone())
    };
    let on_time = nodes[1].create_block_unsafe(&[]).await.expect("block");
    let y = nodes[late].create_block_unsafe(&[]).await.expect("block");
    let y_verdict = nodes[1].add_block(y.clone()).await.expect("process");
    assert_eq!(
        commitments(&x),
        vec![(target.clone(), stale.block_hash.clone(), stale.seq_num)],
        "a peer holding the twin but not the recovery commits to the twin"
    );
    assert_eq!(cited(&on_time), Some(next.block_hash.clone()));
    assert_eq!(
        cited(&y),
        Some(next.block_hash.clone()),
        "the recovery keeps the commitment, and the peer cites the newest block"
    );
    assert_eq!(commitments(&y), vec![], "a kept commitment is not restated");
    assert!(
        matches!(y_verdict, Either::Right(ValidBlock::Valid)),
        "{y_verdict:?}"
    );
}

/// A node judges the statements of a block it made as its peers will: one
/// that commits for a validator not bonded in it is refused before it is
/// sent.
#[tokio::test]
async fn a_node_refuses_its_own_block_whose_recovery_commitment_its_peers_would_refuse() {
    use casper::rust::block_status::{BlockError, InvalidBlock};
    use casper::rust::casper::Casper;
    use casper::rust::committee_handoff::FloorCommittees;
    use models::rust::casper::protocol::casper_message::Statement;

    let mut shard = recovered_while_one_peer_waits(false).await;
    let node = &mut shard.nodes[1];
    let block = node.create_block_unsafe(&[]).await.expect("block");
    let mut snapshot = node.casper.get_snapshot().await.expect("snapshot");
    let epoch = FloorCommittees::epoch_of(
        block.body.state.block_number,
        snapshot.on_chain_state.chain.epoch_length,
    )
    .expect("epoch");
    let mut unbonded = block.clone();
    unbonded
        .body
        .statements
        .push(Statement::RecoveryCommitment {
            target: Bytes::from(vec![7; 65]),
            recovery_id: Bytes::from(vec![1; 32]),
            latest_hash: Bytes::new(),
            latest_seq: 0,
            since_epoch: epoch,
        });
    let unbonded = identity(node).sign_block(&unbonded);
    let verdict = node
        .casper
        .validate_self_created(
            &unbonded,
            &mut snapshot,
            unbonded.body.state.pre_state_hash.clone(),
            unbonded.body.state.post_state_hash.clone(),
        )
        .await
        .expect("judged");
    assert!(
        matches!(
            verdict,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement))
        ),
        "{verdict:?}"
    );
}

/// A recovered target outside the committee its latest block records is not
/// cited, but its block is still a parent. The committer judges its promise
/// by the block it builds on, as validators do: kept by the recovery, so it
/// is not restated, and the block is valid.
#[tokio::test]
async fn a_promise_to_a_target_its_block_builds_on_uncited_is_kept_by_that_block() {
    use casper::rust::casper::Casper;
    use casper::rust::recovery::{cite_committed, commitments_fault, owed_commitments};
    use models::rust::casper::protocol::casper_message::{Bond, Justification};

    let shard = recovered_while_one_peer_waits(false).await;
    let RecoveredWhileOnePeerWaits {
        _directory,
        mut nodes,
        restored,
        record,
        recovery,
        ..
    } = shard;
    let above = propose(&restored, &record)
        .await
        .block_message_opt
        .expect("a block above the recovery");
    for node in nodes.iter_mut().skip(1) {
        admit(node, &above).await;
    }
    let target = recovery.sender.clone();
    let own = identity(&nodes[1]).public_key.bytes.clone();
    let genesis = nodes[VALIDATOR].genesis.block_hash.clone();
    let epoch_length = nodes[1]
        .casper
        .get_snapshot()
        .await
        .expect("snapshot")
        .on_chain_state
        .chain
        .epoch_length;
    let dag = nodes[1]
        .block_dag_storage
        .get_representation()
        .expect("dag");

    let mut latest: HashMap<Bytes, Bytes> = dag.latest_message_hashes().into_iter().collect();
    cite_committed(&mut latest, &own, &dag, &genesis).expect("cite");
    assert_eq!(
        latest.get(&target),
        Some(&above.block_hash),
        "the promise is kept by the block above the recovery: no pin"
    );

    let justifications: Vec<Justification> = latest
        .iter()
        .filter(|(validator, _)| **validator != target)
        .map(|(validator, hash)| Justification {
            validator: validator.clone(),
            latest_block_hash: hash.clone(),
        })
        .collect();
    let bonds: Vec<Bond> = above
        .body
        .state
        .bonds
        .iter()
        .filter(|bond| bond.validator != target)
        .cloned()
        .collect();
    let parents = vec![above.block_hash.clone()];
    let owed = owed_commitments(
        &own,
        &[],
        &justifications,
        &parents,
        &bonds,
        None,
        &dag,
        &genesis,
        above.body.state.block_number + 1,
        epoch_length,
    )
    .expect("owed");
    assert_eq!(owed, Default::default(), "the kept promise is not restated");

    let mut block = above.clone();
    block.sender = own.clone();
    block.header.parents_hash_list = parents;
    block.justifications = justifications;
    block.body.state.bonds = bonds;
    block.body.state.block_number += 1;
    block.body.statements = Vec::new();
    assert_eq!(
        commitments_fault(&block, &block.header.chain_id, &dag, epoch_length).expect("judged"),
        None,
        "the block that no longer restates it is valid"
    );
}

/// The validator casts a nay its own blocks prove dishonest, which only one
/// peer receives, then loses its volume and signing record and recovers
/// through the others, which never held that nay. The recovery reuses the
/// nay's sequence number, so the nay stands on the line the recovery left
/// behind, and the peer holding it still slashes it: a recovery is no shelter
/// for a dishonest vote. A peer judging that slash waits for the nay's block
/// first, and once it holds it, accepts the slash.
#[tokio::test]
async fn a_dishonest_nay_its_validators_recovery_left_behind_is_still_slashed() {
    use block_storage::rust::dag::recovery_lines::{ChainEnd, Side};
    use casper::rust::util::proto_util::block_commitment;
    use models::rust::casper::protocol::casper_message::{
        ClaimFamily, ClaimId, DishonestVoteEvidence, Statement,
    };

    use crate::economics::support::{
        call_pos, casting_nay, create, create_by_own_view, dishonest_votes, finding_no_overflow,
        fund_validators, state_of, SPILLING_RATE_PPM,
    };

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let mut parameters = equal(4);
    fund_validators(&mut parameters.2);
    parameters.2.proof_of_stake.leaky_bucket.reward_rate_ppm = SPILLING_RATE_PPM;
    let (_, mut nodes, mut restored, lost) = restored_with(&record, parameters, 4, 1).await;
    let mut restored = restored.remove(0);
    admit(&mut restored, &lost).await;
    let (claimant, accuser) = (1, 2);
    let voter_key = lost.sender.clone();
    let claimant_key = identity(&nodes[claimant]).public_key.bytes.clone();

    for _ in 0..3 {
        for proposer in [1, 2, 3, VALIDATOR] {
            let block = if proposer == VALIDATOR {
                signed_by_validator(&nodes[VALIDATOR], &record).await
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
    let claiming = call_pos(&mut nodes, claimant, "claimOverflow", &["10n"]).await;
    admit(&mut restored, &claiming).await;
    let claim = ClaimId {
        family: ClaimFamily::Overflow,
        target: claimant_key.clone(),
        opened_at: claiming.body.state.block_number,
        proposer: claimant_key.clone(),
    };
    assert!(
        state_of(&nodes[claimant], &claiming)
            .await
            .claims
            .iter()
            .any(|record| record.claim == claim),
        "the claim opens"
    );

    let mut voting = None;
    for _ in 0..20 {
        let decision = finding_no_overflow(&nodes[VALIDATOR]);
        let block = create(&mut nodes[VALIDATOR], decision).await;
        if block.body.statements.iter().any(
            |statement| matches!(statement, Statement::Vote { claim: voted, .. } if *voted == claim),
        ) {
            voting = Some(block);
            break;
        }
        for proposer in [1, 2, 3] {
            let block = nodes[proposer]
                .create_block_unsafe(&[])
                .await
                .expect("block creation");
            for node in nodes.iter_mut() {
                admit(node, &block).await;
            }
            admit(&mut restored, &block).await;
        }
    }
    let voting = voting.expect("the validator comes to owe a vote on the claim");
    let nay = casting_nay(&mut nodes[VALIDATOR], &voting, &claim).await;
    admit(&mut nodes[accuser], &nay).await;

    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    for committer in [1, 3] {
        commit(&mut nodes, committer, &intent, &mut [&mut restored]).await;
    }
    let recovery = propose(&restored, &directory.path().join("record-of-a-new-volume"))
        .await
        .block_message_opt
        .expect("the committers hold a quorum");
    assert_eq!(
        recovery.seq_num, nay.seq_num,
        "the recovery reuses the nay's sequence number"
    );
    for node in nodes.iter_mut().skip(1) {
        admit(node, &recovery).await;
    }
    let dag = nodes[accuser]
        .block_dag_storage
        .get_representation()
        .expect("dag");
    assert_eq!(
        dag.recovered_side(
            ChainEnd::held(&dag.lookup_unsafe(&nay.block_hash).expect("held")),
            ChainEnd::held(&dag.lookup_unsafe(&recovery.block_hash).expect("held")),
        )
        .expect("lines"),
        Some(Side::Second),
        "the nay stands on the line the recovery left behind"
    );

    let accusing = create_by_own_view(&mut nodes[accuser]).await;
    assert_eq!(
        dishonest_votes(&accusing),
        vec![DishonestVoteEvidence {
            vote_block: block_commitment(&nay),
            claim,
        }],
        "the peer holding the nay slashes it"
    );
    assert_eq!(
        nodes[3].add_block(accusing.clone()).await.expect("process"),
        Either::Left(casper::rust::block_status::BlockError::MissingBlocks),
        "a peer that never received the nay waits for it before judging the slash"
    );
    admit(&mut nodes[1], &nay).await;
    admit(&mut nodes[1], &accusing).await;
    admit(&mut nodes[accuser], &accusing).await;
    assert!(
        state_of(&nodes[1], &accusing)
            .await
            .bonds
            .iter()
            .any(|bond| bond.validator == voter_key && bond.stake.is_zero()),
        "the validator's bond is slashed"
    );
}

/// A freeze covers a frozen validator's blocks numbered from the floor its
/// ejection passed at, and its own blocks off its chain below its last block
/// there. A recovery whose commitments predate that last block reuses its
/// sequence number, and one built on an old parent is numbered below that
/// floor, so only the chain tells it apart: it is refused, or frozen.
#[tokio::test]
async fn a_recovery_on_an_old_parent_after_an_ejection_is_frozen_or_refused() {
    use casper::rust::block_status::ValidBlock;
    use casper::rust::blocks::proposer::block_creator;
    use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
    use casper::rust::blocks::proposer::proposer::DeploySelection;
    use casper::rust::casper::Casper;
    use casper::rust::economics::bucket_view::LeakyBucketProposal;
    use models::rust::casper::protocol::casper_message::{FreezeInterval, Statement};

    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    let (_, mut nodes, mut restored, lost) = restored_with(&record, equal(4), 4, 1).await;
    let mut restored = restored.remove(0);
    let (state, intent) = intent_for(&nodes, 7);
    restored
        .block_store
        .put_recovery_state(&state)
        .expect("recovery state");
    admit(&mut restored, &lost).await;
    for peer in [1, 2] {
        commit(&mut nodes, peer, &intent, &mut [&mut restored]).await;
    }

    let above = signed_by_validator(&nodes[VALIDATOR], &record).await;
    assert_eq!(above.seq_num, lost.seq_num + 1);
    for node in [1, 2, 3] {
        admit(&mut nodes[node], &above).await;
    }
    let mut floor = None;
    for round in 0..30 {
        let block = nodes[1 + round % 3]
            .create_block_unsafe(&[])
            .await
            .expect("block");
        for node in nodes[1..].iter_mut() {
            admit(node, &block).await;
        }
        let lfb = nodes[2].casper.finalize().await.expect("finalization");
        let finalized = nodes[2]
            .block_dag_storage
            .get_representation()
            .expect("dag")
            .is_dag_ancestor(&above.block_hash, &lfb.block_hash)
            .expect("ancestry");
        if finalized && lfb.body.state.block_number > above.body.state.block_number {
            floor = Some(lfb.body.state.block_number);
            break;
        }
    }
    let floor = floor.expect("peer 2 finalizes a block above the one the crash lost");

    let mut snapshot = restored.casper.get_snapshot().await.expect("snapshot");
    snapshot.parents = vec![lost.clone()];
    snapshot.max_block_num = lost.body.state.block_number;
    let validator = restored.casper.get_validator().expect("validator");
    let recovery = match block_creator::create(
        &snapshot,
        &validator,
        None,
        restored.deploy_storage.clone(),
        restored.rejected_deploy_buffer.clone(),
        &restored.runtime_manager,
        &mut restored.block_store,
        DeploySelection::StandardAllowEmpty,
        LeakyBucketProposal::abstaining().fixed(),
    )
    .await
    .expect("block creation")
    {
        BlockCreatorResult::Created(block, ..) => block,
        other => panic!("no recovery is built on the old parent: {other:?}"),
    };
    assert!(
        recovery
            .body
            .statements
            .iter()
            .any(|statement| matches!(statement, Statement::Recovery { .. })),
        "the block is the validator's recovery"
    );
    assert_eq!(
        recovery.seq_num, above.seq_num,
        "it reuses the sequence number"
    );
    assert!(recovery.body.state.block_number < floor);

    let freeze = FreezeInterval {
        from: floor,
        from_hash: above.block_hash.clone(),
        rejoin: None,
    };
    let chain = casper::rust::economics::bucket_view::recorded_chain(
        &nodes[2]
            .block_dag_storage
            .get_representation()
            .expect("dag"),
        &freeze.from_hash,
        0,
    )
    .expect("the recorded chain");
    assert!(
        chain.contains(&lost.block_hash),
        "the block the recovery continues from is on the chain"
    );
    let covered = freeze.covers(
        recovery.body.state.block_number,
        Some(chain.contains(&recovery.block_hash)),
    );
    let verdict = nodes[2].add_block(recovery.clone()).await.expect("process");
    let accepted = matches!(verdict, Either::Right(ValidBlock::Valid));
    assert!(
        !accepted || covered,
        "a recovery numbered {} below the freeze from {} at sequence {} is accepted and not frozen",
        recovery.body.state.block_number,
        floor,
        recovery.seq_num
    );
}
