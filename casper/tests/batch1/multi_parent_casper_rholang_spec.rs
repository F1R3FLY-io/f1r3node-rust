// See casper/src/test/scala/coop/rchain/casper/batch1/MultiParentCasperRholangSpec.scala

use casper::rust::util::rholang::tools::Tools;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::{construct_deploy, proto_util, rspace_util};
use casper::rust::util::{proto_util, rspace_util};
// Changed by DR-134 (DR-66 item 1): offered deploys name their channels from
// their identity.
// use crypto::rust::signatures::secp256k1::Secp256k1;
// use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::deploy_envelope::DeployEnvelope;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

//put a new casper instance at the start of each
//test since we cannot reset it
#[tokio::test]
async fn multi_parent_casper_should_create_blocks_based_on_deploys() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut standalone_node = TestNode::standalone(genesis).await.unwrap();

    let deploy = construct_deploy::basic_deploy_data(
        0,
        None,
        Some(standalone_node.genesis.shard_id.clone()),
    )
    .unwrap();
    let block = standalone_node
        .create_block_unsafe(std::slice::from_ref(&deploy))
        .await
        .unwrap();
    // Changed by DR-134 (DR-66 item 1): offered deploys compare by identity.
    // let deploys: Vec<_> = block
    //     .body
    //     .deploys
    //     .iter()
    //     .map(|pd| &pd.as_legacy().expect("legacy fixture").deploy)
    //     .collect();
    let deploys: Vec<_> = block
        .body
        .deploys
        .iter()
        .map(|pd| pd.identity_bytes().to_vec())
        .collect();
    let parents = proto_util::parent_hashes(&block);

    assert_eq!(parents.len(), 1);
    assert_eq!(parents[0], standalone_node.genesis.block_hash);
    assert_eq!(deploys.len(), 1);
    // Changed by DR-134 (DR-66 item 1).
    // assert_eq!(deploys[0], &deploy);
    assert_eq!(deploys[0], deploy.sig.to_vec());

    let data =
        rspace_util::get_data_at_public_channel_block(&block, 0, &standalone_node.runtime_manager)
            .await;
    assert_eq!(data, vec!["0"]);
}

#[tokio::test]
async fn multi_parent_casper_should_be_able_to_use_the_registry() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut standalone_node = TestNode::standalone(genesis.clone()).await.unwrap();

    let register_source = r#"
new uriCh, rr(`rho:registry:insertArbitrary`), hello in {
  contract hello(@name, return) = {
    return!("Hello, ${name}!" %% {"name" : name})
  } |
  rr!(bundle+{*hello}, *uriCh)
}
"#;

    fn call_source(registry_id: &str) -> String {
        format!(
            r#"
new out, rl(`rho:registry:lookup`), helloCh in {{
  rl!({}, *helloCh) |
  for(hello <- helloCh){{
    hello!("World", *out)
  }}
}}
"#,
            registry_id
        )
    }

    // Unchanged by the dev merge of 2026-11-18 (DR-138, P-SEED): dev derives a
    // body-only deploy's names with `Tools::deploy_name_rng` (its name seed, PR
    // #1025). An offered deploy seeds its names from its identity, so this
    // derivation stays.
    // Changed by DR-134 (DR-66 item 1): an offered deploy seeds its names from
    // its identity (`Tools::user_envelope_rng`).
    // fn calculate_unforgeable_name(timestamp: i64) -> String {
    //     let secp256k1 = Secp256k1;
    //     let public_key = secp256k1.to_public(&construct_deploy::DEFAULT_SEC);
    //     let unforgeable_id = Tools::unforgeable_name_rng(&public_key, timestamp).next();
    fn calculate_unforgeable_name(deploy: &DeployEnvelope) -> String {
        let unforgeable_id = Tools::user_envelope_rng(deploy).next();
        let unforgeable_id_u8: Vec<u8> = unforgeable_id.iter().map(|&b| b as u8).collect();
        hex::encode(unforgeable_id_u8)
    }

    // 900_000 phlogiston: enough for registry insert, under 9M vault balance (avoids "Insufficient funds")
    let register_deploy = construct_deploy::source_deploy_now_full(
        register_source.to_string(),
        Some(900_000),
        None,
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .unwrap();

    let block0 = standalone_node
        .add_block_from_deploys(std::slice::from_ref(&register_deploy))
        .await
        .unwrap();

    let registry_id = rspace_util::get_data_at_private_channel(
        &block0,
        // Changed by DR-134 (DR-66 item 1).
        // &calculate_unforgeable_name(register_deploy.data.time_stamp),
        &calculate_unforgeable_name(&register_deploy.envelope),
        &standalone_node.runtime_manager,
    )
    .await;

    let call_deploy = construct_deploy::source_deploy_now_full(
        call_source(&registry_id[0]),
        Some(900_000),
        None,
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .unwrap();

    let block1 = standalone_node
        .add_block_from_deploys(std::slice::from_ref(&call_deploy))
        .await
        .unwrap();

    let data = rspace_util::get_data_at_private_channel(
        &block1,
        // Changed by DR-134 (DR-66 item 1).
        // &calculate_unforgeable_name(call_deploy.data.time_stamp),
        &calculate_unforgeable_name(&call_deploy.envelope),
        &standalone_node.runtime_manager,
    )
    .await;

    assert_eq!(data, vec!["\"Hello, World!\""]);
}
