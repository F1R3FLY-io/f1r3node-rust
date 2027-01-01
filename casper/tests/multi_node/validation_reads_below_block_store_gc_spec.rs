use std::collections::{BTreeMap, HashMap};

use casper::rust::block_status::ValidBlock;
use casper::rust::casper::MultiParentCasper;
use casper::rust::finality::floor::{finalized_floor_with_candidates, floor_of_block};
use casper::rust::safety::clique_oracle::FtThreshold;
use casper::rust::util::construct_deploy;
use casper::rust::util::mergeable_channels_gc::{collect_garbage, GcProgress, GcSweep};
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use rspace_plus_plus::rspace::history::Either;
use shared::rust::token_amount::TokenAmount;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

const DEPLOY_LIFESPAN: i64 = 4;
const MAX_PARENT_DEPTH: i32 = 8;
const GC_DEPTH_BUFFER: i32 = 1;

const X: usize = 0;
const Y: usize = 1;
const Z: usize = 2;
const W: usize = 3;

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
    node.casper.finalize().await.expect("finalize");
}

async fn propose_to(nodes: &mut [TestNode], proposer: usize, recipients: &[usize]) -> BlockMessage {
    propose_with_to(nodes, proposer, &[], recipients).await
}

async fn propose_with_to(
    nodes: &mut [TestNode],
    proposer: usize,
    deploys: &[Signed<DeployData>],
    recipients: &[usize],
) -> BlockMessage {
    let block = nodes[proposer]
        .create_block_unsafe(deploys)
        .await
        .expect("block creation");
    admit(&mut nodes[proposer], &block).await;
    for &index in recipients {
        if index != proposer {
            admit(&mut nodes[index], &block).await;
        }
    }
    block
}

async fn floor_number(node: &TestNode, block_hash: &BlockHash) -> i64 {
    let dag = node.casper.block_dag().await.expect("dag");
    floor_of_block(
        &dag,
        &node.block_store,
        block_hash,
        FtThreshold::from_ppm(
            node.casper
                .casper_shard_conf()
                .fault_tolerance_threshold_ppm,
        ),
    )
    .await
    .expect("floor")
    .block_number
}

async fn lowest_latest_floor(node: &TestNode) -> i64 {
    let dag = node.casper.block_dag().await.expect("dag");
    let mut lowest = i64::MAX;
    for hash in dag.latest_message_hashes().values() {
        lowest = lowest.min(floor_number(node, hash).await);
    }
    lowest
}

async fn settled_probe_reads(node: &TestNode, block: &BlockMessage) -> Vec<(i64, BlockHash)> {
    let dag = node.casper.block_dag().await.expect("dag");
    let latest: BTreeMap<_, _> = block
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    let (_, settled) = finalized_floor_with_candidates(
        &dag,
        &node.block_store,
        &block.header.parents_hash_list,
        &latest,
        FtThreshold::from_ppm(
            node.casper
                .casper_shard_conf()
                .fault_tolerance_threshold_ppm,
        ),
    )
    .await
    .expect("settled floors");
    let mut reads = Vec::new();
    for floor in settled {
        let bound = floor.block_number - DEPLOY_LIFESPAN;
        let mut cursor = floor.hash.clone();
        loop {
            let meta = dag.lookup(&cursor).expect("lookup").expect("held metadata");
            reads.push((meta.block_number, cursor.clone()));
            if meta.block_number < bound {
                break;
            }
            cursor = if !meta.merge_base.is_empty() {
                meta.merge_base.clone()
            } else if meta.parents.len() == 1 {
                meta.parents[0].clone()
            } else {
                break;
            };
        }
    }
    reads
}

async fn run_block_store_gc(node: &TestNode) {
    let mut conf = node.casper.casper_shard_conf().clone();
    conf.enable_block_store_gc = true;
    let mut sweep = GcSweep::default();
    for _ in 0..200 {
        let progress = collect_garbage(
            &mut sweep,
            &node.block_dag_storage,
            &node.block_store,
            &node.casper.runtime_manager,
            &conf,
            &node.casper.effective_anchor,
        )
        .await
        .expect("block-store GC");
        if matches!(progress, GcProgress::Complete { .. }) {
            return;
        }
    }
    panic!("block-store GC did not finish");
}

