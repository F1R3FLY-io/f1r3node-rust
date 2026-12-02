// See casper/src/test/scala/coop/rchain/casper/batch1/MultiParentCasperDeploySpec.scala

use std::collections::HashMap;

use casper::rust::api::block_api::BlockAPI;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::ProposerResult;
use casper::rust::casper::{Casper, DeployError, MultiParentCasper};
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::construct_deploy;
use casper::rust::util::construct_deploy::DEFAULT_PUB;
use casper::rust::ProposeFunction;
use crypto::rust::public_key::PublicKey;
use models::rust::block_metadata::BlockMetadata;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::offered_deploy::{owner_offer_limited, OfferedDeploy};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// Added by DR-134 (DR-66 item 1): the wall-clock timestamp of an offer that
/// signs its own phlo limit, as `source_deploy_now_full` takes it.
fn now_millis() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis() as i64
}

// Unchanged by the dev merge of 2026-11-18 (DR-138, class d): dev's
// `seed_twin` and its five `direct_deploy_*` tests below submit body-only
// deploys through `casper.deploy`, the admission that DR-134 refuses. Their
// properties hold for an offer as follows:
// - Invalid signature, unknown algorithm: `DeployEnvelope::from_proto` verifies
//   the authorization before Casper sees the offer, so no unverified envelope
//   reaches the pool.
// - Duplicate priority for a stored signature: an offer is keyed by its
//   identity, a hash of its content, so a changed offer is another deploy.
// - Cold rejected-buffer lookup: `deploy_is_known` clones the buffer handle and
//   reads it after the mutex is released (block_admission.rs).
// - Damaged pool copy: dev's quarantine covers the body-only pool table; the
//   envelope table keeps the branch's own checks (P-POOL record in DR-138).
// /// A distinct deploy signed by the same key with `deploy`'s name seed.
// fn seed_twin(
//     deploy: &crypto::rust::signatures::signed::Signed<
//         models::rust::casper::protocol::casper_message::DeployData,
//     >,
// ) -> crypto::rust::signatures::signed::Signed<
//     models::rust::casper::protocol::casper_message::DeployData,
// > {
//     construct_deploy::source_deploy(
//         deploy.data.term.clone(),
//         deploy.data.time_stamp,
//         Some(deploy.data.phlo_limit + 1),
//         Some(deploy.data.phlo_price.clone()),
//         None,
//         Some(deploy.data.valid_after_block_number),
//         Some(deploy.data.shard_id.clone()),
//     )
//     .unwrap()
// }
//
// #[tokio::test]
// async fn direct_deploy_refuses_invalid_signatures_without_persisting_them() {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .unwrap();
//     let node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let mut deploy =
//         construct_deploy::basic_deploy_data(41, None, Some(genesis.genesis_block.shard_id.clone()))
//             .unwrap();
//     let signature = deploy.sig.clone();
//     deploy.data.phlo_limit += 1;
//
//     assert!(matches!(
//         node.casper.deploy(deploy).unwrap(),
//         Either::Left(DeployError::SignatureVerificationFailed)
//     ));
//     assert!(!node.deploy_storage.contains_sig(&signature).unwrap());
//     assert!(!node
//         .casper
//         .rejected_deploy_buffer
//         .lock()
//         .unwrap()
//         .contains_sig(&signature)
//         .unwrap());
// }
//
// #[tokio::test]
// async fn direct_deploy_accepts_after_quarantining_a_damaged_pool_copy() {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .unwrap();
//     let node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let deploy =
//         construct_deploy::basic_deploy_data(44, None, Some(genesis.genesis_block.shard_id.clone()))
//             .unwrap();
//     let signature = deploy.sig.to_vec();
//     let key = node.deploy_storage.store.encode_key(&signature).unwrap();
//     node.deploy_storage
//         .store
//         .raw_store()
//         .put_one(key, vec![0xff, 0x01])
//         .unwrap();
//
//     assert!(matches!(node.casper.deploy(deploy.clone()).unwrap(),
//         Either::Right(id) if id == signature));
//     assert!(node.deploy_storage.contains_sig(&signature).unwrap());
//     assert!(node.deploy_storage.read_all().unwrap().contains(&deploy));
// }
//
// #[tokio::test]
// async fn direct_deploy_preserves_duplicate_priority_for_an_already_stored_signature() {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .unwrap();
//     let node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let mut deploy =
//         construct_deploy::basic_deploy_data(42, None, Some(genesis.genesis_block.shard_id.clone()))
//             .unwrap();
//     let signature = deploy.sig.to_vec();
//     node.casper
//         .rejected_deploy_buffer
//         .lock()
//         .unwrap()
//         .add(vec![deploy.clone()])
//         .unwrap();
//     deploy.data.phlo_limit += 1;
//
//     assert!(matches!(node.casper.deploy(deploy).unwrap(),
//         Either::Left(DeployError::DuplicateDeploy(id)) if id == signature));
// }
//
// #[tokio::test]
// async fn direct_deploy_checks_a_cold_buffer_record_without_holding_its_mutex() {
//     use std::sync::atomic::{AtomicUsize, Ordering};
//     use std::sync::{Arc, Mutex, OnceLock, Weak};
//
//     use block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer;
//     use crypto::rust::signatures::signed::Signed;
//     use models::rust::casper::protocol::casper_message::DeployData;
//     use prost::Message;
//     use shared::rust::store::key_value_store::KvStoreError;
//     use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;
//
//     static BUFFER: OnceLock<Weak<Mutex<KeyValueRejectedDeployBuffer>>> = OnceLock::new();
//     static DECODED: AtomicUsize = AtomicUsize::new(0);
//
//     fn decode(bytes: &[u8]) -> Result<Signed<DeployData>, KvStoreError> {
//         let buffer = BUFFER.get().unwrap().upgrade().unwrap();
//         assert!(buffer.try_lock().is_ok());
//         DECODED.fetch_add(1, Ordering::SeqCst);
//         let proto = models::casper::DeployDataProto::decode(&bytes[b"F1R3DEP\x01".len()..])
//             .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
//         DeployData::from_proto_unverified(proto).map_err(KvStoreError::SerializationError)
//     }
//
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .unwrap();
//     let node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let mut candidate =
//         construct_deploy::basic_deploy_data(45, None, Some(genesis.genesis_block.shard_id.clone()))
//             .unwrap();
//     let signature = candidate.sig.to_vec();
//     let buffer = node.casper.rejected_deploy_buffer.clone();
//     assert!(BUFFER.set(Arc::downgrade(&buffer)).is_ok());
//     {
//         let mut guard = buffer.lock().unwrap();
//         guard.store = KeyValueTypedStoreImpl::with_value_codec(
//             guard.store.raw_store().clone(),
//             |deploy| {
//                 let mut bytes = b"F1R3DEP\x01".to_vec();
//                 DeployData::to_proto_ref(deploy)
//                     .encode(&mut bytes)
//                     .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
//                 Ok(bytes)
//             },
//             |bytes| decode(bytes),
//         );
//         guard
//             .store
//             .put_one(signature.clone(), candidate.clone())
//             .unwrap();
//     }
//     candidate.data.phlo_limit += 1;
//
//     assert!(matches!(node.casper.deploy(candidate).unwrap(),
//         Either::Left(DeployError::DuplicateDeploy(id)) if id == signature));
//     assert_eq!(DECODED.load(Ordering::SeqCst), 1);
// }
//
// #[tokio::test]
// async fn direct_deploy_refuses_an_algorithm_that_the_store_cannot_decode() {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .unwrap();
//     let node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let data =
//         construct_deploy::basic_deploy_data(43, None, Some(genesis.genesis_block.shard_id.clone()))
//             .unwrap()
//             .data;
//     let deploy = crypto::rust::signatures::signed::Signed::create(
//         data,
//         Box::new(crypto::rust::signatures::ed25519::Ed25519),
//         crypto::rust::private_key::PrivateKey::from_bytes(&[1; 32]),
//     )
//     .unwrap();
//     assert!(deploy.verify());
//     let signature = deploy.sig.clone();
//
//     assert!(matches!(node.casper.deploy(deploy).unwrap(),
//         Either::Left(DeployError::UnknownSignatureAlgorithm(algorithm)) if algorithm == "ed25519"));
//     assert!(!node.deploy_storage.contains_sig(&signature).unwrap());
// }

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

    let result = BlockAPI::deploy_offered(
        &node.engine_cell,
        deploy.envelope.to_proto().unwrap(),
        &None,
        false,
        &genesis.genesis_block.shard_id,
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

    let result = BlockAPI::deploy_offered(
        &observer.engine_cell,
        deploy.envelope.to_proto().unwrap(),
        &None,
        true,
        &genesis.genesis_block.shard_id,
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

    let result = BlockAPI::deploy_offered(
        &node.engine_cell,
        deploy.envelope.to_proto().unwrap(),
        &None,
        false,
        &genesis.genesis_block.shard_id,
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

    // Changed by DR-134 (DR-66 item 1): TestNode::deploy submits an offered
    // envelope.
    // let result = node.casper.deploy(deploy.clone());
    let result = node.deploy(deploy.clone());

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

// Unchanged by the dev merge of 2026-11-18 (DR-138, P-SEED): dev renames this
// test `multi_parent_casper_should_accept_one_of_concurrent_deploys_sharing_a_seed`
// and races a body-only deploy against another body-only deploy with the same
// name seed, expecting one acceptance, 15 `DuplicateDeploy` and 16 `SeedReuse`
// refusals. An offer's seed is its identity, so the only deploy with an offer's
// seed is the offer itself, and the race of identical offers below checks the
// same property: one acceptance and 31 duplicates. dev's version follows.
// #[tokio::test]
// async fn multi_parent_casper_should_accept_one_of_concurrent_deploys_sharing_a_seed() {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .expect("Failed to build genesis");
//     let node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let deploy =
//         construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
//             .unwrap();
//     let twin = seed_twin(&deploy);
//     assert_ne!(deploy.sig, twin.sig);
//     let barrier = std::sync::Arc::new(std::sync::Barrier::new(32));
//
//     let handles = (0..32)
//         .map(|i| {
//             let casper = node.casper.clone();
//             let deploy = if i % 2 == 0 {
//                 deploy.clone()
//             } else {
//                 twin.clone()
//             };
//             let barrier = barrier.clone();
//             std::thread::spawn(move || {
//                 barrier.wait();
//                 casper.deploy(deploy).unwrap()
//             })
//         })
//         .collect::<Vec<_>>();
//
//     let results = handles
//         .into_iter()
//         .map(|handle| handle.join().unwrap())
//         .collect::<Vec<_>>();
//     let accepted = results
//         .iter()
//         .filter_map(|result| match result {
//             Either::Right(id) => Some(id.clone()),
//             Either::Left(_) => None,
//         })
//         .collect::<Vec<_>>();
//     assert_eq!(accepted.len(), 1);
//     let winner = &accepted[0];
//     let loser = if winner == &deploy.sig.to_vec() {
//         twin.sig.to_vec()
//     } else {
//         deploy.sig.to_vec()
//     };
//     let duplicates = results
//         .iter()
//         .filter(|result| {
//             matches!(result, Either::Left(DeployError::DuplicateDeploy(id)) if id == winner)
//         })
//         .count();
//     let seed_reuses = results
//         .iter()
//         .filter(|result| {
//             matches!(result, Either::Left(DeployError::SeedReuse(holder)) if holder == winner)
//         })
//         .count();
//
//     assert_eq!(duplicates, 15);
//     assert_eq!(seed_reuses, 16);
//     assert!(node.deploy_storage.contains_sig(winner).unwrap());
//     assert!(!node.deploy_storage.contains_sig(&loser).unwrap());
// }

#[tokio::test]
async fn multi_parent_casper_should_reject_concurrent_identical_deploys() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");
    let node = TestNode::standalone(genesis.clone()).await.unwrap();
    let deploy =
        construct_deploy::basic_deploy_data(0, None, Some(genesis.genesis_block.shard_id.clone()))
            .unwrap();
    let expected_id = deploy.sig.to_vec();
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(32));

    let handles = (0..32)
        .map(|_| {
            let casper = node.casper.clone();
            let deploy = deploy.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                barrier.wait();
                // Changed by DR-134 (DR-66 item 1): the offered envelope goes
                // through the policy that the node adopted at start, as
                // TestNode::deploy does.
                // casper.deploy(deploy).unwrap()
                let policy = casper
                    .adopted_resource_policy
                    .as_ref()
                    .expect("an offered genesis adopts a resource policy");
                casper.deploy_envelope(deploy.envelope, policy).unwrap()
            })
        })
        .collect::<Vec<_>>();

    let results = handles
        .into_iter()
        .map(|handle| handle.join().unwrap())
        .collect::<Vec<_>>();
    let accepted = results
        .iter()
        .filter(|result| matches!(result, Either::Right(id) if id == &expected_id))
        .count();
    let duplicates = results
        .iter()
        .filter(|result| {
            matches!(result, Either::Left(DeployError::DuplicateDeploy(id)) if id == &expected_id)
        })
        .count();

    assert_eq!(accepted, 1);
    assert_eq!(duplicates, 31);
    assert!(node.deploy_storage.contains_sig(&expected_id).unwrap());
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
    // Changed by DR-134 (DR-66 item 1): TestNode::deploy submits an offered
    // envelope.
    // let first = node.casper.deploy(deploy.clone()).unwrap();
    let first = node.deploy(deploy.clone()).unwrap();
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
    // Changed by DR-134 (DR-66 item 1): the offered API takes the signed
    // offer and checks duplicates as the legacy API did.
    // let result = BlockAPI::deploy_offered(
    //     &node.engine_cell,
    //     deploy,
    //     &Some(trigger),
    //     false,
    //     &genesis.genesis_block.shard_id,
    // )
    // .await;
    let result = BlockAPI::deploy_offered(
        &node.engine_cell,
        deploy
            .envelope
            .to_proto()
            .expect("an offered test deploy encodes"),
        &Some(trigger),
        false,
        &genesis.genesis_block.shard_id,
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
    // Changed by DR-134 (DR-66 item 1): the pool removes an offered envelope by
    // its deploy id.
    // node.deploy_storage
    //     .lock()
    //     .remove(vec![deploy.clone()])
    //     .unwrap();
    node.deploy_storage.remove_by_sig(&deploy.sig).unwrap();

    assert!(node
        .block_dag_storage
        .deploy_canonical_appearance(&expected_id)
        .unwrap()
        .is_some());
    // Changed by DR-134 (DR-66 item 1): TestNode::deploy submits an offered
    // envelope.
    // assert!(matches!(
    //     node.casper.deploy(deploy).unwrap(),
    //     Either::Left(DeployError::DuplicateDeploy(id)) if id == expected_id
    // ));
    // Unchanged by the dev merge of 2026-11-18 (DR-138, P-SEED): dev also submits
    // a body-only deploy with this deploy's name seed and expects `SeedReuse`.
    // An offer's seed is its identity, so the only deploy with this seed is the
    // offer itself, which the duplicate assertion below covers.
    // let twin = seed_twin(&deploy);
    assert!(matches!(
        node.deploy(deploy).unwrap(),
        Either::Left(DeployError::DuplicateDeploy(id)) if id == expected_id
    ));
    // assert!(matches!(
    //     node.casper.deploy(twin).unwrap(),
    //     Either::Left(DeployError::SeedReuse(holder)) if holder == expected_id
    // ));
}

// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29):
// `multi_parent_casper_should_reject_a_deploy_in_the_rejected_buffer`, which writes an offered
// envelope into the envelope table of the rejected-deploy buffer and expects its resubmission to be
// a duplicate. That table retires with offered recovery, its only production writer, so no offered
// deploy can be in the buffer; dev's form of the test submits a body-only deploy, which DR-134
// refuses before any duplicate check (block_admission.rs `admit_deploy`). Restore:
// git show 14b867d52:casper/tests/batch1/multi_parent_casper_deploy_spec.rs | sed -n '651,696p'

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
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P5): the outcome and
    // the charge of the offer are in the record of its block, and the node alone fixes a record only
    // when the genesis bonds one validator (window fix F22). It was
    // `.build_genesis_with_parameters(None)`.
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("Failed to build genesis");

    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();

    // Changed by DR-134 (DR-66 item 1): an offer signs its own phlo limit. A
    // Nil term costs 0 under the native meter (COMMs and bytes), so no limit
    // is insufficient for it. The term therefore loops until it exhausts its
    // signed limit, which is a charged user failure (DR-113). The limit is
    // 20,000, as in
    // `signed_limit_exhaustion_is_published_as_a_charged_user_failure`
    // (casper/tests/api/offered_funded_api_test.rs). A limit of 1 is below the
    // estimate of the contract and the first send of the loop, and the check
    // refuses an offer whose estimate passes its signed limit before
    // execution, so no block holds it (`decide` in
    // casper/src/rust/util/rholang/costacc/direct_wallet_funding/execution/gate.rs,
    // P1:2210-2212).
    // let deploy_data = construct_deploy::source_deploy_now_full(
    //     "Nil".to_string(),
    //     Some(1),
    //     None,
    //     None,
    //     None,
    //     Some(genesis.genesis_block.shard_id.clone()),
    // )
    // .unwrap();
    let phlo_limit = 20_000;
    let deploy_data = OfferedDeploy::from_proto(owner_offer_limited(
        &(construct_deploy::DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
        now_millis(),
        "new loop in { contract loop(@n) = { loop!(n + 1) } | loop!(0) }".to_string(),
        0,
        genesis.genesis_block.shard_id.clone(),
        phlo_limit,
    ));
    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P5): the lookup
    // identity of the offer finds its record entry.
    let deploy_sig = deploy_data.sig.clone();

    let result = node.create_block(&[deploy_data]).await.unwrap();

    let block = match result {
        BlockCreatorResult::Created(b, ..) => b,
        other => panic!("Expected Created block, got: {:?}", other),
    };

    assert!(
        !block.body.deploys.is_empty(),
        "Block should have at least one deploy"
    );
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P5): the body entry
    // of an offer is always ordered, with cost 0 and no failure (OfferedProcessedDeploy::ordered). The
    // node adds the block, and the record of the block holds the outcome and the COMM and stored-byte
    // phlo of the run (v6_network::executed_entry). The signed limit runs out, which is the outcome
    // Exhausted (offered_funded_api_test.rs
    // `signed_limit_exhaustion_is_published_as_a_charged_user_failure`). It was:
    // assert!(
    //     block.body.deploys[0].is_failed(),
    //     "Deploy should be marked as failed due to insufficient phlos"
    // );
    let added = node
        .process_block(block.clone())
        .await
        .expect("the node processes its block");
    assert!(
        matches!(added, Either::Right(_)),
        "the node adds its block: {added:?}"
    );
    let executed = crate::helper::v6_network::executed_entry(
        std::slice::from_mut(&mut node),
        &block.block_hash,
        deploy_sig.as_ref(),
    )
    .await;
    assert_eq!(
        executed.outcome,
        casper::rust::v6::block_record::EnvelopeOutcome::Exhausted,
        "Deploy should be marked as failed due to insufficient phlos"
    );
    // Changed by DR-134 (DR-66 item 1): the native meter denies the first
    // charge that does not fit the signed limit (`reserve_native_usage` in
    // rholang/src/rust/interpreter/accounting/native_phlo_rules/execution.rs),
    // so the failed deploy pays the work granted up to the limit.
    // assert_eq!(block.body.deploys[0].cost().cost, 1);
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P5): the charge is
    // the COMM and stored-byte phlo of the record entry. It was
    // `let cost = block.body.deploys[0].cost().cost;`.
    let cost = executed.comm_phlo + executed.byte_phlo;
    assert!(
        cost > 0 && cost <= phlo_limit,
        "Deploy should pay the work granted up to its signed limit ({phlo_limit}), got {cost}"
    );
}

