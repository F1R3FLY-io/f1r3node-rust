use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::util::construct_deploy;
use models::rust::casper::protocol::casper_message::{ProcessedSystemDeploy, SystemDeployData};

use crate::helper::missing_payment_reply::node_without_payment_reply;

#[tokio::test]
async fn missing_precharge_reply_allows_heartbeat_with_queued_deploys() {
    check_missing_reply("chargeDeploy").await;
}

#[tokio::test]
async fn missing_refund_reply_allows_heartbeat_with_queued_deploys() {
    check_missing_reply("refundDeploy").await;
}

async fn check_missing_reply(method: &str) {
    let mut node = node_without_payment_reply(method).await;
    node.allow_empty_blocks = true;
    let deploys = [41, 42].map(|id| {
        construct_deploy::basic_deploy_data(id, None, Some(node.genesis.shard_id.clone())).unwrap()
    });
    let BlockCreatorResult::Created(block, ..) = node.create_block(&deploys).await.unwrap() else {
        panic!("heartbeat must create a block after isolating the first deploy");
    };
    assert!(block.body.deploys.is_empty());
    assert!(matches!(
        block.body.system_deploys.last(),
        Some(ProcessedSystemDeploy::Succeeded {
            system_deploy: SystemDeployData::CloseBlockSystemDeployData { .. },
            ..
        })
    ));
    assert!(!node.deploy_storage.contains_sig(&deploys[0].sig).unwrap());
    assert!(node.deploy_storage.contains_sig(&deploys[1].sig).unwrap());
}