#[tokio::test]
async fn a_silent_signer_can_return_before_old_citations_release_the_gc_window() {
    fn stakes(validators: Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount> {
        validators
            .into_iter()
            .enumerate()
            .map(|(i, key)| (key, if i == W { 1u64 } else { 10u64 }.into()))
            .collect()
    }

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(stakes), Some(4)),
        ))
        .await
        .unwrap();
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
    .unwrap();
    for node in &mut nodes {
        node.allow_empty_blocks = true;
    }
    let all = [X, Y, Z, W];
    let live = [X, Y, Z];
    let mut warm = Vec::new();
    for proposer in all.into_iter().cycle().take(28) {
        warm.push(propose_to(&mut nodes, proposer, &all).await);
    }
    let old = &warm[27];
    let protected = &warm[24];
    let mut missed = Vec::new();
    for proposer in live.into_iter().cycle().take(30) {
        missed.push(propose_to(&mut nodes, proposer, &live).await);
    }
    let dag = nodes[X].casper.block_dag().await.unwrap();
    let local = floor_number(&nodes[X], &dag.last_finalized_block()).await;
    let depth = i64::from(MAX_PARENT_DEPTH + GC_DEPTH_BUFFER) + DEPLOY_LIFESPAN;
    assert!(local - protected.body.state.block_number > depth);
    assert!(dag.is_finalized(&protected.block_hash).unwrap());
    assert_eq!(
        dag.latest_message_hash(&old.sender).as_ref(),
        Some(&old.block_hash)
    );
    drop(dag);
    run_block_store_gc(&nodes[X]).await;
    let held = |node: &TestNode, block: &BlockMessage| {
        node.block_store.get(&block.block_hash).unwrap().is_some()
    };
    assert!(
        !held(&nodes[X], &warm[0]),
        "GC must have deleted older bodies"
    );
    assert!(held(&nodes[X], protected));

    let first = propose_to(&mut nodes, W, &[W]).await;
    let reads = settled_probe_reads(&nodes[X], &first).await;
    assert!(!reads.is_empty());
    for (height, hash) in reads {
        assert!(
            nodes[X].block_store.get(&hash).unwrap().is_some(),
            "missing body at {height}"
        );
    }
    for peer in live {
        admit(&mut nodes[peer], &first).await;
    }
    for block in missed {
        admit(&mut nodes[W], &block).await;
    }
    for proposer in [W, X, Y, W, X, Y] {
        propose_to(&mut nodes, proposer, &all).await;
    }
    assert!(lowest_latest_floor(&nodes[X]).await - protected.body.state.block_number > depth);
    let dag = nodes[X].casper.block_dag().await.unwrap();
    let z = nodes[Z].validator_id_opt.as_ref().unwrap();
    let hash = dag.latest_message_hash(&z.public_key.bytes).unwrap();
    assert!(dag
        .lookup_unsafe(&hash)
        .unwrap()
        .justifications
        .iter()
        .any(|j| j.latest_block_hash == old.block_hash));
    drop(dag);
    run_block_store_gc(&nodes[X]).await;
    assert!(held(&nodes[X], protected), "Z still cites the old view");

    for proposer in all.into_iter().cycle().take(12) {
        propose_to(&mut nodes, proposer, &all).await;
    }
    run_block_store_gc(&nodes[X]).await;
    assert!(
        !held(&nodes[X], protected),
        "the released body should be collected"
    );
}

