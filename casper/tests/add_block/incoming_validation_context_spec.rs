use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::casper::Casper;
use casper::rust::util::construct_deploy;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

#[tokio::test]
async fn incoming_validation_context_preserves_verdicts() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network_with_overrides(genesis, 3, ShardOverrides {
        own_rspace: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let deploy = construct_deploy::basic_deploy_data(0, None, Some(shard_id)).unwrap();
    let block = nodes[0].create_block_unsafe(&[deploy]).await.unwrap();
    let baseline = &nodes[1].casper;
    let incoming = &nodes[2].casper;
    let post_state = Blake2b256Hash::from_bytes_prost(&block.body.state.post_state_hash);
    assert!(nodes[0].runtime_manager.has_root(&post_state).unwrap());
    assert!(!nodes[1].runtime_manager.has_root(&post_state).unwrap());
    assert!(!nodes[2].runtime_manager.has_root(&post_state).unwrap());

    let mut snapshot = baseline.get_snapshot().await.unwrap();
    let conventional = baseline.validate(&block, &mut snapshot).await.unwrap();
    assert_eq!(conventional, Either::Right(ValidBlock::Valid));
    assert!(nodes[1].runtime_manager.has_root(&post_state).unwrap());
    assert!(!nodes[2].runtime_manager.has_root(&post_state).unwrap());
    assert_eq!(
        incoming
            .validate_incoming(&block)
            .await
            .unwrap()
            .verdict
            .unwrap(),
        conventional
    );
    assert!(nodes[2].runtime_manager.has_root(&post_state).unwrap());

    let mut foreign = block.clone();
    foreign.shard_id = "another-shard".to_owned();
    assert_eq!(
        incoming
            .validate_incoming(&foreign)
            .await
            .unwrap()
            .verdict
            .unwrap(),
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidShardId))
    );

    let mut orphan = block;
    let missing = Bytes::from(vec![7; 32]);
    orphan.header.parents_hash_list = vec![missing.clone()];
    assert_eq!(
        incoming
            .validate_incoming(&orphan)
            .await
            .unwrap()
            .verdict
            .unwrap(),
        Either::Left(BlockError::Undecidable(missing))
    );
}

#[tokio::test]
async fn incoming_validation_context_ignores_an_unrelated_proposal_candidate() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network(genesis, 2, None, None, None, None)
        .await
        .unwrap();
    let sender_deploy =
        construct_deploy::basic_deploy_data(0, None, Some(shard_id.clone())).unwrap();
    let receiver_deploy = construct_deploy::basic_deploy_data(1, None, Some(shard_id)).unwrap();
    let block = nodes[0]
        .create_block_unsafe(&[sender_deploy])
        .await
        .unwrap();
    let receiver = &mut nodes[1];
    let unrelated = receiver
        .add_block_from_deploys(&[receiver_deploy])
        .await
        .unwrap();
    assert!(!block
        .header
        .parents_hash_list
        .contains(&unrelated.block_hash));
    assert!(receiver.block_store.remove_if_matches(&unrelated).unwrap());
    assert!(receiver.casper.get_snapshot().await.is_err());

    assert_eq!(
        receiver.process_block(block.clone()).await.unwrap(),
        Either::Right(ValidBlock::Valid)
    );
    assert!(receiver.casper.dag_contains(&block.block_hash).unwrap());
}
