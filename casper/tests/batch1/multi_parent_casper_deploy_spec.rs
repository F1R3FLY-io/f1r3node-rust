// See casper/src/test/scala/coop/rchain/casper/batch1/MultiParentCasperDeploySpec.scala

use std::collections::HashMap;

use casper::rust::api::block_api::BlockAPI;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::ProposerResult;
use casper::rust::casper::{Casper, DeployError, MultiParentCasper};
use casper::rust::util::construct_deploy;
use casper::rust::ProposeFunction;
use crypto::rust::public_key::PublicKey;
use models::rust::block_metadata::BlockMetadata;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// A distinct deploy signed by the same key with `deploy`'s name seed.
fn seed_twin(
    deploy: &crypto::rust::signatures::signed::Signed<
        models::rust::casper::protocol::casper_message::DeployData,
    >,
) -> crypto::rust::signatures::signed::Signed<
    models::rust::casper::protocol::casper_message::DeployData,
> {
    construct_deploy::source_deploy(
        deploy.data.term.clone(),
        deploy.data.time_stamp,
        Some(deploy.data.phlo_limit + 1),
        Some(deploy.data.phlo_price.clone()),
        None,
        Some(deploy.data.valid_after_block_number),
        Some(deploy.data.shard_id.clone()),
    )
    .unwrap()
}

#[tokio::test]
async fn direct_deploy_refuses_invalid_signatures_without_persisting_them() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let mut deploy =
        construct_deploy::basic_deploy_data(41, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let signature = deploy.sig.clone();
    deploy.data.phlo_limit += 1;

    assert!(matches!(
        node.casper.deploy(deploy, None).unwrap(),
        Either::Left(DeployError::SignatureVerificationFailed)
    ));
    assert!(!node.deploy_storage.contains_sig(&signature).unwrap());
    assert!(!node
        .casper
        .rejected_deploy_buffer
        .lock()
        .unwrap()
        .contains_sig(&signature)
        .unwrap());
}

#[tokio::test]
async fn direct_deploy_refuses_a_term_the_parser_panics_on_without_persisting_it() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy = construct_deploy::source_deploy_now(
        "select { x <- @0 => Nil }".to_string(),
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .unwrap();
    let signature = deploy.sig.clone();

    assert!(matches!(
        node.casper.deploy(deploy, None).unwrap(),
        Either::Left(DeployError::ParsingError(_))
    ));
    assert!(!node.deploy_storage.contains_sig(&signature).unwrap());
}

#[tokio::test]
async fn direct_deploy_accepts_after_quarantining_a_damaged_pool_copy() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(44, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let signature = deploy.sig.to_vec();
    let key = node.deploy_storage.store.encode_key(&signature).unwrap();
    node.deploy_storage
        .store
        .raw_store()
        .put_one(key, vec![0xff, 0x01])
        .unwrap();

    assert!(matches!(node.casper.deploy(deploy.clone(), None).unwrap(),
        Either::Right(id) if id == signature));
    assert!(node.deploy_storage.contains_sig(&signature).unwrap());
    assert!(node.deploy_storage.read_all().unwrap().contains(&deploy));
}

#[tokio::test]
async fn direct_deploy_preserves_duplicate_priority_for_an_already_stored_signature() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let mut deploy =
        construct_deploy::basic_deploy_data(42, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let signature = deploy.sig.to_vec();
    node.casper
        .rejected_deploy_buffer
        .lock()
        .unwrap()
        .add(vec![deploy.clone()])
        .unwrap();
    deploy.data.phlo_limit += 1;

    assert!(matches!(node.casper.deploy(deploy, None).unwrap(),
        Either::Left(DeployError::DuplicateDeploy(id)) if id == signature));
}