#[tokio::test]
async fn a_block_citing_a_lagging_floor_parent_is_judged_after_block_store_gc() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(equal_stakes), Some(4)),
        ))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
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
    let all = [X, Y, Z, W];

    for _ in 0..6 {
        for proposer in all {
            propose_to(&mut nodes, proposer, &all).await;
        }
    }

    for round in 0..16 {
        let proposer = if round % 2 == 0 { X } else { Y };
        propose_to(&mut nodes, proposer, &[X, Y]).await;
    }
    let x_tip = nodes[X]
        .block_dag_storage
        .get_representation()
        .expect("dag")
        .get_max_height();
    let deploy = construct_deploy::source_deploy_now(
        "@1!(1)".to_string(),
        None,
        Some(x_tip - 1),
        Some(shard_id.clone()),
    )
    .expect("deploy");
    let p = propose_with_to(&mut nodes, X, &[deploy], &[X]).await;
    assert!(
        p.body.deploys.len() == 1 && !p.body.deploys[0].is_failed,
        "P must carry one applied user deploy; it carries {}",
        p.body.deploys.len()
    );
    let p_floor = floor_number(&nodes[X], &p.block_hash).await;

    let stalled: Vec<BlockMessage> = {
        let dag = nodes[X].casper.block_dag().await.expect("dag");
        let mut hashes: Vec<_> = dag
            .topo_sort(0, None)
            .expect("topo sort")
            .into_iter()
            .flatten()
            .collect();
        hashes.retain(|hash| !nodes[Z].contains(hash) && *hash != p.block_hash);
        hashes
            .iter()
            .map(|hash| nodes[X].block_store.get(hash).unwrap().unwrap())
            .collect()
    };
    for block in &stalled {
        admit(&mut nodes[Z], block).await;
        admit(&mut nodes[W], block).await;
    }

    for proposer in [Z, W, Y, Z] {
        propose_to(&mut nodes, proposer, &all).await;
    }
    let w_last = propose_to(&mut nodes, W, &[Y, Z, W]).await;
    admit(&mut nodes[Z], &p).await;
    admit(&mut nodes[W], &p).await;
    propose_to(&mut nodes, X, &[X, Z, W]).await;
    admit(&mut nodes[X], &w_last).await;

    admit(&mut nodes[Y], &p).await;
    let b = nodes[Y]
        .create_block_unsafe(&[])
        .await
        .expect("block creation");
    assert!(
        b.header.parents_hash_list.contains(&p.block_hash),
        "B must cite X's lagging block P as a parent"
    );

    admit(&mut nodes[Z], &b).await;

    let x_anchor = lowest_latest_floor(&nodes[X]).await;
    let horizon = i64::from(MAX_PARENT_DEPTH) + i64::from(GC_DEPTH_BUFFER) + DEPLOY_LIFESPAN;
    let walk_floor = p_floor - DEPLOY_LIFESPAN;
    assert!(
        x_anchor - horizon > walk_floor,
        "X's GC line {} must sit above the walk bound {} (floor(P) = {p_floor}, \
         X's lowest latest floor = {x_anchor})",
        x_anchor - horizon,
        walk_floor
    );

    let held_before_gc: Vec<BlockHash> = nodes[X]
        .casper
        .block_dag()
        .await
        .expect("dag")
        .topo_sort(0, None)
        .expect("topo sort")
        .into_iter()
        .flatten()
        .filter(|hash| nodes[X].block_store.get(hash).unwrap().is_some())
        .collect();

    run_block_store_gc(&nodes[X]).await;

    let removed = held_before_gc
        .iter()
        .filter(|hash| nodes[X].block_store.get(hash).unwrap().is_none())
        .count();
    assert!(removed > 0, "X's block-store GC must have removed bodies");

    let reads = settled_probe_reads(&nodes[X], &b).await;
    let deleted_reads: Vec<(i64, String)> = reads
        .iter()
        .filter(|(_, hash)| nodes[X].block_store.get(hash).unwrap().is_none())
        .map(|(height, hash)| (*height, hex::encode(&hash[..5])))
        .collect();
    assert!(
        deleted_reads.is_empty(),
        "X's block-store GC removed bodies the settled-floor probe reads for B: {deleted_reads:?}; \
         walk bound {walk_floor}, latest-floor GC line {}",
        x_anchor - horizon
    );

    let verdict = nodes[X].add_block(b.clone()).await.expect("process");
    assert!(
        matches!(verdict, Either::Right(ValidBlock::Valid)),
        "X must judge B valid after its own block-store GC; got {verdict:?}"
    );
}
