use casper::rust::casper::MultiParentCasper;
use casper::rust::util::mergeable_channels_gc::{collect_garbage, GcHorizon, GcSweep};
use models::rust::casper::protocol::casper_message::BlockMessage;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

/// Every node that does not hold `block` admits it, then runs a finalizer
/// cycle.
async fn admit_everywhere(nodes: &mut [TestNode], block: &BlockMessage) {
    for node in nodes.iter_mut() {
        if !node.contains(&block.block_hash) {
            let verdict = node
                .add_block(block.clone())
                .await
                .expect("block processing");
            assert!(
                matches!(verdict, Either::Right(_)),
                "block #{} is valid, got {verdict:?}",
                block.body.state.block_number
            );
        }
        node.casper.finalize().await.expect("finalization");
    }
}

/// A node restarts and rebuilds its view from the blocks its DAG records: it
/// decides exactly what it decided before. Block-store GC has collected the
/// bodies of blocks inside the window the view is rebuilt over, so the rebuild
/// reads only the DAG's records of them.
#[tokio::test]
async fn a_restarted_node_rebuilds_the_view_it_had() {
    let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network_with_overrides(genesis.clone(), 4, ShardOverrides {
        max_parent_depth: Some(3),
        deploy_lifespan: Some(4),
        mergeable_channels_gc_depth_buffer: Some(0),
        ..Default::default()
    })
    .await
    .expect("network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let mut first = None;
    for round in 0..24 {
        let block = nodes[round % 4]
            .create_block_unsafe(&[])
            .await
            .expect("block creation");
        admit_everywhere(&mut nodes, &block).await;
        first.get_or_insert(block);
    }
    let first = first.expect("blocks were proposed");

    let node = &nodes[0];
    let mut sweep = GcSweep::default();
    let horizon = GcHorizon {
        enable_block_store_gc: true,
        ..GcHorizon::of(
            node.casper.casper_shard_conf(),
            node.casper.chain_parameters(),
        )
    };
    for _ in 0..100 {
        if node
            .block_store
            .get(&first.block_hash)
            .expect("block store")
            .is_none()
        {
            break;
        }
        collect_garbage(
            &mut sweep,
            &node.block_dag_storage,
            &node.block_store,
            &node.casper.runtime_manager,
            &horizon,
            &node.casper.effective_anchor,
        )
        .await
        .expect("garbage collection");
    }
    let lfb = node.casper.finalize().await.expect("finalization");
    let window = node
        .casper
        .chain_parameters()
        .leaky_bucket
        .retention_window_blocks;
    assert!(
        node.block_store
            .get(&first.block_hash)
            .expect("block store")
            .is_none(),
        "block-store GC collected the first block's body"
    );
    assert!(
        node.block_dag_storage
            .lookup(&first.block_hash)
            .expect("dag read")
            .is_some(),
        "the DAG still records the first block"
    );
    assert!(
        first.body.state.block_number >= lfb.body.state.block_number - window,
        "the first block lies inside the window the view is rebuilt over"
    );
    assert_eq!(
        node.casper.bucket_view.snapshot().reconciled_floor,
        lfb.body.state.block_number,
        "the view is reconciled at the adopted floor"
    );
    let own = Bytes::copy_from_slice(
        &node
            .validator_id_opt
            .as_ref()
            .expect("validator")
            .public_key
            .bytes,
    );
    let before = node.casper.bucket_view.proposal(&own);
    assert_eq!(
        before.overflow.len(),
        4,
        "before the restart the view tracks the committee"
    );

    let restarted = nodes.remove(0).reopen(&genesis).await;
    assert_eq!(
        restarted.casper.bucket_view.proposal(&own),
        before,
        "the rebuilt view decides as the view it replaces did"
    );
}
