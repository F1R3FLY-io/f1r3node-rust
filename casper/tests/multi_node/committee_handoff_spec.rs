use std::collections::{HashMap, HashSet};

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::safety::clique_oracle::FtThreshold;
use casper::rust::util::construct_deploy::{DEFAULT_PUB, DEFAULT_SEC};
use casper::rust::util::proto_util;
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ProcessedSystemDeploy, Statement, SystemDeployData,
};
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::token_amount::TokenAmount;

use crate::helper::bonding_util;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, DEFAULT_VALIDATOR_KEY_PAIRS};

const EPOCH_LENGTH: i32 = 4;
const GENESIS_VALIDATORS: usize = 3;
const MAX_ROUNDS: usize = 60;

fn handoffs(block: &BlockMessage) -> Vec<(i64, Bytes)> {
    block
        .body
        .statements
        .iter()
        .filter_map(|statement| match statement {
            Statement::CommitteeHandoff {
                epoch,
                committee_root,
            } => Some((*epoch, committee_root.clone())),
            Statement::RecoveryCommitment { .. }
            | Statement::Recovery { .. }
            | Statement::Vote { .. } => None,
        })
        .collect()
}

/// `block` with its handoff replaced by `statement`, signed again by its
/// sender.
fn tampered(node: &TestNode, block: &BlockMessage, statement: Statement) -> BlockMessage {
    let mut block = block.clone();
    block.body.statements = vec![statement];
    node.validator_id_opt
        .as_ref()
        .expect("validator")
        .sign_block(&block)
}

/// `block` with its handoff record stripped of every signed commitment,
/// signed again by its sender.
fn without_signers(node: &TestNode, block: &BlockMessage) -> BlockMessage {
    let mut block = block.clone();
    for deploy in block.body.system_deploys.iter_mut() {
        if let ProcessedSystemDeploy::Succeeded {
            system_deploy:
                SystemDeployData::CloseBlockSystemDeployData {
                    handoff_record: Some(record),
                },
            ..
        } = deploy
        {
            record.commitments.clear();
        }
    }
    node.validator_id_opt
        .as_ref()
        .expect("validator")
        .sign_block(&block)
}

async fn verdict_of(node: &mut TestNode, block: BlockMessage) -> Either<BlockError, ValidBlock> {
    node.add_block(block).await.expect("block processing")
}

/// Every node that does not hold `block` admits it as valid.
async fn admit_everywhere(nodes: &mut [TestNode], block: &BlockMessage) {
    for node in nodes.iter_mut() {
        if !node.contains(&block.block_hash) {
            assert_eq!(
                verdict_of(node, block.clone()).await,
                Either::Right(ValidBlock::Valid),
                "block #{}",
                block.body.state.block_number
            );
        }
    }
}

/// The shard's fault-tolerance threshold and its genesis, as `node` holds them.
fn threshold_and_genesis(node: &TestNode) -> (FtThreshold, BlockMessage) {
    use casper::rust::casper::MultiParentCasper;

    let threshold =
        FtThreshold::from_ppm(node.casper.chain_parameters().fault_tolerance_threshold_ppm);
    let genesis = node
        .block_store
        .get(&node.genesis.block_hash)
        .expect("block store")
        .expect("genesis");
    (threshold, genesis)
}

/// `node`'s DAG and its last finalized block.
fn last_finalized(node: &TestNode) -> (KeyValueDagRepresentation, BlockMessage) {
    let dag = node.block_dag_storage.get_representation().expect("dag");
    let lfb = node
        .block_store
        .get(&dag.last_finalized_block())
        .expect("block store")
        .expect("last finalized block");
    (dag, lfb)
}

