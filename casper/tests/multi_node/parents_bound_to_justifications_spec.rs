use std::collections::HashMap;

use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::blocks::proposer::block_creator;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::DeploySelection;
use casper::rust::casper::{Casper, MultiParentCasper};
use casper::rust::chain_parameters::WindowBasis;
use casper::rust::economics::bucket_view::LeakyBucketProposal;
use casper::rust::util::mergeable_channels_gc::{collect_garbage, GcHorizon, GcSweep};
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::BlockMessage;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::token_amount::TokenAmount;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

const DEPLOY_LIFESPAN: i64 = 4;
const MAX_PARENT_DEPTH: i32 = 8;
const GC_DEPTH_BUFFER: i32 = 1;

const PRUNING: usize = 0;
const ARCHIVE: usize = 1;
const ATTACKER: usize = 3;

fn equal_stakes(validators: Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount> {
    validators
        .into_iter()
        .map(|validator| (validator, 10u64.into()))
        .collect()
}

/// A genesis whose retention window is the parent depth plus the lifespan:
/// an epoch no longer than the lifespan keeps the window at that depth, so
/// block-store GC reaches the old blocks the tests build on.
async fn windowed_genesis() -> GenesisContext {
    let mut parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4));
    let pos = &mut parameters.2.proof_of_stake;
    pos.max_parent_depth = MAX_PARENT_DEPTH;
    pos.deploy_lifespan = DEPLOY_LIFESPAN;
    pos.epoch_length = DEPLOY_LIFESPAN as i32;
    pos.quarantine_length = WindowBasis {
        max_parent_depth: pos.max_parent_depth,
        deploy_lifespan: pos.deploy_lifespan,
        epoch_length: pos.epoch_length,
    }
    .minimum_quarantine() as i32;
    GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis")
}

async fn propose_to_all(nodes: &mut [TestNode], proposer: usize) {
    let block = nodes[proposer]
        .create_block_unsafe(&[])
        .await
        .expect("block creation");
    for node in nodes.iter_mut() {
        let verdict = node.add_block(block.clone()).await.expect("process");
        assert!(
            matches!(verdict, Either::Right(ValidBlock::Valid)),
            "honest block #{} refused: {verdict:?}",
            block.body.state.block_number
        );
        node.casper.finalize().await.expect("finalize");
    }
}

#[tokio::test]
async fn a_block_whose_parent_is_older_than_what_it_cites_is_invalid_on_every_node() {
    let genesis = windowed_genesis().await;
    let mut nodes = TestNode::create_network_with_overrides(genesis, 4, ShardOverrides {
        synchrony_constraint_threshold: Some(0.0),
        finalization_rate: Some(0),
        max_parent_depth: Some(MAX_PARENT_DEPTH),
        deploy_lifespan: Some(DEPLOY_LIFESPAN),
        mergeable_channels_gc_depth_buffer: Some(GC_DEPTH_BUFFER),
        own_rspace: true,
        ..Default::default()
    })
    .await
    .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    for _ in 0..15 {
        for proposer in 0..4 {
            propose_to_all(&mut nodes, proposer).await;
        }
    }

    let ancient: BlockMessage = {
        let dag = nodes[ATTACKER].casper.block_dag().await.expect("dag");
        let level = dag.topo_sort(3, Some(3)).expect("topo sort");
        let hash = level
            .into_iter()
            .flatten()
            .next()
            .expect("a block at height 3");
        nodes[ATTACKER].block_store.get(&hash).unwrap().unwrap()
    };

    let mut snapshot = nodes[ATTACKER]
        .casper
        .get_snapshot()
        .await
        .expect("snapshot");
    snapshot.parents = vec![ancient.clone()];
    snapshot.max_block_num = ancient.body.state.block_number;
    let validator = nodes[ATTACKER].casper.get_validator().expect("validator");
    let created = block_creator::create(
        &snapshot,
        &validator,
        None,
        nodes[ATTACKER].deploy_storage.clone(),
        nodes[ATTACKER].rejected_deploy_buffer.clone(),
        &nodes[ATTACKER].runtime_manager.clone(),
        &mut nodes[ATTACKER].block_store.clone(),
        DeploySelection::StandardAllowEmpty,
        LeakyBucketProposal::abstaining().fixed(),
    )
    .await
    .expect("block creation");
    let BlockCreatorResult::Created(dishonest, ..) = created else {
        panic!("the attacker's block was not created: {created:?}");
    };
    assert_eq!(dishonest.header.parents_hash_list, vec![ancient
        .block_hash
        .clone()]);

    let conf = GcHorizon {
        enable_block_store_gc: true,
        ..GcHorizon::of(
            nodes[PRUNING].casper.casper_shard_conf(),
            nodes[PRUNING].casper.chain_parameters(),
        )
    };
    let mut sweep = GcSweep::default();
    for _ in 0..200 {
        collect_garbage(
            &mut sweep,
            &nodes[PRUNING].block_dag_storage,
            &nodes[PRUNING].block_store,
            &nodes[PRUNING].casper.runtime_manager,
            &conf,
            &nodes[PRUNING].casper.effective_anchor,
        )
        .await
        .expect("block-store GC");
    }
    assert!(
        nodes[PRUNING]
            .block_store
            .get(&ancient.block_hash)
            .unwrap()
            .is_none(),
        "the pruning node's GC must have removed the ancient parent's body"
    );

    for node in [ARCHIVE, PRUNING] {
        let verdict = nodes[node]
            .add_block(dishonest.clone())
            .await
            .expect("process");
        assert!(
            matches!(
                verdict,
                Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents))
            ),
            "node {node} judged a block at #4 with parent #3 as {verdict:?}"
        );
    }

    let honest = nodes[ARCHIVE]
        .create_block_unsafe(&[])
        .await
        .expect("the archive validator's next block");
    assert!(
        honest
            .justifications
            .iter()
            .all(|j| j.latest_block_hash != dishonest.block_hash),
        "a refused block is never cited"
    );
    let verdict = nodes[PRUNING].add_block(honest).await.expect("process");
    assert!(
        matches!(verdict, Either::Right(ValidBlock::Valid)),
        "the pruning node keeps accepting the archive validator's blocks: {verdict:?}"
    );
}

