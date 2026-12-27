use block_storage::rust::dag::deploy_lifecycle_types::{TerminalRecord, TerminalState};
use block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction;
use casper::rust::block_status::ValidBlock;
use casper::rust::casper::{Casper, DeployError, MultiParentCasper};
use casper::rust::util::{construct_deploy, proto_util};
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_validator_replays_a_peer_block_containing_a_locally_evicted_deploy() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let shard = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network_with_overrides(genesis, 2, ShardOverrides {
        own_rspace: true,
        finalization_rate: Some(0),
        ..Default::default()
    })
    .await
    .unwrap();
    let [first, second] = nodes.as_mut_slice() else {
        panic!("expected two validators")
    };
    let deploy = construct_deploy::basic_deploy_data(0, None, Some(shard)).unwrap();

    assert!(matches!(
        first.casper.deploy(deploy.clone(), None).unwrap(),
        Either::Right(_)
    ));
    assert_eq!(
        first
            .casper
            .evict_pending_deploy(&deploy.sig, None)
            .unwrap(),
        MempoolEviction::Removed
    );
    assert!(matches!(
        first.casper.deploy(deploy.clone(), None).unwrap(),
        Either::Left(DeployError::Evicted)
    ));

    let block = second
        .add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .unwrap();
    assert!(block
        .body
        .deploys
        .iter()
        .any(|processed| processed.deploy.sig == deploy.sig && !processed.is_failed));
    assert_eq!(
        first.process_block(block.clone()).await.unwrap(),
        Either::Right(ValidBlock::Valid)
    );
    let first_block = first.block_store.get(&block.block_hash).unwrap().unwrap();
    let second_block = second.block_store.get(&block.block_hash).unwrap().unwrap();
    assert_eq!(
        proto_util::post_state_hash(&first_block),
        proto_util::post_state_hash(&second_block)
    );
    assert_eq!(
        first
            .casper
            .evict_pending_deploy(&deploy.sig, None)
            .unwrap(),
        MempoolEviction::AlreadyIncluded
    );
    assert!(matches!(
        first.casper.deploy(deploy.clone(), None).unwrap(),
        Either::Left(DeployError::DuplicateDeploy(id)) if id == deploy.sig.to_vec()
    ));

    let never_included = b"expired-without-inclusion";
    let dag = first.block_dag_storage.get_representation().unwrap();
    dag.put_deploy_terminal_if_absent(never_included, TerminalRecord {
        state: TerminalState::Expired,
        rejection_count: 0,
        latest_height: 0,
        latest_block_hash: Vec::new(),
    })
    .unwrap();
    assert_eq!(
        first
            .casper
            .evict_pending_deploy(never_included, None)
            .unwrap(),
        MempoolEviction::NotFound
    );
}
