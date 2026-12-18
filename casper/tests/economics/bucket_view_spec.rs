use casper::rust::casper::MultiParentCasper;
use prost::bytes::Bytes;

use super::support::admit_everywhere;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// A node restarts and rebuilds its view from the blocks its DAG records over
/// the retention window: it decides exactly what it decided before.
#[tokio::test]
async fn a_restarted_node_rebuilds_the_view_it_had() {
    let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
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
    let lfb = node.casper.finalize().await.expect("finalization");
    let window = node
        .casper
        .chain_parameters()
        .leaky_bucket
        .retention_window_blocks;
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