#[tokio::test]
async fn multi_parent_casper_should_succeed_if_given_enough_phlos_for_deploy() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();

    // Changed by DR-134 (DR-66 item 1): an offer signs its own phlo limit.
    // let deploy_data = construct_deploy::source_deploy_now_full(
    //     "Nil".to_string(),
    //     Some(100),
    //     None,
    //     None,
    //     None,
    //     Some(genesis.genesis_block.shard_id.clone()),
    // )
    // .unwrap();
    let deploy_data = OfferedDeploy::from_proto(owner_offer_limited(
        &(construct_deploy::DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
        now_millis(),
        "Nil".to_string(),
        0,
        genesis.genesis_block.shard_id.clone(),
        100,
    ));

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
        !block.body.deploys[0].is_failed(),
        "Deploy should succeed with sufficient phlos"
    );
    // Changed by DR-134 (DR-66 item 1): the native meter measures COMMs and
    // bytes, and a Nil deploy has neither, so its measured phlo is 0.
    // assert_eq!(block.body.deploys[0].cost().cost, 3);
    assert_eq!(block.body.deploys[0].cost().cost, 0);
}

// Disabled by DR-134 (DR-66 item 3, user answer Q6 "Delete"): this test pins
// the cost that the legacy meter charges for one matched COMM (443 phlo). The
// cost-accounting branch added it to keep the historical cost of legacy
// deploys (commit 068d51c65), and dev has no such test. The legacy meter and
// body-only deploys are deleted. An offered deploy of this term pays for its
// COMM and its storage bytes under the native meter, and no publication pins
// that cost.
// #[tokio::test]
// async fn legacy_matched_comm_keeps_exact_historical_cost() {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .expect("Failed to build genesis");
//
//     let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let deploy = construct_deploy::source_deploy_now_full(
//         "new x in { x!(1) | for (@n <- x) { Nil } }".to_string(),
//         Some(1_000_000),
//         None,
//         None,
//         None,
//         Some(genesis.genesis_block.shard_id.clone()),
//     )
//     .unwrap();
//
//     let block = node.add_block_from_deploys(&[deploy]).await.unwrap();
//
//     assert_eq!(block.body.deploys.len(), 1);
//     assert!(!block.body.deploys[0].is_failed());
//     assert_eq!(block.body.deploys[0].cost().cost, 443);
// }