#[tokio::test]
async fn a_block_on_a_twin_of_the_block_it_justifies_is_invalid_on_every_node() {
    use models::rust::casper::protocol::casper_message::Justification;

    const TWINNER: usize = 2;
    let genesis = windowed_genesis().await;
    let mut nodes = TestNode::create_network_with_overrides(genesis, 4, ShardOverrides {
        synchrony_constraint_threshold: Some(0.0),
        finalization_rate: Some(0),
        max_parent_depth: Some(MAX_PARENT_DEPTH),
        deploy_lifespan: Some(DEPLOY_LIFESPAN),
        mergeable_channels_gc_depth_buffer: Some(GC_DEPTH_BUFFER),
        own_rspace: true,
        ..Default::default()
    })
    .await
    .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    for _ in 0..2 {
        for proposer in 0..4 {
            propose_to_all(&mut nodes, proposer).await;
        }
    }
    let before = nodes[TWINNER]
        .casper
        .get_snapshot()
        .await
        .expect("the twinner's snapshot");
    let latest = nodes[TWINNER]
        .create_block_unsafe(&[])
        .await
        .expect("the twinner's last block");
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let identity = nodes[TWINNER].casper.get_validator().expect("validator");
    let twin_created = block_creator::create(
        &before,
        &identity,
        None,
        nodes[TWINNER].deploy_storage.clone(),
        nodes[TWINNER].rejected_deploy_buffer.clone(),
        &nodes[TWINNER].runtime_manager.clone(),
        &mut nodes[TWINNER].block_store.clone(),
        DeploySelection::StandardAllowEmpty,
        LeakyBucketProposal::abstaining().fixed(),
    )
    .await
    .expect("twin creation");
    let BlockCreatorResult::Created(twin, ..) = twin_created else {
        panic!("the twin was not created: {twin_created:?}");
    };
    for node in nodes.iter_mut() {
        node.add_block(latest.clone())
            .await
            .expect("process latest");
    }
    assert_ne!(twin.block_hash, latest.block_hash);
    assert_eq!(twin.seq_num, latest.seq_num);
    for node in nodes.iter_mut() {
        let _ = node.add_block(twin.clone()).await;
    }

    for _ in 0..15 {
        for proposer in [0usize, 1, 3] {
            let block = nodes[proposer]
                .create_block_unsafe(&[])
                .await
                .expect("block creation");
            for node in nodes.iter_mut() {
                node.add_block(block.clone()).await.expect("process");
                node.casper.finalize().await.expect("finalize");
            }
        }
    }

    let mut snapshot = nodes[ATTACKER]
        .casper
        .get_snapshot()
        .await
        .expect("snapshot");
    snapshot.parents = vec![twin.clone()];
    snapshot.max_block_num = twin.body.state.block_number;
    let twinner = identity.public_key.bytes.clone();
    snapshot.justifications.retain(|j| j.validator != twinner);
    snapshot.justifications.insert(Justification {
        validator: twinner.clone(),
        latest_block_hash: latest.block_hash.clone(),
    });
    let validator = nodes[ATTACKER].casper.get_validator().expect("validator");
    let created = block_creator::create(
        &snapshot,
        &validator,
        None,
        nodes[ATTACKER].deploy_storage.clone(),
        nodes[ATTACKER].rejected_deploy_buffer.clone(),
        &nodes[ATTACKER].runtime_manager.clone(),
        &mut nodes[ATTACKER].block_store.clone(),
        DeploySelection::StandardAllowEmpty,
        LeakyBucketProposal::abstaining().fixed(),
    )
    .await
    .expect("block creation");
    let BlockCreatorResult::Created(dishonest, ..) = created else {
        panic!("the attacker's block was not created: {created:?}");
    };

    let conf = GcHorizon {
        enable_block_store_gc: true,
        ..GcHorizon::of(
            nodes[PRUNING].casper.casper_shard_conf(),
            nodes[PRUNING].casper.chain_parameters(),
        )
    };
    let mut sweep = GcSweep::default();
    for _ in 0..200 {
        collect_garbage(
            &mut sweep,
            &nodes[PRUNING].block_dag_storage,
            &nodes[PRUNING].block_store,
            &nodes[PRUNING].casper.runtime_manager,
            &conf,
            &nodes[PRUNING].casper.effective_anchor,
        )
        .await
        .expect("block-store GC");
    }

    for node in [ARCHIVE, PRUNING] {
        let verdict = nodes[node]
            .add_block(dishonest.clone())
            .await
            .expect("process");
        assert!(
            matches!(
                verdict,
                Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents))
            ),
            "node {node} judged a block on a twin of the block it justifies as {verdict:?}"
        );
    }
}

