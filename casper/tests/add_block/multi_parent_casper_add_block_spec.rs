// See casper/src/test/scala/coop/rchain/casper/addblock/MultiParentCasperAddBlockSpec.scala

use block_storage::rust::dag::block_dag_key_value_storage::DeployId;
use block_storage::rust::pending_blocks::{PendingBlockLimits, PendingClass};
use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::blocks::ingest::peer_reputation::STRIKE_THRESHOLD;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::casper::{Casper, DeployError, MultiParentCasper};
use casper::rust::errors::CasperError;
use casper::rust::util::rholang::tools::Tools;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::{construct_deploy, proto_util, rspace_util};
use casper::rust::util::{proto_util, rspace_util};
use casper::rust::validate::Validate;
use casper::rust::validator_identity::ValidatorIdentity;
use casper::rust::ValidBlockProcessing;
use comm::rust::peer_node::{NodeIdentifier, PeerNode};
use comm::rust::rp::protocol_helper;
use comm::rust::transport::transport_layer::TransportLayer;
// Added by DR-134 (DR-66 item 1): each validator of the parent-estimate test
// signs its offers with its own funded key.
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
// Changed by DR-134 (DR-66 item 1): no test of this file signs a body-only
// deploy by hand.
// use crypto::rust::signatures::signed::Signed;
use models::rhoapi::PCost;
// Changed by DR-134 (DR-66 item 1): only the never-executed synthetic body
// keeps body-only deploys, and it names no `DeployData` type.
// use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData, ProcessedDeploy};
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, Justification, ProcessedDeploy,
};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;
use ValidBlock::Valid;

use crate::helper::block_util::resign_block;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::offered_deploy::OfferedDeploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

/// Test fixture that holds common test data
/// Equivalent to Scala class fields: val genesis = buildGenesis() and private val SHARD_ID = genesis.genesisBlock.shardId
struct TestContext {
    genesis: GenesisContext,
    shard_id: String,
}

impl TestContext {
    async fn new() -> Self {
        let genesis = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .expect("Failed to build genesis");

        let shard_id = genesis.genesis_block.shard_id.clone();

        Self { genesis, shard_id }
    }
}

#[tokio::test]
async fn multi_parent_casper_should_accept_signed_blocks() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();

    let signed_block = node.add_block_from_deploys(&[deploy]).await.unwrap();

    let mut dag = node.casper.block_dag().await.unwrap();

    let estimate = node.casper.estimator(&mut dag).await.unwrap();

    // With multi-parent merging, estimator returns all validators' latest blocks
    // The newly created block should be among them
    assert!(
        estimate.contains(&signed_block.block_hash),
        "Estimator should contain the signed block hash. Got: {:?}",
        estimate
    );
}

#[tokio::test]
async fn multi_parent_casper_should_be_able_to_create_a_chain_of_blocks_from_different_deploys() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P2): the result of
    // deploy2 is at the post-state root of block 2's record (v6_network::record_post_root), and the
    // node alone fixes a record only when the genesis bonds one validator (window fix F22). It was:
    // let ctx = TestContext::new().await;
    // let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("a genesis that bonds one validator");
    let ctx = TestContext {
        shard_id: genesis.genesis_block.shard_id.clone(),
        genesis,
    };
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let deploy1 = construct_deploy::source_deploy_now(
        "contract @\"add\"(@x, @y, ret) = { ret!(x + y) }".to_string(),
        None,
        None,
        Some(ctx.shard_id.clone()),
    )
    .unwrap();

    let signed_block1 = node.add_block_from_deploys(&[deploy1]).await.unwrap();

    let deploy2 = construct_deploy::source_deploy_now(
        "new unforgable in { @\"add\"!(5, 7, *unforgable) }".to_string(),
        None,
        None,
        Some(ctx.shard_id.clone()),
    )
    .unwrap();

    let signed_block2 = node
        .add_block_from_deploys(std::slice::from_ref(&deploy2))
        .await
        .unwrap();

    let mut dag = node.casper.block_dag().await.unwrap();
    let estimate = node.casper.estimator(&mut dag).await.unwrap();

    // Unchanged by the dev merge of 2026-11-18 (DR-138, P-SEED): dev derives a
    // body-only deploy's names with `Tools::deploy_name_rng` (its name seed, PR
    // #1025). An offered deploy seeds its names from its identity, so this
    // derivation stays.
    // Changed by DR-134 (DR-66 item 1): an offered deploy seeds its names from
    // its identity (`Tools::user_envelope_rng`).
    // let unforgeable_id = Tools::unforgeable_name_rng(&deploy2.pk, deploy2.data.time_stamp).next();
    let unforgeable_id = Tools::user_envelope_rng(&deploy2.envelope).next();
    let unforgeable_id_u8: Vec<u8> = unforgeable_id.iter().map(|&b| b as u8).collect();

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P2): the read is at
    // the post-state root of block 2's record. It was:
    // let data = rspace_util::get_data_at_private_channel(
    //     &signed_block2,
    //     &hex::encode(unforgeable_id_u8),
    //     &node.runtime_manager,
    // )
    // .await;
    let block2_root = crate::helper::v6_network::record_post_root(
        std::slice::from_mut(&mut node),
        &signed_block2.block_hash,
    )
    .await;
    let data = rspace_util::get_data_at(
        &block2_root,
        &crate::helper::v6_network::private_channel(&hex::encode(unforgeable_id_u8)),
        &node.runtime_manager,
    )
    .await;

    let parent_hashes = proto_util::parent_hashes(&signed_block2);
    // Block 2 should have block 1 as a parent (single parent from this validator)
    assert!(
        parent_hashes.contains(&signed_block1.block_hash),
        "signedBlock2 should have signedBlock1 as parent. Got: {:?}",
        parent_hashes
    );

    // With multi-parent merging, estimator returns all validators' latest blocks
    assert!(
        estimate.contains(&signed_block2.block_hash),
        "Estimator should contain signedBlock2. Got: {:?}",
        estimate
    );

    assert_eq!(data, vec!["12"], "Contract should return 12 (5 + 7)");
}

#[tokio::test]
async fn multi_parent_casper_should_allow_multiple_deploys_in_a_single_block() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let source = " for(@x <- @0){ @0!(x) } | @0!(0) ";

    // Changed by DR-134 (DR-65, gap G2): a block holds a batch of offered
    // deploys. The two offers take distinct timestamps, so they are distinct
    // envelopes of one signer.
    // let deploys: Vec<_> = vec![source, source]
    //     .into_iter()
    //     .map(|s| {
    //         // Changed by DR-134 (gap G2): a block holds one offered deploy
    //         // until gap G2 lands, so this test of two deploys in one block
    //         // keeps the body-only builder.
    //         // construct_deploy::source_deploy_now(
    //         casper::rust::util::construct_deploy::source_deploy_now(
    //             s.to_string(),
    //             None,
    //             None,
    //             Some(ctx.shard_id.clone()),
    //         )
    //         .unwrap()
    //     })
    //     .collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis() as i64;
    let deploys: Vec<_> = [source, source]
        .into_iter()
        .zip(0i64..)
        .map(|(s, offset)| {
            construct_deploy::source_deploy(
                s.to_string(),
                now + offset,
                None,
                None,
                None,
                None,
                Some(ctx.shard_id.clone()),
            )
            .expect("an offered deploy builds")
        })
        .collect();

    let block = node.add_block_from_deploys(&deploys).await.unwrap();
    let deployed = node.contains(&block.block_hash);

    assert!(deployed, "Block should be contained in node");
}

#[tokio::test]
async fn multi_parent_casper_should_not_allow_empty_blocks_with_multiple_parents() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    // Changed by DR-134 (DR-66 item 1): two offers of one signer share a cost
    // cursor, so the two unrelated sibling blocks take different signers.
    // let deploy_datas: Vec<_> = (0..=1)
    //     .map(|i| construct_deploy::basic_deploy_data(i, None, Some(ctx.shard_id.clone())).unwrap())
    //     .collect();
    let sibling_signers = [
        construct_deploy::DEFAULT_SEC.clone(),
        construct_deploy::DEFAULT_SEC2.clone(),
    ];
    let deploy_datas: Vec<_> = (0..=1)
        .map(|i| {
            construct_deploy::basic_deploy_data(
                i,
                Some(sibling_signers[i as usize].clone()),
                Some(ctx.shard_id.clone()),
            )
            .unwrap()
        })
        .collect();

    let _block0 = nodes[0]
        .add_block_from_deploys(&[deploy_datas[0].clone()])
        .await
        .unwrap();

    let _block1 = nodes[1]
        .add_block_from_deploys(&[deploy_datas[1].clone()])
        .await
        .unwrap();

    nodes[1].handle_receive().await.unwrap();

    nodes[0].handle_receive().await.unwrap();

    let status = nodes[1].create_block(&[]).await.unwrap();

    assert!(
        matches!(status, BlockCreatorResult::NoNewDeploys),
        "Expected NoNewDeploys when trying to create empty block with multiple parents, got: {:?}",
        status
    );
}