#[tokio::test]
async fn direct_deploy_checks_a_cold_buffer_record_without_holding_its_mutex() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex, OnceLock, Weak};

    use block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer;
    use crypto::rust::signatures::signed::Signed;
    use models::rust::casper::protocol::casper_message::DeployData;
    use prost::Message;
    use shared::rust::store::key_value_store::KvStoreError;
    use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

    static BUFFER: OnceLock<Weak<Mutex<KeyValueRejectedDeployBuffer>>> = OnceLock::new();
    static DECODED: AtomicUsize = AtomicUsize::new(0);

    fn decode(bytes: &[u8]) -> Result<Signed<DeployData>, KvStoreError> {
        let buffer = BUFFER.get().unwrap().upgrade().unwrap();
        assert!(buffer.try_lock().is_ok());
        DECODED.fetch_add(1, Ordering::SeqCst);
        let proto = models::casper::DeployDataProto::decode(&bytes[b"F1R3DEP\x01".len()..])
            .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
        DeployData::from_proto_unverified(proto).map_err(KvStoreError::SerializationError)
    }

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let mut candidate =
        construct_deploy::basic_deploy_data(45, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let signature = candidate.sig.to_vec();
    let buffer = node.casper.rejected_deploy_buffer.clone();
    assert!(BUFFER.set(Arc::downgrade(&buffer)).is_ok());
    {
        let mut guard = buffer.lock().unwrap();
        guard.store = KeyValueTypedStoreImpl::with_value_codec(
            guard.store.raw_store().clone(),
            |deploy| {
                let mut bytes = b"F1R3DEP\x01".to_vec();
                DeployData::to_proto_ref(deploy)
                    .encode(&mut bytes)
                    .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
                Ok(bytes)
            },
            |bytes| decode(bytes),
        );
        guard
            .store
            .put_one(signature.clone(), candidate.clone())
            .unwrap();
    }
    candidate.data.phlo_limit += 1;

    assert!(matches!(node.casper.deploy(candidate, None).unwrap(),
        Either::Left(DeployError::DuplicateDeploy(id)) if id == signature));
    assert_eq!(DECODED.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn direct_deploy_refuses_an_algorithm_that_the_store_cannot_decode() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let data =
        construct_deploy::basic_deploy_data(43, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap()
            .data;
    let deploy = crypto::rust::signatures::signed::Signed::create(
        data,
        Box::new(crypto::rust::signatures::ed25519::Ed25519),
        crypto::rust::private_key::PrivateKey::from_bytes(&[1; 32]),
    )
    .unwrap();
    assert!(deploy.verify());
    let signature = deploy.sig.clone();

    assert!(matches!(node.casper.deploy(deploy, None).unwrap(),
        Either::Left(DeployError::UnknownSignatureAlgorithm(algorithm)) if algorithm == "ed25519"));
    assert!(!node.deploy_storage.contains_sig(&signature).unwrap());
}

#[tokio::test]
async fn validator_bond_check_uses_selected_parent_metadata() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let mut snapshot = node.casper.get_snapshot().await.unwrap();
    let validator = node.casper.get_validator().unwrap().public_key.bytes;
    let bonded_parent = snapshot.parents[0].clone();
    let mut unbonded_parent = bonded_parent.clone();
    unbonded_parent.block_hash = Bytes::from(vec![42; 32]);
    unbonded_parent.body.state.bonds.clear();

    snapshot.dag = snapshot.dag.detached_fixture().unwrap().build();

    snapshot
        .dag
        .fixture_mut()
        .dag_set
        .insert(unbonded_parent.block_hash.clone());
    snapshot
        .dag
        .block_metadata_index
        .write()
        .add(BlockMetadata::from_block(
            &unbonded_parent,
            None,
            None,
            None,
        ))
        .unwrap();

    snapshot.parents = vec![unbonded_parent.clone()];
    assert!(!snapshot.is_validator_bonded(&validator).unwrap());

    snapshot.last_finalized_block = unbonded_parent.block_hash;
    snapshot.parents = vec![bonded_parent];
    assert!(snapshot.is_validator_bonded(&validator).unwrap());
}

#[tokio::test]
async fn selected_parent_metadata_matches_block_bonds_after_admission() {
    fn assert_bonds_match(snapshot: &casper::rust::casper::CasperSnapshot) {
        let parent = snapshot.parents.first().unwrap();
        let metadata = snapshot.dag.lookup_unsafe(&parent.block_hash).unwrap();
        let bonds = parent
            .body
            .state
            .bonds
            .iter()
            .map(|bond| (bond.validator.clone(), bond.stake.clone()))
            .collect();
        assert_eq!(metadata.weight_map, bonds);
    }

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    assert_bonds_match(&node.casper.get_snapshot().await.unwrap());

    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let block = node.add_block_from_deploys(&[deploy]).await.unwrap();
    let snapshot = node.casper.get_snapshot().await.unwrap();
    assert_eq!(snapshot.parents[0].block_hash, block.block_hash);
    assert_bonds_match(&snapshot);
}

#[tokio::test]
async fn block_api_rejects_deploy_from_unbonded_validator() {
    fn bonds_without_first(
        validators: Vec<PublicKey>,
    ) -> HashMap<PublicKey, shared::rust::token_amount::TokenAmount> {
        GenesisBuilder::create_bonds(validators.into_iter().skip(1).collect())
    }

    let parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(bonds_without_first), None);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();

    let result = BlockAPI::deploy(
        &node.engine_cell,
        deploy.clone(),
        &None,
        false,
        &genesis.genesis_block.shard_id,
        None,
    )
    .await;

    assert!(result
        .unwrap_err()
        .to_string()
        .contains("validator is not bonded"));
    assert!(!node.deploy_storage.contains_sig(&deploy.sig).unwrap());
}

