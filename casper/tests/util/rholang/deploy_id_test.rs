// See casper/src/test/scala/coop/rchain/casper/util/rholang/DeployIdTest.scala

use std::time::SystemTime;

// Changed by DR-134 (DR-66 item 1, DR-71): test 1 reads an offered block, so no
// test of this file uses a bare runtime manager.
// use casper::rust::util::rholang::runtime_manager::RuntimeManager;
// Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P10): both reads take
// record roots, so no block body state is read. It was
// `use casper::rust::util::{construct_deploy, proto_util};`.
use casper::rust::util::construct_deploy;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{Expr, GDeployId, GUnforgeable, Par};
use models::rust::casper::protocol::casper_message::DeployData;

// Added by DR-134 (DR-66 item 1): the deploy of a block is an offered deploy.
use crate::helper::offered_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;
// Changed by DR-134 (DR-66 item 1, DR-71): test 1 reads an offered block.
// use crate::util::rholang::resources::with_runtime_manager;

fn default_sec() -> PrivateKey { construct_deploy::DEFAULT_SEC.clone() }

fn deploy(
    deployer: PrivateKey,
    rho: String,
    _timestamp: Option<i64>,
    shard_id: String,
) -> Signed<DeployData> {
    construct_deploy::source_deploy(
        rho,
        SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64,
        None,
        None,
        Some(deployer),
        None,
        Some(shard_id),
    )
    .unwrap()
}

// Changed by DR-134 (DR-66 item 1, DR-71): every user deploy is an offered
// deploy, and its deploy id is the 32-byte deploy identity that the offer
// signs. A block carries the offer, and the test reads the deploy id that the
// term saw from the deploy's return channel, the first name of its identity
// rng, at the post-state. An exploratory dry run has its own dry-run identity,
// so it cannot show the id of a deploy.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn deploy_id_should_be_equal_to_deploy_signature() {
//     with_runtime_manager(|runtime_manager, genesis_context, _| async move {
//         let sk = default_sec();
//
//         let d = deploy(
//             sk,
//             r#"new return, deployId(`rho:system:deployId`) in { return!(*deployId) }"#.to_string(),
//             None,
//             genesis_context.genesis_block.shard_id.clone(),
//         );
//
//         let result = runtime_manager
//             .capture_results(&RuntimeManager::empty_state_hash_fixed(), &d)
//             .await
//             .unwrap();
//
//         assert_eq!(result.len(), 1);
//
//         let expected = Par {
//             unforgeables: vec![GUnforgeable {
//                 unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
//                     sig: d.sig.to_vec(),
//                 })),
//             }],
//             ..Default::default()
//         };
//         assert_eq!(result[0], expected);
//     })
//     .await
//     .unwrap();
// }
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_id_should_be_equal_to_deploy_signature() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P10): the deploy
    // returns its id at the post-state root of its block's record, and the node alone fixes a record
    // only when the genesis bonds one validator (window fix F22). It was
    // `.build_genesis_with_parameters(None)`.
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("Failed to build genesis context");
    let mut node = TestNode::standalone(genesis)
        .await
        .expect("Failed to create standalone node");

    let offer = offered_deploy::source_deploy_now(
        r#"new return, deployId(`rho:system:deployId`) in { return!(*deployId) }"#.to_string(),
        Some(default_sec()),
        None,
        Some(node.genesis.shard_id.clone()),
    )
    .unwrap();
    let identity = offer.sig.clone();
    let block = node.add_block_from_deploys(&[offer]).await.unwrap();

    let mut return_rand =
        casper::rust::util::rholang::tools::Tools::user_identity_rng(identity.as_ref());
    let return_name = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(models::rhoapi::GPrivate {
                id: return_rand.next().into_iter().map(|b| b as u8).collect(),
            })),
        }],
        ..Default::default()
    };
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P10): the read is at
    // the post-state root of the block's record. The root argument was
    // `proto_util::post_state_hash(&block)`.
    let block_root = crate::helper::v6_network::record_post_root(
        std::slice::from_mut(&mut node),
        &block.block_hash,
    )
    .await;
    let result = node
        .runtime_manager
        .get_data(block_root, &return_name)
        .await
        .unwrap();

    assert_eq!(result.len(), 1);

    let expected = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId {
                sig: identity.to_vec(),
            })),
        }],
        ..Default::default()
    };
    assert_eq!(result[0], expected);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_id_should_be_resolved_during_normalization() {
    let mut genesis_builder = GenesisBuilder::new();
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F22): the
    // engine runs a block and fixes its record only after the finalizer orders the block, which
    // takes a finalizing part of the bonded stake. The one node of the test holds 1 of the 16 stake
    // units of the four default validators and orders nothing, so it is the only validator of the
    // genesis, as in exploratory_dry_run_spec.rs. It was:
    // GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    let genesis_parameters_tuple =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    let genesis_context = genesis_builder
        .build_genesis_with_parameters(Some(genesis_parameters_tuple))
        .await
        .expect("Failed to build genesis context");

    let mut node = TestNode::standalone(genesis_context)
        .await
        .expect("Failed to create standalone node");

    let sk = default_sec();

    // Changed by DR-134 (DR-66 item 1): the deploy of the block is an offered
    // deploy. The exploratory read below keeps a legacy deploy.
    // let contract = deploy(
    //     sk.clone(),
    //     r#"contract @"check"(input, ret) = { new deployId(`rho:system:deployId`) in { ret!(*input == *deployId) }}"#
    //         .to_string(),
    //     None,
    //     node.genesis.shard_id.clone(),
    // );
    let contract = offered_deploy::source_deploy_now(
        r#"contract @"check"(input, ret) = { new deployId(`rho:system:deployId`) in { ret!(*input == *deployId) }}"#
            .to_string(),
        Some(sk.clone()),
        None,
        Some(node.genesis.shard_id.clone()),
    )
    .unwrap();

    let contract_call = deploy(
        sk,
        r#"new return, deployId(`rho:system:deployId`), ret in { @"check"!(*deployId, *return) }"#
            .to_string(),
        None,
        node.genesis.shard_id.clone(),
    );

    let block = node.add_block_from_deploys(&[contract]).await.unwrap();

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run of the deploy's term, signer key and parameters, which the retired
    // wrapper `capture_results` ran. It was:
    // git show 14b867d52:casper/tests/util/rholang/deploy_id_test.rs | sed -n '177,185p'
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F22): the dry run
    // reads the post-state of the block's record. The body of a protocol-6 block holds the root
    // that the block attests, the state before its own deploys, so the contract is installed only
    // at the post-state root of the record that the engine fixes for the block. The node is alone,
    // so its empty blocks fix the record (test_node.rs, fix F11). The root argument was
    // `&proto_util::post_state_hash(&block),`.
    let record =
        crate::helper::v6_network::records_of(std::slice::from_mut(&mut node), &block.block_hash)
            .await
            .into_iter()
            .next()
            .expect("a standalone node holds the record");
    let (result, _) = node
        .runtime_manager
        .play_exploratory_dry_run(
            contract_call.data.term.clone(),
            casper::rust::v6::record::ExecutionRecord::post_root(&record),
            Some(contract_call.pk.clone()),
            node.adopted_policy(),
            contract_call.data.parameters.clone(),
        )
        .await
        .expect("the dry run of the contract call runs");

    assert_eq!(result.len(), 1);
    let expected = Par {
        exprs: vec![Expr {
            expr_instance: Some(ExprInstance::GBool(false)),
        }],
        ..Default::default()
    };
    assert_eq!(result[0], expected);
}