/// Three genesis validators with stakes 1, 3 and 5, and a fourth node whose
/// key bonds `newcomer_stake` in the first block and never proposes.
async fn network_with_a_newcomer(newcomer_stake: u64) -> (Vec<TestNode>, String) {
    let key_pairs = vec![
        DEFAULT_VALIDATOR_KEY_PAIRS[0].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[1].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[2].clone(),
        (DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
    ];
    let bonds: HashMap<PublicKey, TokenAmount> = key_pairs
        .iter()
        .take(GENESIS_VALIDATORS)
        .enumerate()
        .map(|(i, (_, pk))| (pk.clone(), (2 * i as u64 + 1).into()))
        .collect();
    let mut parameters = GenesisBuilder::build_genesis_parameters(key_pairs, &bonds);
    parameters.2.proof_of_stake.epoch_length = EPOCH_LENGTH;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 4, None, None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let shard_id = genesis.genesis_block.shard_id.clone();
    let bond = bonding_util::bonding_deploy(newcomer_stake, &DEFAULT_SEC, Some(shard_id.clone()))
        .expect("bond deploy");
    TestNode::propagate_block_at_index(&mut nodes, 0, &[bond])
        .await
        .expect("bond block");
    (nodes, shard_id)
}

/// The newcomer's node starts and asks its peers for its last block once,
/// before its bond takes effect. They answer then, so it signs as soon as it
/// is bonded.
#[tokio::test]
async fn a_newcomer_that_asked_before_its_bond_signs_once_it_is_bonded() {
    use casper::rust::blocks::proposer::propose_result::{
        CheckProposeConstraintsFailure, ProposeFailure, ProposeStatus,
    };
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::StartCheck;

    use super::restore_kit::propose;

    let (mut nodes, _) = network_with_a_newcomer(4).await;
    let directory = tempfile::tempdir().expect("temporary directory");
    let record = directory.path().join("signing-record");
    *nodes[3].casper.start_check.lock() = Some(StartCheck::new(false));
    let question = nodes[3]
        .casper
        .recovery_intent()
        .expect("intent")
        .expect("a starting validator asks");
    for peer in 0..GENESIS_VALIDATORS {
        let answer = nodes[peer]
            .casper
            .answer_start_check(&question)
            .expect("judged")
            .expect("a peer answers a validator that is not bonded yet");
        nodes[3].casper.note_start_answer(answer).expect("noted");
    }

    let mut waited = false;
    for round in 0..MAX_ROUNDS {
        let outcome = propose(&nodes[3], &record).await;
        if let Some(first) = outcome.block_message_opt {
            assert!(waited, "it asked before its bond");
            assert_eq!(first.seq_num, 1);
            return;
        }
        let status = outcome.propose_result.propose_status;
        assert!(
            matches!(
                status,
                ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
                    CheckProposeConstraintsFailure::NotBonded
                ))
            ),
            "only its bond holds it: {status:?}"
        );
        waited = true;
        let block = nodes[round % GENESIS_VALIDATORS]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        admit_everywhere(&mut nodes, &block).await;
    }
    panic!("the newcomer was never bonded in {MAX_ROUNDS} rounds");
}

/// The newcomer bonds more stake than the genesis validators hold together
/// and never proposes, so finality leaves it out until it does. A second bond
/// changes the committee again while it is a member: the handoff of that
/// committee must be recorded on the stake that has spoken, with proof that
/// no signer heard from the newcomer.
#[tokio::test]
async fn a_silent_newcomer_does_not_block_the_next_handoff_record() {
    use casper::rust::util::construct_deploy::DEFAULT_SEC2;

    let (mut nodes, shard_id) = network_with_a_newcomer(1000).await;
    let newcomer = Bytes::copy_from_slice(&DEFAULT_PUB.bytes);
    let mut record = None;
    for round in 0..MAX_ROUNDS {
        let proposer = round % GENESIS_VALIDATORS;
        let block = if round == 4 {
            let bond = bonding_util::bonding_deploy(7, &DEFAULT_SEC2, Some(shard_id.clone()))
                .expect("bond deploy");
            TestNode::propagate_block_at_index(&mut nodes, proposer, &[bond])
                .await
                .expect("second bond block")
        } else {
            let block = nodes[proposer]
                .create_block_unsafe(&[])
                .await
                .expect("block creation");
            admit_everywhere(&mut nodes, &block).await;
            block
        };
        if let Some(found) = proto_util::handoff_record(&block).filter(|r| r.epoch == 3) {
            record = Some(found.clone());
            break;
        }
    }

    let record = record.expect("the handoff of epoch 3 is recorded");
    assert_eq!(
        record
            .unheard
            .iter()
            .map(|unheard| unheard.validator.clone())
            .collect::<Vec<_>>(),
        vec![newcomer],
        "the record leaves out the newcomer, and only it"
    );
}