#[tokio::test]
async fn block_api_rejects_deploy_from_keyless_read_only_node() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let nodes = TestNode::create_network(genesis.clone(), 1, None, None, None, Some(1))
        .await
        .unwrap();
    let observer = &nodes[1];
    assert!(observer.casper.get_validator().is_none());
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();

    let result = BlockAPI::deploy(
        &observer.engine_cell,
        deploy.clone(),
        &None,
        true,
        &genesis.genesis_block.shard_id,
        None,
    )
    .await;

    assert!(result
        .unwrap_err()
        .to_string()
        .contains("node is running in read-only mode"));
    assert!(!observer.deploy_storage.contains_sig(&deploy.sig).unwrap());
}

#[tokio::test]
async fn block_api_accepts_deploy_from_bonded_validator_without_autopropose() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();

    let result = BlockAPI::deploy(
        &node.engine_cell,
        deploy.clone(),
        &None,
        false,
        &genesis.genesis_block.shard_id,
        None,
    )
    .await;

    assert!(result.is_ok(), "{result:?}");
    assert!(node.deploy_storage.contains_sig(&deploy.sig).unwrap());
}

#[tokio::test]
async fn multi_parent_casper_should_accept_a_deploy_and_return_its_id() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let node = TestNode::standalone(genesis.clone()).await.unwrap();

    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();

    let result = node.casper.deploy(deploy.clone(), None);

    assert!(result.is_ok(), "Deploy failed: {:?}", result.err());

    // Scala: deployId = res.right.get
    let deploy_id_either = result.unwrap();
    let deploy_id = match deploy_id_either {
        Either::Right(id) => id,
        Either::Left(err) => {
            panic!("Deploy returned error: {:?}", err)
        }
    };

    assert_eq!(deploy_id, deploy.sig.to_vec());
}

#[tokio::test]
async fn multi_parent_casper_should_accept_one_of_concurrent_deploys_sharing_a_seed() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let twin = seed_twin(&deploy);
    assert_ne!(deploy.sig, twin.sig);
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(32));

    let handles = (0..32)
        .map(|i| {
            let casper = node.casper.clone();
            let deploy = if i % 2 == 0 {
                deploy.clone()
            } else {
                twin.clone()
            };
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                casper.deploy(deploy, None).unwrap()
            })
        })
        .collect::<Vec<_>>();

    let results = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect::<Vec<_>>();
    let accepted = results
        .iter()
        .filter_map(|result| match result {
            Either::Right(id) => Some(id.clone()),
            Either::Left(_) => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(accepted.len(), 1);
    let winner = &accepted[0];
    let loser = if winner == &deploy.sig.to_vec() {
        twin.sig.to_vec()
    } else {
        deploy.sig.to_vec()
    };
    let duplicates = results
        .iter()
        .filter(|result| {
            matches!(result, Either::Left(DeployError::DuplicateDeploy(id)) if id == winner)
        })
        .count();
    let seed_reuses = results
        .iter()
        .filter(|result| {
            matches!(result, Either::Left(DeployError::SeedReuse(holder)) if holder == winner)
        })
        .count();

    assert_eq!(duplicates, 15);
    assert_eq!(seed_reuses, 16);
    assert!(node.deploy_storage.contains_sig(winner).unwrap());
    assert!(!node.deploy_storage.contains_sig(&loser).unwrap());
}

#[tokio::test]
async fn block_api_should_not_trigger_propose_for_a_duplicate_deploy() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let first = node.casper.deploy(deploy.clone(), None).unwrap();
    assert!(matches!(first, Either::Right(_)));

    let calls = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let calls_for_trigger = calls.clone();
    let trigger: std::sync::Arc<ProposeFunction> = std::sync::Arc::new(move |_, _| {
        let calls = calls_for_trigger.clone();
        Box::pin(async move {
            calls.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(ProposerResult::Empty)
        })
    });

    let expected_id = deploy.sig.to_vec();
    let result = BlockAPI::deploy(
        &node.engine_cell,
        deploy,
        &Some(trigger),
        false,
        &genesis.genesis_block.shard_id,
        None,
    )
    .await;

    let error = result.unwrap_err();
    assert!(matches!(
        error.downcast_ref::<DeployError>(),
        Some(DeployError::DuplicateDeploy(id)) if id == &expected_id
    ));
    assert_eq!(calls.load(std::sync::atomic::Ordering::SeqCst), 0);
}

#[tokio::test]
async fn multi_parent_casper_should_reject_a_deploy_already_in_the_dag() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let expected_id = deploy.sig.to_vec();

    node.add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .unwrap();
    node.deploy_storage.remove(vec![deploy.clone()]).unwrap();

    assert!(node
        .block_dag_storage
        .deploy_canonical_appearance(&expected_id)
        .unwrap()
        .is_some());
    let twin = seed_twin(&deploy);
    assert!(matches!(
        node.casper.deploy(deploy, None).unwrap(),
        Either::Left(DeployError::DuplicateDeploy(id)) if id == expected_id
    ));
    assert!(matches!(
        node.casper.deploy(twin, None).unwrap(),
        Either::Left(DeployError::SeedReuse(holder)) if holder == expected_id
    ));
}

