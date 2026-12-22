use std::sync::atomic::Ordering;

use casper::rust::api::block_api::{
    BlockAPI, BlockNotFoundError, BlockPrunedError, BlockUnavailableError,
    ExploratoryDeployBusyError, ExploratoryDeployReadOnlyError, InvalidHashError,
};
use casper::rust::casper::Casper;
use models::rhoapi::expr::ExprInstance;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn state_query_reads_the_verified_body_once() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let nodes = TestNode::create_network(genesis.clone(), 1, None, None, None, Some(1))
        .await
        .unwrap();
    let node = nodes.last().unwrap();
    let hash = hex::encode(&genesis.genesis_block.block_hash);
    for target in [None, Some(hash.clone())] {
        let before = node.block_store.test_body_reads();
        let (data, block, _) = BlockAPI::exploratory_deploy(
            &node.engine_cell,
            "new ret in {ret!(7)}".into(),
            target,
            false,
            false,
            None,
            Vec::new(),
        )
        .await
        .unwrap();
        assert_eq!(block.block_hash, hash);
        assert_eq!(
            block.block_number,
            genesis.genesis_block.body.state.block_number
        );
        assert_eq!(data.len(), 1);
        assert_eq!(data[0].exprs[0].expr_instance, Some(ExprInstance::GInt(7)));
        assert_eq!(node.block_store.test_body_reads() - before, 1);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn state_query_preserves_target_errors_and_busy_precedence() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let nodes = TestNode::create_network(genesis.clone(), 1, None, None, None, Some(1))
        .await
        .unwrap();
    let node = nodes.last().unwrap();
    let hash = hex::encode(&genesis.genesis_block.block_hash);
    let mut permits = Vec::new();
    while let Some(permit) = node.runtime_manager.try_acquire_exploratory_deploy_permit() {
        permits.push(permit);
    }
    for target in ["1", "zzzzzz"] {
        let error = BlockAPI::exploratory_deploy(
            &node.engine_cell,
            "Nil".into(),
            Some(target.into()),
            false,
            false,
            None,
            Vec::new(),
        )
        .await
        .unwrap_err();
        assert!(error.downcast_ref::<InvalidHashError>().is_some());
    }
    let error = BlockAPI::exploratory_deploy(
        &node.engine_cell,
        "Nil".into(),
        Some("ff".repeat(32)),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .unwrap_err();
    assert!(error.downcast_ref::<BlockNotFoundError>().is_some());
    let error = BlockAPI::exploratory_deploy(
        &node.engine_cell,
        "Nil".into(),
        Some(hash.clone()),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .unwrap_err();
    assert!(error.downcast_ref::<ExploratoryDeployBusyError>().is_some());
    let prefix = hash[..6].to_string();
    let error = BlockAPI::exploratory_deploy(
        &node.engine_cell,
        "Nil".into(),
        Some(prefix.clone()),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .unwrap_err();
    assert!(error.downcast_ref::<ExploratoryDeployBusyError>().is_some());
    drop(permits);
    let (_, block, _) = BlockAPI::exploratory_deploy(
        &node.engine_cell,
        "Nil".into(),
        Some(prefix),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .unwrap();
    assert_eq!(block.block_hash, hash);
    let stored = node
        .block_store
        .get(&genesis.genesis_block.block_hash)
        .unwrap()
        .unwrap();
    assert!(node.block_store.remove_if_matches(&stored).unwrap());
    node.casper
        .effective_anchor_handle()
        .store(-1, Ordering::Release);
    let error = BlockAPI::exploratory_deploy(
        &node.engine_cell,
        "Nil".into(),
        Some(hash.clone()),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .unwrap_err();
    assert!(error.downcast_ref::<BlockUnavailableError>().is_some());
    node.casper
        .effective_anchor_handle()
        .store(0, Ordering::Release);
    let error = BlockAPI::exploratory_deploy(
        &node.engine_cell,
        "Nil".into(),
        Some(hash),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .unwrap_err();
    assert!(error.downcast_ref::<BlockPrunedError>().is_some());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn state_query_still_verifies_deploy_signatures() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let nodes = TestNode::create_network(genesis.clone(), 1, None, None, None, Some(1))
        .await
        .unwrap();
    let node = nodes.last().unwrap();
    let mut corrupt = genesis.genesis_block.clone();
    assert!(!corrupt.body.deploys.is_empty());
    corrupt.body.deploys[0].deploy.sig = vec![0; 64].into();
    node.block_store.put_block_message(&corrupt).unwrap();
    let error = BlockAPI::exploratory_deploy(
        &node.engine_cell,
        "Nil".into(),
        Some(hex::encode(&corrupt.block_hash)),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .unwrap_err();
    assert!(error.to_string().contains("Invalid signature"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn state_query_keeps_validator_read_restriction() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis).await.unwrap();
    for target in [None, Some("1".into()), Some("ff".repeat(32))] {
        let error = BlockAPI::exploratory_deploy(
            &node.engine_cell,
            "Nil".into(),
            target,
            false,
            false,
            None,
            Vec::new(),
        )
        .await
        .unwrap_err();
        assert!(error
            .downcast_ref::<ExploratoryDeployReadOnlyError>()
            .is_some());
    }
}
