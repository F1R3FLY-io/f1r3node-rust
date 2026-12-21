use casper::rust::casper::{Casper, DeployError};
use casper::rust::util::construct_deploy;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const SOURCES: [(&str, &str); 4] = [
    (
        "contract q(@s, ...r) = { Nil }",
        "invalid proc variant for into_name",
    ),
    (
        "select { s <- @Nil => { Nil } }",
        "Select is not implemented in this version of Rholang",
    ),
    (
        "new s, c in { for(@{contract q(@s, ...r) = { Nil }} <- c) { s!(42) } }",
        "invalid proc variant for into_name",
    ),
    (
        "new s, c in { for(@{select { s <- @Nil => { Nil } }} <- c) { s!(42) } }",
        "Select is not implemented in this version of Rholang",
    ),
];

#[tokio::test]
async fn admission_refuses_each_source_the_parser_panics_on_and_then_admits_a_good_deploy() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let shard = genesis.genesis_block.shard_id.clone();

    for (source, panic_text) in SOURCES {
        let deploy =
            construct_deploy::source_deploy_now(source.to_string(), None, None, Some(shard.clone()))
                .unwrap();
        let signature = deploy.sig.clone();
        let outcome = node.casper.deploy(deploy, None).unwrap();
        let Either::Left(DeployError::ParsingError(message)) = outcome else {
            panic!("{source}: not refused as a parsing error");
        };
        assert!(
            message.contains("the parser failed on this term"),
            "{source}: {message}"
        );
        assert!(message.contains(panic_text), "{source}: {message}");
        assert!(!node.deploy_storage.contains_sig(&signature).unwrap());
        assert!(!node
            .casper
            .rejected_deploy_buffer
            .lock()
            .unwrap()
            .contains_sig(&signature)
            .unwrap());
    }

    let good = construct_deploy::basic_deploy_data(77, None, Some(shard)).unwrap();
    let signature = good.sig.to_vec();
    assert!(matches!(node.casper.deploy(good, None).unwrap(),
        Either::Right(id) if id == signature));
    assert!(node.deploy_storage.contains_sig(&signature).unwrap());
}
