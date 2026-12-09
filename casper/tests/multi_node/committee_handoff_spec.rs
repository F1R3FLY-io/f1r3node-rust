use std::collections::{HashMap, HashSet};

use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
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
        .map(|statement| match statement {
            Statement::CommitteeHandoff {
                epoch,
                committee_root,
            } => (*epoch, committee_root.clone()),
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
            for node in nodes.iter_mut() {
                if !node.contains(&block.block_hash) {
                    assert_eq!(
                        verdict_of(node, block.clone()).await,
                        Either::Right(ValidBlock::Valid)
                    );
                }
            }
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

/// A block owes the handoffs of its floor's epoch and the next, and no block
/// built after the last finalized block has a floor below that block's. So
/// handoff rows must stay while the floor of the last finalized block is in
/// their epoch, even after the block itself has passed into the next one.
#[tokio::test]
async fn handoff_rows_stay_while_the_finalized_floor_is_in_their_epoch() {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::finality::floor::floor_of_block;
    use casper::rust::safety::clique_oracle::FtThreshold;

    let (mut nodes, _) = network_with_a_newcomer(1000).await;
    let ftt = FtThreshold::from_ppm(
        nodes[0]
            .casper
            .casper_shard_conf()
            .fault_tolerance_threshold_ppm,
    );
    let epoch = |height: i64| height / i64::from(EPOCH_LENGTH);
    let mut rows_made = 0;
    let mut crossed = false;
    for round in 0..MAX_ROUNDS {
        let proposer = round % GENESIS_VALIDATORS;
        let floor_before = {
            let dag = nodes[proposer]
                .block_dag_storage
                .get_representation()
                .expect("dag");
            floor_of_block(
                &dag,
                &nodes[proposer].block_store,
                &dag.last_finalized_block(),
                ftt,
            )
            .await
            .expect("finalized floor")
            .block_number
        };
        let block = nodes[proposer]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        for node in nodes.iter_mut() {
            if !node.contains(&block.block_hash) {
                assert_eq!(
                    verdict_of(node, block.clone()).await,
                    Either::Right(ValidBlock::Valid)
                );
            }
        }
        let dag = nodes[0]
            .block_dag_storage
            .get_representation()
            .expect("dag");
        let own_floor = floor_of_block(&dag, &nodes[0].block_store, &block.block_hash, ftt)
            .await
            .expect("block floor");
        assert!(
            own_floor.block_number >= floor_before,
            "block #{} has floor {} below its proposer's finalized floor {}",
            block.body.state.block_number,
            own_floor.block_number,
            floor_before
        );

        let lfb = dag.last_finalized_block();
        let lfb_height = dag.lookup(&lfb).expect("lookup").expect("lfb").block_number;
        let floor = floor_of_block(&dag, &nodes[0].block_store, &lfb, ftt)
            .await
            .expect("finalized floor");
        let rows = dag.committee_handoffs.handoffs_for(2).expect("rows").len();
        rows_made = rows_made.max(rows);
        if epoch(floor.block_number) <= 2 {
            assert_eq!(
                rows, rows_made,
                "epoch-2 handoff rows were pruned while the finalized floor (#{}) is in epoch 2 \
                 and the last finalized block is #{}",
                floor.block_number, lfb_height
            );
            crossed |= epoch(lfb_height) > 2;
        } else if crossed {
            break;
        }
    }
    assert!(rows_made > 0, "no epoch-2 handoff was made");
    assert!(
        crossed,
        "the last finalized block never passed into epoch 3 while its floor was in epoch 2"
    );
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

        for node in nodes.iter_mut() {
            if node.contains(&block.block_hash) {
                continue;
            }
            assert_eq!(
                verdict_of(node, block.clone()).await,
                Either::Right(ValidBlock::Valid),
                "every node accepts block #{} with handoffs {:?}",
                block.body.state.block_number,
                block_handoffs
            );
        }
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
    let recorded = nodes[0]
        .runtime_manager
        .handoff_records(&record_block.body.state.post_state_hash)
        .await
        .expect("handoff records");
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