/// A validator signs its first block as its term ends: the block's bonds
/// leave it out, and it covers every other latest message, so it is the only
/// main parent. The next block does not cite its sender, and every block it
/// does cite was made before the sender had signed. The shard builds on it
/// and finalizes past it.
#[tokio::test]
async fn a_shard_builds_on_the_first_block_of_a_validator_whose_term_ended_with_it() {
    use casper::rust::util::construct_deploy;

    const LEAVING: usize = 3;
    let mut parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4));
    parameters.2.proof_of_stake.epoch_length = 4;
    for vault in parameters.2.vaults.iter_mut() {
        vault.initial_balance = 100_000_000u64.into();
    }
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network(genesis, 4, Some(0.0), None, None, None)
        .await
        .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let leaving = nodes[LEAVING].casper.get_validator().expect("validator");
    let withdraw = construct_deploy::source_deploy_now_full(
        r#"new rl(`rho:registry:lookup`), posCh, deployerId(`rho:system:deployerId`), ret in {
             rl!(`rho:system:pos`, *posCh) |
             for (@(_, pos) <- posCh) { @pos!("withdraw", *deployerId, *ret) }
           }"#
        .to_string(),
        None,
        None,
        Some(leaving.private_key.clone()),
        None,
        Some(shard_id),
    )
    .expect("deploy");
    let block = nodes[0]
        .create_block_unsafe(&[withdraw])
        .await
        .expect("block creation");
    assert!(!block.body.deploys[0].is_failed, "the withdrawal succeeds");
    for node in nodes.iter_mut() {
        node.add_block(block.clone()).await.expect("process");
    }

    let bonded_in = |block: &BlockMessage| {
        block
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == leaving.public_key.bytes)
    };
    let mut first = None;
    for round in 0..40 {
        let candidate = nodes[LEAVING]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        if !bonded_in(&candidate) {
            first = Some(candidate);
            break;
        }
        propose_to_all(&mut nodes, round % 3).await;
    }
    let first = first.expect("the validator's term ends");
    assert_eq!(first.seq_num, 1);
    for node in nodes.iter_mut() {
        let verdict = node.add_block(first.clone()).await.expect("process");
        assert!(
            matches!(verdict, Either::Right(ValidBlock::Valid)),
            "its first block: {verdict:?}"
        );
    }

    for round in 0..12 {
        propose_to_all(&mut nodes, round % 3).await;
    }
    for node in &nodes {
        let dag = node.casper.block_dag().await.expect("dag");
        assert!(
            dag.is_finalized(&first.block_hash).expect("finality"),
            "the shard finalizes past it"
        );
    }
}