/// What a validator serves a joiner with its last finalized block proves it,
/// with the handoff records followed page by page, across a committee change
/// after a finality stall: every anchor passes but one whose committee's
/// handoff its state has not recorded yet, which a joiner refuses and asks
/// again. The proof does not carry over to another block, witnesses short of
/// a quorum prove nothing, and a joiner refuses an anchor when the records it
/// followed stop short of the one the proof names, or the proof names one past
/// the anchor's floor epoch.
#[tokio::test]
async fn a_joiner_checks_the_anchor_against_signatures_from_genesis_on() {
    use casper::rust::committee_handoff::{
        anchor_epoch, anchor_proof, latest_record_at, verify_anchor, CommitteeChain,
    };
    use casper::rust::util::proto_util::hash_block;

    let (mut nodes, _) = network_with_a_newcomer(1000).await;
    let mut withheld_checked = false;
    let (threshold, genesis) = threshold_and_genesis(&nodes[0]);
    let mut proven = Vec::new();
    let mut refused = Vec::new();
    for round in 0..6 + MAX_ROUNDS {
        let proposer = if round < 6 {
            0
        } else {
            round % GENESIS_VALIDATORS
        };
        let block = nodes[proposer]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        admit_everywhere(&mut nodes, &block).await;
        let (dag, anchor) = last_finalized(&nodes[0]);
        if anchor.header.parents_hash_list.is_empty() {
            continue;
        }
        let state = &anchor.body.state.post_state_hash;
        let floor_epoch = anchor_epoch(&anchor, EPOCH_LENGTH).expect("anchor epoch");
        let last_record = latest_record_at(&nodes[0].runtime_manager, state, floor_epoch)
            .await
            .expect("last record");
        let proof = anchor_proof(
            &anchor,
            &genesis,
            last_record.as_ref(),
            &dag,
            &nodes[0].block_store,
            threshold,
        )
        .expect("anchor proof")
        .expect("a quorum signed the last finalized block or built on it");
        let chain = followed_page_by_page(&nodes[0], state, &proof, &genesis.block_hash, threshold)
            .await
            .expect("every served record verifies");
        match verify_anchor(&anchor, &proof, &chain, EPOCH_LENGTH, threshold) {
            Ok(()) => proven.push(anchor.body.state.block_number),
            Err(reason) => {
                assert!(
                    reason.contains("a handoff may not be recorded yet"),
                    "anchor #{} refused: {reason}",
                    anchor.body.state.block_number
                );
                refused.push(anchor.body.state.block_number);
                continue;
            }
        }

        let mut forged = anchor.clone();
        forged.body.state.post_state_hash = vec![0xEE; 32].into();
        forged.block_hash = hash_block(&forged);
        assert!(
            verify_anchor(&forged, &proof, &chain, EPOCH_LENGTH, threshold).is_err(),
            "another block with the same proof is refused"
        );
        let lightest = Bytes::copy_from_slice(&DEFAULT_VALIDATOR_KEY_PAIRS[0].1.bytes);
        let mut lightest_only = proof.clone();
        lightest_only
            .witnesses
            .retain(|path| path[0].sender == lightest);
        lightest_only.unheard.clear();
        assert!(
            verify_anchor(&anchor, &lightest_only, &chain, EPOCH_LENGTH, threshold).is_err(),
            "the validator with the least stake alone is no quorum"
        );
        if proof.last_record_epoch > 0 {
            let withheld =
                CommitteeChain::from_genesis(&proof, &genesis.block_hash).expect("genesis");
            assert!(
                verify_anchor(&anchor, &proof, &withheld, EPOCH_LENGTH, threshold).is_err(),
                "a chain short of the record the proof names is refused"
            );
            let mut overstated = proof.clone();
            overstated.last_record_epoch = floor_epoch + 1;
            assert!(
                verify_anchor(&anchor, &overstated, &chain, EPOCH_LENGTH, threshold).is_err(),
                "a record named past the anchor's floor epoch is refused"
            );
            withheld_checked = true;
        }
    }
    assert!(
        withheld_checked,
        "an anchor after the committee change names its record"
    );
    refused.dedup();
    proven.dedup();
    assert!(
        refused.len() <= 1 && refused.iter().all(|n| proven.iter().any(|p| p > n)),
        "only an anchor whose handoff is unrecorded is refused, and later anchors pass: \
         refused {refused:?}, proven {proven:?}"
    );
    assert!(
        proven.len() > 10,
        "anchors after the committee change are proven: {proven:?}"
    );
}

