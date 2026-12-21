use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::genesis::contracts::standard_deploys::POS_GENERATOR_PK;
use casper::rust::util::{construct_deploy, proto_util};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::Signed;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

#[tokio::test]
async fn missing_precharge_reply_quarantines_deploy_and_allows_next_block() {
    check_missing_reply("chargeDeploy").await;
}

#[tokio::test]
async fn missing_refund_reply_quarantines_deploy_and_allows_next_block() {
    check_missing_reply("refundDeploy").await;
}

async fn check_missing_reply(method: &str) {
    let mut genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let seed = TestNode::standalone(genesis.clone()).await.unwrap();
    let block = &mut genesis.genesis_block;
    let mut terms: Vec<_> = block
        .body
        .deploys
        .iter()
        .map(|pd| pd.deploy.clone())
        .collect();
    let method = format!(r#""{method}""#);
    let pos = terms
        .iter_mut()
        .find(|d| d.data.term.contains(&method))
        .unwrap();
    pos.data.term = pos.data.term.replace(&method, r#""disabledPaymentMethod""#);
    let signer = PrivateKey::from_bytes(&hex::decode(POS_GENERATOR_PK).unwrap());
    *pos = Signed::create(pos.data.clone(), Box::new(Secp256k1), signer).unwrap();
    let (_, root, processed) = seed
        .runtime_manager
        .compute_genesis(terms, block.header.timestamp, block.body.state.block_number)
        .await
        .unwrap();
    block.body.deploys = processed;
    block.body.state.post_state_hash = root;
    *block = proto_util::unsigned_block_proto(
        block.body.clone(),
        block.header.clone(),
        vec![],
        block.shard_id.clone(),
        None,
    );
    let deploy =
        construct_deploy::basic_deploy_data(41, None, Some(block.shard_id.clone())).unwrap();
    let sig = deploy.sig.clone();
    let mut node = TestNode::standalone(genesis).await.unwrap();
    node.allow_empty_blocks = true;
    assert!(matches!(
        node.create_block(&[deploy]).await.unwrap(),
        BlockCreatorResult::NoNewDeploys
    ));
    assert!(!node.deploy_storage.contains_sig(&sig).unwrap());
    assert!(matches!(
        node.create_block(&[]).await.unwrap(),
        BlockCreatorResult::Created(..)
    ));
}