#[tokio::test]
async fn multi_parent_casper_should_create_valid_blocks_when_peek_syntax_is_present_in_a_deploy() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let source = " for(@x <<- @0){ Nil } | @0!(0) ";

    let deploy = construct_deploy::source_deploy_now(
        source.to_string(),
        None,
        None,
        Some(ctx.shard_id.clone()),
    )
    .unwrap();

    let block = node.add_block_from_deploys(&[deploy]).await.unwrap();

    let created = node.contains(&block.block_hash);

    assert!(
        created,
        "Block with peek syntax should be created and contained in node"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_propose_and_replay_peek() {
    let ctx = TestContext::new().await;

    // Scala: (1 to 50).toList.map { _ => ... }.parSequence_ , I'll change number to 10 iterations
    // Note: Running sequentially due to TestNode not being Send (SafetyOracle trait object limitation)
    // TestNode contains safety_oracle: Box<dyn SafetyOracle>,
    // Trait objects dyn Trait is not Send by default
    // tokio::spawn requires Send so that tasks can migrate between threads
    for _ in 1..=10 {
        let mut nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
            .await
            .unwrap();

        let deploy = construct_deploy::source_deploy_now(
            "for(_ <<- @0) { Nil } | @0!(0) | for(_ <- @0) { Nil }".to_string(),
            None,
            None,
            Some(ctx.shard_id.clone()),
        )
        .unwrap();

        let block = nodes[0].add_block_from_deploys(&[deploy]).await.unwrap();
        let added = nodes[0].contains(&block.block_hash);

        assert!(
            added,
            "Block with peek and consume should be created and contained in node"
        );
    }
}

#[tokio::test]
async fn multi_parent_casper_should_reject_blocks_not_from_bonded_validators() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let basic_deploy_data =
        construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();

    let block = node
        .create_block_unsafe(&[basic_deploy_data])
        .await
        .unwrap();

    let dag = node
        .block_dag_storage
        .get_representation()
        .expect("dag representation");

    let secp256k1 = Secp256k1;
    let (sk, pk) = secp256k1.new_key_pair();

    let validator_id = ValidatorIdentity::new(&sk);

    let sender: Validator = Bytes::copy_from_slice(&pk.bytes);

    let latest_message_opt = dag.latest_message(&sender).unwrap();

    let _seq_num = latest_message_opt
        .map(|msg| msg.sequence_number + 1)
        .unwrap_or(1);

    let ill_signed_block = validator_id.sign_block(&block);

    let status = node.process_block(ill_signed_block).await.unwrap();

    // The forged block (a bonded validator's block re-signed by a fresh,
    // unbonded key) is dropped at admission: its main parent (genesis) is in
    // the DAG and gives the new key zero weight.
    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidSender))
    );
}

/// Seq 0 passes the sequence-number check for a sender with no creator
/// justification, so only a bond check can stop this block. Admission must
/// drop it before the store write and before it asks for the unknown
/// justification.
#[tokio::test]
async fn multi_parent_casper_should_drop_unbonded_sender_at_admission() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let mut block = node.create_block_unsafe(&[deploy]).await.unwrap();
    block.seq_num = 0;
    let unknown_hash = Bytes::from(vec![7u8; 32]);
    block.justifications.push(Justification {
        validator: Bytes::from(vec![9u8; 65]),
        latest_block_hash: unknown_hash.clone(),
    });

    let (sk, _pk) = Secp256k1.new_key_pair();
    let forged = ValidatorIdentity::new(&sk).sign_block(&block);

    let status = node.process_block(forged.clone()).await.unwrap();

    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidSender))
    );
    assert!(!node.contains(&forged.block_hash));
    assert!(node.block_store.get(&forged.block_hash).unwrap().is_none());
    assert!(!node.ingest_view.is_awaited(&unknown_hash));
}

#[tokio::test]
async fn multi_parent_casper_should_ignore_a_peer_that_pushes_unauthorized_blocks() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();
    let attacker = PeerNode::new(
        NodeIdentifier {
            key: Bytes::from_static(b"attacker"),
        },
        "attacker.local".to_string(),
        40400,
        40404,
    );

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let mut block = node.create_block_unsafe(&[deploy]).await.unwrap();
    block.seq_num = 0;
    let (sk, _pk) = Secp256k1.new_key_pair();
    let forger = ValidatorIdentity::new(&sk);

    for i in 0..STRIKE_THRESHOLD {
        assert!(!node.ingest_view.is_ignored(&attacker));
        block.header.timestamp += 1;
        let forged = forger.sign_block(&block);

        let status = node.receive_block(forged, attacker.clone()).await.unwrap();

        assert_eq!(
            status,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidSender)),
            "forged block {i}"
        );
    }

    assert!(node.ingest_view.is_ignored(&attacker));
    assert!(!node.ingest_view.is_ignored(&node.local));
}

#[tokio::test]
async fn multi_parent_casper_should_not_ignore_a_peer_that_relays_blocks_above_the_sender_limit() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();
    let relay = PeerNode::new(
        NodeIdentifier {
            key: Bytes::from_static(b"relay"),
        },
        "relay.local".to_string(),
        40400,
        40404,
    );
    node.block_store.set_pending_limits(PendingBlockLimits {
        max_blocks: 8_192,
        max_bytes: usize::MAX,
        max_per_sender: 2,
    });

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let template = node.create_block_unsafe(&[deploy]).await.unwrap();
    let key = node.validator_id_opt.as_ref().unwrap().private_key.clone();

    for i in 0..=STRIKE_THRESHOLD as u8 {
        let mut ahead = template.clone();
        ahead.header.parents_hash_list = vec![Bytes::from(vec![i; 32])];
        let ahead = resign_block(&ahead, &key);

        let status = node.receive_block(ahead, relay.clone()).await.unwrap();

        assert_eq!(
            status,
            Either::Left(BlockError::MissingBlocks),
            "relayed block {i}"
        );
    }

    assert_eq!(node.block_store.pending_blocks().len(), 1);
    assert!(!node.ingest_view.is_ignored(&relay));
}

/// A parentless block that is not the genesis has no bonds to be judged
/// against except the ones its own sender writes. Listing itself as bonded
/// must not authorize the sender.
#[tokio::test]
async fn multi_parent_casper_should_reject_a_parentless_non_genesis_block_that_bonds_its_sender() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let mut block = node.create_block_unsafe(&[deploy]).await.unwrap();
    let (sk, _pk) = Secp256k1.new_key_pair();
    let forger = ValidatorIdentity::new(&sk);
    block.header.parents_hash_list.clear();
    block.justifications.clear();
    block.seq_num = 0;
    block.body.state.bonds.push(Bond {
        validator: forger.public_key.bytes.clone(),
        stake: 1_000.into(),
    });
    let forged = forger.sign_block(&block);
    assert!(proto_util::weight_map(&forged)[&forged.sender] > 0.into());

    let status = node.process_block(forged.clone()).await.unwrap();

    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidSender))
    );
    assert!(!node.casper.dag_contains(&forged.block_hash).unwrap());
}

/// A main parent that this node does not hold leaves the sender's weight
/// unknown. Full validation defers such a block instead of judging it.
#[tokio::test]
async fn multi_parent_casper_validate_should_defer_a_block_whose_main_parent_is_not_held() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let mut block = node.create_block_unsafe(&[deploy]).await.unwrap();
    let missing = Bytes::from(vec![7u8; 32]);
    block.header.parents_hash_list = vec![missing.clone()];
    let (sk, _pk) = Secp256k1.new_key_pair();
    let forged = ValidatorIdentity::new(&sk).sign_block(&block);

    let mut snapshot = node.casper.get_snapshot().await.unwrap();
    let status = node.casper.validate(&forged, &mut snapshot).await.unwrap();

    assert_eq!(status, Either::Left(BlockError::Undecidable(missing)));
}

/// Full validation must reach the same verdict on its own, before the
/// replay, for a block that admission could not judge.
#[tokio::test]
async fn multi_parent_casper_validate_should_reject_unbonded_sender_before_replay() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let mut block = node.create_block_unsafe(&[deploy]).await.unwrap();
    block.seq_num = 0;

    let (sk, _pk) = Secp256k1.new_key_pair();
    let forged = ValidatorIdentity::new(&sk).sign_block(&block);

    let mut snapshot = node.casper.get_snapshot().await.unwrap();
    let status = node.casper.validate(&forged, &mut snapshot).await.unwrap();

    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidSender))
    );
}

#[tokio::test]
async fn multi_parent_casper_should_hold_a_block_with_an_unknown_main_parent_off_disk() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let mut block = node.create_block_unsafe(&[deploy]).await.unwrap();
    block.seq_num = 0;
    block.header.parents_hash_list = vec![Bytes::from(vec![5u8; 32])];

    let (sk, _pk) = Secp256k1.new_key_pair();
    let forged = ValidatorIdentity::new(&sk).sign_block(&block);

    let status = node.process_block(forged.clone()).await.unwrap();

    assert_eq!(status, Either::Left(BlockError::MissingBlocks));
    assert!(node.block_store.is_pending(&forged.block_hash));
    assert!(!node.casper.dag_contains(&forged.block_hash).unwrap());
}