/// Every handoff record PoS holds in `state`, by epoch.
async fn all_records(
    node: &TestNode,
    state: &Bytes,
) -> std::collections::BTreeMap<i64, models::rust::casper::protocol::casper_message::HandoffRecord>
{
    let recorded: Vec<i64> = node
        .runtime_manager
        .recorded_epochs(state)
        .await
        .expect("recorded epochs")
        .into_iter()
        .collect();
    node.runtime_manager
        .handoff_records(state, &recorded)
        .await
        .expect("records")
}

/// The committee a joiner derives from `proof`'s genesis by following the
/// handoff records `node` serves from `state`, a page at a time, up to the
/// epoch the proof names.
async fn followed_page_by_page(
    node: &TestNode,
    state: &Bytes,
    proof: &models::rust::casper::protocol::casper_message::AnchorProof,
    genesis_hash: &Bytes,
    threshold: FtThreshold,
) -> Result<casper::rust::committee_handoff::CommitteeChain, String> {
    use casper::rust::committee_handoff::{records_page, CommitteeChain};

    let mut chain = CommitteeChain::from_genesis(proof, genesis_hash)?;
    let recorded = node
        .runtime_manager
        .recorded_epochs(state)
        .await
        .expect("recorded epochs");
    loop {
        let page = records_page(&recorded, chain.epoch(), proof.last_record_epoch);
        if page.is_empty() {
            return Ok(chain);
        }
        for record in node
            .runtime_manager
            .handoff_records(state, &page)
            .await
            .expect("records")
            .values()
        {
            chain.follow(record, threshold)?;
        }
    }
}

/// The committee of the last epoch `records` name, derived from genesis by
/// verifying each record against the committee before it, as a joiner does.
fn derived_committee(
    genesis: &BlockMessage,
    records: &std::collections::BTreeMap<
        i64,
        models::rust::casper::protocol::casper_message::HandoffRecord,
    >,
    threshold: FtThreshold,
) -> Vec<models::rust::casper::protocol::casper_message::Bond> {
    let mut committee = genesis.body.state.bonds.clone();
    for record in records.values() {
        casper::rust::committee_handoff::verify_record(
            record,
            &committee,
            &casper::rust::committee_handoff::Genesis::of(genesis),
            threshold,
        )
        .expect("each record holds against the committee before it");
        committee = record.committee.clone();
    }
    committee
}

fn by_validator(
    committee: &[models::rust::casper::protocol::casper_message::Bond],
) -> std::collections::BTreeMap<Bytes, shared::rust::token_amount::TokenAmount> {
    committee
        .iter()
        .map(|bond| (bond.validator.clone(), bond.stake.clone()))
        .collect()
}

/// The lowest-stake genesis validator proposes alone, so finality stalls
/// across the epoch change that adds the newcomer; then all three rotate. A
/// 6-block stall leaves the floor in epoch 2 for one rotation, a 12-block one
/// jumps it from epoch 0 to 4. Either way the handoff of epoch 2 is recorded,
/// by one block while each block builds on the last, a joiner deriving
/// committees from genesis reaches the one in force, and the handoff rows go
/// once the finalized floor holds the record.
#[tokio::test]
async fn a_handoff_is_recorded_however_far_a_stalled_floor_jumps() {
    for stall in [6, 12] {
        let (mut nodes, _) = network_with_a_newcomer(1000).await;
        let (threshold, genesis) = threshold_and_genesis(&nodes[0]);
        let mut joinable = false;
        let mut pruned = false;
        let mut carriers = 0;
        for round in 0..stall + MAX_ROUNDS {
            let proposer = if round < stall {
                0
            } else {
                round % GENESIS_VALIDATORS
            };
            let block = nodes[proposer]
                .create_block_unsafe(&[])
                .await
                .expect("block creation");
            if proto_util::handoff_record(&block).is_some_and(|record| record.epoch == 2) {
                carriers += 1;
            }
            admit_everywhere(&mut nodes, &block).await;
            let (dag, lfb) = last_finalized(&nodes[0]);
            let state = &lfb.body.state.post_state_hash;
            let records = all_records(&nodes[0], state).await;
            let in_force = nodes[0]
                .runtime_manager
                .current_committee(state)
                .await
                .expect("committee");
            joinable |= records.contains_key(&2)
                && by_validator(&derived_committee(&genesis, &records, threshold))
                    == by_validator(&in_force);
            pruned = joinable
                && dag
                    .committee_handoffs
                    .handoffs_for(2)
                    .expect("rows")
                    .is_empty();
            if pruned {
                break;
            }
        }
        assert!(
            joinable,
            "after a {stall}-block stall the handoff of epoch 2 is recorded and a joiner \
             reaches the committee in force"
        );
        assert!(
            pruned,
            "after a {stall}-block stall the epoch-2 handoff rows go once recorded"
        );
        assert_eq!(
            carriers, 1,
            "after a {stall}-block stall one block records the handoff of epoch 2"
        );
    }
}