#[tokio::test]
async fn multi_parent_casper_should_reject_a_deploy_in_the_rejected_buffer() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let expected_id = deploy.sig.to_vec();

    node.rejected_deploy_buffer
        .lock()
        .unwrap()
        .add(vec![deploy.clone()])
        .unwrap();

    let twin = seed_twin(&deploy);
    assert!(matches!(
        node.casper.deploy(deploy, None).unwrap(),
        Either::Left(DeployError::DuplicateDeploy(id)) if id == expected_id
    ));
    assert!(matches!(
        node.casper.deploy(twin, None).unwrap(),
        Either::Left(DeployError::SeedReuse(holder)) if holder == expected_id
    ));
}

#[tokio::test]
async fn multi_parent_casper_should_not_create_a_block_with_a_repeated_deploy() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();

    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();

    // Scala: node0.propagateBlock(deploy)(node1)
    // node0 propagates block with deploy to node1 only
    let _block = {
        let (node0_slice, rest) = nodes.split_at_mut(1);
        let node1_slice = &mut rest[0..1];
        let mut nodes_for_propagate: Vec<&mut TestNode> = node1_slice.iter_mut().collect();
        node0_slice[0]
            .propagate_block(std::slice::from_ref(&deploy), &mut nodes_for_propagate)
            .await
            .unwrap()
    };

    // Scala: node1.createBlock(deploy)
    // node1 tries to create block with the same deploy
    let create_block_result2 = nodes[1]
        .create_block(std::slice::from_ref(&deploy))
        .await
        .unwrap();

    // Should return NoNewDeploys since deploy was already used
    assert!(
        matches!(create_block_result2, BlockCreatorResult::NoNewDeploys),
        "Expected NoNewDeploys, got: {:?}",
        create_block_result2
    );
}