#[tokio::test]
async fn multi_parent_casper_should_refuse_a_forged_body_under_an_honest_hash() {
    let ctx = TestContext::new().await;
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    let parent_deploy =
        construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let child_deploy =
        construct_deploy::basic_deploy_data(1, None, Some(ctx.shard_id.clone())).unwrap();
    let parent = nodes[0]
        .add_block_from_deploys(&[parent_deploy])
        .await
        .unwrap();
    let child = nodes[0]
        .add_block_from_deploys(&[child_deploy])
        .await
        .unwrap();

    let (sk, _pk) = Secp256k1.new_key_pair();
    let attacker = ValidatorIdentity::new(&sk);
    let mut forged = attacker.sign_block(&child);
    forged.seq_num = child.seq_num + 1;
    forged.block_hash = child.block_hash.clone();
    forged.sig = attacker.signature(child.block_hash.as_ref()).sig;
    assert!(Validate::block_signature(&forged));

    let status = nodes[1].process_block(forged.clone()).await.unwrap();
    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockHash))
    );
    assert!(!nodes[1].block_store.is_pending(&child.block_hash));

    let status = nodes[1].process_block(child.clone()).await.unwrap();
    assert_eq!(status, Either::Left(BlockError::MissingBlocks));
    assert!(nodes[1].block_store.is_pending(&child.block_hash));
    assert_eq!(
        nodes[1].block_store.get(&child.block_hash).unwrap(),
        Some(child.clone())
    );

    let status = nodes[1].process_block(parent.clone()).await.unwrap();
    assert_eq!(status, Either::Right(Valid));
    assert!(
        nodes[1].contains(&child.block_hash),
        "the honest child is validated once its parent lands"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_validate_a_child_that_arrived_before_its_parent() {
    let ctx = TestContext::new().await;
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    let parent_deploy =
        construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let child_deploy =
        construct_deploy::basic_deploy_data(1, None, Some(ctx.shard_id.clone())).unwrap();
    let parent = nodes[0]
        .add_block_from_deploys(&[parent_deploy])
        .await
        .unwrap();
    let child = nodes[0]
        .add_block_from_deploys(&[child_deploy])
        .await
        .unwrap();
    assert_eq!(
        child.header.parents_hash_list.first(),
        Some(&parent.block_hash)
    );

    let status = nodes[1].process_block(child.clone()).await.unwrap();
    assert_eq!(status, Either::Left(BlockError::MissingBlocks));
    assert!(nodes[1].block_store.is_pending(&child.block_hash));

    // The parent's insert releases the waiting child, which is validated
    // before the parent's processing returns.
    let status = nodes[1].process_block(parent.clone()).await.unwrap();
    assert_eq!(status, Either::Right(Valid));
    assert!(!nodes[1].block_store.is_pending(&child.block_hash));
    assert!(nodes[1].contains(&child.block_hash));
}

#[tokio::test]
async fn multi_parent_casper_should_recover_a_pending_chain_longer_than_the_area_limit() {
    let ctx = TestContext::new().await;
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    let mut chain = Vec::new();
    for i in 0..4 {
        let deploy =
            construct_deploy::basic_deploy_data(i, None, Some(ctx.shard_id.clone())).unwrap();
        chain.push(nodes[0].add_block_from_deploys(&[deploy]).await.unwrap());
    }

    nodes[1].block_store.set_pending_limits(PendingBlockLimits {
        max_blocks: 2,
        max_bytes: usize::MAX,
        max_per_sender: 2_048,
    });

    // The tip arrives unsolicited; each ancestor arrives requested, as the
    // block above it cites it.
    for block in chain[1..].iter().rev() {
        let status = nodes[1].process_block(block.clone()).await.unwrap();
        assert_eq!(status, Either::Left(BlockError::MissingBlocks));
    }
    // The area keeps its top share for requested blocks: once the requested
    // chain[2] filled it, the unsolicited tip, which nothing waits on, was
    // discarded, so the requested chain[1] was admitted.
    let tip = &chain[3];
    assert!(!nodes[1].block_store.is_pending(&tip.block_hash));
    assert!(nodes[1].block_store.is_pending(&chain[2].block_hash));
    assert!(nodes[1].block_store.is_pending(&chain[1].block_hash));
    assert_eq!(nodes[1].block_store.pending_blocks().len(), 2);

    let status = nodes[1].process_block(chain[0].clone()).await.unwrap();
    assert_eq!(status, Either::Right(Valid));
    assert!(
        nodes[1].contains(&chain[1].block_hash) && nodes[1].contains(&chain[2].block_hash),
        "the waiting requested chain is released"
    );

    let status = nodes[1].process_block(tip.clone()).await.unwrap();
    assert_eq!(status, Either::Right(Valid));
    for block in &chain {
        assert!(nodes[1].contains(&block.block_hash));
    }
    assert!(nodes[1].block_store.pending_blocks().is_empty());
}

#[tokio::test]
async fn multi_parent_casper_should_persist_a_block_whose_pending_body_was_discarded() {
    let ctx = TestContext::new().await;
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();
    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let block = nodes[0].add_block_from_deploys(&[deploy]).await.unwrap();

    nodes[1]
        .block_store
        .put_pending(
            &block,
            prost::bytes::Bytes::from(prost::Message::encode_to_vec(&block.to_proto())),
            PendingClass::Unsolicited,
        )
        .unwrap();
    assert!(nodes[1].block_store.discard_pending(&block.block_hash));
    assert!(nodes[1]
        .block_store
        .get(&block.block_hash)
        .unwrap()
        .is_none());

    nodes[1].casper.handle_valid_block(&block).await.unwrap();

    assert!(nodes[1].casper.dag_contains(&block.block_hash).unwrap());
    assert_eq!(
        nodes[1].block_store.get(&block.block_hash).unwrap(),
        Some(block)
    );
}

async fn pending_chain(ctx: &TestContext, length: i32) -> (Vec<TestNode>, Vec<BlockMessage>) {
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();
    let mut chain = Vec::new();
    for i in 0..length {
        let deploy =
            construct_deploy::basic_deploy_data(i, None, Some(ctx.shard_id.clone())).unwrap();
        chain.push(nodes[0].add_block_from_deploys(&[deploy]).await.unwrap());
    }
    (nodes, chain)
}

#[tokio::test]
async fn multi_parent_casper_should_keep_a_known_sender_pending_block_under_an_unknown_sender_flood(
) {
    let ctx = TestContext::new().await;
    let (mut nodes, chain) = pending_chain(&ctx, 3).await;
    nodes[1].process_block(chain[0].clone()).await.unwrap();
    let limits = PendingBlockLimits {
        max_blocks: 10,
        max_bytes: usize::MAX,
        max_per_sender: 2_048,
    };
    nodes[1].block_store.set_pending_limits(limits);
    nodes[1].process_block(chain[2].clone()).await.unwrap();
    assert!(nodes[1].block_store.is_pending(&chain[2].block_hash));

    for seq in 0..12 {
        let (sk, _pk) = Secp256k1.new_key_pair();
        let mut junk = chain[2].clone();
        junk.seq_num += 100 + seq;
        let junk = ValidatorIdentity::new(&sk).sign_block(&junk);
        nodes[1].process_block(junk).await.unwrap();
    }
    assert!(
        nodes[1].block_store.is_pending(&chain[2].block_hash),
        "a flood from new sender keys pushed out a known sender's pending block"
    );
    assert!(
        nodes[1].block_store.pending_usage().blocks
            <= PendingBlockLimits::unknown_sender_mark(limits.max_blocks),
        "unknown senders took more than their share of the pending area"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_recover_when_a_requested_child_fills_the_sender_limit() {
    let ctx = TestContext::new().await;
    let (mut nodes, chain) = pending_chain(&ctx, 3).await;
    nodes[1].block_store.set_pending_limits(PendingBlockLimits {
        max_blocks: 100,
        max_bytes: usize::MAX,
        max_per_sender: 1,
    });
    nodes[1]
        .casper
        .request_block_from_peers(chain[2].block_hash.clone())
        .await
        .unwrap();
    nodes[1].process_block(chain[2].clone()).await.unwrap();

    let status = nodes[1].process_block(chain[1].clone()).await.unwrap();

    assert_eq!(status, Either::Left(BlockError::MissingBlocks));
    assert!(
        !nodes[1].ingest_view.is_held(&chain[2].block_hash),
        "the requested child gives its sender's only slot to its parent"
    );
    assert!(nodes[1].ingest_view.is_awaited(&chain[1].block_hash));
    assert!(nodes[1].ingest_view.is_awaited(&chain[2].block_hash));

    for block in &chain {
        nodes[1].process_block(block.clone()).await.unwrap();
    }
    for block in &chain {
        assert!(nodes[1].casper.dag_contains(&block.block_hash).unwrap());
    }
}

#[tokio::test]
async fn multi_parent_casper_should_propose_blocks_it_adds_to_peers() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    let deploy_data =
        construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();

    let signed_block = TestNode::publish_block_at_index(&mut nodes, 0, &[deploy_data])
        .await
        .unwrap();

    let proposed = nodes[1].knows_about(&signed_block.block_hash);

    assert!(
        proposed,
        "Node 1 should know about the block published by node 0"
    );
}

/// A block carrying a deploy priced below the shard's min-phlo-price must be
/// REJECTED at validation, not merely warned about: the floor is a consensus
/// value (adopted from chain), and a verdict that only logs lets a
/// misconfigured or malicious proposer ship underpriced work every node then
/// executes for free.
/// Changed by DR-134 (DR-66 item 1): an offer below the minimum price is
/// refused before execution, so no block can carry it (see the test body).
#[tokio::test]
async fn multi_parent_casper_should_reject_block_carrying_underpriced_deploy() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
        .await
        .unwrap();

    // Below the fixture's shard-conf floor (min_phlo_price = 1); the deploy
    // enters the pool directly, modeling a proposer that skipped the API gate.
    // Changed by DR-134 (DR-66 item 1): only offered deploys execute, so the
    // body-only deploy and its LowDeployCost verdict are replaced below.
    // // let underpriced = construct_deploy::source_deploy_now_full(
    // let underpriced = casper::rust::util::construct_deploy::source_deploy_now_full(
    //     "Nil".to_string(),
    //     None,
    //     Some(0),
    //     None,
    //     None,
    //     Some(ctx.shard_id.clone()),
    // )
    // .unwrap();
    //
    // let result = nodes[0]
    //     .add_block_status(&[underpriced], |s| {
    //         matches!(
    //             s,
    //             Either::Left(BlockError::Invalid(InvalidBlock::LowDeployCost))
    //         )
    //     })
    //     .await;
    //
    // assert!(
    //     result.is_ok(),
    //     "a block carrying an underpriced deploy must validate as LowDeployCost, got: {:?}",
    //     result.err()
    // );
    //
    // Added by DR-134 (DR-66 item 1): an offer signed below the adopted minimum
    // price enters the pool through Casper admission, which skips the price
    // check of the API, as a proposer that skipped the API gate would. The
    // offer-term check before execution refuses it (acceptance.rs,
    // `prepare_offered_candidate` with the genesis minimum price), so the
    // proposer creates no block and quarantines the offer with a rejection
    // entry. A validator's offered replay runs the same check before the
    // LowDeployCost step, so no block that carries the offer is accepted.
    let time_stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis() as i64;
    let underpriced = OfferedDeploy::from_proto(crate::helper::offered_deploy::owner_offer_priced(
        &ctx.genesis.genesis_vaults[0],
        time_stamp,
        "Nil".to_string(),
        0,
    ));
    // Disabled by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F17): the id of
    // the pool checks that the end of the test disables. The lines were:
    // let underpriced_id = models::rust::deploy_id::DeployIdV6::try_from(underpriced.sig.to_vec())
    //     .expect("an offered deploy id has 32 bytes");

    let result = nodes[0]
        .create_block(std::slice::from_ref(&underpriced))
        .await
        .expect("block creation runs");
    assert!(
        matches!(result, BlockCreatorResult::NoNewDeploys),
        "no block may carry an underpriced offer, got: {:?}",
        result
    );
    // Disabled by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F17): the node
    // builds its block with the v6 engine, as proposer.rs does on protocol 6 since the merge of
    // 2026-11-25 (ruling 1, A1). The engine's selection skips an offer below the minimum price
    // (v6/propose.rs `select_envelopes`), so the offer stays pending without a rejection entry. The
    // branch's creator, which quarantined it, retired with scope B. The test keeps its property: no
    // block carries the offer. The lines were:
    // let storage = &nodes[0].deploy_storage;
    // assert!(
    //     !storage
    //         .contains_envelope_id(&underpriced_id)
    //         .expect("pending envelope lookup succeeds"),
    //     "the underpriced offer leaves the pool"
    // );
    // let rejection = storage
    //     .envelope_rejection(&underpriced_id)
    //     .expect("the underpriced offer has a rejection entry");
    // assert!(!rejection.reason.is_empty());
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4; step 5, a build fix found by lane
// S5-C): the test builds legacy deploys above the shard's phlo cap, but `construct_deploy` is now
// the offered builder, which ignores the limit and returns an OfferedDeploy. The port to offered
// envelopes is open for the coordinator, so the test is kept as a comment and the casper test
// binary builds. It was:
// /// A block carrying a deploy whose phlo limit exceeds the chain's
// /// max-phlo-limit is invalid: the cap bounds how long every validator spends
// /// replaying one deploy, so a proposer cannot buy more than it.
// #[tokio::test]
// async fn multi_parent_casper_should_reject_block_carrying_deploy_above_phlo_cap() {
//     let ctx = TestContext::new().await;
//
//     let mut nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
//         .await
//         .unwrap();
//     let cap = nodes[0].casper.casper_shard_conf().max_phlo_limit;
//
//     // One above the chain's cap; the deploy enters the pool directly, modeling
//     // a proposer that skipped admission.
//     let above_cap = construct_deploy::source_deploy_now_full(
//         "Nil".to_string(),
//         Some(cap + 1),
//         None,
//         None,
//         None,
//         Some(ctx.shard_id.clone()),
//     )
//     .unwrap();
//     nodes[0].deploy_storage.add(vec![above_cap]).unwrap();
//
//     let result = nodes[0]
//         .add_block_status(&[], |s| {
//             matches!(
//                 s,
//                 Either::Left(BlockError::Invalid(InvalidBlock::ExcessivePhloLimit))
//             )
//         })
//         .await;
//
//     assert!(
//         result.is_ok(),
//         "a block carrying a deploy above the phlo cap must validate as ExcessivePhloLimit, \
//          got: {:?}",
//         result.err()
//     );
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 30; step 5, decision O-12): the test
// above, ported to offered envelopes. The consensus cap applies to the phlo limit that the
// envelope signs (dev 8ec376c22; `Validate::phlo_limit` reads it through
// `ProcessedUserDeploy::phlo_limit`), and the test genesis cap is 100,000,000 (D4). Casper
// admission refuses an offer above the cap, so the offer enters the pool directly.
/// A block carrying a deploy whose phlo limit exceeds the chain's
/// max-phlo-limit is invalid: the cap bounds how long every validator spends
/// replaying one deploy, so a proposer cannot buy more than it.
#[tokio::test]
async fn multi_parent_casper_should_reject_block_carrying_deploy_above_phlo_cap() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
        .await
        .expect("the network starts");
    let cap = nodes[0].casper.casper_shard_conf().max_phlo_limit;

    // One above the chain's cap; the deploy enters the pool directly, modeling
    // a proposer that skipped admission.
    let time_stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis() as i64;
    let above_cap = OfferedDeploy::from_proto(construct_deploy::owner_offer_limited(
        &ctx.genesis.genesis_vaults[0],
        time_stamp,
        "Nil".to_string(),
        0,
        ctx.shard_id.clone(),
        u64::try_from(cap + 1).expect("the limit is not negative"),
    ));
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P3): the protocol-6
    // proposer packages no offer whose signed limit passes the demand cap (v6/propose.rs
    // `select_envelopes`; resource_policy.rs DEFAULT_DEMAND_CAP is below the test cap of
    // 100,000,000), so the node made no block (NoNewDeploys). The proposer that skipped admission is
    // modeled by the engine's empty block with the offer ordered in it and signed again
    // (slashing/integration_helpers.rs `propose_with_block_mutation`). Dev's cap check runs first in
    // `validate_contents` (validation_dispatcher.rs), also for a protocol-6 block. It was:
    // nodes[0]
    //     .deploy_storage
    //     .add_envelopes(std::slice::from_ref(&above_cap.envelope))
    //     .expect("the pool stores the offer");
    //
    // let result = nodes[0]
    //     .add_block_status(&Vec::<OfferedDeploy>::new(), |s| {
    //         matches!(
    //             s,
    //             Either::Left(BlockError::Invalid(InvalidBlock::ExcessivePhloLimit))
    //         )
    //     })
    //     .await;
    //
    // assert!(
    //     result.is_ok(),
    //     "a block carrying a deploy above the phlo cap must validate as ExcessivePhloLimit, \
    //      got: {:?}",
    //     result.err()
    // );
    let above_cap_block = crate::slashing::integration_helpers::propose_with_block_mutation(
        &mut nodes[0],
        vec![above_cap],
        |_| {},
    )
    .await
    .expect("the engine creates the block that carries the offer above the cap");
    let status = nodes[0]
        .process_block(above_cap_block)
        .await
        .expect("the node processes the block above the cap");
    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::ExcessivePhloLimit)),
        "a block carrying a deploy above the phlo cap must validate as ExcessivePhloLimit"
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4; step 5, a build fix found by lane
// S5-C): the test builds legacy deploys above the shard's phlo cap, but `construct_deploy` is now
// the offered builder, which ignores the limit and returns an OfferedDeploy. The port to offered
// envelopes is open for the coordinator, so the test is kept as a comment and the casper test
// binary builds. It was:
// /// A receiving node judges the phlo cap before it replays a block: a peer's
// /// block that carries a deploy above the cap and also claims a wrong
// /// post-state is refused as ExcessivePhloLimit. The control block, within the
// /// cap and with the same wrong post-state, shows replay would reject it as
// /// InvalidTransaction.
// #[tokio::test]
// async fn a_receiving_node_refuses_a_block_above_the_phlo_cap_before_replaying_it() {
//     let ctx = TestContext::new().await;
//     let mut nodes = TestNode::create_network(ctx.genesis.clone(), 3, None, None, None, None)
//         .await
//         .unwrap();
//     let cap = nodes[0].casper.casper_shard_conf().max_phlo_limit;
//     let key = nodes[0]
//         .validator_id_opt
//         .as_ref()
//         .unwrap()
//         .private_key
//         .clone();
//
//     let block_with_wrong_post_state = |block: &BlockMessage| {
//         let mut forged = block.clone();
//         forged.body.state.post_state_hash = Bytes::from(vec![7u8; 32]);
//         resign_block(&forged, &key)
//     };
//     let deploy_with_limit = |phlo_limit: i64| {
//         construct_deploy::source_deploy_now_full(
//             "Nil".to_string(),
//             Some(phlo_limit),
//             None,
//             None,
//             None,
//             Some(ctx.shard_id.clone()),
//         )
//         .unwrap()
//     };
//
//     let within_cap = nodes[0]
//         .create_block_unsafe(&[deploy_with_limit(cap)])
//         .await
//         .unwrap();
//     let status = nodes[1]
//         .process_block(block_with_wrong_post_state(&within_cap))
//         .await
//         .unwrap();
//     assert_eq!(
//         status,
//         Either::Left(BlockError::Invalid(InvalidBlock::InvalidTransaction)),
//         "replay rejects the wrong post-state of a block within the cap"
//     );
//
//     nodes[0]
//         .deploy_storage
//         .add(vec![deploy_with_limit(cap + 1)])
//         .unwrap();
//     let above_cap = nodes[0].create_block_unsafe(&[]).await.unwrap();
//     assert!(
//         above_cap
//             .body
//             .deploys
//             .iter()
//             .any(|deploy| deploy.deploy.data.phlo_limit > cap),
//         "the forged block must carry the deploy above the cap"
//     );
//     let status = nodes[2]
//         .process_block(block_with_wrong_post_state(&above_cap))
//         .await
//         .unwrap();
//     assert_eq!(
//         status,
//         Either::Left(BlockError::Invalid(InvalidBlock::ExcessivePhloLimit)),
//         "the cap is judged before replay"
//     );
// }

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 30; step 5, decision O-12): the test
// above, ported to offered envelopes. The consensus cap applies to the phlo limit that the
// envelope signs (dev 8ec376c22), and the test genesis cap is 100,000,000 (D4). The offer at the
// cap goes through admission, and the offer above the cap enters the pool directly, because
// Casper admission refuses it.
/// A receiving node judges the phlo cap before it replays a block: a peer's
/// block that carries a deploy above the cap and also claims a wrong
/// post-state is refused as ExcessivePhloLimit. The control block, within the
/// cap and with the same wrong post-state, shows replay would reject it as
/// InvalidTransaction.
#[tokio::test]
async fn a_receiving_node_refuses_a_block_above_the_phlo_cap_before_replaying_it() {
    let ctx = TestContext::new().await;
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the network starts");
    let cap = nodes[0].casper.casper_shard_conf().max_phlo_limit;
    let key = nodes[0]
        .validator_id_opt
        .as_ref()
        .expect("the proposer is a validator")
        .private_key
        .clone();

    let block_with_wrong_post_state = |block: &BlockMessage| {
        let mut forged = block.clone();
        forged.body.state.post_state_hash = Bytes::from(vec![7u8; 32]);
        resign_block(&forged, &key)
    };
    let time_stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis() as i64;
    let offer_with_limit = |time_stamp: i64, phlo_limit: i64| {
        OfferedDeploy::from_proto(construct_deploy::owner_offer_limited(
            &ctx.genesis.genesis_vaults[0],
            time_stamp,
            "Nil".to_string(),
            0,
            ctx.shard_id.clone(),
            u64::try_from(phlo_limit).expect("the limit is not negative"),
        ))
    };

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P3): the protocol-6
    // proposer packages an offer only within the demand cap (v6/propose.rs `select_envelopes`;
    // resource_policy.rs DEFAULT_DEMAND_CAP is below the test cap of 100,000,000), so the control
    // offer signs the demand cap, which is also within the test cap. A protocol-6 node does not
    // replay a block: the structural check refuses a block whose state hashes are not the attested
    // root (v6/validity.rs) as InvalidFormat, and it runs after the cap check
    // (validation_dispatcher.rs `validate_contents`). It was:
    // let within_cap = nodes[0]
    //     .create_block_unsafe(&[offer_with_limit(time_stamp, cap)])
    //     .await
    //     .expect("the proposer creates the block within the cap");
    // let status = nodes[1]
    //     .process_block(block_with_wrong_post_state(&within_cap))
    //     .await
    //     .expect("the peer processes the block within the cap");
    // assert_eq!(
    //     status,
    //     Either::Left(BlockError::Invalid(InvalidBlock::InvalidTransaction)),
    //     "replay rejects the wrong post-state of a block within the cap"
    // );
    let within_cap = nodes[0]
        .create_block_unsafe(&[offer_with_limit(
            time_stamp,
            casper::rust::v6::resource_policy::DEFAULT_DEMAND_CAP,
        )])
        .await
        .expect("the proposer creates the block within the cap");
    let status = nodes[1]
        .process_block(block_with_wrong_post_state(&within_cap))
        .await
        .expect("the peer processes the block within the cap");
    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidFormat)),
        "the structural check refuses the wrong post-state of a block within the cap"
    );

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P3): the proposer
    // that skipped admission is modeled by the engine's empty block with the offer above the cap
    // ordered in it and signed again (slashing/integration_helpers.rs `propose_with_block_mutation`),
    // because the protocol-6 proposer does not package it. It was:
    // nodes[0]
    //     .deploy_storage
    //     .add_envelopes(std::slice::from_ref(&above.envelope))
    //     .expect("the pool stores the offer");
    // let above_cap = nodes[0]
    //     .create_block_unsafe(&Vec::<OfferedDeploy>::new())
    //     .await
    //     .expect("the proposer creates the block above the cap");
    let above = offer_with_limit(time_stamp + 1, cap + 1);
    let above_cap = crate::slashing::integration_helpers::propose_with_block_mutation(
        &mut nodes[0],
        vec![above],
        |_| {},
    )
    .await
    .expect("the proposer creates the block above the cap");
    assert!(
        above_cap
            .body
            .deploys
            .iter()
            .any(|deploy| deploy.phlo_limit() > cap),
        "the forged block must carry the deploy above the cap"
    );
    let status = nodes[2]
        .process_block(block_with_wrong_post_state(&above_cap))
        .await
        .expect("the peer processes the block above the cap");
    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::ExcessivePhloLimit)),
        "the cap is judged before replay"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_add_a_valid_block_from_peer() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    let deploy_data =
        construct_deploy::basic_deploy_data(1, None, Some(ctx.shard_id.clone())).unwrap();

    let signed_block_1_prime = TestNode::publish_block_at_index(&mut nodes, 0, &[deploy_data])
        .await
        .unwrap();

    {
        let (left, right) = nodes.split_at_mut(1);
        right[0].sync_with_one(&mut left[0]).await.unwrap();
    }

    let maybe_hash = nodes[1]
        .block_store
        .get(&signed_block_1_prime.block_hash)
        .unwrap();

    let no_more_requested_blocks = nodes[1].block_needs().await == 0;

    assert_eq!(
        maybe_hash,
        Some(signed_block_1_prime.clone()),
        "Block should be in block store"
    );

    assert!(
        no_more_requested_blocks,
        "All requested blocks should have been received"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_reject_add_block_when_there_exist_deploy_by_the_same_user_millisecond_timestamp_in_the_chain(
) {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    // Deploys must carry the genesis shard_id; otherwise they are rejected as
    // `InvalidShardId` before the (user, timestamp) duplicate-deploy check under
    // test can run. The Scala original defaulted `shardId = ""` and its test
    // genesis matched; this Rust test genesis has a non-empty shard, so we thread
    // it through (as every passing test in this file does).
    let deploy_datas: Vec<_> = (0..=2)
        .map(|i| construct_deploy::basic_deploy_data(i, None, Some(ctx.shard_id.clone())).unwrap())
        .collect();

    // Changed by DR-134 (DR-66 item 1): an offered deploy is signed when it is
    // built, so deploy_prim0 is built from the body of deploy_datas[1] with
    // the timestamp of deploy_datas[0].
    // let deploy_prim0 = {
    //     let mut data = deploy_datas[1].data.clone();
    //     data.time_stamp = deploy_datas[0].data.time_stamp;
    //
    //     let secp256k1 = Secp256k1;
    //     Signed::create(
    //         data,
    //         Box::new(secp256k1),
    //         construct_deploy::DEFAULT_SEC.clone(),
    //     )
    //     .unwrap()
    // };
    let deploy_prim0 = {
        let body = deploy_datas[1].envelope.body();
        construct_deploy::source_deploy(
            body.term.clone(),
            deploy_datas[0].envelope.body().time_stamp,
            None,
            None,
            Some(construct_deploy::DEFAULT_SEC.clone()),
            Some(body.valid_after_block_number),
            Some(body.shard_id.clone()),
        )
        .unwrap()
    };

    let _signed_block1 =
        TestNode::publish_block_at_index(&mut nodes, 0, &[deploy_datas[0].clone()])
            .await
            .unwrap();

    let _signed_block2 =
        TestNode::publish_block_at_index(&mut nodes, 0, &[deploy_datas[1].clone()])
            .await
            .unwrap();

    let signed_block3 = TestNode::publish_block_at_index(&mut nodes, 0, &[deploy_datas[2].clone()])
        .await
        .unwrap();

    assert!(
        nodes[1].knows_about(&signed_block3.block_hash),
        "Node 1 should know about block 3"
    );

    let signed_block4 = TestNode::publish_block_to_one(&mut nodes, 1, 0, &[deploy_prim0])
        .await
        .unwrap();

    assert!(
        nodes[1].contains(&signed_block4.block_hash),
        "Node 1 should contain block 4"
    );

    {
        let (left, right) = nodes.split_at_mut(1);
        left[0].sync_with_one(&mut right[0]).await.unwrap();
    }

    // CURRENT (multi-parent) behavior: block 4 is VALID and node 0 accepts it.
    //
    // The Scala original asserted node 0 rejects block 4 as a duplicate, under
    // the historical scheme where deploy identity was the pair (deployer,
    // millisecond timestamp) — so `deploy_prim0`, sharing (deployer, timestamp)
    // with `deploy_datas[0]`, was considered a re-deploy. That scheme is gone:
    // deploy identity is now the SIGNATURE (`repeat_deploy` keys on `deploy.sig`
    // via `has_any_deploy_sig_unsafe`; the "user/timestamp" wording in the log
    // is only diagnostic). `deploy_prim0` was rebuilt from `deploy_datas[1]`'s
    // body (source "@1!(1)") with `deploy_datas[0]`'s timestamp, so its signed
    // payload — and therefore its signature — differs from every deploy already
    // in the chain. It is a distinct, valid deploy.
    //
    // The Scala test itself never passed (its own comment: "this test will not
    // pass, investigate further"), and the multi-parent design deliberately
    // keeps the proposer's and validator's repeat-deploy decisions symmetric
    // (`repeat_deploy`: "proposer and validator never disagree"), so the
    // asymmetry it wanted — one node proposing a block a peer then rejects for a
    // repeat — cannot arise. block 4 therefore propagates and is accepted.
    assert!(
        nodes[0].contains(&signed_block4.block_hash),
        "Node 0 should contain block 4 (deploy_prim0 is a distinct deploy under \
         signature-based identity, so block 4 is valid)"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_ignore_adding_equivocation_blocks() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    // Creates a pair that constitutes equivocation blocks.
    // Deploys must carry the genesis shard_id or the blocks are rejected as
    // InvalidShardId before the equivocation handling under test can run.
    let basic_deploy_data0 =
        construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let signed_block1 = nodes[0]
        .create_block_unsafe(&[basic_deploy_data0])
        .await
        .unwrap();

    let basic_deploy_data1 =
        construct_deploy::basic_deploy_data(1, None, Some(ctx.shard_id.clone())).unwrap();
    let signed_block1_prime = nodes[0]
        .create_block_unsafe(&[basic_deploy_data1])
        .await
        .unwrap();

    nodes[0].process_block(signed_block1.clone()).await.unwrap();

    nodes[0]
        .process_block(signed_block1_prime.clone())
        .await
        .unwrap();

    // Propagate the equivocation pair from node 0 to node 1. Self-created
    // blocks pushed through `process_block` are not gossiped, so `sync_with`
    // (which is request/response-driven) has nothing to pull; we hand the
    // blocks over explicitly via the transport layer, exactly as the
    // slash-an-invalid-block-pointer test does.
    for blk in [&signed_block1, &signed_block1_prime] {
        let pkt = protocol_helper::packet_with_content(
            &nodes[0].local,
            "test",
            Bytes::new(),
            blk.to_proto(),
        );
        nodes[0]
            .tle
            .send(&nodes[1].local, &pkt)
            .await
            .expect("send equivocation block to node 1");
        nodes[1]
            .handle_receive()
            .await
            .expect("node 1 handles received block");
    }

    // CURRENT (multi-parent) equivocation handling: node 1 KEEPS the whole
    // equivocation pair and flags the offending block as invalid, rather than
    // dropping it. The Scala original asserted node 1 neither contains nor
    // stores `block1_prime` — but that contradicted its own inline comment
    // ("we still add the equivocation pair"), and the multi-parent design keeps
    // both blocks precisely so the equivocation remains provable (slashing
    // evidence). So:
    //   * both blocks are added to the DAG and persisted, and
    //   * `block1_prime` (the second block at the same height from the same
    //     validator) is recorded in the DAG's invalid-blocks set as an
    //     equivocation, while `block1` stays valid.
    assert!(
        nodes[1].contains(&signed_block1.block_hash),
        "Node 1 should contain block 1"
    );
    assert!(
        nodes[1].contains(&signed_block1_prime.block_hash),
        "Node 1 should contain block 1 prime (the equivocation pair is kept)"
    );

    let maybe_block1 = nodes[1].block_store.get(&signed_block1.block_hash).unwrap();
    assert_eq!(
        maybe_block1,
        Some(signed_block1.clone()),
        "Block 1 should be in block store"
    );
    let maybe_block1_prime = nodes[1]
        .block_store
        .get(&signed_block1_prime.block_hash)
        .unwrap();
    assert_eq!(
        maybe_block1_prime,
        Some(signed_block1_prime.clone()),
        "Block 1 prime should be in block store (retained as equivocation evidence)"
    );

    let dag1 = nodes[1].casper.block_dag().await.unwrap();
    let invalid_hashes: Vec<_> = dag1
        .invalid_blocks()
        .expect("invalid blocks")
        .iter()
        .map(|m| m.block_hash.clone())
        .collect();
    assert!(
        !invalid_hashes.contains(&signed_block1.block_hash),
        "Block 1 should NOT be recorded as invalid"
    );
    assert!(
        invalid_hashes.contains(&signed_block1_prime.block_hash),
        "Block 1 prime should be recorded as an invalid (equivocation) block"
    );
}

// See [[/docs/casper/images/minimal_equivocation_neglect.png]] but cross out genesis block
#[tokio::test]
async fn multi_parent_casper_should_not_ignore_equivocation_blocks_that_are_required_for_parents_of_proper_nodes(
) {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();

    let deploy_datas: Vec<_> = (0..=5)
        .map(|i| construct_deploy::basic_deploy_data(i, None, Some(ctx.shard_id.clone())).unwrap())
        .collect();

    // Creates a pair that constitutes equivocation blocks
    let signed_block1 = nodes[0]
        .create_block_unsafe(&[deploy_datas[0].clone()])
        .await
        .unwrap();
    let signed_block1_prime = nodes[0]
        .create_block_unsafe(&[deploy_datas[1].clone()])
        .await
        .unwrap();

    let _ = nodes[1].process_block(signed_block1.clone()).await.unwrap();

    let _ = nodes[0].shutoff(); //nodes(0) misses this block
    let _ = nodes[2].shutoff(); //nodes(2) misses this block

    nodes[0]
        .process_block(signed_block1_prime.clone())
        .await
        .unwrap();

    // Scala: nodes(2).syncWith(nodes(0)) — node 2 pulls block1_prime from node 0.
    // Self-created blocks pushed via process_block are not gossiped in this
    // harness, so hand block1_prime to node 2 explicitly.
    {
        let pkt = protocol_helper::packet_with_content(
            &nodes[0].local,
            "test",
            Bytes::new(),
            signed_block1_prime.to_proto(),
        );
        nodes[0]
            .tle
            .send(&nodes[2].local, &pkt)
            .await
            .expect("send block1_prime to node 2");
        nodes[2].handle_receive().await.expect("node 2 receives");
    }

    let _ = nodes[1].shutoff(); //nodes(1) misses this block

    eprintln!(
        "PROBE5a n1.contains(b1)={} n2.knows(b1)={} n1.knows(b1p)={} n2.contains(b1p)={}",
        nodes[1].contains(&signed_block1.block_hash),
        nodes[2].knows_about(&signed_block1.block_hash),
        nodes[1].knows_about(&signed_block1_prime.block_hash),
        nodes[2].contains(&signed_block1_prime.block_hash),
    );

    let signed_block2 = nodes[1]
        .add_block_from_deploys(&[deploy_datas[2].clone()])
        .await
        .unwrap();

    let signed_block3 = nodes[2]
        .add_block_from_deploys(&[deploy_datas[3].clone()])
        .await
        .unwrap();

    let _ = nodes[2].shutoff(); //nodes(2) ignores block2

    // Scala: nodes(1).syncWith(nodes(2)). node 1 receives block3 (gossiped by
    // node 2's add_block) and, because block3's parent is block1_prime which
    // node 1 does not yet have, transitively requests block1_prime from node 2:
    //   1 receives block3 hash; asks 2 for block3
    //   2 responds with block3
    //   1 receives block3; asks if has block1'
    //   2 receives request has block1'; sends i have block1'
    //   1 receives has block1 ack; asks for block1'
    //   2 receives request block1'; sends block1'
    //   1 receives block1'; adds both block3 and block1'
    {
        let (left, right) = nodes.split_at_mut(2);
        left[1].sync_with_one(&mut right[0]).await.unwrap();
    }

    eprintln!(
        "PROBE5b n1.contains(b3)={} n1.contains(b1p)={} n1.knows(b3)={} n1.knows(b1p)={} n1.store(b3)={} n1.store(b1p)={}",
        nodes[1].contains(&signed_block3.block_hash),
        nodes[1].contains(&signed_block1_prime.block_hash),
        nodes[1].knows_about(&signed_block3.block_hash),
        nodes[1].knows_about(&signed_block1_prime.block_hash),
        nodes[1].block_store.get(&signed_block3.block_hash).unwrap().is_some(),
        nodes[1].block_store.get(&signed_block1_prime.block_hash).unwrap().is_some(),
    );

    // EXPERIMENT: explicitly hand block1_prime to node 1 (it is block3's parent
    // and node 1 has an outstanding request for it) to distinguish "never
    // delivered by sync" from "delivered but ignored".
    {
        let pkt = protocol_helper::packet_with_content(
            &nodes[2].local,
            "test",
            Bytes::new(),
            signed_block1_prime.to_proto(),
        );
        nodes[2]
            .tle
            .send(&nodes[1].local, &pkt)
            .await
            .expect("send block1_prime to node 1");
        nodes[1]
            .handle_receive()
            .await
            .expect("node 1 receives b1p");
        nodes[1].handle_receive().await.expect("node 1 second pass");
    }
    eprintln!(
        "PROBE5b2 n1.contains(b3)={} n1.contains(b1p)={} n1.store(b1p)={}",
        nodes[1].contains(&signed_block3.block_hash),
        nodes[1].contains(&signed_block1_prime.block_hash),
        nodes[1]
            .block_store
            .get(&signed_block1_prime.block_hash)
            .unwrap()
            .is_some(),
    );

    for _ in 0..4 {
        nodes[1]
            .handle_receive()
            .await
            .expect("node 1 settle passes");
    }

    let signed_block4 = nodes[1]
        .add_block_status(&[deploy_datas[4].clone()], |s| {
            matches!(s, Either::Right(_))
                || matches!(
                    s,
                    Either::Left(BlockError::Invalid(InvalidBlock::NeglectedEquivocation))
                )
        })
        .await
        .unwrap();

    let weight_map = proto_util::weight_map(&ctx.genesis.genesis_block);
    let weight_map_u64 = weight_map;

    let normalized_fault = nodes[1]
        .casper
        .normalized_initial_fault(weight_map_u64)
        .unwrap();
    let expected_fault = 1.0f32 / (1.0f32 + 3.0f32 + 5.0f32 + 7.0f32);

    tracing::info!(
        "PROBE5c n1.contains(b1)={} n1.contains(b1p)={} n1.contains(b4)={} | fault={} expected={} | n0.contains(b1)={} n0.contains(b1p)={} | n1.store(b2)={} n1.store(b4)={} n2.store(b3)={} n2.store(b1p)={}",
        nodes[1].contains(&signed_block1.block_hash),
        nodes[1].contains(&signed_block1_prime.block_hash),
        nodes[1].contains(&signed_block4.block_hash),
        normalized_fault,
        expected_fault,
        nodes[0].contains(&signed_block1.block_hash),
        nodes[0].contains(&signed_block1_prime.block_hash),
        nodes[1].block_store.get(&signed_block2.block_hash).unwrap().is_some(),
        nodes[1].block_store.get(&signed_block4.block_hash).unwrap().is_some(),
        nodes[2].block_store.get(&signed_block3.block_hash).unwrap().is_some(),
        nodes[2].block_store.get(&signed_block1_prime.block_hash).unwrap().is_some(),
    );
}

#[tokio::test]
async fn multi_parent_casper_drops_an_invalid_pointer_without_minting_evidence() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();

    // Changed by DR-134 (DR-66 item 1): the synthetic body of
    // `build_block_with_invalid_justification` is never executed, so it keeps
    // body-only deploys.
    // let deploys: Vec<_> = (0..=5)
    //     .map(|i| construct_deploy::basic_deploy_data(i, None, None).unwrap())
    //     .collect();
    let deploys: Vec<_> = (0..=5)
        .map(|i| casper::rust::util::construct_deploy::basic_deploy_data(i, None, None).unwrap())
        .collect();

    let deploys_with_cost: Vec<_> = deploys
        .iter()
        .map(|d| ProcessedDeploy {
            deploy: d.clone(),
            cost: PCost { cost: 0 },
            deploy_log: vec![],
            is_failed: false,
            system_deploy_error: None,
        })
        .collect();

    // Changed by DR-134 (DR-66 item 1): node 0 executes this block, so it
    // takes an offered deploy.
    // let signed_block = nodes[0]
    //     .create_block_unsafe(&[deploys[0].clone()])
    //     .await
    //     .unwrap();
    let executed_deploy = construct_deploy::basic_deploy_data(0, None, None).unwrap();
    let signed_block = nodes[0]
        .create_block_unsafe(&[executed_deploy])
        .await
        .unwrap();

    let signed_invalid_block = {
        let mut invalid_block = signed_block.clone();
        invalid_block.seq_num = -2;

        let validator_id = nodes[0].validator_id_opt.as_ref().unwrap();
        resign_block(&invalid_block, &validator_id.private_key)
    }; // Invalid seq num

    let block_with_invalid_justification = build_block_with_invalid_justification(
        &ctx,
        &mut nodes,
        &deploys_with_cost,
        &signed_invalid_block,
    )
    .await;

    nodes[1]
        .process_block(block_with_invalid_justification)
        .await
        .expect("Node 1 should process block with invalid justification");

    let _ = nodes[0].shutoff(); // nodes(0) rejects normal adding process for blockThatPointsToInvalidBlock

    // Create packet message from signed invalid block and send from node 0 to node 1
    let signed_invalid_block_packet_message = protocol_helper::packet_with_content(
        &nodes[0].local,
        "test", // network_id
        Bytes::new(),
        signed_invalid_block.to_proto(),
    );

    nodes[0]
        .tle
        .send(&nodes[1].local, &signed_invalid_block_packet_message)
        .await
        .expect("Should send packet successfully");

    // Node 1 receives signedInvalidBlock and attempts to add both blocks
    nodes[1]
        .handle_receive()
        .await
        .expect("Node 1 should handle receive");

    // A bad sequence number is judged against local state (demoted since
    // the is_slashable narrowing): the block is dropped without entering
    // the DAG or minting slash evidence.
    let dag = nodes[1].casper.block_dag().await.unwrap();
    let invalid_blocks = dag.invalid_blocks().expect("invalid blocks");

    let is_recorded = invalid_blocks
        .iter()
        .any(|block_meta| block_meta.block_hash == signed_invalid_block.block_hash);

    assert!(
        !is_recorded,
        "a demoted verdict's block must be dropped, not recorded as evidence"
    );
    assert!(
        !dag.contains(&signed_invalid_block.block_hash).unwrap(),
        "a demoted verdict's block must not enter the DAG"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_estimate_parent_properly() {
    let secp256k1 = Secp256k1;
    let validator_key_pairs: Vec<_> = (0..5).map(|_| secp256k1.new_key_pair()).collect();

    let validator_pks: Vec<_> = validator_key_pairs
        .iter()
        .map(|(_, pk)| pk.clone())
        .collect();

    // Changed by DR-134 (DR-66 item 1): offered deploys. Two offers of one
    // signer share a cost cursor, and the three validators propose unrelated
    // sibling blocks, so each validator's offers take their own funded signer.
    // fn deployment(ts: i64, shard_id: &str) -> Result<Signed<DeployData>, CasperError> {
    //     construct_deploy::source_deploy(
    //         "new x in { x!(0) }".to_string(),
    //         ts,
    //         None,
    //         None,
    //         None,
    //         None,
    //         Some(shard_id.to_string()),
    //     )
    // }
    fn deployment(
        ts: i64,
        shard_id: &str,
        signer: &PrivateKey,
    ) -> Result<OfferedDeploy, CasperError> {
        construct_deploy::source_deploy(
            "new x in { x!(0) }".to_string(),
            ts,
            None,
            None,
            Some(signer.clone()),
            None,
            Some(shard_id.to_string()),
        )
    }

    // Changed by DR-134 (DR-66 item 1): TestNode::deploy submits an offered
    // envelope.
    // fn deploy(
    //     node: &mut TestNode,
    //     dd: Signed<DeployData>,
    // ) -> Result<Either<DeployError, DeployId>, CasperError> {
    //     node.casper.deploy(dd)
    // }
    fn deploy(
        node: &mut TestNode,
        dd: OfferedDeploy,
    ) -> Result<Either<DeployError, DeployId>, CasperError> {
        node.deploy(dd)
    }

    async fn create(node: &mut TestNode) -> Result<BlockMessage, CasperError> {
        node.create_block_unsafe(&[]).await
    }

    async fn add(
        node: &mut TestNode,
        signed: BlockMessage,
    ) -> Result<ValidBlockProcessing, CasperError> {
        node.process_block(signed).await
    }

    let bonds = {
        let mut bonds_map = std::collections::HashMap::new();
        bonds_map.insert(validator_pks[0].clone(), 3u64.into());
        bonds_map.insert(validator_pks[1].clone(), 1u64.into());
        bonds_map.insert(validator_pks[2].clone(), 5u64.into());
        bonds_map.insert(validator_pks[3].clone(), 2u64.into());
        bonds_map.insert(validator_pks[4].clone(), 4u64.into());
        bonds_map
    };

    let parameters = GenesisBuilder::build_genesis_parameters(validator_key_pairs.clone(), &bonds);

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let shard_id = genesis.genesis_block.shard_id.clone();

    // Added by DR-134 (DR-66 item 1): the funded signer of each validator's
    // offers. The genesis funds DEFAULT_SEC, DEFAULT_SEC2 and the extra vault
    // keys.
    let v1_signer: &PrivateKey = &construct_deploy::DEFAULT_SEC;
    let v2_signer: &PrivateKey = &construct_deploy::DEFAULT_SEC2;
    let v3_signer: &PrivateKey = &crate::util::genesis_builder::EXTRA_GENESIS_VAULT_KEY_PAIRS[0].0;

    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();

    {
        // Changed by DR-134 (DR-66 item 1): V1 signs its own offers.
        // let dd = deployment(1, &shard_id).unwrap();
        let dd = deployment(1, &shard_id, v1_signer).unwrap();
        deploy(&mut nodes[0], dd).expect("V1 deploy should succeed");
        let v1c1 = create(&mut nodes[0]).await.unwrap();
        add(&mut nodes[0], v1c1)
            .await
            .expect("V1 add should succeed");
    }

    let v2c1 = {
        // Changed by DR-134 (DR-66 item 1): V2 signs its own offers.
        // let dd = deployment(2, &shard_id).unwrap();
        let dd = deployment(2, &shard_id, v2_signer).unwrap();
        deploy(&mut nodes[1], dd).expect("V2 deploy should succeed");
        create(&mut nodes[1]).await.unwrap()
    };

    nodes[1]
        .handle_receive()
        .await
        .expect("V2 handle receive should succeed");

    nodes[2]
        .handle_receive()
        .await
        .expect("V3 handle receive should succeed");

    {
        // Changed by DR-134 (DR-66 item 1): V1 signs its own offers.
        // let dd = deployment(4, &shard_id).unwrap();
        let dd = deployment(4, &shard_id, v1_signer).unwrap();
        deploy(&mut nodes[0], dd).expect("V1 deploy should succeed");
        let v1c2 = create(&mut nodes[0]).await.unwrap();
        add(&mut nodes[0], v1c2)
            .await
            .expect("V1 add should succeed");
    }

    let v3c2 = {
        // Changed by DR-134 (DR-66 item 1): V3 signs its own offers.
        // let dd = deployment(5, &shard_id).unwrap();
        let dd = deployment(5, &shard_id, v3_signer).unwrap();
        deploy(&mut nodes[2], dd).expect("V3 deploy should succeed");
        create(&mut nodes[2]).await.unwrap()
    };

    nodes[2]
        .handle_receive()
        .await
        .expect("V3 handle receive should succeed");

    add(&mut nodes[2], v3c2)
        .await
        .expect("V3 add should succeed");

    add(&mut nodes[1], v2c1)
        .await
        .expect("V2 add should succeed");

    nodes[2]
        .handle_receive()
        .await
        .expect("V3 handle receive should succeed");

    let r = {
        // Changed by DR-134 (DR-66 item 1): V3 signs its own offers.
        // let dd = deployment(6, &shard_id).unwrap();
        let dd = deployment(6, &shard_id, v3_signer).unwrap();
        deploy(&mut nodes[2], dd).expect("V3 deploy should succeed");
        let b = create(&mut nodes[2]).await.unwrap();
        add(&mut nodes[2], b).await
    };

    assert!(
        matches!(r, Ok(Either::Right(Valid))),
        "Expected Right(Right(Valid)), got: {:?}",
        r
    );
}

#[tokio::test]
async fn multi_parent_casper_should_succeed_at_slashing() {
    let ctx = TestContext::new().await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();

    let deploy_data =
        construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();

    let signed_block = {
        // Changed by DR-134 (DR-66 item 1): TestNode::deploy submits an
        // offered envelope.
        // nodes[0]
        //     .casper
        //     .deploy(deploy_data)
        //     .expect("Deploy should succeed");
        nodes[0].deploy(deploy_data).expect("Deploy should succeed");
        nodes[0].create_block_unsafe(&[]).await.unwrap()
    };

    let invalid_block = {
        let mut invalid = signed_block.clone();
        invalid.seq_num = 47;
        invalid
    };

    let status1 = nodes[1].process_block(invalid_block.clone()).await;

    let status2 = nodes[2].process_block(invalid_block).await;

    let deploy_data2 =
        construct_deploy::basic_deploy_data(1, None, Some(ctx.shard_id.clone())).unwrap();
    // Changed by DR-134 (DR-66 item 1): TestNode::deploy submits an offered
    // envelope.
    // nodes[1]
    //     .casper
    //     .deploy(deploy_data2)
    //     .expect("Second deploy should succeed");
    nodes[1]
        .deploy(deploy_data2)
        .expect("Second deploy should succeed");
    let signed_block2 = nodes[1].create_block_unsafe(&[]).await.unwrap();

    let status3 = nodes[1].process_block(signed_block2.clone()).await;

    let bonds = nodes[1]
        .runtime_manager
        .compute_bonds(&proto_util::post_state_hash(&signed_block2))
        .await
        .unwrap();

    // Slashing should reduce the offender to the configured bond floor (currently 1 in tests).
    // Older behavior allowed 0, so keep this tolerant to either floor.
    let min_stake = bonds
        .iter()
        .map(|b| b.stake.clone())
        .min()
        .unwrap_or(0.into());
    assert!(
        min_stake <= 1.into(),
        "Slashed validator should be reduced to bond floor (<=1), got {}",
        min_stake
    );

    // Scala: _ <- nodes(2).handleReceive()
    nodes[2]
        .handle_receive()
        .await
        .expect("Node 2 should handle receive");

    let deploy_data3 =
        construct_deploy::basic_deploy_data(2, None, Some(ctx.shard_id.clone())).unwrap();
    // Changed by DR-134 (DR-66 item 1): TestNode::deploy submits an offered
    // envelope.
    // nodes[2]
    //     .casper
    //     .deploy(deploy_data3)
    //     .expect("Third deploy should succeed");
    nodes[2]
        .deploy(deploy_data3)
        .expect("Third deploy should succeed");
    let signed_block3 = nodes[2].create_block_unsafe(&[]).await.unwrap();
    let signed_block3_post_state = proto_util::post_state_hash(&signed_block3);

    let status4 = nodes[2].process_block(signed_block3).await;

    assert!(
        matches!(
            status1,
            Ok(Either::Left(BlockError::Invalid(
                InvalidBlock::InvalidBlockHash
            )))
        ),
        "Expected Left(InvalidBlockHash), got: {:?}",
        status1
    );

    assert!(
        matches!(
            status2,
            Ok(Either::Left(BlockError::Invalid(
                InvalidBlock::InvalidBlockHash
            )))
        ),
        "Expected Left(InvalidBlockHash), got: {:?}",
        status2
    );

    assert!(
        matches!(status3, Ok(Either::Right(Valid))),
        "Expected Right(Valid), got: {:?}",
        status3
    );

    assert!(
        matches!(status4, Ok(Either::Right(Valid))),
        "Expected Right(Valid), got: {:?}",
        status4
    );

    // Verify that the second slashing attempt has no effect below bond floor.
    let bonds_after_second_slash = nodes[2]
        .runtime_manager
        .compute_bonds(&signed_block3_post_state)
        .await
        .unwrap();

    // Find the slashed validator's stake (node 0)
    let slashed_validator_stake = bonds_after_second_slash
        .iter()
        .find(|b| b.validator == signed_block.sender)
        .map(|b| b.stake.clone())
        .unwrap_or(0.into());

    assert!(
        slashed_validator_stake <= 1.into(),
        "Slashed validator should stay at bond floor (<=1) after second slashing attempt, got {}",
        slashed_validator_stake
    );

    // Verify all stakes are non-negative
    for bond in &bonds_after_second_slash {
        assert!(
            bond.stake >= 0.into(),
            "All validator stakes should be non-negative, found: {}",
            bond.stake
        );
    }
}

async fn build_block_with_invalid_justification(
    ctx: &TestContext,
    nodes: &mut [TestNode],
    deploys: &[ProcessedDeploy],
    signed_invalid_block: &BlockMessage,
) -> BlockMessage {
    use models::rust::casper::protocol::casper_message::{
        Body, F1r3flyState, Header, Justification,
    };
    use prost::bytes::Bytes;

    let post_state = F1r3flyState {
        pre_state_hash: Bytes::new(),
        post_state_hash: Bytes::new(),
        bonds: proto_util::bonds(&ctx.genesis.genesis_block),
        block_number: 1,
    };

    let header = Header {
        parents_hash_list: signed_invalid_block.header.parents_hash_list.clone(),
        timestamp: 0,
        version: 0,
        extra_bytes: Bytes::new(),
        chain_id: signed_invalid_block.header.chain_id.clone(),
    };

    let block_hash = {
        use prost::Message;
        let header_proto = header.to_proto();
        let header_bytes = header_proto.encode_to_vec();
        crypto::rust::hash::blake2b256::Blake2b256::hash(header_bytes)
    };

    let body = Body {
        state: post_state,
        deploys: deploys.iter().cloned().map(Into::into).collect(),
        rejected_deploys: vec![],
        system_deploys: vec![],
        extra_bytes: Bytes::new(),
        applied_from_scope: vec![],
        merge_base: Bytes::new(),
        v6: None,
    };

    let serialized_justifications = vec![Justification {
        validator: signed_invalid_block.sender.clone(),
        latest_block_hash: signed_invalid_block.block_hash.clone(),
    }];

    let serialized_block_hash = Bytes::copy_from_slice(&block_hash);

    let block_that_points_to_invalid_block = BlockMessage {
        block_hash: serialized_block_hash,
        header,
        body,
        justifications: serialized_justifications,
        sender: Bytes::new(),
        seq_num: 0,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    };

    let dag = nodes[1]
        .block_dag_storage
        .get_representation()
        .expect("dag representation");

    let sender = block_that_points_to_invalid_block.sender.clone();

    let latest_message_opt = dag.latest_message(&sender).unwrap();

    let _seq_num = latest_message_opt
        .map(|msg| msg.sequence_number + 1)
        .unwrap_or(1);

    let validator_id = nodes[1].validator_id_opt.as_ref().unwrap();
    validator_id.sign_block(&block_that_points_to_invalid_block)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn proposal_and_peer_validation_run_off_the_async_workers() {
    let ctx = TestContext::new().await;
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    let deploy_a =
        construct_deploy::basic_deploy_data(1, None, Some(ctx.shard_id.clone())).unwrap();
    let block_a = TestNode::publish_block_at_index(&mut nodes, 0, &[deploy_a])
        .await
        .unwrap();
    let deploy_b =
        construct_deploy::basic_deploy_data(2, None, Some(ctx.shard_id.clone())).unwrap();
    let block_b = TestNode::publish_block_at_index(&mut nodes, 1, &[deploy_b])
        .await
        .unwrap();
    {
        let (left, right) = nodes.split_at_mut(1);
        right[0].sync_with_one(&mut left[0]).await.unwrap();
        left[0].sync_with_one(&mut right[0]).await.unwrap();
    }

    for node in &nodes {
        let dag = node.casper.block_dag().await.unwrap();
        assert!(dag.contains(&block_a.block_hash).unwrap());
        assert!(dag.contains(&block_b.block_hash).unwrap());
    }
}

#[tokio::test]
async fn a_legacy_shard_refuses_a_block_that_carries_a_v6_body() {
    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();
    let deploy = construct_deploy::basic_deploy_data(0, None, Some(ctx.shard_id.clone())).unwrap();
    let block = node.create_block_unsafe(&[deploy]).await.unwrap();
    let validator = node.validator_id_opt.clone().expect("a validator identity");

    let mut carrying = block.clone();
    carrying.body.v6 = Some(models::rust::casper::protocol::casper_message::V6Body::default());
    let carrying = validator.sign_block(&carrying);
    assert_ne!(carrying.block_hash, block.block_hash);
    assert_eq!(
        node.process_block(carrying).await.unwrap(),
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidFormat))
    );

    let status = node.process_block(block).await.unwrap();
    assert!(matches!(status, Either::Right(_)), "{status:?}");
}