/// Two validators each record the handoff of epoch 2 in blocks that do not
/// see each other, and a third block merges both. Every node accepts all
/// three, and the merged state holds one record of epoch 2, the same on every
/// read.
#[tokio::test]
async fn sibling_blocks_recording_one_handoff_merge_into_one_record() {
    use casper::rust::rholang::runtime::RuntimeOps;

    let (mut nodes, _) = network_with_a_newcomer(1000).await;
    let mut siblings = None;
    for round in 0..MAX_ROUNDS {
        let proposer = round % GENESIS_VALIDATORS;
        let block = nodes[proposer]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        if proto_util::handoff_record(&block).is_some_and(|record| record.epoch == 2) {
            let other = (proposer + 1) % GENESIS_VALIDATORS;
            let sibling = nodes[other]
                .create_block_unsafe(&[])
                .await
                .expect("block creation");
            siblings = Some((proposer, block, sibling));
            break;
        }
        admit_everywhere(&mut nodes, &block).await;
    }
    let (proposer, first, second) = siblings.expect("a block records the handoff of epoch 2");
    assert!(
        proto_util::handoff_record(&second).is_some_and(|record| record.epoch == 2),
        "the sibling, which has not seen the first, records the handoff too"
    );
    for block in [&first, &second] {
        admit_everywhere(&mut nodes, block).await;
    }
    let merger = (proposer + 2) % GENESIS_VALIDATORS;
    let merging = nodes[merger]
        .create_block_unsafe(&[])
        .await
        .expect("block creation");
    assert!(
        [&first, &second]
            .iter()
            .all(|block| merging.header.parents_hash_list.contains(&block.block_hash)),
        "the third block builds on both"
    );
    admit_everywhere(&mut nodes, &merging).await;

    let state = &merging.body.state.post_state_hash;
    let carried =
        [&first, &second].map(|block| proto_util::handoff_record(block).expect("a record").clone());
    let mut read = Vec::new();
    for _ in 0..10 {
        let runtime = nodes[0]
            .runtime_manager
            .spawn_runtime(state)
            .await
            .expect("runtime");
        let mut reads = RuntimeOps::new(runtime);
        let recorded: Vec<i64> = reads
            .recorded_epochs(state)
            .await
            .expect("recorded epochs")
            .into_iter()
            .collect();
        let records = reads
            .handoff_records(state, &recorded)
            .await
            .expect("records");
        assert_eq!(records.len(), 1, "one record: {:?}", records.keys());
        let record = records.get(&2).expect("the record of epoch 2").clone();
        assert!(
            carried.contains(&record),
            "a record one of the blocks carried"
        );
        read.push(record);
    }
    read.dedup();
    assert_eq!(read.len(), 1, "every read finds the same record");
}

