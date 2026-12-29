use casper::rust::genesis::contracts::standard_deploys::POS_GENERATOR_PK;
use casper::rust::util::proto_util;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::Signed;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

pub async fn node_without_payment_reply(method: &str) -> TestNode {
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
    TestNode::standalone(genesis).await.unwrap()
}