#[tokio::test]
async fn multi_parent_casper_should_fail_when_deploying_with_insufficient_phlos() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();

    let deploy_data = construct_deploy::source_deploy_now_full(
        "Nil".to_string(),
        Some(1),
        None,
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .unwrap();

    let result = node.create_block(&[deploy_data]).await.unwrap();

    let block = match result {
        BlockCreatorResult::Created(b, ..) => b,
        other => panic!("Expected Created block, got: {:?}", other),
    };

    assert!(
        !block.body.deploys.is_empty(),
        "Block should have at least one deploy"
    );
    assert!(
        block.body.deploys[0].is_failed,
        "Deploy should be marked as failed due to insufficient phlos"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_succeed_if_given_enough_phlos_for_deploy() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();

    let deploy_data = construct_deploy::source_deploy_now_full(
        "Nil".to_string(),
        Some(100),
        None,
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .unwrap();

    let result = node.create_block(&[deploy_data]).await.unwrap();

    let block = match result {
        BlockCreatorResult::Created(b, ..) => b,
        other => panic!("Expected Created block, got: {:?}", other),
    };

    // Scala: assert(!block.body.deploys.head.isFailed)
    assert!(
        !block.body.deploys.is_empty(),
        "Block should have at least one deploy"
    );
    assert!(
        !block.body.deploys[0].is_failed,
        "Deploy should succeed with sufficient phlos"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_reject_deploy_with_phlo_price_lower_than_min_phlo_price() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let node = TestNode::standalone(genesis.clone()).await.unwrap();

    // The API reads the floor from the running casper's shard conf (1 in the
    // test fixture), so an underpriced deploy is one below that value.
    let min_phlo_price = 1i64;
    let phlo_price = 0u64;
    let is_node_read_only = false;
    let shard_id = genesis.genesis_block.shard_id.clone();

    let deploy_data = construct_deploy::source_deploy_now_full(
        "Nil".to_string(),
        None,
        Some((phlo_price).into()),
        None,
        None,
        Some(shard_id.clone()),
    )
    .unwrap();

    // Scala: BlockAPI.deploy[Effect](deployData, None, minPhloPrice = minPhloPrice, isNodeReadOnly, shardId = SHARD_ID)
    let result = BlockAPI::deploy(
        &node.engine_cell,
        deploy_data,
        &None,
        is_node_read_only,
        &shard_id,
        None,
    )
    .await;

    // Scala: err.isLeft shouldBe true
    assert!(
        result.is_err(),
        "Deploy with low phloPrice should be rejected"
    );

    // Scala: ex shouldBe a[RuntimeException]
    // Scala: ex.getMessage shouldBe s"Phlo price $phloPrice is less than minimum price $minPhloPrice."
    let error = result.unwrap_err();
    let error_message = format!("{:?}", error);
    let expected_message = format!(
        "Phlo price {} is less than minimum price {}",
        phlo_price, min_phlo_price
    );
    assert!(
        error_message.contains(&expected_message),
        "Error message should contain: '{}'\nGot: {}",
        expected_message,
        error_message
    );
}

#[tokio::test]
async fn multi_parent_casper_should_refuse_deploy_with_phlo_limit_above_the_cap() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let cap = node.casper.chain_parameters().max_phlo_limit;
    let shard_id = genesis.genesis_block.shard_id.clone();

    let deploy_with_limit = |phlo_limit: i64| {
        construct_deploy::source_deploy_now_full(
            "Nil".to_string(),
            Some(phlo_limit),
            None,
            None,
            None,
            Some(shard_id.clone()),
        )
        .unwrap()
    };

    let refused = BlockAPI::deploy(
        &node.engine_cell,
        deploy_with_limit(cap + 1),
        &None,
        false,
        &shard_id,
        None,
    )
    .await;
    let error_message = format!(
        "{:?}",
        refused.expect_err("a deploy above the cap is refused")
    );
    let expected_message = format!(
        "Phlo limit {} is greater than maximum limit {}",
        cap + 1,
        cap
    );
    assert!(
        error_message.contains(&expected_message),
        "Error message should contain: '{}'\nGot: {}",
        expected_message,
        error_message
    );

    BlockAPI::deploy(
        &node.engine_cell,
        deploy_with_limit(cap),
        &None,
        false,
        &shard_id,
        None,
    )
    .await
    .expect("a deploy at the cap is admitted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_stakes_survive_proposal_peer_replay_and_metadata() {
    use casper::rust::casper::CASPER_PROTOCOL_VERSION;
    use casper::rust::util::proto_util;
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    for validator in &mut parameters.2.proof_of_stake.validators {
        validator.stake = "100000000000000000000".parse().unwrap();
    }
    parameters.2.proof_of_stake.maximum_bond = "100000000000000000000000".parse().unwrap();
    parameters.2.native_token_decimals = 18;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .unwrap();
    assert_eq!(
        genesis.genesis_block.header.version,
        CASPER_PROTOCOL_VERSION
    );
    assert!(genesis
        .genesis_block
        .body
        .state
        .bonds
        .iter()
        .all(|bond| bond.stake > (i64::MAX as u64).into()));
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let block = TestNode::propagate_block_at_index(&mut nodes, 0, &[deploy])
        .await
        .unwrap();
    assert_eq!(block.header.version, CASPER_PROTOCOL_VERSION);
    assert_eq!(proto_util::hash_block(&block), block.block_hash);
    assert_eq!(
        block.body.state.bonds,
        genesis.genesis_block.body.state.bonds
    );
    for node in &nodes {
        assert!(node.casper.dag_contains(&block.block_hash).unwrap());
        let metadata = node
            .block_dag_storage
            .get_representation()
            .unwrap()
            .lookup(&block.block_hash)
            .unwrap()
            .unwrap();
        for bond in &block.body.state.bonds {
            assert_eq!(metadata.weight_map[&bond.validator], bond.stake);
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn uint256_fees_transfers_and_rewards_survive_peer_replay() {
    use casper::rust::util::rspace_util;
    use num_bigint::BigInt;
    use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoMap};
    use rholang::rust::interpreter::util::vault_address::VaultAddress;
    use shared::rust::token_amount::TokenAmount;

    async fn balance(node: &TestNode, hash: &Bytes, address: &str) -> BigInt {
        let source = r#"
            new return, rl(`rho:registry:lookup`), systemCh, vaultCh, balanceCh in {
                rl!(`rho:vault:system`, *systemCh) |
                for (@(_, system) <- systemCh) {
                    @system!("findOrCreate", "ADDRESS", *vaultCh) |
                    for (@(true, vault) <- vaultCh) { @vault!("balance", *return) }
                }
            }
        "#
        .replace("ADDRESS", address);
        let (values, _) = node
            .runtime_manager
            .play_exploratory_deploy(source, hash, None, Vec::new())
            .await
            .unwrap();
        assert_eq!(values.len(), 1);
        RhoBigInt::unapply(&values[0]).unwrap()
    }

    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    let funding: BigInt = BigInt::from(1) << 230;
    let price: BigInt = BigInt::from(1) << 128;
    let amount: BigInt = BigInt::from(1) << 150;
    let payer = VaultAddress::from_public_key(&construct_deploy::DEFAULT_PUB).unwrap();
    parameters
        .2
        .vaults
        .iter_mut()
        .find(|vault| vault.vault_address == payer)
        .unwrap()
        .initial_balance = TokenAmount::new(funding.clone()).unwrap();
    for validator in &mut parameters.2.proof_of_stake.validators {
        validator.stake = TokenAmount::new(BigInt::from(1) << 190).unwrap();
    }
    parameters.2.proof_of_stake.maximum_bond = TokenAmount::max();
    parameters.2.proof_of_stake.min_phlo_price = TokenAmount::new(BigInt::from(1) << 65).unwrap();
    parameters.2.proof_of_stake.epoch_length = 1;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .unwrap();
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();
    let recipient = "1111LAd2PWaHsw84gxarNx99YVK2aZhCThhrPsWTV7cs1BPcvHftP";
    let term = r#"
        new rl(`rho:registry:lookup`), systemCh, vaultCh, recipientCh, authCh, ret,
            deployerId(`rho:system:deployerId`), abort(`rho:execution:abort`) in {
            rl!(`rho:vault:system`, *systemCh) |
            for (@(_, system) <- systemCh) {
                @system!("findOrCreate", "PAYER", *vaultCh) |
                @system!("findOrCreate", "RECIPIENT", *recipientCh) |
                @system!("deployerAuthKey", *deployerId, *authCh) |
                for (@(true, vault) <- vaultCh & @(true, _) <- recipientCh & key <- authCh) {
                    @vault!("transfer", "RECIPIENT", AMOUNTn, *key, *ret) |
                    for (@result <- ret) {
                        match result {
                            (true, _) => { @1!(true) }
                            _ => { abort!(result) }
                        }
                    }
                }
            }
        }
    "#
    .replace("PAYER", &payer.to_base58())
    .replace("RECIPIENT", recipient)
    .replace("AMOUNT", &amount.to_string());
    let mut paid = BigInt::from(0);
    for (timestamp, term, failed) in [(1, term, false), (2, "@0!(1 + true)".to_string(), true)] {
        let deploy = construct_deploy::source_deploy(
            term,
            timestamp,
            Some(5_000_000),
            Some(TokenAmount::new(price.clone()).unwrap()),
            None,
            None,
            Some(genesis.genesis_block.shard_id.clone()),
        )
        .unwrap();
        let block = nodes[0].add_block_from_deploys(&[deploy]).await.unwrap();
        let validation = nodes[1].process_block(block.clone()).await.unwrap();
        assert!(matches!(validation, Either::Right(_)), "{validation:?}");
        assert_eq!(block.body.deploys.len(), 1);
        let processed = &block.body.deploys[0];
        assert_eq!(processed.is_failed, failed);
        assert!(processed.system_deploy_error.is_none());
        assert!(processed.cost.cost > 0);
        let fee = BigInt::from(processed.cost.cost) * &price;
        assert_eq!(
            processed.deploy.data.total_phlo_charge() - processed.refund_amount(),
            fee
        );
        assert!(
            &fee * block.body.state.bonds[0].stake.as_bigint() > TokenAmount::max().into_bigint()
        );
        paid += fee;
        for node in &nodes {
            assert!(node.casper.dag_contains(&block.block_hash).unwrap());
            let hash = &block.body.state.post_state_hash;
            assert_eq!(
                rspace_util::get_data_at_public_channel_block(&block, 1, &node.runtime_manager)
                    .await,
                vec!["true"],
                "The transfer must reply successfully before balances are read"
            );
            assert_eq!(
                balance(node, hash, &payer.to_base58()).await,
                &funding - &amount - &paid
            );
            assert_eq!(balance(node, hash, recipient).await, amount);
            let (values, _) = node.runtime_manager.play_exploratory_deploy(
                "new return, rl(`rho:registry:lookup`), posCh in { rl!(`rho:system:pos`, *posCh) | for (@(_, pos) <- posCh) { @pos!(\"getRewards\", *return) } }".into(), hash, None, Vec::new()
            ).await.unwrap();
            assert_eq!(values.len(), 1);
            let rewards = RhoMap::unapply(&values[0]).unwrap();
            let total: BigInt = rewards
                .values()
                .map(|value| RhoBigInt::unapply(value).unwrap())
                .sum();
            assert_eq!(total, paid);
        }
    }
}

mod deploy_pool_limits {
    use block_storage::rust::dag::deploy_lifecycle_types::TerminalState;
    use block_storage::rust::deploy::key_value_deploy_storage::DeployPoolLimits;
    use casper::rust::api::block_api::DeployExpiredError;
    use crypto::rust::signatures::signed::Signed;
    use models::rust::casper::protocol::casper_message::DeployData;

    use super::*;
    use crate::helper::test_node::ShardOverrides;

    fn deploy(timestamp: i64, valid_after: Option<i64>, shard: &str) -> Signed<DeployData> {
        construct_deploy::source_deploy(
            format!("@{}!({})", timestamp, timestamp),
            timestamp,
            None,
            None,
            None,
            valid_after,
            Some(shard.to_string()),
        )
        .unwrap()
    }

    async fn node(overrides: ShardOverrides) -> TestNode {
        let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
        let genesis = GenesisBuilder::new()
            .build_genesis_with_parameters(Some(parameters))
            .await
            .unwrap();
        TestNode::create_network_with_overrides(genesis, 1, overrides)
            .await
            .unwrap()
            .remove(0)
    }

    async fn node_with_limits(max_records: usize, max_bytes: u64) -> TestNode {
        node(ShardOverrides {
            finalization_rate: Some(0),
            deploy_admission: Some(DeployPoolLimits {
                max_records,
                max_bytes,
            }),
            ..Default::default()
        })
        .await
    }

    fn has_lifecycle_row(node: &TestNode, deploy: &Signed<DeployData>) -> bool {
        node.block_dag_storage
            .get_representation()
            .unwrap()
            .deploy_lifecycle_events(&deploy.sig)
            .unwrap()
            .is_some()
    }

    #[tokio::test]
    async fn the_record_limit_refuses_without_persistence_and_a_removal_frees_one_slot() {
        let node = node_with_limits(3, 1024 * 1024).await;
        let shard = node.genesis.shard_id.clone();
        let admitted: Vec<_> = (10..13).map(|ts| deploy(ts, None, &shard)).collect();
        for deploy in &admitted {
            assert!(matches!(
                node.casper.deploy(deploy.clone(), None).unwrap(),
                Either::Right(_)
            ));
            assert!(has_lifecycle_row(&node, deploy));
        }
        let overflow = deploy(13, None, &shard);
        assert!(matches!(
            node.casper.deploy(overflow.clone(), None).unwrap(),
            Either::Left(DeployError::PoolBusy {
                resource: "records",
                required: 4,
                limit: 3,
            })
        ));
        assert!(!node.deploy_storage.contains_sig(&overflow.sig).unwrap());
        assert!(!has_lifecycle_row(&node, &overflow));
        assert!(matches!(
            node.casper.deploy(admitted[0].clone(), None).unwrap(),
            Either::Left(DeployError::DuplicateDeploy(_))
        ));
        assert!(node.deploy_storage.remove_by_sig(&admitted[0].sig).unwrap());
        assert!(matches!(
            node.casper.deploy(overflow.clone(), None).unwrap(),
            Either::Right(_)
        ));
    }

    #[tokio::test]
    async fn included_pool_records_keep_their_charge_until_the_store_removes_them() {
        let mut node = node_with_limits(2, 1024 * 1024).await;
        let shard = node.genesis.shard_id.clone();
        let admitted = [deploy(20, None, &shard), deploy(21, None, &shard)];
        for deploy in &admitted {
            assert!(matches!(
                node.casper.deploy(deploy.clone(), None).unwrap(),
                Either::Right(_)
            ));
        }
        let BlockCreatorResult::Created(block, ..) = node.create_block(&[]).await.unwrap() else {
            panic!("expected a block while the pool is full");
        };
        assert_eq!(block.body.deploys.len(), admitted.len());
        assert!(matches!(
            node.process_block(block).await.unwrap(),
            Either::Right(_)
        ));
        let candidate = deploy(22, None, &shard);
        let signals = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = signals.clone();
        let trigger: std::sync::Arc<ProposeFunction> = std::sync::Arc::new(move |_, _| {
            observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Ok(ProposerResult::Empty) })
        });
        let error = BlockAPI::deploy(
            &node.engine_cell,
            candidate.clone(),
            &Some(trigger),
            false,
            &shard,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<DeployError>(),
            Some(DeployError::PoolBusy {
                resource: "records",
                ..
            })
        ));
        assert_eq!(signals.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(node.deploy_storage.remove_by_sig(&admitted[0].sig).unwrap());
        assert!(matches!(
            node.casper.deploy(candidate, None).unwrap(),
            Either::Right(_)
        ));
    }

    #[tokio::test]
    async fn a_byte_limit_and_an_oversized_record_have_different_refusals() {
        let node = node_with_limits(128, 1024).await;
        let shard = node.genesis.shard_id.clone();
        let sized = |timestamp, payload_bytes| {
            construct_deploy::source_deploy(
                format!("@0!(\"{}\")", "x".repeat(payload_bytes)),
                timestamp,
                None,
                None,
                None,
                None,
                Some(shard.clone()),
            )
            .unwrap()
        };
        let first = sized(30, 600);
        let second = sized(31, 600);
        let oversized = sized(32, 2048);
        assert!(matches!(
            node.casper.deploy(first.clone(), None).unwrap(),
            Either::Right(_)
        ));
        assert!(matches!(
            node.casper.deploy(second.clone(), None).unwrap(),
            Either::Left(DeployError::PoolBusy {
                resource: "bytes",
                limit: 1024,
                ..
            })
        ));
        assert!(matches!(
            node.casper.deploy(oversized.clone(), None).unwrap(),
            Either::Left(DeployError::RecordTooLarge { limit: 1024, .. })
        ));
        assert!(!node.deploy_storage.contains_sig(&second.sig).unwrap());
        assert!(!node.deploy_storage.contains_sig(&oversized.sig).unwrap());
        assert!(node.deploy_storage.remove_by_sig(&first.sig).unwrap());
        assert!(matches!(
            node.casper.deploy(second, None).unwrap(),
            Either::Right(_)
        ));
    }

    #[tokio::test]
    async fn a_never_included_deploy_settles_expired_and_frees_its_slot() {
        use casper::rust::blocks::proposer::block_creator;
        use casper::rust::blocks::proposer::proposer::DeploySelection;

        let mut node = node(ShardOverrides {
            max_parent_depth: Some(2),
            deploy_lifespan: Some(2),
            finalization_rate: Some(0),
            deploy_admission: Some(DeployPoolLimits {
                max_records: 1,
                max_bytes: 1024 * 1024,
            }),
            ..Default::default()
        })
        .await;
        let shard = node.genesis.shard_id.clone();
        let expiring = deploy(40, None, &shard);
        assert!(matches!(
            node.casper.deploy(expiring.clone(), None).unwrap(),
            Either::Right(_)
        ));
        for block_index in 0..12 {
            let mut snapshot = node.casper.get_snapshot().await.unwrap();
            if block_index == 0 {
                snapshot
                    .on_chain_state
                    .shard_conf
                    .max_user_deploys_per_block = 0;
            }
            let validator = node.casper.get_validator().unwrap();
            let mut store = node.block_store.clone();
            let BlockCreatorResult::Created(block, ..) = block_creator::create(
                &snapshot,
                &validator,
                None,
                node.deploy_storage.clone(),
                node.rejected_deploy_buffer.clone(),
                &node.runtime_manager,
                &mut store,
                DeploySelection::StandardAllowEmpty,
                casper::rust::economics::bucket_view::LeakyBucketProposal::abstaining().fixed(),
            )
            .await
            .unwrap() else {
                panic!("expected an empty block");
            };
            assert!(block.body.deploys.is_empty());
            assert!(matches!(
                node.process_block(block).await.unwrap(),
                Either::Right(_)
            ));
            node.casper.finalize().await.unwrap();
        }
        let dag = node.block_dag_storage.get_representation().unwrap();
        assert!(dag
            .deploy_canonical_appearance(&expiring.sig)
            .unwrap()
            .is_none());
        assert_eq!(
            dag.deploy_terminal(&expiring.sig)
                .unwrap()
                .map(|record| record.state),
            Some(TerminalState::Expired)
        );
        assert!(!node.deploy_storage.contains_sig(&expiring.sig).unwrap());
        let replacement = deploy(41, Some(dag.latest_block_number()), &shard);
        assert!(matches!(
            node.casper.deploy(replacement, None).unwrap(),
            Either::Right(_)
        ));
    }

    #[tokio::test]
    async fn the_api_refuses_a_validity_height_beyond_the_parent_depth_horizon() {
        let node = node(ShardOverrides {
            max_parent_depth: Some(4),
            ..Default::default()
        })
        .await;
        let shard = node.genesis.shard_id.clone();
        let next = node
            .block_dag_storage
            .get_representation()
            .unwrap()
            .latest_block_number();
        let boundary = deploy(50, Some(next + 4), &shard);
        let beyond = deploy(51, Some(next + 5), &shard);
        assert!(BlockAPI::deploy(
            &node.engine_cell,
            boundary.clone(),
            &None,
            false,
            &shard,
            None
        )
        .await
        .is_ok());
        let error = BlockAPI::deploy(
            &node.engine_cell,
            beyond.clone(),
            &None,
            false,
            &shard,
            None,
        )
        .await
        .unwrap_err();
        assert!(matches!(
            error.downcast_ref::<DeployError>(),
            Some(DeployError::InvalidFreshness)
        ));
        assert!(node.deploy_storage.contains_sig(&boundary.sig).unwrap());
        assert!(!node.deploy_storage.contains_sig(&beyond.sig).unwrap());
    }

    #[tokio::test]
    async fn the_api_expiry_check_uses_the_next_block_number_that_the_proposer_builds() {
        let mut node = node(ShardOverrides {
            deploy_lifespan: Some(2),
            ..Default::default()
        })
        .await;
        let shard = node.genesis.shard_id.clone();
        let next = node
            .block_dag_storage
            .get_representation()
            .unwrap()
            .latest_block_number();
        let boundary = deploy(60, Some(next - 1), &shard);
        let expired = deploy(61, Some(next - 2), &shard);
        assert!(BlockAPI::deploy(
            &node.engine_cell,
            boundary.clone(),
            &None,
            false,
            &shard,
            None
        )
        .await
        .is_ok());
        let error = BlockAPI::deploy(
            &node.engine_cell,
            expired.clone(),
            &None,
            false,
            &shard,
            None,
        )
        .await
        .unwrap_err();
        assert!(error.downcast_ref::<DeployExpiredError>().is_some());
        assert!(!node.deploy_storage.contains_sig(&expired.sig).unwrap());
        let BlockCreatorResult::Created(block, ..) = node.create_block(&[]).await.unwrap() else {
            panic!("expected a block for the boundary deploy");
        };
        assert_eq!(block.body.state.block_number, next);
        assert!(block
            .body
            .deploys
            .iter()
            .any(|processed| processed.deploy.sig == boundary.sig));
    }
}