/// Two members commit to a recovering validator while the committee changes,
/// so their handoff blocks carry the commitment too. The handoff still counts
/// and is recorded.
#[tokio::test]
async fn a_handoff_made_beside_a_recovery_commitment_is_recorded() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::recovery::sign_intent;
    use models::rust::casper::protocol::casper_message::RecoveryState;

    let (mut nodes, _) = network_with_a_newcomer(1).await;
    let chain = nodes[0].genesis.block_hash.clone();
    let recovering = nodes[0].validator_id_opt.clone().expect("validator");
    let intent = sign_intent(
        &recovering,
        &RecoveryState {
            recovery_id: vec![7; 32].into(),
            anchor_hash: chain.clone(),
        },
        &chain,
    );
    let mut committed_handoffs = 0;
    let mut record = None;
    for round in 0..MAX_ROUNDS {
        let proposer = round % GENESIS_VALIDATORS;
        if proposer != 0 && round < GENESIS_VALIDATORS {
            assert!(nodes[proposer]
                .casper
                .note_recovery_intent(intent.clone())
                .expect("intent"));
        }
        let block = nodes[proposer]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        if !handoffs(&block).is_empty() && block.body.statements.len() > 1 {
            committed_handoffs += 1;
        }
        admit_everywhere(&mut nodes, &block).await;
        if let Some(found) = proto_util::handoff_record(&block) {
            record = Some(found.clone());
            break;
        }
    }

    assert_eq!(
        committed_handoffs, 2,
        "both committers hand off in a block carrying their commitment"
    );
    assert_eq!(record.expect("the handoff is recorded").epoch, 2);
}

/// Three genesis validators; a fourth bonds in the first block. The
/// committee picked at the epoch change at block 4 adds it, so the members
/// of the current committee each hand off epoch 2's committee once, and no
/// handoff names epoch 1, whose committee is genesis's.
#[tokio::test]
async fn each_member_hands_off_a_changed_committee_once_and_a_wrong_handoff_is_invalid() {
    let (mut nodes, _) = network_with_a_newcomer(1000).await;

    let members: HashSet<Bytes> = nodes
        .iter()
        .take(GENESIS_VALIDATORS)
        .map(|node| {
            node.validator_id_opt
                .as_ref()
                .expect("validator")
                .public_key
                .bytes
                .clone()
        })
        .collect();
    let mut made: HashMap<Bytes, Vec<(i64, Bytes)>> = HashMap::new();
    let mut tamper_checked = false;
    let mut all_made_at = None;
    let mut record_block = None;

    for round in 0..MAX_ROUNDS {
        let proposer = round % GENESIS_VALIDATORS;
        let block = nodes[proposer]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        let block_handoffs = handoffs(&block);

        if !tamper_checked {
            if let Some((epoch, root)) = block_handoffs.first().cloned() {
                let judge = (proposer + 1) % GENESIS_VALIDATORS;
                let mut wrong_root = root.to_vec();
                wrong_root[0] ^= 0xff;
                let wrong_root = tampered(&nodes[proposer], &block, Statement::CommitteeHandoff {
                    epoch,
                    committee_root: wrong_root.into(),
                });
                let wrong_epoch = tampered(&nodes[proposer], &block, Statement::CommitteeHandoff {
                    epoch: epoch + 1,
                    committee_root: root,
                });
                for forged in [wrong_root, wrong_epoch] {
                    assert_eq!(
                        verdict_of(&mut nodes[judge], forged).await,
                        Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement))
                    );
                }
                tamper_checked = true;
            }
        }

        if record_block.is_none() && proto_util::handoff_record(&block).is_some() {
            let judge = (proposer + 1) % GENESIS_VALIDATORS;
            let forged = without_signers(&nodes[proposer], &block);
            assert_eq!(
                verdict_of(&mut nodes[judge], forged).await,
                Either::Left(BlockError::Invalid(InvalidBlock::InvalidStatement)),
                "a record without its quorum is invalid"
            );
            record_block = Some(block.clone());
        }

        admit_everywhere(&mut nodes, &block).await;
        made.entry(block.sender.clone())
            .or_default()
            .extend(block_handoffs);
        // Two more rotations after every member's handoff show none repeats.
        if all_made_at.is_none()
            && members
                .iter()
                .all(|member| made.get(member).is_some_and(|h| !h.is_empty()))
        {
            all_made_at = Some(round);
        }
        if record_block.is_some()
            && all_made_at.is_some_and(|at| round >= at + 2 * GENESIS_VALIDATORS)
        {
            break;
        }
    }

    let record_block = record_block.expect("a block records the handoff");
    let record = proto_util::handoff_record(&record_block)
        .expect("the record block carries a record")
        .clone();
    assert_eq!(record.epoch, 2);
    let recorded = all_records(&nodes[0], &record_block.body.state.post_state_hash).await;
    assert_eq!(recorded.get(&2), Some(&record), "PoS holds the record");

    assert!(tamper_checked, "no handoff was made in {MAX_ROUNDS} rounds");
    let roots: HashSet<&Bytes> = made.values().flatten().map(|(_, root)| root).collect();
    assert_eq!(roots.len(), 1, "every handoff names one committee");
    for member in &members {
        assert_eq!(
            made.get(member)
                .map(|h| h.iter().map(|(epoch, _)| *epoch).collect::<Vec<_>>()),
            Some(vec![2]),
            "each member hands off epoch 2 exactly once, and nothing names epoch 1"
        );
    }
}