#[tokio::test]
async fn multi_parent_casper_should_reject_deploy_with_phlo_price_lower_than_min_phlo_price() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let node = TestNode::standalone(genesis.clone()).await.unwrap();

    // The API reads the floor from the running casper's shard conf (1 in the
    // test fixture), so an underpriced deploy is one below that value.
    // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's test price is
    // a `u64`, so the minimum is one too.
    // let min_phlo_price = 1i64;
    let min_phlo_price = 1u64;
    let phlo_price = 0u64;
    let is_node_read_only = false;
    let shard_id = genesis.genesis_block.shard_id.clone();

    // Changed by DR-134 (DR-66 item 1): an offer signed at a price below the
    // adopted minimum goes through the offered deploy API.
    // let deploy_data = construct_deploy::source_deploy_now_full(
    //     "Nil".to_string(),
    //     None,
    //     Some(phlo_price),
    //     None,
    //     None,
    //     Some(shard_id.clone()),
    // )
    // .unwrap();
    //
    // // Scala: BlockAPI.deploy[Effect](deployData, None, minPhloPrice = minPhloPrice, isNodeReadOnly, shardId = SHARD_ID)
    // let result = BlockAPI::deploy_offered(
    //     &node.engine_cell,
    //     deploy_data,
    //     &None,
    //     is_node_read_only,
    //     &shard_id,
    // )
    // .await;
    let offer = crate::helper::offered_deploy::owner_offer_priced(
        &(construct_deploy::DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
        now_millis(),
        "Nil".to_string(),
        // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): dev's test
        // price is a `u64`.
        // phlo_price as u64,
        phlo_price,
    );
    let result = BlockAPI::deploy_offered(
        &node.engine_cell,
        offer,
        &None,
        is_node_read_only,
        &shard_id,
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
    // Changed by DR-134 (DR-66 item 1): the offered API's minimum-price message.
    // let expected_message = format!(
    //     "Phlo price {} is less than minimum price {}",
    //     phlo_price, min_phlo_price
    // );
    assert!(
        phlo_price < min_phlo_price,
        "the offer is priced below the minimum"
    );
    let expected_message = "offered phloPrice is below the adopted minimum".to_string();
    assert!(
        error_message.contains(&expected_message),
        "Error message should contain: '{}'\nGot: {}",
        expected_message,
        error_message
    );
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 30; step 5, decision O-12): the test
// built legacy deploys above the shard's phlo cap, but `construct_deploy` is now the offered
// builder, which ignores the limit and returns an OfferedDeploy. The test is ported to offered
// envelopes: the consensus cap applies to the phlo limit that the envelope signs (dev 8ec376c22;
// block_admission.rs), and the test genesis cap is 100,000,000 (D4). As in dev's test, an offer
// one above the cap is refused and an offer at the cap is admitted. It was:
// #[tokio::test]
// async fn multi_parent_casper_should_refuse_deploy_with_phlo_limit_above_the_cap() {
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(None)
//         .await
//         .expect("Failed to build genesis");
//
//     let node = TestNode::standalone(genesis.clone()).await.unwrap();
//     let cap = node.casper.casper_shard_conf().max_phlo_limit;
//     let shard_id = genesis.genesis_block.shard_id.clone();
//
//     let deploy_with_limit = |phlo_limit: i64| {
//         construct_deploy::source_deploy_now_full(
//             "Nil".to_string(),
//             Some(phlo_limit),
//             None,
//             None,
//             None,
//             Some(shard_id.clone()),
//         )
//         .unwrap()
//     };
//
//     let refused = BlockAPI::deploy(
//         &node.engine_cell,
//         deploy_with_limit(cap + 1),
//         &None,
//         false,
//         &shard_id,
//     )
//     .await;
//     let error_message = format!(
//         "{:?}",
//         refused.expect_err("a deploy above the cap is refused")
//     );
//     let expected_message = format!(
//         "Phlo limit {} is greater than maximum limit {}",
//         cap + 1,
//         cap
//     );
//     assert!(
//         error_message.contains(&expected_message),
//         "Error message should contain: '{}'\nGot: {}",
//         expected_message,
//         error_message
//     );
//
//     BlockAPI::deploy(
//         &node.engine_cell,
//         deploy_with_limit(cap),
//         &None,
//         false,
//         &shard_id,
//     )
//     .await
//     .expect("a deploy at the cap is admitted");
// }
#[tokio::test]
async fn multi_parent_casper_should_refuse_deploy_with_phlo_limit_above_the_cap() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    let node = TestNode::standalone(genesis.clone())
        .await
        .expect("the standalone node starts");
    let cap = node.casper.casper_shard_conf().max_phlo_limit;
    assert_eq!(cap, 100_000_000, "the test genesis cap (D4)");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let owner = (construct_deploy::DEFAULT_SEC.clone(), DEFAULT_PUB.clone());
    let offer_with_limit = |time_stamp: i64, phlo_limit: i64| {
        owner_offer_limited(
            &owner,
            time_stamp,
            "Nil".to_string(),
            0,
            shard_id.clone(),
            u64::try_from(phlo_limit).expect("the limit is not negative"),
        )
    };

    let time_stamp = now_millis();
    let refused = BlockAPI::deploy_offered(
        &node.engine_cell,
        offer_with_limit(time_stamp, cap + 1),
        &None,
        false,
        &shard_id,
    )
    .await;
    let error_message = format!(
        "{:?}",
        refused.expect_err("an offer above the cap is refused")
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

    BlockAPI::deploy_offered(
        &node.engine_cell,
        offer_with_limit(time_stamp + 1, cap),
        &None,
        false,
        &shard_id,
    )
    .await
    .expect("an offer at the cap is admitted");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn large_stakes_survive_proposal_peer_replay_and_metadata() {
    // Changed by the dev merge of 2026-11-18 (DR-138): the test genesis is the
    // offered genesis, so it and its blocks carry header version 6 instead of
    // dev's `CASPER_PROTOCOL_VERSION`.
    // use casper::rust::casper::CASPER_PROTOCOL_VERSION;
    const OFFERED_PROTOCOL_VERSION: i64 = 6;
    use casper::rust::util::proto_util;
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    for validator in &mut parameters.2.proof_of_stake.validators {
        validator.stake = "100000000000000000000".parse().unwrap();
    }
    parameters.2.proof_of_stake.maximum_bond = "100000000000000000000000".parse().unwrap();
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered genesis
    // policy of the tests and the schedule that each test offer signs have
    // decimal scale 8 (`offered_deploy::selected_schedule`), and genesis refuses
    // a policy whose scale differs from the token's
    // (`PhloGenesisPolicy::validate_context`). Only the token-metadata contract
    // reads the decimals, and no assertion here depends on them, so the token
    // keeps the default scale.
    // parameters.2.native_token_decimals = 18;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .unwrap();
    // assert_eq!(
    //     genesis.genesis_block.header.version,
    //     CASPER_PROTOCOL_VERSION
    // );
    assert_eq!(
        genesis.genesis_block.header.version,
        OFFERED_PROTOCOL_VERSION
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
    // assert_eq!(block.header.version, CASPER_PROTOCOL_VERSION);
    assert_eq!(block.header.version, OFFERED_PROTOCOL_VERSION);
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

// Unchanged by the dev merge of 2026-11-18 (DR-138, P-PRICE, class d): dev's
// test below checks the legacy fee arithmetic, the precharge of `phlo_limit`
// times a 2^128 `phlo_price` minus the refund, and the rewards that it pays.
// DR-134 removed that charging: an offered deploy pays its measured COMMs and
// stored bytes at the schedule price, and the offered boundary accepts prices
// in [0, i64::MAX] only, so the deploy below is refused before execution.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn uint256_fees_transfers_and_rewards_survive_peer_replay() {
//     use casper::rust::util::rspace_util;
//     use num_bigint::BigInt;
//     use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoMap};
//     use rholang::rust::interpreter::util::vault_address::VaultAddress;
//     use shared::rust::token_amount::TokenAmount;
//
//     async fn balance(node: &TestNode, hash: &Bytes, address: &str) -> BigInt {
//         let source = r#"
//             new return, rl(`rho:registry:lookup`), systemCh, vaultCh, balanceCh in {
//                 rl!(`rho:vault:system`, *systemCh) |
//                 for (@(_, system) <- systemCh) {
//                     @system!("findOrCreate", "ADDRESS", *vaultCh) |
//                     for (@(true, vault) <- vaultCh) { @vault!("balance", *return) }
//                 }
//             }
//         "#
//         .replace("ADDRESS", address);
//         let (values, _) = node
//             .runtime_manager
//             .play_exploratory_deploy(source, hash, None, Vec::new())
//             .await
//             .unwrap();
//         assert_eq!(values.len(), 1);
//         RhoBigInt::unapply(&values[0]).unwrap()
//     }
//
//     let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
//     let funding: BigInt = BigInt::from(1) << 230;
//     let price: BigInt = BigInt::from(1) << 128;
//     let amount: BigInt = BigInt::from(1) << 150;
//     let payer = VaultAddress::from_public_key(&construct_deploy::DEFAULT_PUB).unwrap();
//     parameters
//         .2
//         .vaults
//         .iter_mut()
//         .find(|vault| vault.vault_address == payer)
//         .unwrap()
//         .initial_balance = TokenAmount::new(funding.clone()).unwrap();
//     for validator in &mut parameters.2.proof_of_stake.validators {
//         validator.stake = TokenAmount::new(BigInt::from(1) << 190).unwrap();
//     }
//     parameters.2.proof_of_stake.maximum_bond = TokenAmount::max();
//     parameters.2.proof_of_stake.min_phlo_price = TokenAmount::new(BigInt::from(1) << 65).unwrap();
//     parameters.2.proof_of_stake.epoch_length = 1;
//     let genesis = GenesisBuilder::new()
//         .build_genesis_with_parameters(Some(parameters))
//         .await
//         .unwrap();
//     let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
//         .await
//         .unwrap();
//     let recipient = "1111LAd2PWaHsw84gxarNx99YVK2aZhCThhrPsWTV7cs1BPcvHftP";
//     let term = r#"
//         new rl(`rho:registry:lookup`), systemCh, vaultCh, recipientCh, authCh, ret,
//             deployerId(`rho:system:deployerId`), abort(`rho:execution:abort`) in {
//             rl!(`rho:vault:system`, *systemCh) |
//             for (@(_, system) <- systemCh) {
//                 @system!("findOrCreate", "PAYER", *vaultCh) |
//                 @system!("findOrCreate", "RECIPIENT", *recipientCh) |
//                 @system!("deployerAuthKey", *deployerId, *authCh) |
//                 for (@(true, vault) <- vaultCh & @(true, _) <- recipientCh & key <- authCh) {
//                     @vault!("transfer", "RECIPIENT", AMOUNTn, *key, *ret) |
//                     for (@result <- ret) {
//                         match result {
//                             (true, _) => { @1!(true) }
//                             _ => { abort!(result) }
//                         }
//                     }
//                 }
//             }
//         }
//     "#
//     .replace("PAYER", &payer.to_base58())
//     .replace("RECIPIENT", recipient)
//     .replace("AMOUNT", &amount.to_string());
//     let mut paid = BigInt::from(0);
//     for (timestamp, term, failed) in [(1, term, false), (2, "@0!(1 + true)".to_string(), true)] {
//         let deploy = construct_deploy::source_deploy(
//             term,
//             timestamp,
//             Some(5_000_000),
//             Some(TokenAmount::new(price.clone()).unwrap()),
//             None,
//             None,
//             Some(genesis.genesis_block.shard_id.clone()),
//         )
//         .unwrap();
//         let block = nodes[0].add_block_from_deploys(&[deploy]).await.unwrap();
//         let validation = nodes[1].process_block(block.clone()).await.unwrap();
//         assert!(matches!(validation, Either::Right(_)), "{validation:?}");
//         assert_eq!(block.body.deploys.len(), 1);
//         let processed = &block.body.deploys[0];
//         assert_eq!(processed.is_failed, failed);
//         assert!(processed.system_deploy_error.is_none());
//         assert!(processed.cost.cost > 0);
//         let fee = BigInt::from(processed.cost.cost) * &price;
//         assert_eq!(
//             processed.deploy.data.total_phlo_charge() - processed.refund_amount(),
//             fee
//         );
//         assert!(
//             &fee * block.body.state.bonds[0].stake.as_bigint() > TokenAmount::max().into_bigint()
//         );
//         paid += fee;
//         for node in &nodes {
//             assert!(node.casper.dag_contains(&block.block_hash).unwrap());
//             let hash = &block.body.state.post_state_hash;
//             assert_eq!(
//                 rspace_util::get_data_at_public_channel_block(&block, 1, &node.runtime_manager)
//                     .await,
//                 vec!["true"],
//                 "The transfer must reply successfully before balances are read"
//             );
//             assert_eq!(
//                 balance(node, hash, &payer.to_base58()).await,
//                 &funding - &amount - &paid
//             );
//             assert_eq!(balance(node, hash, recipient).await, amount);
//             let (values, _) = node.runtime_manager.play_exploratory_deploy(
//                 "new return, rl(`rho:registry:lookup`), posCh in { rl!(`rho:system:pos`, *posCh) | for (@(_, pos) <- posCh) { @pos!(\"getRewards\", *return) } }".into(), hash, None, Vec::new()
//             ).await.unwrap();
//             assert_eq!(values.len(), 1);
//             let rewards = RhoMap::unapply(&values[0]).unwrap();
//             let total: BigInt = rewards
//                 .values()
//                 .map(|value| RhoBigInt::unapply(value).unwrap())
//                 .sum();
//             assert_eq!(total, paid);
//         }
//     }
// }

// Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): dev's tests submit
// body-only deploys through `casper.deploy` and `BlockAPI::deploy`, which
// DR-134 refuses; the module after this one ports each test to an offered
// deploy.
// mod deploy_pool_limits {
//     use block_storage::rust::dag::deploy_lifecycle_types::TerminalState;
//     use block_storage::rust::deploy::key_value_deploy_storage::DeployPoolLimits;
//     use casper::rust::api::block_api::DeployExpiredError;
//     use crypto::rust::signatures::signed::Signed;
//     use models::rust::casper::protocol::casper_message::DeployData;
//
//     use super::*;
//     use crate::helper::test_node::ShardOverrides;
//
//     fn deploy(timestamp: i64, valid_after: Option<i64>, shard: &str) -> Signed<DeployData> {
//         construct_deploy::source_deploy(
//             format!("@{}!({})", timestamp, timestamp),
//             timestamp,
//             None,
//             None,
//             None,
//             valid_after,
//             Some(shard.to_string()),
//         )
//         .unwrap()
//     }
//
//     async fn node(overrides: ShardOverrides) -> TestNode {
//         let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
//         let genesis = GenesisBuilder::new()
//             .build_genesis_with_parameters(Some(parameters))
//             .await
//             .unwrap();
//         TestNode::create_network_with_overrides(genesis, 1, overrides)
//             .await
//             .unwrap()
//             .remove(0)
//     }
//
//     async fn node_with_limits(max_records: usize, max_bytes: u64) -> TestNode {
//         node(ShardOverrides {
//             finalization_rate: Some(0),
//             deploy_admission: Some(DeployPoolLimits {
//                 max_records,
//                 max_bytes,
//             }),
//             ..Default::default()
//         })
//         .await
//     }
//
//     fn has_lifecycle_row(node: &TestNode, deploy: &Signed<DeployData>) -> bool {
//         node.block_dag_storage
//             .get_representation()
//             .unwrap()
//             .deploy_lifecycle_events(&deploy.sig)
//             .unwrap()
//             .is_some()
//     }
//
//     #[tokio::test]
//     async fn the_record_limit_refuses_without_persistence_and_a_removal_frees_one_slot() {
//         let node = node_with_limits(3, 1024 * 1024).await;
//         let shard = node.genesis.shard_id.clone();
//         let admitted: Vec<_> = (10..13).map(|ts| deploy(ts, None, &shard)).collect();
//         for deploy in &admitted {
//             assert!(matches!(
//                 node.casper.deploy(deploy.clone()).unwrap(),
//                 Either::Right(_)
//             ));
//             assert!(has_lifecycle_row(&node, deploy));
//         }
//         let overflow = deploy(13, None, &shard);
//         assert!(matches!(
//             node.casper.deploy(overflow.clone()).unwrap(),
//             Either::Left(DeployError::PoolBusy {
//                 resource: "records",
//                 required: 4,
//                 limit: 3,
//             })
//         ));
//         assert!(!node.deploy_storage.contains_sig(&overflow.sig).unwrap());
//         assert!(!has_lifecycle_row(&node, &overflow));
//         assert!(matches!(
//             node.casper.deploy(admitted[0].clone()).unwrap(),
//             Either::Left(DeployError::DuplicateDeploy(_))
//         ));
//         assert!(node.deploy_storage.remove_by_sig(&admitted[0].sig).unwrap());
//         assert!(matches!(
//             node.casper.deploy(overflow.clone()).unwrap(),
//             Either::Right(_)
//         ));
//     }
//
//     #[tokio::test]
//     async fn included_pool_records_keep_their_charge_until_the_store_removes_them() {
//         let mut node = node_with_limits(2, 1024 * 1024).await;
//         let shard = node.genesis.shard_id.clone();
//         let admitted = [deploy(20, None, &shard), deploy(21, None, &shard)];
//         for deploy in &admitted {
//             assert!(matches!(
//                 node.casper.deploy(deploy.clone()).unwrap(),
//                 Either::Right(_)
//             ));
//         }
//         let BlockCreatorResult::Created(block, ..) = node.create_block(&[]).await.unwrap() else {
//             panic!("expected a block while the pool is full");
//         };
//         assert_eq!(block.body.deploys.len(), admitted.len());
//         assert!(matches!(
//             node.process_block(block).await.unwrap(),
//             Either::Right(_)
//         ));
//         let candidate = deploy(22, None, &shard);
//         let signals = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
//         let observed = signals.clone();
//         let trigger: std::sync::Arc<ProposeFunction> = std::sync::Arc::new(move |_, _| {
//             observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
//             Box::pin(async { Ok(ProposerResult::Empty) })
//         });
//         let error = BlockAPI::deploy(
//             &node.engine_cell,
//             candidate.clone(),
//             &Some(trigger),
//             false,
//             &shard,
//         )
//         .await
//         .unwrap_err();
//         assert!(matches!(
//             error.downcast_ref::<DeployError>(),
//             Some(DeployError::PoolBusy {
//                 resource: "records",
//                 ..
//             })
//         ));
//         assert_eq!(signals.load(std::sync::atomic::Ordering::SeqCst), 0);
//         assert!(node.deploy_storage.remove_by_sig(&admitted[0].sig).unwrap());
//         assert!(matches!(
//             node.casper.deploy(candidate).unwrap(),
//             Either::Right(_)
//         ));
//     }
//
//     #[tokio::test]
//     async fn a_byte_limit_and_an_oversized_record_have_different_refusals() {
//         let node = node_with_limits(128, 1024).await;
//         let shard = node.genesis.shard_id.clone();
//         let sized = |timestamp, payload_bytes| {
//             construct_deploy::source_deploy(
//                 format!("@0!(\"{}\")", "x".repeat(payload_bytes)),
//                 timestamp,
//                 None,
//                 None,
//                 None,
//                 None,
//                 Some(shard.clone()),
//             )
//             .unwrap()
//         };
//         let first = sized(30, 600);
//         let second = sized(31, 600);
//         let oversized = sized(32, 2048);
//         assert!(matches!(
//             node.casper.deploy(first.clone()).unwrap(),
//             Either::Right(_)
//         ));
//         assert!(matches!(
//             node.casper.deploy(second.clone()).unwrap(),
//             Either::Left(DeployError::PoolBusy {
//                 resource: "bytes",
//                 limit: 1024,
//                 ..
//             })
//         ));
//         assert!(matches!(
//             node.casper.deploy(oversized.clone()).unwrap(),
//             Either::Left(DeployError::RecordTooLarge { limit: 1024, .. })
//         ));
//         assert!(!node.deploy_storage.contains_sig(&second.sig).unwrap());
//         assert!(!node.deploy_storage.contains_sig(&oversized.sig).unwrap());
//         assert!(node.deploy_storage.remove_by_sig(&first.sig).unwrap());
//         assert!(matches!(
//             node.casper.deploy(second).unwrap(),
//             Either::Right(_)
//         ));
//     }
//
//     #[tokio::test]
//     async fn a_never_included_deploy_settles_expired_and_frees_its_slot() {
//         use casper::rust::blocks::proposer::block_creator;
//         use casper::rust::blocks::proposer::proposer::DeploySelection;
//
//         let mut node = node(ShardOverrides {
//             max_parent_depth: Some(2),
//             deploy_lifespan: Some(2),
//             finalization_rate: Some(0),
//             deploy_admission: Some(DeployPoolLimits {
//                 max_records: 1,
//                 max_bytes: 1024 * 1024,
//             }),
//             ..Default::default()
//         })
//         .await;
//         let shard = node.genesis.shard_id.clone();
//         let expiring = deploy(40, None, &shard);
//         assert!(matches!(
//             node.casper.deploy(expiring.clone()).unwrap(),
//             Either::Right(_)
//         ));
//         for block_index in 0..12 {
//             let mut snapshot = node.casper.get_snapshot().await.unwrap();
//             if block_index == 0 {
//                 snapshot
//                     .on_chain_state
//                     .shard_conf
//                     .max_user_deploys_per_block = 0;
//             }
//             let validator = node.casper.get_validator().unwrap();
//             let mut store = node.block_store.clone();
//             let BlockCreatorResult::Created(block, ..) = block_creator::create(
//                 &snapshot,
//                 &validator,
//                 None,
//                 node.deploy_storage.clone(),
//                 node.rejected_deploy_buffer.clone(),
//                 &node.runtime_manager,
//                 &mut store,
//                 DeploySelection::StandardAllowEmpty,
//             )
//             .await
//             .unwrap() else {
//                 panic!("expected an empty block");
//             };
//             assert!(block.body.deploys.is_empty());
//             assert!(matches!(
//                 node.process_block(block).await.unwrap(),
//                 Either::Right(_)
//             ));
//             node.casper.finalize().await.unwrap();
//         }
//         let dag = node.block_dag_storage.get_representation().unwrap();
//         assert!(dag
//             .deploy_canonical_appearance(&expiring.sig)
//             .unwrap()
//             .is_none());
//         assert_eq!(
//             dag.deploy_terminal(&expiring.sig)
//                 .unwrap()
//                 .map(|record| record.state),
//             Some(TerminalState::Expired)
//         );
//         assert!(!node.deploy_storage.contains_sig(&expiring.sig).unwrap());
//         let replacement = deploy(41, Some(dag.latest_block_number()), &shard);
//         assert!(matches!(
//             node.casper.deploy(replacement).unwrap(),
//             Either::Right(_)
//         ));
//     }
//
//     #[tokio::test]
//     async fn the_api_refuses_a_validity_height_beyond_the_parent_depth_horizon() {
//         let node = node(ShardOverrides {
//             max_parent_depth: Some(4),
//             ..Default::default()
//         })
//         .await;
//         let shard = node.genesis.shard_id.clone();
//         let next = node
//             .block_dag_storage
//             .get_representation()
//             .unwrap()
//             .latest_block_number();
//         let boundary = deploy(50, Some(next + 4), &shard);
//         let beyond = deploy(51, Some(next + 5), &shard);
//         assert!(
//             BlockAPI::deploy(&node.engine_cell, boundary.clone(), &None, false, &shard)
//                 .await
//                 .is_ok()
//         );
//         let error = BlockAPI::deploy(&node.engine_cell, beyond.clone(), &None, false, &shard)
//             .await
//             .unwrap_err();
//         assert!(matches!(
//             error.downcast_ref::<DeployError>(),
//             Some(DeployError::InvalidFreshness)
//         ));
//         assert!(node.deploy_storage.contains_sig(&boundary.sig).unwrap());
//         assert!(!node.deploy_storage.contains_sig(&beyond.sig).unwrap());
//     }
//
//     #[tokio::test]
//     async fn the_api_expiry_check_uses_the_next_block_number_that_the_proposer_builds() {
//         let mut node = node(ShardOverrides {
//             deploy_lifespan: Some(2),
//             ..Default::default()
//         })
//         .await;
//         let shard = node.genesis.shard_id.clone();
//         let next = node
//             .block_dag_storage
//             .get_representation()
//             .unwrap()
//             .latest_block_number();
//         let boundary = deploy(60, Some(next - 1), &shard);
//         let expired = deploy(61, Some(next - 2), &shard);
//         assert!(
//             BlockAPI::deploy(&node.engine_cell, boundary.clone(), &None, false, &shard)
//                 .await
//                 .is_ok()
//         );
//         let error = BlockAPI::deploy(&node.engine_cell, expired.clone(), &None, false, &shard)
//             .await
//             .unwrap_err();
//         assert!(error.downcast_ref::<DeployExpiredError>().is_some());
//         assert!(!node.deploy_storage.contains_sig(&expired.sig).unwrap());
//         let BlockCreatorResult::Created(block, ..) = node.create_block(&[]).await.unwrap() else {
//             panic!("expected a block for the boundary deploy");
//         };
//         assert_eq!(block.body.state.block_number, next);
//         assert!(block
//             .body
//             .deploys
//             .iter()
//             .any(|processed| processed.deploy.sig == boundary.sig));
//     }
// }

// Added by the dev merge of 2026-11-18 (DR-138, P-POOL): dev's pool-limit and
// admission-window tests (dev 241683829), ported to offered deploys. Each test
// keeps dev's name, sequence and assertions; a deploy is an offer submitted
// through `TestNode::deploy` or `BlockAPI::deploy_offered`.
mod deploy_pool_limits {
    use block_storage::rust::dag::deploy_lifecycle_types::TerminalState;
    use block_storage::rust::deploy::key_value_deploy_storage::DeployPoolLimits;
    use casper::rust::api::block_api::DeployExpiredError;

    use super::*;
    use crate::helper::test_node::ShardOverrides;

    /// An offer carries a funding intent and signatures besides its term, so
    /// the byte test uses terms of several KiB: the term, not that overhead,
    /// decides which records fit.
    const PAYLOAD_BYTES: usize = 40 * 1024;
    const BYTE_LIMIT: u64 = 64 * 1024;

    fn deploy(timestamp: i64, valid_after: Option<i64>, shard: &str) -> OfferedDeploy {
        construct_deploy::source_deploy(
            format!("@{}!({})", timestamp, timestamp),
            timestamp,
            None,
            None,
            None,
            valid_after,
            Some(shard.to_string()),
        )
        .expect("an offered test deploy builds")
    }

    fn proto(deploy: &OfferedDeploy) -> models::casper::DeployDataProto {
        deploy
            .envelope
            .to_proto()
            .expect("an offered test deploy encodes")
    }

    async fn node(overrides: ShardOverrides) -> TestNode {
        let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
        let genesis = GenesisBuilder::new()
            .build_genesis_with_parameters(Some(parameters))
            .await
            .expect("the offered genesis builds");
        TestNode::create_network_with_overrides(genesis, 1, overrides)
            .await
            .expect("the test network starts")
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

    fn has_lifecycle_row(node: &TestNode, deploy: &OfferedDeploy) -> bool {
        node.block_dag_storage
            .get_representation()
            .expect("the DAG representation reads")
            .deploy_lifecycle_events(&deploy.sig)
            .expect("the lifecycle row reads")
            .is_some()
    }

    #[tokio::test]
    async fn the_record_limit_refuses_without_persistence_and_a_removal_frees_one_slot() {
        let node = node_with_limits(3, 1024 * 1024).await;
        let shard = node.genesis.shard_id.clone();
        let admitted: Vec<_> = (10..13).map(|ts| deploy(ts, None, &shard)).collect();
        for deploy in &admitted {
            assert!(matches!(
                node.deploy(deploy.clone()).expect("admission runs"),
                Either::Right(_)
            ));
            assert!(has_lifecycle_row(&node, deploy));
        }
        let overflow = deploy(13, None, &shard);
        assert!(matches!(
            node.deploy(overflow.clone()).expect("admission runs"),
            Either::Left(DeployError::PoolBusy {
                resource: "records",
                required: 4,
                limit: 3,
            })
        ));
        assert!(!node
            .deploy_storage
            .contains_sig(&overflow.sig)
            .expect("the pool reads"));
        assert!(!has_lifecycle_row(&node, &overflow));
        assert!(matches!(
            node.deploy(admitted[0].clone()).expect("admission runs"),
            Either::Left(DeployError::DuplicateDeploy(_))
        ));
        assert!(node
            .deploy_storage
            .remove_by_sig(&admitted[0].sig)
            .expect("the pool removes the record"));
        assert!(matches!(
            node.deploy(overflow).expect("admission runs"),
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
                node.deploy(deploy.clone()).expect("admission runs"),
                Either::Right(_)
            ));
        }
        let BlockCreatorResult::Created(block, ..) =
            node.create_block(&[]).await.expect("block creation runs")
        else {
            panic!("expected a block while the pool is full");
        };
        assert_eq!(block.body.deploys.len(), admitted.len());
        assert!(matches!(
            node.process_block(block)
                .await
                .expect("the block is processed"),
            Either::Right(_)
        ));
        let candidate = deploy(22, None, &shard);
        let signals = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let observed = signals.clone();
        let trigger: std::sync::Arc<ProposeFunction> = std::sync::Arc::new(move |_, _| {
            observed.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Box::pin(async { Ok(ProposerResult::Empty) })
        });
        let error = BlockAPI::deploy_offered(
            &node.engine_cell,
            proto(&candidate),
            &Some(trigger),
            false,
            &shard,
        )
        .await
        .expect_err("a full pool refuses the offer");
        assert!(matches!(
            error.downcast_ref::<DeployError>(),
            Some(DeployError::PoolBusy {
                resource: "records",
                ..
            })
        ));
        assert_eq!(signals.load(std::sync::atomic::Ordering::SeqCst), 0);
        assert!(node
            .deploy_storage
            .remove_by_sig(&admitted[0].sig)
            .expect("the pool removes the record"));
        assert!(matches!(
            node.deploy(candidate).expect("admission runs"),
            Either::Right(_)
        ));
    }

    #[tokio::test]
    async fn a_byte_limit_and_an_oversized_record_have_different_refusals() {
        let node = node_with_limits(128, BYTE_LIMIT).await;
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
            .expect("an offered test deploy builds")
        };
        let first = sized(30, PAYLOAD_BYTES);
        let second = sized(31, PAYLOAD_BYTES);
        let oversized = sized(32, 2 * PAYLOAD_BYTES);
        assert!(matches!(
            node.deploy(first.clone()).expect("admission runs"),
            Either::Right(_)
        ));
        assert!(matches!(
            node.deploy(second.clone()).expect("admission runs"),
            Either::Left(DeployError::PoolBusy {
                resource: "bytes",
                limit: BYTE_LIMIT,
                ..
            })
        ));
        assert!(matches!(
            node.deploy(oversized.clone()).expect("admission runs"),
            Either::Left(DeployError::RecordTooLarge {
                limit: BYTE_LIMIT,
                ..
            })
        ));
        assert!(!node
            .deploy_storage
            .contains_sig(&second.sig)
            .expect("the pool reads"));
        assert!(!node
            .deploy_storage
            .contains_sig(&oversized.sig)
            .expect("the pool reads"));
        assert!(node
            .deploy_storage
            .remove_by_sig(&first.sig)
            .expect("the pool removes the record"));
        assert!(matches!(
            node.deploy(second).expect("admission runs"),
            Either::Right(_)
        ));
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F18): the node
    // builds each block with its v6 engine, as proposer.rs does on protocol 6. Dev's creator builds
    // a block without the v6 body, which a protocol-6 node refuses (InvalidFormat). The engine takes
    // its envelope cap from its own limits, so the first block keeps the offer out with a minimum
    // price above the offer's price in its snapshot; the offer's window then closes, as the cap of
    // 0 did. The node is alone, so its empty blocks pass the progress rule (test_node.rs, fix F11).
    // The import of dev's creator retires. It was:
    // use casper::rust::blocks::proposer::block_creator;
    #[tokio::test]
    async fn a_never_included_deploy_settles_expired_and_frees_its_slot() {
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
            node.deploy(expiring.clone()).expect("admission runs"),
            Either::Right(_)
        ));
        for block_index in 0..12 {
            let mut snapshot = node
                .casper
                .get_snapshot()
                .await
                .expect("the snapshot is taken");
            // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F18). It
            // was:
            // if block_index == 0 {
            //     snapshot
            //         .on_chain_state
            //         .shard_conf
            //         .max_user_deploys_per_block = 0;
            // }
            // let validator = node.casper.get_validator().expect("the node validates");
            // let mut store = node.block_store.clone();
            // let BlockCreatorResult::Created(block, ..) = block_creator::create(
            //     &snapshot,
            //     &validator,
            //     None,
            //     node.deploy_storage.clone(),
            //     node.rejected_deploy_buffer.clone(),
            //     &node.runtime_manager,
            //     &mut store,
            //     DeploySelection::StandardAllowEmpty,
            // )
            // .await
            // .expect("block creation runs") else {
            //     panic!("expected an empty block");
            // };
            if block_index == 0 {
                snapshot.on_chain_state.shard_conf.min_phlo_price =
                    shared::rust::token_amount::TokenAmount::from(u64::MAX);
            }
            let validator = node.casper.get_validator().expect("the node validates");
            let engine = node
                .casper
                .v6
                .clone()
                .expect("a protocol-6 node has the v6 engine");
            let BlockCreatorResult::Created(block, ..) = engine
                .create_block(&snapshot, &validator, DeploySelection::StandardAllowEmpty)
                .await
                .expect("block creation runs")
            else {
                panic!("expected an empty block");
            };
            assert!(block.body.deploys.is_empty());
            assert!(matches!(
                node.process_block(block)
                    .await
                    .expect("the block is processed"),
                Either::Right(_)
            ));
            node.casper.finalize().await.expect("finalization runs");
            // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F18): the
            // engine runs the block that the finalizer cycle has just ordered. The test runs on the
            // current-thread runtime, so the engine's own task runs only when the test yields, and
            // without this step no block cites the record of an earlier one: the engine fixes no
            // record, its attestation stays at genesis, and the state floor, which is the last
            // finalized block of a protocol-6 node and the basis of the deploy-lifecycle settle,
            // never moves. With it, the next block cites the record, the engine fixes it, and the
            // state floor moves.
            crate::helper::v6_network::tick_until_idle(&node, 64).await;
        }
        let dag = node
            .block_dag_storage
            .get_representation()
            .expect("the DAG representation reads");
        assert!(dag
            .deploy_canonical_appearance(&expiring.sig)
            .expect("the carrier index reads")
            .is_none());
        assert_eq!(
            dag.deploy_terminal(&expiring.sig)
                .expect("the terminal record reads")
                .map(|record| record.state),
            Some(TerminalState::Expired)
        );
        assert!(!node
            .deploy_storage
            .contains_sig(&expiring.sig)
            .expect("the pool reads"));
        let replacement = deploy(41, Some(dag.latest_block_number()), &shard);
        assert!(matches!(
            node.deploy(replacement).expect("admission runs"),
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
            .expect("the DAG representation reads")
            .latest_block_number();
        let boundary = deploy(50, Some(next + 4), &shard);
        let beyond = deploy(51, Some(next + 5), &shard);
        assert!(BlockAPI::deploy_offered(
            &node.engine_cell,
            proto(&boundary),
            &None,
            false,
            &shard
        )
        .await
        .is_ok());
        let error =
            BlockAPI::deploy_offered(&node.engine_cell, proto(&beyond), &None, false, &shard)
                .await
                .expect_err("the horizon refuses the offer");
        assert!(matches!(
            error.downcast_ref::<DeployError>(),
            Some(DeployError::InvalidFreshness)
        ));
        assert!(node
            .deploy_storage
            .contains_sig(&boundary.sig)
            .expect("the pool reads"));
        assert!(!node
            .deploy_storage
            .contains_sig(&beyond.sig)
            .expect("the pool reads"));
    }

    #[tokio::test]
    async fn the_api_expiry_check_uses_the_next_block_number_that_the_proposer_builds() {
        let mut node = node(ShardOverrides {
            deploy_lifespan: Some(2),
            ..Default::default()
        })
        .await;
        let shard = node.genesis.shard_id.clone();
        // Added by the dev merge of 2026-11-18 (DR-138, P-POOL): an offer names a
        // nonnegative valid-after block, so one filler block moves the next block
        // number from 1 to 2 before the test names `next - 2`.
        node.add_block_from_deploys(&[deploy(59, None, &shard)])
            .await
            .expect("the filler block is added");
        let next = node
            .block_dag_storage
            .get_representation()
            .expect("the DAG representation reads")
            .latest_block_number();
        let boundary = deploy(60, Some(next - 1), &shard);
        let expired = deploy(61, Some(next - 2), &shard);
        assert!(BlockAPI::deploy_offered(
            &node.engine_cell,
            proto(&boundary),
            &None,
            false,
            &shard
        )
        .await
        .is_ok());
        let error =
            BlockAPI::deploy_offered(&node.engine_cell, proto(&expired), &None, false, &shard)
                .await
                .expect_err("the closed window refuses the offer");
        assert!(error.downcast_ref::<DeployExpiredError>().is_some());
        assert!(!node
            .deploy_storage
            .contains_sig(&expired.sig)
            .expect("the pool reads"));
        let BlockCreatorResult::Created(block, ..) =
            node.create_block(&[]).await.expect("block creation runs")
        else {
            panic!("expected a block for the boundary deploy");
        };
        assert_eq!(block.body.state.block_number, next);
        assert!(block
            .body
            .deploys
            .iter()
            .any(|processed| processed.identity_bytes() == boundary.sig.as_ref()));
    }
}