/// The block where a bond takes effect names the newcomer before any block
/// cites it. A node restoring past that block, while the newcomer has never
/// signed, lands the chain, and the newcomer's slot holds the genesis hash
/// every node seeded it with.
#[tokio::test]
async fn a_restore_past_the_bond_of_a_validator_that_never_signed_lands_the_chain() {
    restore_past_a_never_signed_bond(0).await;
}

/// As above, with a restore window that starts above genesis, so the node
/// holds no block at height 0 when the block naming the newcomer lands.
#[tokio::test]
async fn a_restore_window_above_genesis_lands_past_the_bond_of_a_validator_that_never_signed() {
    restore_past_a_never_signed_bond(2).await;
}

/// Restores the chain from `min_height` up to the last finalized block, after
/// the newcomer's bond took effect while it never signed.
async fn restore_past_a_never_signed_bond(min_height: i64) {
    use std::collections::BTreeMap;

    use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
    use casper::rust::engine::initializing::land_restored_chain;
    use comm::rust::rp::chain_id::ChainIdCell;
    use models::rust::block_hash::BlockHash;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

    let (mut nodes, _) = network_with_a_newcomer(1).await;
    let newcomer = Bytes::copy_from_slice(&DEFAULT_PUB.bytes);
    let mut finalized_with_the_newcomer = 0;
    for round in 0..MAX_ROUNDS {
        let block = nodes[round % GENESIS_VALIDATORS]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        admit_everywhere(&mut nodes, &block).await;
        let (_, lfb) = last_finalized(&nodes[0]);
        if lfb
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == newcomer)
        {
            finalized_with_the_newcomer += 1;
            if finalized_with_the_newcomer == 3 {
                break;
            }
        }
    }
    assert_eq!(
        finalized_with_the_newcomer, 3,
        "the newcomer's bond takes effect in the finalized chain"
    );
    let genesis = nodes[0].genesis.block_hash.clone();
    let (dag, anchor) = last_finalized(&nodes[0]);
    assert_eq!(dag.latest_message_hash(&newcomer), Some(genesis.clone()));
    let mut height_map: BTreeMap<i64, HashSet<BlockHash>> = BTreeMap::new();
    for hash in dag
        .topo_sort(min_height, Some(anchor.body.state.block_number))
        .expect("topological sort")
        .into_iter()
        .flatten()
    {
        let height = dag.lookup_unsafe(&hash).expect("held block").block_number;
        height_map.entry(height).or_default().insert(hash);
    }
    let names_the_newcomer = |hash: &BlockHash| {
        nodes[0]
            .block_store
            .get(hash)
            .expect("block store")
            .expect("window block")
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == newcomer)
    };
    assert_eq!(
        height_map.keys().next() == Some(&0),
        min_height == 0,
        "the window holds genesis only when it starts at height 0"
    );
    assert!(
        height_map.values().flatten().any(names_the_newcomer),
        "the window holds a block whose bonds name the newcomer"
    );

    let mut store = InMemoryStoreManager::new();
    let restored = BlockDagKeyValueStorage::new(&mut store).await.expect("dag");
    land_restored_chain(
        &restored,
        &nodes[0].block_store,
        &genesis,
        &ChainIdCell::known(genesis.clone()),
        &anchor,
        min_height,
        &height_map,
    )
    .expect("the restored chain lands");
    assert_eq!(
        restored
            .get_representation()
            .expect("dag")
            .latest_message_hash(&newcomer),
        Some(genesis),
        "the newcomer's slot holds the genesis hash every node seeded it with"
    );
}
