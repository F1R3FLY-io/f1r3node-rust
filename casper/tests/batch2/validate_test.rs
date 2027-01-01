// See casper/src/test/scala/coop/rchain/casper/batch2/ValidateTest.scala

use std::collections::HashMap;

use block_storage::rust::dag::block_dag_key_value_storage::{
    InsertMode, KeyValueDagRepresentation,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use block_storage::rust::test::indexed_block_dag_storage::IndexedBlockDagStorage;
use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::casper::CasperSnapshot;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::metrics_constants::{
    REPEAT_DEPLOY_ANCESTOR_BODY_READS_METRIC, REPEAT_DEPLOY_CARRIER_FALLBACK_SCAN_METRIC,
    REPEAT_DEPLOY_CARRIER_INDEX_ABSENCE_METRIC, REPEAT_DEPLOY_CARRIER_INDEX_HIT_METRIC,
    REPEAT_DEPLOY_CARRIER_ROW_READS_METRIC, REPEAT_DEPLOY_CARRIER_WATERMARK_ENGAGED_METRIC,
    REPEAT_DEPLOY_CARRIER_WATERMARK_NOT_READY_METRIC,
};
use casper::rust::util::rholang::interpreter_util;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::{construct_deploy, proto_util};
use casper::rust::validate::Validate;
use casper::rust::validator_identity::ValidatorIdentity;
use casper_message::Justification;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use metrics_util::debugging::{DebugValue, DebuggingRecorder, Snapshotter};
use models::rust::block_implicits::get_random_block;
use models::rust::casper::protocol::casper_message;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Bond, DeployData, ProcessedDeploy, RejectedDeploy,
};
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::block_dag_storage_fixture::with_storage;
use crate::helper::block_generator::{
    build_block, create_block, create_genesis_block, create_validator_block,
};
use crate::helper::block_util::generate_validator;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_test_rnode_store_manager_from_genesis;

const SHARD_ID: &str = "root-shard";

fn mk_casper_snapshot(dag: KeyValueDagRepresentation) -> CasperSnapshot {
    CasperSnapshot::new(dag, prost::bytes::Bytes::new())
}

fn record_metrics<T>(f: impl FnOnce() -> T) -> (T, Snapshotter) {
    let recorder = DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    let result = metrics::with_local_recorder(&recorder, f);
    (result, snapshotter)
}

#[allow(clippy::mutable_key_type)]
fn counter_value(snapshotter: &Snapshotter, metric_name: &str) -> u64 {
    snapshotter
        .snapshot()
        .into_hashmap()
        .iter()
        .filter_map(|(key, (_, _, value))| {
            if key.key().name() != metric_name {
                return None;
            }
            match value {
                DebugValue::Counter(value) => Some(*value),
                _ => None,
            }
        })
        .sum()
}

fn assert_repeat_deploy_stages(snapshotter: &Snapshotter, stages: &[(&str, usize)]) {
    let snapshot = snapshotter.snapshot().into_vec();
    for (stage, expected) in stages {
        let name = format!("block.validation.repeat-deploy.{stage}.time");
        let count: usize = snapshot
            .iter()
            .filter(|(key, _, _, _)| key.key().name() == name)
            .map(|(_, _, _, value)| match value {
                DebugValue::Histogram(values) => {
                    assert!(values
                        .iter()
                        .all(|value| value.into_inner().is_finite() && value.into_inner() >= 0.0));
                    values.len()
                }
                _ => 0,
            })
            .sum();
        assert_eq!(count, *expected, "{name}");
    }
}

fn assert_repeat_deploy_attribution(snapshotter: &Snapshotter, probes: usize, scans: usize) {
    assert_repeat_deploy_stages(snapshotter, &[
        ("parents", 1),
        ("rejected-sigs", 0),
        ("retry-gate", 0),
        ("carrier.watermark", 1),
        ("carrier.probes", probes),
        ("ancestor-scan", scans),
    ]);
}

fn create_chain(
    block_store: &mut KeyValueBlockStore,
    block_dag_storage: &mut IndexedBlockDagStorage,
    length: usize,
    bonds: Vec<Bond>,
) -> BlockMessage {
    let genesis = create_genesis_block(
        block_store,
        block_dag_storage,
        None,
        Some(bonds.clone()),
        None,
        None,
        None,
        None,
        None,
        None,
    );

    let _final_block = (1..length).fold(genesis.clone(), |block, _| {
        create_block(
            block_store,
            block_dag_storage,
            vec![block.block_hash.clone()],
            &genesis,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        )
    });

    genesis
}

fn create_chain_with_round_robin_validators(
    block_store: &mut KeyValueBlockStore,
    block_dag_storage: &mut IndexedBlockDagStorage,
    length: usize,
    validator_length: usize,
) -> BlockMessage {
    let validator_round_robin_cycle = std::iter::repeat(0..validator_length).flatten();

    let validators: Vec<Bytes> = std::iter::repeat_with(|| generate_validator(None))
        .take(validator_length)
        .collect();

    let genesis = create_genesis_block(
        block_store,
        block_dag_storage,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    );

    let fold_result = (0..length).zip(validator_round_robin_cycle).fold(
        (genesis.clone(), genesis.clone(), HashMap::new()),
        |acc, (_, validator_num)| {
            let (genesis, block, latest_messages) = acc;
            let creator = validators[validator_num].clone();
            let bnext = create_block(
                block_store,
                block_dag_storage,
                vec![block.block_hash.clone()],
                &genesis,
                Some(creator.clone()),
                None,
                Some(latest_messages.clone()),
                None,
                None,
                None,
                None,
                None,
                None,
                None,
            );

            let latest_messages_next = {
                let mut updated = latest_messages.clone();
                updated.insert(bnext.sender.clone(), bnext.block_hash.clone());
                updated
            };

            (genesis, bnext, latest_messages_next)
        },
    );

    fold_result.0 // .map(_._1) in Scala
}

fn signed_block(
    i: usize,
    private_key: &PrivateKey,
    block_dag_storage: &mut IndexedBlockDagStorage,
) -> BlockMessage {
    let secp256k1 = Secp256k1;
    let pk = secp256k1.to_public(private_key);
    let mut block = block_dag_storage.lookup_by_id_unsafe(i as i64);
    let dag = block_dag_storage
        .get_representation()
        .expect("dag representation");
    let sender = Bytes::copy_from_slice(&pk.bytes);
    let latest_message_opt = dag.latest_message(&sender).unwrap_or(None);
    let seq_num = latest_message_opt.map_or(0, |block_metadata| block_metadata.sequence_number) + 1;

    block.seq_num = seq_num;
    ValidatorIdentity::new(private_key).sign_block(&block)
}

fn with_block_number(block: &BlockMessage, n: i64) -> BlockMessage {
    let mut new_state = block.body.state.clone();
    new_state.block_number = n;
    let mut new_block = block.clone();
    new_block.body.state = new_state;
    new_block
}

//helper functions
fn with_sig_algorithm(block: &BlockMessage, algorithm: &str) -> BlockMessage {
    let mut new_block = block.clone();
    new_block.sig_algorithm = algorithm.to_string();
    new_block
}

fn with_sender(block: &BlockMessage, sender: &Bytes) -> BlockMessage {
    let mut new_block = block.clone();
    new_block.sender = sender.clone();
    new_block
}

fn with_sig(block: &BlockMessage, sig: &Bytes) -> BlockMessage {
    let mut new_block = block.clone();
    new_block.sig = sig.clone();
    new_block
}

fn with_seq_num(block: &BlockMessage, seq_num: i32) -> BlockMessage {
    let mut new_block = block.clone();
    new_block.seq_num = seq_num;
    new_block
}

fn with_shard_id(block: &BlockMessage, shard_id: &str) -> BlockMessage {
    let mut new_block = block.clone();
    new_block.shard_id = shard_id.to_string();
    new_block
}

fn with_post_state_hash(block: &BlockMessage, post_state_hash: &Bytes) -> BlockMessage {
    let mut new_block = block.clone();
    new_block.body.state.post_state_hash = post_state_hash.clone();
    new_block
}

fn with_block_hash(block: &BlockMessage, block_hash: &Bytes) -> BlockMessage {
    let mut new_block = block.clone();
    new_block.block_hash = block_hash.clone();
    new_block
}

fn modified_timestamp_header(block: &BlockMessage, timestamp: i64) -> BlockMessage {
    let mut modified_timestamp_header = block.header.clone();
    modified_timestamp_header.timestamp = timestamp;

    let mut block_with_modified_header = block.clone();
    block_with_modified_header.header = modified_timestamp_header;
    block_with_modified_header
}

fn create_signed_deploy_with_data(
    updated_deploy_data: DeployData,
) -> Result<Signed<DeployData>, String> {
    let secp = Secp256k1;
    Signed::create(
        updated_deploy_data,
        Box::new(secp),
        construct_deploy::DEFAULT_SEC.clone(),
    )
}

fn create_justifications(pairs: Vec<(Bytes, Bytes)>) -> HashMap<Bytes, Bytes> {
    pairs.into_iter().collect()
}

// Many tests use checks that must be added later
// TODO: Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_signature_validation_should_return_false_on_unknown_algorithms() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 2, vec![]);

        let unknown_algorithm = "unknownAlgorithm";
        let rsa = "RSA";

        let block0 =
            with_sig_algorithm(&block_dag_storage.lookup_by_id_unsafe(0), unknown_algorithm);
        let block1 = with_sig_algorithm(&block_dag_storage.lookup_by_id_unsafe(1), rsa);

        let result0 = Validate::block_signature(&block0);
        assert!(!result0);

        let result1 = Validate::block_signature(&block1);
        assert!(!result1);

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.last.contains(s"signature algorithm $unknownAlgorithm is unsupported") should be(true)
        // log.warns.last.contains(s"signature algorithm $rsa is unsupported") should be(true)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_signature_validation_should_return_false_on_invalid_secp256k1_signatures() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let secp256k1 = Secp256k1;
        let (private_key, public_key) = secp256k1.new_key_pair();

        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 6, vec![]);
        let (_wrong_sk, wrong_pk) = secp256k1.new_key_pair();

        assert_ne!(
            public_key.bytes, wrong_pk.bytes,
            "Public keys should be different"
        );
        let empty = Bytes::new();
        let invalid_key = hex::decode("abcdef1234567890").unwrap().into();

        let block0 = with_sender(
            &signed_block(0, &private_key, &mut block_dag_storage),
            &empty,
        );

        let block1 = with_sender(
            &signed_block(1, &private_key, &mut block_dag_storage),
            &invalid_key,
        );

        let block2 = with_sender(
            &signed_block(2, &private_key, &mut block_dag_storage),
            &Bytes::copy_from_slice(&wrong_pk.bytes),
        );

        let block3 = with_sig(
            &signed_block(3, &private_key, &mut block_dag_storage),
            &empty,
        );

        let block4 = with_sig(
            &signed_block(4, &private_key, &mut block_dag_storage),
            &invalid_key,
        );

        let block5 = with_sig(
            &signed_block(5, &private_key, &mut block_dag_storage),
            &block0.sig,
        ); //wrong sig

        let blocks = [block0, block1, block2, block3, block4, block5];

        for (i, block) in blocks.iter().enumerate() {
            let result = Validate::block_signature(block);
            assert!(!result, "Block {} should have invalid signature", i);
        }

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size should be(blocks.length)
        // log.warns.forall(_.contains("signature is invalid")) should be(true)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_signature_validation_should_return_true_on_valid_secp256k1_signatures() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let n = 6;
        let secp256k1 = Secp256k1;
        let (private_key, _public_key) = secp256k1.new_key_pair();

        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, n, vec![]);

        let condition = (0..n).all(|i| {
            let block = signed_block(i, &private_key, &mut block_dag_storage);
            Validate::block_signature(&block)
        });

        assert!(condition);

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns should be(Nil)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn timestamp_validation_should_not_accept_blocks_with_future_time() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 1, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(0);

        // modifiedTimestampHeader = block.header.copy(timestamp = 99999999)
        // Note: In Scala tests LogicalTime starts from 0, but in Rust we use real Unix timestamps
        // So we need a timestamp that's actually in the future relative to current time
        let current_time = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let future_timestamp = current_time + 20000; // 20 seconds in future (> DRIFT of 15 seconds)

        let _dag = block_dag_storage
            .get_representation()
            .expect("dag representation");

        let result_invalid = Validate::timestamp(
            &modified_timestamp_header(&block, future_timestamp),
            &block_store,
        );
        assert_eq!(
            result_invalid,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidTimestamp))
        );

        let result_valid = Validate::timestamp(&block, &block_store);
        assert_eq!(result_valid, Either::Right(ValidBlock::Valid));

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // _ = log.warns.size should be(1)
        // result = log.warns.head.contains("block timestamp") should be(true)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn timestamp_validation_should_not_accept_blocks_that_were_published_before_parent_time() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 2, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(1);
        let modified_timestamp_header = modified_timestamp_header(&block, -1);

        let _dag = block_dag_storage
            .get_representation()
            .expect("dag representation");

        let result_invalid = Validate::timestamp(&modified_timestamp_header, &block_store);
        assert_eq!(
            result_invalid,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidTimestamp))
        );

        let result_valid = Validate::timestamp(&block, &block_store);
        assert_eq!(result_valid, Either::Right(ValidBlock::Valid));

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size should be(1)
        // log.warns.head.contains("block timestamp") should be(true)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_number_validation_should_only_accept_0_as_the_number_for_a_block_with_no_parents() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 1, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(0);
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result_invalid =
            Validate::block_number(&with_block_number(&block, 1), &mut casper_snapshot);
        assert_eq!(
            result_invalid,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockNumber))
        );

        let result_valid = Validate::block_number(&block, &mut casper_snapshot);
        assert_eq!(result_valid, Either::Right(ValidBlock::Valid));

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size should be(1)
        // log.warns.head.contains("not zero, but block has no parents") should be(true)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_number_validation_should_return_false_for_non_sequential_numbering() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 2, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(1);
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result_invalid =
            Validate::block_number(&with_block_number(&block, 17), &mut casper_snapshot);
        assert_eq!(
            result_invalid,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockNumber))
        );

        let result_valid = Validate::block_number(&block, &mut casper_snapshot);
        assert_eq!(result_valid, Either::Right(ValidBlock::Valid));

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size should be(1)
        // log.warns.head.contains("is not one more than maximum parent number") should be(true)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_number_validation_should_return_true_for_sequential_numbering() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let n = 6;
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, n, vec![]);
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        // Test each block in the chain for sequential numbering
        let condition = (0..n).all(|i| {
            let block = block_dag_storage.lookup_by_id_unsafe(i as i64);
            let result = Validate::block_number(&block, &mut casper_snapshot);
            result == Either::Right(ValidBlock::Valid)
        });

        assert!(condition);

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns should be(Nil)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_number_validation_should_correctly_validate_a_multi_parent_block_where_the_parents_have_different_block_numbers(
) {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let create_block_with_number =
            |block_store: &mut KeyValueBlockStore,
             block_dag_storage: &mut IndexedBlockDagStorage,
             n: i64,
             _genesis: &BlockMessage,
             parent_hashes: Vec<Bytes>| {
                let current_time = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64;

                let block = models::rust::block_implicits::get_random_block(
                    Some(n),
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(current_time),
                    Some(parent_hashes),
                    None,
                    None,
                    None,
                    None,
                    None,
                    Some(Box::new(|block| proto_util::hash_block(&block))),
                );

                block_store
                    .put(block.block_hash.clone(), &block)
                    .expect("Failed to put block");
                block_dag_storage
                    .insert(
                        &block,
                        block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Normal,
                    )
                    .expect("Failed to insert block");

                block
            };

        // Note we need to create a useless chain to satisfy the assert in TopoSort
        let genesis = create_chain(&mut block_store, &mut block_dag_storage, 8, vec![]);

        let b1 = create_block_with_number(
            &mut block_store,
            &mut block_dag_storage,
            3,
            &genesis,
            vec![],
        );

        let b2 = create_block_with_number(
            &mut block_store,
            &mut block_dag_storage,
            7,
            &genesis,
            vec![],
        );

        let b3 =
            create_block_with_number(&mut block_store, &mut block_dag_storage, 8, &genesis, vec![
                b1.block_hash.clone(),
                b2.block_hash.clone(),
            ]);

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let s1 = Validate::block_number(&b3, &mut casper_snapshot);
        assert_eq!(s1, Either::Right(ValidBlock::Valid));

        let s2 = Validate::block_number(&with_block_number(&b3, 4), &mut casper_snapshot);
        assert_eq!(
            s2,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockNumber))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn future_deploy_validation_should_work() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();

        let updated_processed_deploy = {
            let mut updated_deploy_data = deploy.deploy.data.clone();
            updated_deploy_data.valid_after_block_number = -1;

            let updated_signed_deploy = create_signed_deploy_with_data(updated_deploy_data)
                .expect("Failed to create signed deploy");

            ProcessedDeploy {
                deploy: updated_signed_deploy,
                ..deploy
            }
        };

        let block = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![updated_processed_deploy]),
            None,
            None,
            None,
            None,
        );

        let status = Validate::future_transaction(&block);

        assert_eq!(status, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn future_deploy_validation_should_not_accept_blocks_with_a_deploy_for_a_future_block_number()
{
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();

        let updated_processed_deploy = {
            let mut updated_deploy_data = deploy.deploy.data.clone();
            updated_deploy_data.valid_after_block_number = i64::MAX;

            let updated_signed_deploy = create_signed_deploy_with_data(updated_deploy_data)
                .expect("Failed to create signed deploy");

            ProcessedDeploy {
                deploy: updated_signed_deploy,
                ..deploy
            }
        };

        let block_with_future_deploy = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![updated_processed_deploy]),
            None,
            None,
            None,
            None,
        );

        let status = Validate::future_transaction(&block_with_future_deploy);

        assert_eq!(
            status,
            Either::Left(BlockError::Invalid(InvalidBlock::ContainsFutureDeploy))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_expiration_validation_should_work() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let block = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
        );
        let status = Validate::transaction_expiration(&block, 10, None);
        assert_eq!(status, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_expiration_validation_should_not_accept_blocks_with_a_deploy_that_is_expired() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();

        let updated_processed_deploy = {
            let mut updated_deploy_data = deploy.deploy.data.clone();
            updated_deploy_data.valid_after_block_number = i64::MIN;

            let updated_signed_deploy = create_signed_deploy_with_data(updated_deploy_data)
                .expect("Failed to create signed deploy");

            ProcessedDeploy {
                deploy: updated_signed_deploy,
                ..deploy
            }
        };

        let block_with_expired_deploy = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![updated_processed_deploy]),
            None,
            None,
            None,
            None,
        );

        let status = Validate::transaction_expiration(&block_with_expired_deploy, 10, None);
        assert_eq!(
            status,
            Either::Left(BlockError::Invalid(InvalidBlock::ContainsExpiredDeploy))
        );
    })
    .await
}

// C10 / Test-1: cover `Validate::deploys_shard_identifier` — the
// 14-step block_summary validator chain entry that rejects blocks
// whose deploys carry a foreign shard_id. Prior to this commit the
// validator had zero direct test callers, so a regression renaming
// the field or short-circuiting the per-deploy check would not be
// caught by any add_block / slashing integration test.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploys_shard_identifier_should_accept_blocks_with_all_matching_shard_ids() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy =
            construct_deploy::basic_processed_deploy(0, Some(SHARD_ID.to_string())).unwrap();
        let block = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            Some(SHARD_ID.to_string()),
            None,
            None,
        );

        let status = Validate::deploys_shard_identifier(&block, SHARD_ID);
        assert_eq!(status, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploys_shard_identifier_should_reject_blocks_with_a_foreign_deploy_shard_id() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let foreign_deploy =
            construct_deploy::basic_processed_deploy(0, Some("rogue-shard".to_string())).unwrap();
        let block_with_foreign_deploy = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![foreign_deploy]),
            None,
            Some(SHARD_ID.to_string()),
            None,
            None,
        );

        let status = Validate::deploys_shard_identifier(&block_with_foreign_deploy, SHARD_ID);
        assert_eq!(
            status,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidShardId))
        );
    })
    .await
}

// C10 / Test-2: cover `Validate::time_based_expiration` — the
// validator that rejects blocks containing time-expired deploys
// (i.e. deploys whose `expiration_timestamp` is set and is less than
// the block timestamp). Prior to this commit it had zero direct
// test callers; a regression would silently accept time-expired
// deploys.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn time_based_expiration_should_accept_blocks_with_unexpired_deploys() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        // No expiration_timestamp (None) ⇒ deploy never time-expires.
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let block = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
        );

        let status = Validate::time_based_expiration(&block);
        assert_eq!(status, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn time_based_expiration_should_reject_blocks_with_a_time_expired_deploy() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();

        // Force `expiration_timestamp = 1` — strictly less than the
        // block's `header.timestamp` (set to current wall time by
        // `create_genesis_block`). The deploy is therefore time-expired
        // for any block created after the unix epoch.
        let expired_processed_deploy = {
            let mut data = deploy.deploy.data.clone();
            data.expiration_timestamp = Some(1);
            let signed =
                create_signed_deploy_with_data(data).expect("failed to sign expired deploy");
            ProcessedDeploy {
                deploy: signed,
                ..deploy
            }
        };

        let block_with_time_expired_deploy = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![expired_processed_deploy]),
            None,
            None,
            None,
            None,
        );

        let status = Validate::time_based_expiration(&block_with_time_expired_deploy);
        assert_eq!(
            status,
            Either::Left(BlockError::Invalid(InvalidBlock::ContainsTimeExpiredDeploy))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sequence_number_validation_should_only_accept_0_as_the_number_for_a_block_with_no_parents()
{
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 1, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(0);
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let block_with_seq_1 = with_seq_num(&block, 1);
        let result_invalid = Validate::sequence_number(&block_with_seq_1, &mut casper_snapshot);
        assert_eq!(
            result_invalid,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidSequenceNumber))
        );

        let result_valid = Validate::sequence_number(&block, &mut casper_snapshot);
        assert_eq!(result_valid, Either::Right(ValidBlock::Valid));

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size should be(1)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sequence_number_validation_should_return_false_for_non_sequential_numbering() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 2, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(1);
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let block_with_seq_1 = with_seq_num(&block, 1);
        let result = Validate::sequence_number(&block_with_seq_1, &mut casper_snapshot);
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidSequenceNumber))
        );

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size should be(1)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sequence_number_validation_should_return_true_for_sequential_numbering() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let n = 20;
        let validator_count = 3;
        let _genesis = create_chain_with_round_robin_validators(
            &mut block_store,
            &mut block_dag_storage,
            n,
            validator_count,
        );
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let condition = (0..n).all(|i| {
            let block = block_dag_storage.lookup_by_id_unsafe(i as i64);
            let result = Validate::sequence_number(&block, &mut casper_snapshot);
            result == Either::Right(ValidBlock::Valid)
        });

        assert!(condition);

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns should be(Nil)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_validation_should_return_valid_for_empty_blocks() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 2, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(0);
        let block2 = block_dag_storage.lookup_by_id_unsafe(1);
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result1 = Validate::repeat_deploy(&block, &mut casper_snapshot, &block_store, 50, None);
        assert_eq!(result1, Either::Right(ValidBlock::Valid));

        let result2 =
            Validate::repeat_deploy(&block2, &mut casper_snapshot, &block_store, 50, None);
        assert_eq!(result2, Either::Right(ValidBlock::Valid));
    })
    .await
}

/// Two distinct deploys by one key whose name seeds are equal: same
/// timestamp and valid-after block, different phlo limit.
fn seed_sharing_pair() -> (
    casper_message::ProcessedDeploy,
    casper_message::ProcessedDeploy,
) {
    let deploy = |phlo_limit: i64| {
        casper_message::ProcessedDeploy::empty(
            construct_deploy::source_deploy(
                "new x in { x!(1) }".to_string(),
                7,
                Some(phlo_limit),
                None,
                None,
                None,
                None,
            )
            .expect("deploy"),
        )
    };
    let (first, second) = (deploy(100_000), deploy(100_001));
    assert_ne!(first.deploy.sig, second.deploy.sig);
    (first, second)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_seed_reuse_rejects_a_deploy_reusing_an_ancestors_name_seed() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let (first, second) = seed_sharing_pair();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![first]),
            None,
            None,
            None,
            None,
        );
        let block = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![second]),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let snapshot = mk_casper_snapshot(block_dag_storage.get_representation().expect("dag"));

        assert_eq!(
            Validate::deploy_seed_reuse(&block, &snapshot, &block_store, None, 50),
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_seed_reuse_rejects_two_deploys_sharing_a_name_seed_in_one_block() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let (first, second) = seed_sharing_pair();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let block = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![first, second]),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let snapshot = mk_casper_snapshot(block_dag_storage.get_representation().expect("dag"));

        assert_eq!(
            Validate::deploy_seed_reuse(&block, &snapshot, &block_store, None, 50),
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy))
        );
    })
    .await
}

/// The same signature again is the same deploy: seed reuse does not apply
/// (repeat-deploy validation judges re-inclusion).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn deploy_seed_reuse_accepts_the_same_deploy_and_distinct_seeds() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let (first, _) = seed_sharing_pair();
        let other = construct_deploy::basic_processed_deploy(1, None).expect("deploy");
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![first.clone()]),
            None,
            None,
            None,
            None,
        );
        let block = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![first, other]),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let snapshot = mk_casper_snapshot(block_dag_storage.get_representation().expect("dag"));

        assert_eq!(
            Validate::deploy_seed_reuse(&block, &snapshot, &block_store, None, 50),
            Either::Right(ValidBlock::Valid)
        );
    })
    .await
}

//Test 18: "Repeat deploy validation" should "not accept blocks with a repeated deploy"
// +
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_validation_should_not_accept_blocks_with_a_repeated_deploy() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
        );

        let block1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let (result, snapshotter) = record_metrics(|| {
            Validate::repeat_deploy(&block1, &mut casper_snapshot, &block_store, 50, None)
        });
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy))
        );
        assert_eq!(
            counter_value(
                &snapshotter,
                REPEAT_DEPLOY_CARRIER_WATERMARK_NOT_READY_METRIC
            ),
            1
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_FALLBACK_SCAN_METRIC),
            1
        );
        assert!(counter_value(&snapshotter, REPEAT_DEPLOY_ANCESTOR_BODY_READS_METRIC) >= 1);
    })
    .await
}

/// Production order: a candidate is validated BEFORE insertion, so its own
/// deploys are not yet in any inserted block, and fresh deploys must clear
/// the repeat check — the parent-scope scan and the ancestor traversal have
/// nothing to find for them.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_accepts_fresh_deploys_in_block_not_yet_inserted() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let genesis_deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![genesis_deploy]),
            None,
            None,
            None,
            None,
        );

        let fresh_deploy = construct_deploy::basic_processed_deploy(1, None).unwrap();
        let candidate = build_block(
            vec![genesis.block_hash.clone()],
            None,
            1786500000000,
            None,
            None,
            Some(vec![fresh_deploy]),
            None,
            None,
            None,
            Some(1),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result =
            Validate::repeat_deploy(&candidate, &mut casper_snapshot, &block_store, 50, None);
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

/// genesis → b1 … b`length`, indexed by height. `carriers` places one deploy
/// at a height.
fn linear_chain(
    block_store: &mut KeyValueBlockStore,
    block_dag_storage: &mut IndexedBlockDagStorage,
    length: i64,
    carriers: &[(i64, &ProcessedDeploy)],
) -> Vec<BlockMessage> {
    let genesis = create_genesis_block(
        block_store,
        block_dag_storage,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
        None,
    );
    let mut chain = vec![genesis.clone()];
    for height in 1..=length {
        let deploys = carriers
            .iter()
            .find(|(at, _)| *at == height)
            .map(|(_, deploy)| vec![(*deploy).clone()]);
        let parent = chain
            .last()
            .expect("chain starts at genesis")
            .block_hash
            .clone();
        chain.push(create_block(
            block_store,
            block_dag_storage,
            vec![parent],
            &genesis,
            None,
            None,
            None,
            deploys,
            None,
            None,
            None,
            None,
            None,
            None,
        ));
    }
    chain
}

/// An uninserted block on `tip` that carries `deploy`.
fn candidate_on(tip: &BlockMessage, deploy: &ProcessedDeploy) -> BlockMessage {
    build_block(
        vec![tip.block_hash.clone()],
        None,
        1786500000000,
        None,
        None,
        Some(vec![deploy.clone()]),
        None,
        None,
        None,
        Some(1),
    )
}

fn deploy_valid_after(valid_after_block_number: i64) -> ProcessedDeploy {
    let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
    let mut data = deploy.deploy.data.clone();
    data.valid_after_block_number = valid_after_block_number;
    ProcessedDeploy {
        deploy: create_signed_deploy_with_data(data).expect("signed deploy"),
        ..deploy
    }
}

/// Fast-path equivalence, repeat case: with the carrier index certified
/// complete, a row hit routes to the exact scan and the repeat is flagged
/// exactly as the uncertified path flags it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_certified_index_still_flags_a_repeated_deploy() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
        );

        let block1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        dag.carrier_index
            .write()
            .set_watermark_if_absent(0)
            .expect("certify");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let (result, snapshotter) = record_metrics(|| {
            Validate::repeat_deploy(&block1, &mut casper_snapshot, &block_store, 50, None)
        });
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy))
        );
        assert_repeat_deploy_attribution(&snapshotter, 1, 1);
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_WATERMARK_ENGAGED_METRIC),
            1
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_ROW_READS_METRIC),
            1
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_INDEX_HIT_METRIC),
            1
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_INDEX_ABSENCE_METRIC),
            0
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_FALLBACK_SCAN_METRIC),
            1
        );
        assert!(counter_value(&snapshotter, REPEAT_DEPLOY_ANCESTOR_BODY_READS_METRIC) >= 1);
    })
    .await
}

fn genesis_and_child_with(
    block_store: &mut KeyValueBlockStore,
    block_dag_storage: &mut IndexedBlockDagStorage,
    deploys: Option<Vec<ProcessedDeploy>>,
) -> (BlockMessage, BlockMessage) {
    let genesis = create_genesis_block(
        block_store,
        block_dag_storage,
        None,
        None,
        None,
        deploys.clone(),
        None,
        None,
        None,
        None,
    );
    let child = create_block(
        block_store,
        block_dag_storage,
        vec![genesis.block_hash.clone()],
        &genesis,
        None,
        None,
        None,
        deploys,
        None,
        None,
        None,
        None,
        None,
        None,
    );
    (genesis, child)
}

fn is_undecidable_on(result: &Either<BlockError, ValidBlock>, missing: &Bytes) -> bool {
    matches!(result, Either::Left(BlockError::Undecidable(hash, _)) if hash == missing)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_defers_when_the_repeating_block_body_is_gone() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let (genesis, child) =
            genesis_and_child_with(&mut block_store, &mut block_dag_storage, Some(vec![deploy]));
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        dag.carrier_index
            .write()
            .set_watermark_if_absent(0)
            .expect("certify");
        let mut casper_snapshot = mk_casper_snapshot(dag);
        assert!(block_store
            .discard_stored(&genesis.block_hash)
            .expect("discard"));

        let result = Validate::repeat_deploy(&child, &mut casper_snapshot, &block_store, 50, None);
        assert!(
            is_undecidable_on(&result, &genesis.block_hash),
            "{result:?}"
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn timestamp_defers_when_a_parent_body_is_gone() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let (genesis, child) =
            genesis_and_child_with(&mut block_store, &mut block_dag_storage, None);
        assert!(block_store
            .discard_stored(&genesis.block_hash)
            .expect("discard"));

        let result = Validate::timestamp(&child, &block_store);
        assert!(
            is_undecidable_on(&result, &genesis.block_hash),
            "{result:?}"
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn justification_follows_defers_when_the_main_parent_body_is_gone() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let (genesis, child) =
            genesis_and_child_with(&mut block_store, &mut block_dag_storage, None);
        assert!(block_store
            .discard_stored(&genesis.block_hash)
            .expect("discard"));

        let result = Validate::justification_follows(&child, &block_store);
        assert!(
            is_undecidable_on(&result, &genesis.block_hash),
            "{result:?}"
        );
    })
    .await
}

/// Fast-path equivalence, fresh case: with the carrier index certified
/// complete, a fresh sig's absence proof skips the ancestor scan and the
/// verdict stays Valid — identical to the uncertified path.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_certified_index_accepts_fresh_deploys() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let genesis_deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![genesis_deploy]),
            None,
            None,
            None,
            None,
        );

        let fresh_deploy = construct_deploy::basic_processed_deploy(1, None).unwrap();
        let candidate = build_block(
            vec![genesis.block_hash.clone()],
            None,
            1786500000000,
            None,
            None,
            Some(vec![fresh_deploy]),
            None,
            None,
            None,
            Some(1),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        dag.carrier_index
            .write()
            .set_watermark_if_absent(0)
            .expect("certify");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let (result, snapshotter) = record_metrics(|| {
            Validate::repeat_deploy(&candidate, &mut casper_snapshot, &block_store, 50, None)
        });
        assert_eq!(result, Either::Right(ValidBlock::Valid));
        assert_repeat_deploy_attribution(&snapshotter, 1, 0);
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_WATERMARK_ENGAGED_METRIC),
            1
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_ROW_READS_METRIC),
            1
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_INDEX_ABSENCE_METRIC),
            1
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_INDEX_HIT_METRIC),
            0
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_FALLBACK_SCAN_METRIC),
            0
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_ANCESTOR_BODY_READS_METRIC),
            0
        );
    })
    .await
}

/// Fast-path soundness on the invalid-carrier gap that made the removed
/// deploy_index fast path unportable: a sig carried ONLY by an INVALID
/// ancestor is still a repeat (the ancestor scan reads bodies without a
/// validity qualifier), and the certified index must reach the same
/// verdict — the `CarriedInvalid` row routes the sig to the exact scan
/// instead of proving absence.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_certified_index_still_flags_a_repeat_via_an_invalid_ancestor() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let genesis_deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![genesis_deploy]),
            None,
            None,
            None,
            None,
        );

        let carried = construct_deploy::basic_processed_deploy(1, None).unwrap();
        let invalid_carrier = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![carried.clone()]),
            None,
            None,
            None,
            None,
            Some(true),
            None,
        );

        let candidate = build_block(
            vec![invalid_carrier.block_hash.clone()],
            None,
            1786500000000,
            None,
            None,
            Some(vec![carried]),
            None,
            None,
            None,
            Some(1),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut uncertified_snapshot = mk_casper_snapshot(dag);
        let scan_verdict = Validate::repeat_deploy(
            &candidate,
            &mut uncertified_snapshot,
            &block_store,
            50,
            None,
        );
        assert_eq!(
            scan_verdict,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy)),
            "the ancestor scan flags a repeat carried by an invalid ancestor"
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        dag.carrier_index
            .write()
            .set_watermark_if_absent(0)
            .expect("certify");
        let mut certified_snapshot = mk_casper_snapshot(dag);
        let index_verdict =
            Validate::repeat_deploy(&candidate, &mut certified_snapshot, &block_store, 50, None);
        assert_eq!(
            index_verdict, scan_verdict,
            "index-served and scan-served verdicts must be equal"
        );
    })
    .await
}

/// The duplicate scan walks the block's ancestry, and a storage failure during
/// that walk used to be swallowed: the expansion returned nothing, the walk ended
/// early, and the block passed. So a DAG that cannot be read all the way down —
/// a truncated one, or a damaged one — silently ADMITS the repeat deploy the scan
/// exists to reject. A validator that cannot read the set it must scan has to
/// refuse the verdict, not return the one that absence produces.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_validation_should_surface_a_storage_failure_not_admit_the_deploy() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();

        // Genesis carries the deploy: it is the duplicate the scan must find.
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
        );

        // Reaching genesis means expanding this block's parents, and one of them
        // is not in the DAG — so the expansion fails and the walk stops here.
        let mid = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![
                genesis.block_hash.clone(),
                Bytes::from(b"ancestor-absent-from-this-dag".to_vec()),
            ],
            &genesis,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let head = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![mid.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::repeat_deploy(&head, &mut casper_snapshot, &block_store, 50, None);
        assert!(
            matches!(result, Either::Left(BlockError::Undecidable(_, _))),
            "an ancestry this node cannot read must name the block it is missing, not be \
             swallowed (which admits the repeated deploy genesis carries) and not be \
             reported as a storage fault (which becomes a slashable verdict). Validation \
             reports the gap; whether this node may act on it is decided by the block \
             processor, which alone knows if its own history is cut short. Got {:?}",
            result
        );
    })
    .await
}

/// Fast-path ENGAGEMENT pin: the three certified-index tests above assert
/// verdicts that are identical whether the scan ran or was skipped, so a
/// regression that silently disables the fast path would ship clean past
/// them. This test makes the skip itself observable: the candidate's
/// ancestry contains an unreadable parent, so the exact scan CANNOT
/// succeed (the uncertified control below proves it errors) — a Valid
/// verdict is therefore only reachable through the engaged absence proof.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_certified_index_engagement_skips_the_scan() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let genesis_deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![genesis_deploy]),
            None,
            None,
            None,
            None,
        );

        // An ancestor the walk cannot expand sits between the candidate
        // and genesis, so any scan of the candidate's ancestry fails.
        let mid = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![
                genesis.block_hash.clone(),
                Bytes::from(b"ancestor-absent-from-this-dag".to_vec()),
            ],
            &genesis,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let fresh_deploy = construct_deploy::basic_processed_deploy(1, None).unwrap();
        let candidate = build_block(
            vec![mid.block_hash.clone()],
            None,
            1786500000000,
            None,
            None,
            Some(vec![fresh_deploy]),
            None,
            None,
            None,
            Some(1),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut uncertified_snapshot = mk_casper_snapshot(dag);
        let (scan_verdict, snapshotter) = record_metrics(|| {
            Validate::repeat_deploy(
                &candidate,
                &mut uncertified_snapshot,
                &block_store,
                50,
                None,
            )
        });
        assert_repeat_deploy_attribution(&snapshotter, 0, 1);
        assert!(
            matches!(scan_verdict, Either::Left(_)),
            "control: with the fast path off, the unreadable ancestry must fail the scan; \
             got {:?}",
            scan_verdict
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        dag.carrier_index
            .write()
            .set_watermark_if_absent(0)
            .expect("certify");
        let mut certified_snapshot = mk_casper_snapshot(dag);
        let result =
            Validate::repeat_deploy(&candidate, &mut certified_snapshot, &block_store, 50, None);
        assert_eq!(
            result,
            Either::Right(ValidBlock::Valid),
            "a fresh sig's absence proof must skip the scan entirely — this Valid is \
             unreachable through the scan path"
        );
    })
    .await
}

/// The scan reads each ancestor's body to test it for the deploy signature, and
/// an ancestor the DAG knows about may not be in the block store — that is the
/// normal shape after an LFS restore, which fills the DAG from the sync window.
/// The block is not judged: it defers on the unheld ancestor.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_validation_defers_on_an_unreadable_ancestor_body() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // In the DAG, absent from the block store: inserted through the DAG-only
        // path, the way an LFS restore populates metadata it has no body for.
        let ghost = get_random_block(
            Some(1),
            Some(1),
            None,
            None,
            None,
            None,
            None,
            Some(vec![genesis.block_hash.clone()]),
            None,
            None,
            None,
            None,
            Some(SHARD_ID.to_string()),
            None,
        );
        block_dag_storage
            .insert(&ghost, InsertMode::Normal)
            .expect("dag-only insert");

        let head = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![ghost.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            Some(2),
            None,
            None,
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::repeat_deploy(&head, &mut casper_snapshot, &block_store, 50, None);
        assert!(
            is_undecidable_on(&result, &ghost.block_hash),
            "an ancestor whose body is missing defers the block; got {:?}",
            result
        );
    })
    .await
}

/// The retry gate at the validity layer: a re-inclusion whose kept
/// rejection is LIVE (above the block's frozen floor) is
/// `PrematureDeployRetry` — never a legal recovery, never
/// `InvalidRepeatDeploy` (which would misread the retry as a plain
/// duplicate and slash-classify differently).
///
/// DAG: genesis (no deploys) → block_x (body.deploys=[deploy]) →
/// block_m (rejected_deploys=[deploy]) → block_w (body.deploys=[deploy],
/// the re-inclusion). The floor derived at ftt=1.0 (nothing witnessed)
/// is genesis, so the rejection at block_m is NOT settled — the latest
/// canonical disposition in block_w's parent scope is a rejection, the
/// gate is closed, and the verdict is the non-slashable premature-retry
/// arm on every node. The gate-OPEN half (settled rejection → Valid) is
/// pinned by the retry-gate e2e spec and the proposer-side lib test.
///
/// Companion test:
/// `repeat_deploy_blocks_double_execution_when_finalized_and_in_rejected_in_scope`
/// covers the symmetric case where the sig's latest disposition in the
/// parent scope is a WIN (clean inclusion, never rejected) and the
/// recovery exemption must NOT apply.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_rejects_premature_retry_of_a_live_rejection() {
    use std::sync::Arc;

    use dashmap::DashSet;

    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let deploy_sig: Bytes = deploy.deploy.sig.clone();

        // Genesis carries no user deploys: keeps the LFB clean of `deploy`
        // so the resolver cannot find a canonical clean inclusion.
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // block_x carries the deploy in body.deploys but is NOT marked
        // approved/finalized (insert_indexed only marks genesis approved).
        // The resolver's LFB BFS walks main parents up from genesis and
        // never visits block_x, so the resolver returns `Pending`.
        let block_x = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // block_m is the merge that rejected the deploy: its on-chain
        // rejected_deploys record is the disposition the deterministic
        // exemption reads (and the source `rejected_in_scope` is derived
        // from in the real pipeline).
        let mut block_m = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![block_x.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        block_m.body.rejected_deploys = vec![
            models::rust::casper::protocol::casper_message::RejectedDeploy {
                sig: deploy_sig.clone(),
                duplicate: false,
                carrier: prost::bytes::Bytes::new(),
            },
        ];
        block_store
            .put(block_m.block_hash.clone(), &block_m)
            .unwrap();

        // block_w re-includes the deploy. repeat_deploy walks block_w's
        // ancestor chain and finds block_x with deploy in body.deploys —
        // an "ancestor occurrence" that without the exemption would be
        // flagged as repeat.
        let block_w = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![block_m.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut snapshot = mk_casper_snapshot(dag);

        // The snapshot flag mirrors what the recovery pipeline derives from
        // the on-chain record above; the validation exemption itself no
        // longer reads it (node-local), but keep it for realism.
        let rejected: DashSet<Bytes> = DashSet::new();
        rejected.insert(deploy_sig);
        snapshot.rejected_in_scope = Arc::new(rejected);

        let ctx = casper::rust::finality::floor_context::FloorContext::derive(
            &snapshot.dag,
            &block_store,
            std::slice::from_ref(&block_m.block_hash),
            &std::collections::BTreeMap::new(),
            casper::rust::safety::clique_oracle::FtThreshold::from_f32_lossy(1.0),
        )
        .await
        .expect("derive floor context");
        assert_eq!(
            ctx.floor.hash, genesis.block_hash,
            "staging precondition: with nothing witnessed the floor is genesis, \
             so the rejection at block_m is live"
        );

        let (result, snapshotter) = record_metrics(|| {
            Validate::repeat_deploy(&block_w, &mut snapshot, &block_store, 50, Some(&ctx))
        });
        assert_repeat_deploy_stages(&snapshotter, &[
            ("parents", 1),
            ("rejected-sigs", 1),
            ("retry-gate", 1),
            ("carrier.watermark", 0),
            ("carrier.probes", 0),
            ("ancestor-scan", 0),
        ]);
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::PrematureDeployRetry)),
            "re-inclusion against a live rejection is a premature retry on \
             every node; got {:?}",
            result,
        );
    })
    .await
}

async fn floor_context_at_genesis(
    snapshot: &CasperSnapshot,
    block_store: &KeyValueBlockStore,
    parent: &BlockMessage,
    genesis: &BlockMessage,
) -> casper::rust::finality::floor_context::FloorContext {
    let ctx = casper::rust::finality::floor_context::FloorContext::derive(
        &snapshot.dag,
        block_store,
        std::slice::from_ref(&parent.block_hash),
        &std::collections::BTreeMap::new(),
        casper::rust::safety::clique_oracle::FtThreshold::from_f32_lossy(1.0),
    )
    .await
    .expect("derive floor context");
    assert_eq!(ctx.floor.hash, genesis.block_hash);
    ctx
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_flags_a_floor_live_copy_below_the_tip_window() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = deploy_valid_after(0);
        let chain = linear_chain(&mut block_store, &mut block_dag_storage, 4, &[(1, &deploy)]);
        let candidate = candidate_on(&chain[4], &deploy);

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut snapshot = mk_casper_snapshot(dag);
        let ctx = floor_context_at_genesis(&snapshot, &block_store, &chain[4], &chain[0]).await;

        assert_eq!(
            Validate::transaction_expiration(&candidate, 3, Some(ctx.floor.block_number)),
            Either::Right(ValidBlock::Valid),
            "staging: the deploy must still be live on the floor clock"
        );
        assert_eq!(
            Validate::repeat_deploy(&candidate, &mut snapshot, &block_store, 3, Some(&ctx)),
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy)),
        );
    })
    .await
}

/// A chain to height 4 with the deploy's carrier at `carrier_height`, and a
/// carrier index certified from 0 and pruned below `prune_cutoff`, above the
/// carrier. Validating a block on height 4 that carries the deploy again
/// (lifespan 3) must not take the index's absence as proof.
async fn assert_a_pruned_carrier_index_is_not_trusted(
    valid_after: i64,
    carrier_height: i64,
    prune_cutoff: i64,
) {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = deploy_valid_after(valid_after);
        let chain = linear_chain(&mut block_store, &mut block_dag_storage, 4, &[(
            carrier_height,
            &deploy,
        )]);
        let candidate = candidate_on(&chain[4], &deploy);

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        dag.carrier_index
            .write()
            .set_watermark_if_absent(0)
            .expect("certify");
        dag.prune_carriers_below(prune_cutoff).expect("prune");
        assert!(dag
            .carrier_index_proves_absence(&deploy.deploy.sig)
            .expect("probe"));
        let mut snapshot = mk_casper_snapshot(dag);
        let ctx = floor_context_at_genesis(&snapshot, &block_store, &chain[4], &chain[0]).await;

        let (result, snapshotter) = record_metrics(|| {
            Validate::repeat_deploy(&candidate, &mut snapshot, &block_store, 3, Some(&ctx))
        });
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy)),
        );
        assert_eq!(
            counter_value(&snapshotter, REPEAT_DEPLOY_CARRIER_WATERMARK_ENGAGED_METRIC),
            0
        );
    })
    .await
}

/// The scan starts at 1, below the tip window (2), because the deploy is
/// older than that window.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_below_the_tip_window_does_not_trust_a_pruned_carrier_index() {
    assert_a_pruned_carrier_index_is_not_trusted(0, 1, 2).await;
}

/// A late block: the scan starts at its tip window (2), but the node has
/// already pruned below 3.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_in_the_tip_window_does_not_trust_a_carrier_index_pruned_above_its_start() {
    assert_a_pruned_carrier_index_is_not_trusted(1, 2, 3).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_keeps_the_gate_for_a_rejection_below_the_tip_window() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = deploy_valid_after(0);
        let chain = linear_chain(&mut block_store, &mut block_dag_storage, 5, &[(1, &deploy)]);
        let mut record = chain[2].clone();
        record.body.rejected_deploys = vec![RejectedDeploy {
            sig: deploy.deploy.sig.clone(),
            duplicate: false,
            carrier: Bytes::new(),
        }];
        block_store.put(record.block_hash.clone(), &record).unwrap();
        let candidate = candidate_on(&chain[5], &deploy);

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut snapshot = mk_casper_snapshot(dag);
        let mut ctx = floor_context_at_genesis(&snapshot, &block_store, &chain[5], &chain[0]).await;

        assert_eq!(
            Validate::repeat_deploy(&candidate, &mut snapshot, &block_store, 3, Some(&ctx)),
            Either::Left(BlockError::Invalid(InvalidBlock::PrematureDeployRetry)),
            "a record above the floor keeps the gate closed"
        );

        ctx.floor = casper::rust::finality::floor::Floor {
            hash: record.block_hash.clone(),
            block_number: proto_util::block_number(&record),
        };
        assert_eq!(
            Validate::repeat_deploy(&candidate, &mut snapshot, &block_store, 3, Some(&ctx)),
            Either::Right(ValidBlock::Valid),
            "a settled rejection keeps the retry legal when its carrier and its \
             record both sit below the tip window"
        );
    })
    .await
}

/// Companion to `repeat_deploy_rejects_premature_retry_of_a_live_rejection`.
/// Tests the case the recovery exemption must NOT cover: a sig whose
/// canonical inclusion in the block's parent scope is CLEAN. The
/// exemption reads the sig's latest canonical disposition, and a clean
/// win is never a kept rejection — so the sig stays in the check set and
/// the ancestor scan flags the duplicate, regardless of any
/// `rejected_in_scope` membership. Re-including a cleanly-won sig is
/// double-execution, not recovery.
///
/// DAG: genesis (body.deploys=[deploy], clean) → block_w
/// (body.deploys=[deploy], re-inclusion). No rejection record names the
/// sig anywhere in scope, so no exemption applies and the repeat check
/// must return `InvalidRepeatDeploy`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn repeat_deploy_blocks_double_execution_when_finalized_and_in_rejected_in_scope() {
    use std::sync::Arc;

    use dashmap::DashSet;

    with_storage(|mut block_store, mut block_dag_storage| async move {
        let deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();
        let deploy_sig: Bytes = deploy.deploy.sig.clone();

        // Genesis IS the LFB and contains `deploy` clean in body.deploys.
        // The resolver therefore reports `Finalized` for this sig.
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(vec![deploy.clone()]),
            None,
            None,
            None,
            None,
        );

        // block_w re-includes the deploy. The ancestor scan finds genesis's
        // clean inclusion; no rejection disposition exists to exempt it.
        let block_w = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            None,
            None,
            Some(vec![deploy]),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let dag = block_dag_storage.get_representation().expect("dag representation");
        let mut snapshot = mk_casper_snapshot(dag);

        // `rejected_in_scope` membership is set to show it is NOT what
        // decides: the exemption reads the parent-scope canonical
        // disposition, and this sig's disposition is a clean win.
        let rejected: DashSet<Bytes> = DashSet::new();
        rejected.insert(deploy_sig);
        snapshot.rejected_in_scope = Arc::new(rejected);

        let result = Validate::repeat_deploy(&block_w, &mut snapshot, &block_store, 50, None);
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy)),
            "double-execution of a Finalized sig (rejected_in_scope membership notwithstanding) must be caught; got {:?}",
            result,
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sender_validation_should_return_true_for_genesis_and_blocks_from_bonded_validators_and_false_otherwise(
) {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let validator = generate_validator(Some("Validator"));
        let impostor = generate_validator(Some("Impostor"));

        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 3, vec![Bond {
            validator: validator.clone(),
            stake: 1.into(),
        }]);

        let genesis = block_dag_storage.lookup_by_id_unsafe(0);
        let valid_block = with_sender(&block_dag_storage.lookup_by_id_unsafe(1), &validator);
        let invalid_block = with_sender(&block_dag_storage.lookup_by_id_unsafe(2), &impostor);
        let _dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let result_genesis = Validate::block_sender_has_weight(&genesis, &genesis, &block_store);
        assert!(result_genesis.unwrap());

        let result_valid = Validate::block_sender_has_weight(&valid_block, &genesis, &block_store);
        assert!(result_valid.unwrap());

        let result_invalid =
            Validate::block_sender_has_weight(&invalid_block, &genesis, &block_store);
        assert!(!result_invalid.unwrap());
    })
    .await
}

// ============================================================================
// Parent validation tests - Testing validator progress check (InvalidParents)
// ============================================================================

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_allow_first_block_from_new_validator() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // First block from v0 - build without inserting (we're validating it)
        let b1 = build_block(
            vec![genesis.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(&b1, &genesis, &mut casper_snapshot, -1, i32::MAX, false);
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_allow_empty_block_when_new_parents_exist() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let v1 = generate_validator(Some("Validator1"));
        let bonds = vec![
            Bond {
                validator: v0.clone(),
                stake: 10.into(),
            },
            Bond {
                validator: v1.clone(),
                stake: 10.into(),
            },
        ];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // v0 creates first block (inserted into DAG - this is v0's "previous" block)
        let b1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );

        // v1 creates a block (inserted into DAG - represents a block v0 receives)
        let b2 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v1.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // v0 creates empty block with parents [b1, b2] - build without inserting
        // b2 is new (not an ancestor of b1), so this should be valid
        let b3 = build_block(
            vec![b1.block_hash.clone(), b2.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(2),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(&b3, &genesis, &mut casper_snapshot, -1, i32::MAX, false);
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

/// The progress verdict must not move when a finality marker does.
///
/// The ancestor walk is bounded only to stop it running the length of the
/// chain; finality carries no meaning in this rule. Bounding it on
/// `is_finalized` made the verdict depend on how much the validating node had
/// finalized: the walk halts at a marked block, so an ancestor BELOW that
/// marker never enters the closure and a parent pointing at it reads as "new".
/// Two nodes holding different markers then reach different verdicts on the
/// same block — and the node holding fewer markers is the one that walks
/// further and rejects, so catching up rejects legal history.
///
/// Here the chain is genesis <- b1 <- b2 <- b3 and the block under test names
/// b1 — already in b3's past, so it makes no progress and must be rejected.
/// Marking b2 finalized truncates the finality-bounded walk at b2, hiding b1
/// and flipping the verdict to Valid. The height-bounded walk reaches b1
/// regardless, so the marker is irrelevant.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_progress_verdict_is_independent_of_finality_markers() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );
        let b2 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b1.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(2),
            None,
            None,
        );
        let b3 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b2.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(3),
            None,
            None,
        );
        let _ = &b3;

        // The marker that used to truncate the walk: b2 finalized, so a
        // finality-bounded traversal from b3 never reaches b1.
        block_dag_storage
            .record_directly_finalized(b2.block_hash.clone(), 1.0, |_| async { Ok(()) })
            .await
            .expect("mark b2 finalized");

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Empty block naming b1 — already in v0's own past via b3 -> b2 -> b1.
        let candidate = build_block(
            vec![b1.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(4),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        assert!(
            dag.is_finalized(&b2.block_hash).unwrap(),
            "fixture precondition: b2 must carry the finality marker, or this \
             test is not exercising the truncation it is about",
        );
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(
            &candidate,
            &genesis,
            &mut casper_snapshot,
            -1,
            i32::MAX,
            false,
        );
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents)),
            "b1 is in the proposer's own past, so this block makes no progress \
             and must be rejected — whether or not b2 happens to be marked \
             finalized on THIS node. A walk bounded by finality stops at b2, \
             never sees b1, and calls the block Valid; the verdict then differs \
             between nodes holding different markers",
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_allows_an_empty_protocol_7_block_on_the_proposers_own_block() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let v1 = generate_validator(Some("Validator1"));
        let bonds = vec![
            Bond {
                validator: v0.clone(),
                stake: 10.into(),
            },
            Bond {
                validator: v1.clone(),
                stake: 10.into(),
            },
        ];
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let b1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;
        let candidate = |v6: Option<casper_message::V6Body>| {
            let mut block = build_block(
                vec![b1.block_hash.clone()],
                Some(v0.clone()),
                now,
                Some(bonds.clone()),
                None,
                None,
                None,
                None,
                None,
                Some(2),
            );
            block.body.v6 = v6;
            block
        };
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let protocol_7 = candidate(Some(casper_message::V6Body::default()));
        assert!(protocol_7.body.deploys.is_empty() && protocol_7.body.system_deploys.is_empty());
        assert_eq!(
            Validate::parents(
                &protocol_7,
                &genesis,
                &mut casper_snapshot,
                -1,
                i32::MAX,
                false
            ),
            Either::Right(ValidBlock::Valid),
            "a protocol 7 body has no system deploys, so its empty block is the heartbeat \
             empty block of that protocol",
        );

        let without_close_block = candidate(None);
        assert_eq!(
            Validate::parents(
                &without_close_block,
                &genesis,
                &mut casper_snapshot,
                -1,
                i32::MAX,
                false,
            ),
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents)),
            "an earlier-protocol empty block without CloseBlock still needs a new parent",
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_reject_empty_block_when_no_new_parents_exist() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // v0 creates first block (inserted into DAG - this is v0's "previous" block)
        let b1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // v0 creates another empty block with parent [b1] - build without inserting
        // No new parents (b1 is an ancestor of itself), so this should fail
        let b2 = build_block(
            vec![b1.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(2),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(&b2, &genesis, &mut casper_snapshot, -1, i32::MAX, false);
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_allow_block_with_user_deploys_regardless_of_parents() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // v0 creates first block (inserted into DAG - this is v0's "previous" block)
        let b1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Create a user deploy (uses construct_deploy helper)
        let user_deploy = construct_deploy::basic_processed_deploy(0, None).unwrap();

        // v0 creates block with user deploys and parent [b1] - build without inserting
        // No new parents but has deploys, so this should still be valid
        let b2 = build_block(
            vec![b1.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            Some(vec![user_deploy]),
            None,
            None,
            None,
            Some(2),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(&b2, &genesis, &mut casper_snapshot, -1, i32::MAX, false);
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_allow_proposal_when_previous_block_is_genesis() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        // Create genesis with v0 as sender (so v0's "previous block" is genesis)
        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // v0 creates empty block with parent [genesis] - build without inserting
        // Since v0's previous block is genesis (which has no parents), this should be valid
        let b1 = build_block(
            vec![genesis.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(&b1, &genesis, &mut casper_snapshot, -1, i32::MAX, false);
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_enforce_max_number_of_parents_constraint() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let v1 = generate_validator(Some("Validator1"));
        let v2 = generate_validator(Some("Validator2"));
        let bonds = vec![
            Bond {
                validator: v0.clone(),
                stake: 10.into(),
            },
            Bond {
                validator: v1.clone(),
                stake: 10.into(),
            },
            Bond {
                validator: v2.clone(),
                stake: 10.into(),
            },
        ];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b1 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v0.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );

        let b2 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v1.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );

        let b3 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v2.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(1),
            None,
            None,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Create block with 3 parents but maxNumberOfParents = 2 - build without inserting
        let b4 = build_block(
            vec![
                b1.block_hash.clone(),
                b2.block_hash.clone(),
                b3.block_hash.clone(),
            ],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(2),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        // maxNumberOfParents = 2, but block has 3 parents
        let result = Validate::parents(&b4, &genesis, &mut casper_snapshot, 2, i32::MAX, false);
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_summary_validation_should_short_circuit_after_first_invalidity() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let _genesis = create_chain(&mut block_store, &mut block_dag_storage, 2, vec![]);
        let block = block_dag_storage.lookup_by_id_unsafe(1);
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");

        let secp256k1 = Secp256k1;
        let (sk, pk) = secp256k1.new_key_pair();
        let sender = Bytes::copy_from_slice(&pk.bytes);
        let latest_message_opt = dag.latest_message(&sender).unwrap_or(None);
        let _seq_num =
            latest_message_opt.map_or(0, |block_metadata| block_metadata.sequence_number) + 1;

        let signed_block = ValidatorIdentity::new(&sk)
            .sign_block(&with_seq_num(&with_block_number(&block, 17), 1));

        let mut casper_snapshot = mk_casper_snapshot(dag);

        // Use unlimited parents (-1) like in Scala tests: Estimator.UnlimitedParents
        let max_number_of_parents = -1;
        let runtime_manager =
            crate::util::rholang::resources::mk_runtime_manager("block-summary", None).await;

        let result = Validate::block_summary(
            &signed_block,
            &get_random_block(
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                None,
                Some(Box::new(|block| proto_util::hash_block(&block))),
            ),
            &mut casper_snapshot,
            "root",
            i32::MAX,
            max_number_of_parents,
            i32::MAX, // max_parent_depth: disable depth check for this test
            &block_store,
            &runtime_manager,
            false,
            &mut None,
        )
        .await;

        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockNumber))
        );

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size should be(1)
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn justification_follow_validation_should_return_valid_for_proper_justifications_and_failed_otherwise(
) {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v1 = generate_validator(Some("Validator One"));
        let v2 = generate_validator(Some("Validator Two"));
        let v1_bond = Bond {
            validator: v1.clone(),
            stake: 2.into(),
        };
        let v2_bond = Bond {
            validator: v2.clone(),
            stake: 3.into(),
        };
        let bonds = vec![v1_bond, v2_bond];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b2 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v2.clone()),
            Some(bonds.clone()),
            Some(create_justifications(vec![
                (v1.clone(), genesis.block_hash.clone()),
                (v2.clone(), genesis.block_hash.clone()),
            ])),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b3 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            Some(v1.clone()),
            Some(bonds.clone()),
            Some(create_justifications(vec![
                (v1.clone(), genesis.block_hash.clone()),
                (v2.clone(), genesis.block_hash.clone()),
            ])),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b4 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b2.block_hash.clone()],
            &genesis,
            Some(v2.clone()),
            Some(bonds.clone()),
            Some(create_justifications(vec![
                (v1.clone(), genesis.block_hash.clone()),
                (v2.clone(), b2.block_hash.clone()),
            ])),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b5 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b2.block_hash.clone()],
            &genesis,
            Some(v1.clone()),
            Some(bonds.clone()),
            Some(create_justifications(vec![
                (v1.clone(), b3.block_hash.clone()),
                (v2.clone(), b2.block_hash.clone()),
            ])),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let _b6 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b4.block_hash.clone()],
            &genesis,
            Some(v2.clone()),
            Some(bonds.clone()),
            Some(create_justifications(vec![
                (v1.clone(), b5.block_hash.clone()),
                (v2.clone(), b4.block_hash.clone()),
            ])),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b7 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b4.block_hash.clone()],
            &genesis,
            Some(v1.clone()),
            Some(vec![]),
            Some(create_justifications(vec![
                (v1.clone(), b5.block_hash.clone()),
                (v2.clone(), b4.block_hash.clone()),
            ])),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let _b8 = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b7.block_hash.clone()],
            &genesis,
            Some(v1.clone()),
            Some(bonds.clone()),
            Some(create_justifications(vec![
                (v1.clone(), b7.block_hash.clone()),
                (v2.clone(), b4.block_hash.clone()),
            ])),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // Test blocks 1 to 6 should return Valid
        let condition = (1..=6).all(|i| {
            let block = block_dag_storage.lookup_by_id_unsafe(i as i64);
            let _dag = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let result = Validate::justification_follows(&block, &block_store);
            result == Either::Right(ValidBlock::Valid)
        });
        assert!(condition);

        let block_id_7 = block_dag_storage.lookup_by_id_unsafe(7);
        let _dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let result = Validate::justification_follows(&block_id_7, &block_store);
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidFollows))
        );

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size shouldBe 1
        // log.warns.forall(_.contains("do not match the bonded validators")) shouldBe true
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn justification_regression_validation_should_return_valid_for_proper_justifications_and_justification_regression_detected_otherwise(
) {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator 1"));
        let v1 = generate_validator(Some("Validator 2"));

        // bonds = List(v0, v1).zipWithIndex.map { case (v, i) => Bond(v, 2L * i.toLong + 1L) }
        let bonds = vec![
            Bond {
                validator: v0.clone(),
                stake: 1.into(), // 2 * 0 (index) + 1 = 1
            },
            Bond {
                validator: v1.clone(),
                stake: 3.into(), // 2 * 1(index) + 1 = 3
            },
        ];

        let b0 = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b1 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b0.clone()],
            &b0,
            vec![b0.clone(), b0.clone()],
            v0.clone(),
            bonds.clone(),
            None,
            None,
            SHARD_ID.to_string(),
        );

        let b2 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b1.clone()],
            &b0,
            vec![b1.clone(), b0.clone()],
            v0.clone(),
            bonds.clone(),
            None,
            None,
            SHARD_ID.to_string(),
        );

        let b3 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b0.clone()],
            &b0,
            vec![b2.clone(), b0.clone()],
            v1.clone(),
            bonds.clone(),
            None,
            None,
            SHARD_ID.to_string(),
        );

        let b4 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b3.clone()],
            &b0,
            vec![b2.clone(), b3.clone()],
            v1.clone(),
            bonds.clone(),
            None,
            None,
            SHARD_ID.to_string(),
        );

        let condition = (0..=4).all(|i| {
            let block = block_dag_storage.lookup_by_id_unsafe(i as i64);
            let dag = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = mk_casper_snapshot(dag);
            let result = Validate::justification_regressions(&block, &mut casper_snapshot);
            result == Either::Right(ValidBlock::Valid)
        });
        assert!(condition);

        // The justification block for validator 0 should point to b2 or above.
        let justifications_with_regression = vec![
            Justification {
                validator: v0.clone(),
                latest_block_hash: b1.block_hash.clone(),
            },
            Justification {
                validator: v1.clone(),
                latest_block_hash: b4.block_hash.clone(),
            },
        ];

        let block_with_justification_regression = get_random_block(
            None,
            None,
            None,
            None,
            Some(v1.clone()),
            None,
            None,
            None,
            Some(justifications_with_regression),
            None,
            None,
            None,
            None,
            Some(Box::new(|block| proto_util::hash_block(&block))),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::justification_regressions(
            &block_with_justification_regression,
            &mut casper_snapshot,
        );
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::JustificationRegression))
        );

        // Add log validation mechanism when LogStub mechanism from Scala will be implemented on Rust.
        // log.warns.size shouldBe 1
    })
    .await
}

/// A block held as an equivocation is held so only because its twin arrived
/// first, so citing it below the sender's previous citation is a regression
/// like any other.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_justification_regressing_to_an_equivocation_is_still_a_regression() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator 1"));
        let v1 = generate_validator(Some("Validator 2"));

        let bonds = vec![
            Bond {
                validator: v0.clone(),
                stake: 1.into(), // 2 * 0 (index) + 1 = 1
            },
            Bond {
                validator: v1.clone(),
                stake: 3.into(), // 2 * 1 (index) + 1 = 3
            },
        ];

        let b0 = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        let b1 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b0.clone()],
            &b0,
            vec![b0.clone(), b0.clone()],
            v0.clone(),
            bonds.clone(),
            Some(1),
            None,
            SHARD_ID.to_string(),
        );

        let b2 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b0.clone()],
            &b0,
            vec![b1.clone(), b0.clone()],
            v1.clone(),
            bonds.clone(),
            Some(1),
            None,
            SHARD_ID.to_string(),
        );

        let b3 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b0.clone()],
            &b0,
            vec![b1.clone(), b2.clone()],
            v0.clone(),
            bonds.clone(),
            Some(2),
            None,
            SHARD_ID.to_string(),
        );

        let b4 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b0.clone()],
            &b0,
            vec![b3.clone(), b2.clone()],
            v1.clone(),
            bonds.clone(),
            Some(2),
            None,
            SHARD_ID.to_string(),
        );

        let b5 = create_validator_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![b0.clone()],
            &b0,
            vec![b3.clone(), b4.clone()],
            v0.clone(),
            bonds.clone(),
            Some(1),
            Some(true),
            SHARD_ID.to_string(),
        );

        let justifications_with_invalid_block = vec![
            Justification {
                validator: v0.clone(),
                latest_block_hash: b5.block_hash.clone(),
            },
            Justification {
                validator: v1.clone(),
                latest_block_hash: b4.block_hash.clone(),
            },
        ];

        let block_with_invalid_justification = get_random_block(
            None,
            None,
            None,
            None,
            Some(v1.clone()),
            None,
            None,
            None,
            Some(justifications_with_invalid_block),
            None,
            None,
            None,
            None,
            None,
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::justification_regressions(
            &block_with_invalid_justification,
            &mut casper_snapshot,
        );
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::JustificationRegression))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn bonds_cache_validation_should_succeed_on_a_valid_block_and_fail_on_modified_bonds() {
    with_storage(|block_store, mut block_dag_storage| async move {
        let context = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .unwrap();
        let genesis = context.genesis_block.clone();

        block_dag_storage
            .insert(
                &genesis,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .unwrap();

        let mut kvm = mk_test_rnode_store_manager_from_genesis(&context);

        let m_store = crate::util::rholang::resources::mergeable_store_from_dyn(&mut *kvm)
            .await
            .unwrap();

        let runtime_manager = RuntimeManager::create_with_store(
            (*kvm).r_space_stores().await.unwrap(),
            m_store,
            Genesis::default_mergeable_tags_arc(),
            rholang::rust::interpreter::external_services::ExternalServices::noop(),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        interpreter_util::validate_block_checkpoint(
            &genesis,
            &block_store,
            &mut casper_snapshot,
            &runtime_manager,
            None,
            None,
            None,
        )
        .await
        .unwrap();

        let result_valid = Validate::bonds_cache(&genesis, &runtime_manager).await;
        assert_eq!(result_valid, Either::Right(ValidBlock::Valid));

        let modified_bonds = vec![];

        let mut modified_post_state = genesis.body.state.clone();
        modified_post_state.bonds = modified_bonds;

        let mut modified_body = genesis.body.clone();
        modified_body.state = modified_post_state;

        let mut modified_genesis = genesis.clone();
        modified_genesis.body = modified_body;

        let result_invalid = Validate::bonds_cache(&modified_genesis, &runtime_manager).await;
        assert_eq!(
            result_invalid,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidBondsCache))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn field_format_validation_should_succeed_on_a_valid_block_and_fail_on_empty_fields() {
    with_storage(|_block_store, mut block_dag_storage| async move {
        let context = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .unwrap();
        let (sk, pk) = &context.validator_key_pairs[0];

        block_dag_storage
            .insert(
                &context.genesis_block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .unwrap();
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let sender = Bytes::copy_from_slice(&pk.bytes);
        let latest_message_opt = dag.latest_message(&sender).unwrap_or(None);
        let seq_num =
            latest_message_opt.map_or(0, |block_metadata| block_metadata.sequence_number) + 1;

        let genesis =
            ValidatorIdentity::new(sk).sign_block(&with_seq_num(&context.genesis_block, seq_num));

        let result = Validate::format_of_fields(&genesis);
        assert!(result);

        let invalid_block = with_sig(&genesis, &Bytes::new());
        let result = Validate::format_of_fields(&invalid_block);
        assert!(!result);

        let invalid_block = with_sig_algorithm(&genesis, "");
        let result = Validate::format_of_fields(&invalid_block);
        assert!(!result);

        let invalid_block = with_shard_id(&genesis, "");
        let result = Validate::format_of_fields(&invalid_block);
        assert!(!result);

        let invalid_block = with_post_state_hash(&genesis, &Bytes::new());
        let result = Validate::format_of_fields(&invalid_block);
        assert!(!result);
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_hash_format_validation_should_fail_on_invalid_hash() {
    with_storage(|_block_store, mut block_dag_storage| async move {
        let context = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .unwrap();
        let (sk, pk) = &context.validator_key_pairs[0];
        let sender = Bytes::copy_from_slice(&pk.bytes);

        block_dag_storage
            .insert(
                &context.genesis_block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .unwrap();
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");

        let latest_message_opt = dag.latest_message(&sender).unwrap_or(None);
        let seq_num =
            latest_message_opt.map_or(0, |block_metadata| block_metadata.sequence_number) + 1;

        let genesis =
            ValidatorIdentity::new(sk).sign_block(&with_seq_num(&context.genesis_block, seq_num));

        let result = Validate::block_hash(&genesis);
        assert_eq!(result, Either::Right(ValidBlock::Valid));

        let invalid_block = with_block_hash(&genesis, &Bytes::copy_from_slice("123".as_bytes()));
        let result = Validate::block_hash(&invalid_block);
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidBlockHash))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn block_version_validation_should_work() {
    with_storage(|_block_store, mut block_dag_storage| async move {
        let context = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .unwrap();
        let (sk, pk) = &context.validator_key_pairs[0];
        let sender = Bytes::copy_from_slice(&pk.bytes);

        block_dag_storage
            .insert(
                &context.genesis_block,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .unwrap();
        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");

        let latest_message_opt = dag.latest_message(&sender).unwrap_or(None);
        let seq_num =
            latest_message_opt.map_or(0, |block_metadata| block_metadata.sequence_number) + 1;

        let genesis =
            ValidatorIdentity::new(sk).sign_block(&with_seq_num(&context.genesis_block, seq_num));

        let result = Validate::version(&genesis, -1);
        assert!(!result);

        let result = Validate::version(&genesis, 1);
        assert!(result);
    })
    .await
}

// ── Parent-depth enforcement (symmetric to proposer-side filterDeepParents) ──
//
// `validate::parents` rejects blocks whose own parents spread more than
// `max_parent_depth` apart — a frozen property of the block, never a
// comparison against this node's tip. Symmetric to the proposer-side
// `Estimator::filterDeepParents` in `engine::multi_parent_casper::create_block`,
// which drops parents more than `max_parent_depth` below the highest parent
// it selected.

fn build_linear_chain(
    block_store: &mut KeyValueBlockStore,
    block_dag_storage: &mut IndexedBlockDagStorage,
    length: usize,
    bonds: Vec<Bond>,
    validator: Bytes,
) -> Vec<BlockMessage> {
    let genesis = create_genesis_block(
        block_store,
        block_dag_storage,
        None,
        Some(bonds.clone()),
        None,
        None,
        None,
        None,
        None,
        None,
    );
    let mut chain = vec![genesis.clone()];
    for i in 1..length {
        let parent = chain.last().unwrap().clone();
        let block = create_block(
            block_store,
            block_dag_storage,
            vec![parent.block_hash.clone()],
            &genesis,
            Some(validator.clone()),
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(i as i32),
            None,
            None,
        );
        chain.push(block);
    }
    chain
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_pass_when_parent_within_horizon() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        // Chain of 5 blocks. Tip at chain[4] (block_number=4).
        let chain = build_linear_chain(
            &mut block_store,
            &mut block_dag_storage,
            5,
            bonds.clone(),
            v0.clone(),
        );
        let genesis = chain[0].clone();
        let tip = chain[4].clone();

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Test block parents the tip directly (depth 0). max_parent_depth=2, buffer=0.
        let test_block = build_block(
            vec![tip.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(5),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(
            &test_block,
            &genesis,
            &mut casper_snapshot,
            -1,   // max_number_of_parents (unlimited)
            2,    // max_parent_depth
            true, // disable_validator_progress_check (isolate depth check)
        );
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_pass_at_parent_spread_boundary() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        // Chain of 6 blocks, block_numbers 0..5.
        let chain = build_linear_chain(
            &mut block_store,
            &mut block_dag_storage,
            6,
            bonds.clone(),
            v0.clone(),
        );
        let genesis = chain[0].clone();

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Parents spread exactly max_parent_depth apart: block 5 and block 1.
        let test_block = build_block(
            vec![chain[5].block_hash.clone(), chain[1].block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(6),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        // The rule measures the SPREAD of the block's own parents, not the
        // block's age against this node's tip: 5 - 1 = 4 <= max_parent_depth.
        let result = Validate::parents(
            &test_block,
            &genesis,
            &mut casper_snapshot,
            -1,
            4,
            true, // disable_validator_progress_check (isolate depth check)
        );
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_reject_parent_spread_beyond_the_bound() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        // Chain of 7 blocks, block_numbers 0..6.
        let chain = build_linear_chain(
            &mut block_store,
            &mut block_dag_storage,
            7,
            bonds.clone(),
            v0.clone(),
        );
        let genesis = chain[0].clone();

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Parents 6 and 1: a spread of 5, one past the bound. The low parent is
        // not genesis, so the genesis exemption cannot mask the rejection.
        let test_block = build_block(
            vec![chain[6].block_hash.clone(), chain[1].block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(7),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(
            &test_block,
            &genesis,
            &mut casper_snapshot,
            -1,
            4,
            true, // disable_validator_progress_check (isolate depth check)
        );
        assert_eq!(
            result,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents)),
            "parents 6 and 1 spread 5 apart, past max_parent_depth = 4",
        );
    })
    .await
}

/// THE anchor regression. The depth rule must key on the block's own parent
/// frontier, never on the validating node's tip. Anchored on the tip, a node
/// that has run ahead — catching up, or joined by LFS and replaying history —
/// computes a larger depth than the proposer did and rejects a block that was
/// perfectly legal when it was produced, while a node at the proposer's height
/// accepts the same block. That is a validity verdict that differs per node.
///
/// Here the block has a single parent, so its parent spread is 0 and it is
/// legal at any bound; the node's tip is far above it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_ignores_how_far_ahead_this_node_is() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        // Chain of 10 blocks: this node's tip is far above the block under test.
        let chain = build_linear_chain(
            &mut block_store,
            &mut block_dag_storage,
            10,
            bonds.clone(),
            v0.clone(),
        );
        let genesis = chain[0].clone();

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let test_block = build_block(
            vec![chain[2].block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(3),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(
            &test_block,
            &genesis,
            &mut casper_snapshot,
            -1,
            4,
            true, // disable_validator_progress_check (isolate depth check)
        );
        assert_eq!(
            result,
            Either::Right(ValidBlock::Valid),
            "the block's single parent is its own frontier, so its parent spread \
             is 0 and it is legal at any bound. Anchored on this node's tip it \
             would read as depth 7 and be rejected — a verdict that depends on \
             how far ahead the validator happens to be",
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_exempt_genesis_from_depth_check() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        // Chain of 12 blocks. Tip at chain[11] (block_number=11). Genesis depth=11.
        let chain = build_linear_chain(
            &mut block_store,
            &mut block_dag_storage,
            12,
            bonds.clone(),
            v0.clone(),
        );
        let genesis = chain[0].clone();

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Test block parents genesis directly. depth=11, max_parent_depth=4, buffer=0 →
        // would normally be REJECTED (11 > 4) — but genesis (block_number=0) is exempt.
        let test_block = build_block(
            vec![genesis.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(12),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        let result = Validate::parents(
            &test_block,
            &genesis,
            &mut casper_snapshot,
            -1,
            4,
            true, // disable_validator_progress_check (isolate depth check)
        );
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_should_skip_depth_check_when_max_parent_depth_is_unlimited() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let bonds = vec![Bond {
            validator: v0.clone(),
            stake: 10.into(),
        }];

        // Chain of 7 blocks. Max block_number = 6, latest_block_number() returns 7.
        let chain = build_linear_chain(
            &mut block_store,
            &mut block_dag_storage,
            7,
            bonds.clone(),
            v0.clone(),
        );
        let genesis = chain[0].clone();
        let parent_at_depth_6 = chain[1].clone(); // depth=7-1=6

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let test_block = build_block(
            vec![parent_at_depth_6.block_hash.clone()],
            Some(v0.clone()),
            now,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            Some(7),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = mk_casper_snapshot(dag);

        // depth=5 but max_parent_depth=i32::MAX → check skipped, passes regardless
        let result = Validate::parents(
            &test_block,
            &genesis,
            &mut casper_snapshot,
            -1,
            i32::MAX,
            true, // disable_validator_progress_check (isolate depth check)
        );
        assert_eq!(result, Either::Right(ValidBlock::Valid));
    })
    .await
}

/// C12 (GuardBridge `honest_forkchoice_parents_validate` / `capped_parents_validate`):
/// `Validate::parents` is the receive-side mirror of the proposer's `filter_deep_parents`.
/// Depth is the SPREAD of the block's own parents: a pair spread within
/// `max_parent_depth` is ACCEPTED, one beyond it is `InvalidParents`, and raising the
/// bound to cover the spread accepts the same block — the rule keys on the configured
/// depth alone, with no separate buffer. The test block is sent by a FRESH validator
/// (no prior message), so it is `Valid` as soon as the depth check passes, isolating
/// the depth filter from the validator-progress check.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn parent_validation_enforces_max_parent_depth_horizon() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let v0 = generate_validator(Some("Validator0"));
        let v_fresh = generate_validator(Some("FreshValidator"));
        let bonds = vec![
            Bond { validator: v0.clone(), stake: 10.into() },
            Bond { validator: v_fresh.clone(), stake: 10.into() },
        ];

        let genesis = create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            Some(bonds.clone()),
            None,
            None,
            None,
            None,
            None,
            None,
        );

        // Linear chain genesis <- b1 <- b2 <- b3, all by v0 (consecutive block numbers),
        // so b3 is the highest tip. Depth is relative: b2 is at depth 1 from b3, b1 at depth 2.
        let b1 = create_block(
            &mut block_store, &mut block_dag_storage, vec![genesis.block_hash.clone()],
            &genesis, Some(v0.clone()), Some(bonds.clone()),
            None, None, None, None, None, Some(1), None,
            None,
        );
        let b2 = create_block(
            &mut block_store, &mut block_dag_storage, vec![b1.block_hash.clone()],
            &genesis, Some(v0.clone()), Some(bonds.clone()),
            None, None, None, None, None, Some(2), None,
            None,
        );
        let b3 = create_block(
            &mut block_store, &mut block_dag_storage, vec![b2.block_hash.clone()],
            &genesis, Some(v0.clone()), Some(bonds.clone()),
            None, None, None, None, None, Some(3), None,
            None,
        );

        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        // Depth is the SPREAD of a block's own parents. b_ok merges b3 and b2
        // (spread 1); b_deep merges b3 and b1 (spread 2). Both from the fresh
        // validator.
        let b_ok = build_block(
            vec![b3.block_hash.clone(), b2.block_hash.clone()], Some(v_fresh.clone()), now, Some(bonds.clone()),
            None, None, None, None, None, Some(4),
        );
        let b_deep = build_block(
            vec![b3.block_hash.clone(), b1.block_hash.clone()], Some(v_fresh.clone()), now, Some(bonds.clone()),
            None, None, None, None, None, Some(4),
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut snap = mk_casper_snapshot(dag);

        // Read the ACTUAL heights the storage assigned rather than assume the
        // numbering scheme; b1 is structurally deeper than b2, so the spreads
        // strictly order regardless of the absolute numbers.
        let b1_num = snap.dag.lookup_unsafe(&b1.block_hash).expect("b1 metadata").block_number;
        let b2_num = snap.dag.lookup_unsafe(&b2.block_hash).expect("b2 metadata").block_number;
        let b3_num = snap.dag.lookup_unsafe(&b3.block_hash).expect("b3 metadata").block_number;
        let spread_ok = b3_num - b2_num;
        let spread_deep = b3_num - b1_num;
        assert!(
            spread_deep > spread_ok && spread_ok >= 1,
            "b_deep must spread strictly further than b_ok (spreads deep={spread_deep}, ok={spread_ok})"
        );
        // Horizon = spread_ok: b_ok sits exactly at the bound (accept), b_deep is past it (reject).
        let horizon = spread_ok as i32;

        let ok = Validate::parents(&b_ok, &genesis, &mut snap, -1, horizon, false);
        assert_eq!(
            ok,
            Either::Right(ValidBlock::Valid),
            "parents spread exactly max_parent_depth apart must validate"
        );

        let deep = Validate::parents(&b_deep, &genesis, &mut snap, -1, horizon, false);
        assert_eq!(
            deep,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidParents)),
            "parents spread beyond max_parent_depth must be InvalidParents"
        );

        // Raising the bound to cover the wider spread accepts the same block —
        // the rule keys on the configured depth alone, with no separate buffer.
        let raised = Validate::parents(&b_deep, &genesis, &mut snap, -1, spread_deep as i32, false);
        assert_eq!(
            raised,
            Either::Right(ValidBlock::Valid),
            "a bound covering the spread must accept the same parents"
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn floor_packaging_checks_the_committed_floor_and_the_floor_committee() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let context = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .unwrap();
        let genesis = context.genesis_block.clone();

        block_store
            .put(genesis.block_hash.clone(), &genesis)
            .unwrap();
        block_dag_storage
            .insert(
                &genesis,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .unwrap();

        let mut kvm = mk_test_rnode_store_manager_from_genesis(&context);
        let m_store = crate::util::rholang::resources::mergeable_store_from_dyn(&mut *kvm)
            .await
            .unwrap();
        let runtime_manager = RuntimeManager::create_with_store(
            (*kvm).r_space_stores().await.unwrap(),
            m_store,
            Genesis::default_mergeable_tags_arc(),
            rholang::rust::interpreter::external_services::ExternalServices::noop(),
        );

        let mut casper_snapshot = mk_casper_snapshot(
            block_dag_storage
                .get_representation()
                .expect("dag representation"),
        );
        interpreter_util::validate_block_checkpoint(
            &genesis,
            &block_store,
            &mut casper_snapshot,
            &runtime_manager,
            None,
            None,
            None,
        )
        .await
        .unwrap();

        let floor_state = proto_util::post_state_hash(&genesis);
        let active = runtime_manager
            .get_active_validators(&floor_state)
            .await
            .unwrap();
        let floor_bonds: Vec<Bond> = runtime_manager
            .compute_bonds(&floor_state)
            .await
            .unwrap()
            .into_iter()
            .filter(|bond| active.contains(&bond.validator))
            .collect();
        let justifications: HashMap<_, _> = floor_bonds
            .iter()
            .map(|bond| (bond.validator.clone(), genesis.block_hash.clone()))
            .collect();

        let child = create_block(
            &mut block_store,
            &mut block_dag_storage,
            vec![genesis.block_hash.clone()],
            &genesis,
            None,
            Some(floor_bonds),
            Some(justifications),
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let snapshot = mk_casper_snapshot(
            block_dag_storage
                .get_representation()
                .expect("dag representation"),
        );

        let ctx = casper::rust::finality::floor_context::FloorContext::derive(
            &snapshot.dag,
            &block_store,
            &child.header.parents_hash_list,
            &child
                .justifications
                .iter()
                .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
                .collect(),
            casper::rust::safety::clique_oracle::FtThreshold::from_ppm(
                snapshot
                    .on_chain_state
                    .shard_conf
                    .fault_tolerance_threshold_ppm,
            ),
        )
        .await
        .expect("the child's floor derives");
        let mut child = child;
        child.body.state.floor = Some(ctx.committed());
        let packaging = |block: BlockMessage| {
            let (runtime_manager, ctx) = (&runtime_manager, &ctx);
            async move { Validate::floor_packaging(&block, runtime_manager, Some(ctx)).await }
        };

        assert_eq!(
            packaging(child.clone()).await,
            Either::Right(ValidBlock::Valid)
        );

        let mut wrong_frontier = child.clone();
        if let Some(floor) = wrong_frontier.body.state.floor.as_mut() {
            floor.frontier_number += 1;
        }
        let mut no_floor = child.clone();
        no_floor.body.state.floor = None;
        for block in [wrong_frontier, no_floor] {
            assert_eq!(
                packaging(block).await,
                Either::Left(BlockError::Invalid(InvalidBlock::InvalidFloor))
            );
        }

        let mut wrong_bonds = child.clone();
        wrong_bonds.body.state.bonds = Vec::new();
        assert_eq!(
            packaging(wrong_bonds).await,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidBondsCache))
        );
    })
    .await
}

/// T-RECOMPUTE (`interpreter_util::validate_block_checkpoint` :259/:269 → `block_status.rs:153`).
///
/// This is the enforcement seam that makes ALL merge-determinism consequential: the
/// validator RECOMPUTES the parents' post-state (`compute_parents_post_state`) and, before
/// trusting the block, checks the recomputed pre-state and rejected-deploy set against what
/// the block RECORDED. A block that lies about either is rejected. Without this gate a
/// dishonest proposer could record any post-state and the merge proofs would be inert.
///
/// Three phases against ONE genesis+runtime (the recompute is deterministic and the two
/// reject paths return before any replay, so no state carries across phases):
///   • baseline  — untampered genesis recomputes a MATCHING pre-state and replays ⇒ `Right(Some)`.
///   • pre-state — flip one byte of the recorded `pre_state_hash`; the recompute disagrees ⇒
///                 `Right(None)` (reject, NO replay — the :259 gate).
///   • rejected  — append a bogus `rejected_deploys` sig the recompute never produces; pre-state
///                 still matches so control reaches the :269 gate ⇒ `Left(InvalidRejectedDeploy)`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_recompute_rejects_pre_state_and_rejected_deploy_tampering() {
    with_storage(|block_store, mut block_dag_storage| async move {
        let context = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .unwrap();
        let genesis = context.genesis_block.clone();

        block_store
            .put(genesis.block_hash.clone(), &genesis)
            .unwrap();
        block_dag_storage
            .insert(
                &genesis,
                block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
            )
            .unwrap();

        let mut kvm = mk_test_rnode_store_manager_from_genesis(&context);
        let m_store = crate::util::rholang::resources::mergeable_store_from_dyn(&mut *kvm)
            .await
            .unwrap();
        let runtime_manager = RuntimeManager::create_with_store(
            (*kvm).r_space_stores().await.unwrap(),
            m_store,
            Genesis::default_mergeable_tags_arc(),
            rholang::rust::interpreter::external_services::ExternalServices::noop(),
        );

        // ── Phase 1 (baseline / GREEN): honest genesis recomputes + replays ──────────────
        let mut snap_ok = mk_casper_snapshot(
            block_dag_storage
                .get_representation()
                .expect("dag representation"),
        );
        let valid = interpreter_util::validate_block_checkpoint(
            &genesis,
            &block_store,
            &mut snap_ok,
            &runtime_manager,
            None,
            None,
            None,
        )
        .await
        .expect("checkpoint (baseline)");
        assert!(
            matches!(valid, Either::Right(Some(_))),
            "untampered genesis must recompute a matching pre-state and replay to Some(state), got {valid:?}"
        );

        // ── Phase 2 (pre-state tamper / RED): recorded pre-state ≠ recompute ⇒ reject, NO replay ──
        let mut bad_pre = proto_util::pre_state_hash(&genesis).to_vec();
        bad_pre[0] ^= 0xFF;
        let mut tampered_pre = genesis.clone();
        tampered_pre.body.state.pre_state_hash = Bytes::from(bad_pre);

        let mut snap_pre = mk_casper_snapshot(
            block_dag_storage
                .get_representation()
                .expect("dag representation"),
        );
        let rejected_pre = interpreter_util::validate_block_checkpoint(
            &tampered_pre,
            &block_store,
            &mut snap_pre,
            &runtime_manager,
            None,
            None,
            None,
        )
        .await
        .expect("checkpoint (pre-state tamper)");
        assert_eq!(
            rejected_pre,
            Either::Right(None),
            "a tampered pre-state hash must be rejected WITHOUT replay (the recompute-vs-recorded gate, :259)"
        );

        // ── Phase 3 (rejected-deploy tamper / RED): recorded rejected set ≠ recompute ⇒ InvalidRejectedDeploy ──
        let mut tampered_rej = genesis.clone();
        tampered_rej.body.rejected_deploys.push(RejectedDeploy {
            sig: Bytes::from(vec![0xABu8; 64]),
            duplicate: false,
            carrier: Bytes::new(),
        });

        let mut snap_rej = mk_casper_snapshot(
            block_dag_storage
                .get_representation()
                .expect("dag representation"),
        );
        let rejected_rej = interpreter_util::validate_block_checkpoint(
            &tampered_rej,
            &block_store,
            &mut snap_rej,
            &runtime_manager,
            None,
            None,
            None,
        )
        .await
        .expect("checkpoint (rejected-deploy tamper)");
        assert_eq!(
            rejected_rej,
            Either::Left(BlockError::Invalid(InvalidBlock::InvalidRejectedDeploy)),
            "a block claiming a rejected-deploy the validator's recompute does not produce must be InvalidRejectedDeploy (:269)"
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn justification_regressions_use_the_signed_predecessor_during_catch_up() {
    with_storage(|mut block_store, mut storage| async move {
        let sender = generate_validator(Some("Sender"));
        let peer = generate_validator(Some("Peer"));
        let genesis = create_genesis_block(
            &mut block_store,
            &mut storage,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let message = |author: &Bytes, seq, views: Vec<(&Bytes, &BlockMessage)>| {
            let mut block = build_block(
                views.iter().map(|(_, b)| b.block_hash.clone()).collect(),
                Some(author.clone()),
                seq as i64,
                None,
                Some(
                    views
                        .into_iter()
                        .map(|(v, b)| Justification {
                            validator: v.clone(),
                            latest_block_hash: b.block_hash.clone(),
                        })
                        .collect(),
                ),
                None,
                None,
                None,
                None,
                Some(seq),
            );
            block.block_hash = proto_util::hash_block(&block);
            block
        };
        let peer_old = message(&peer, 1, vec![(&peer, &genesis)]);
        let predecessor = message(&sender, 1, vec![(&sender, &genesis), (&peer, &peer_old)]);
        let candidate = message(&sender, 2, vec![
            (&sender, &predecessor),
            (&peer, &peer_old),
        ]);
        let regressive = message(&sender, 2, vec![(&sender, &predecessor), (&peer, &genesis)]);
        for block in [&peer_old, &predecessor] {
            storage.insert(block, InsertMode::Normal).unwrap();
        }
        let check = |block, storage: &IndexedBlockDagStorage| {
            let mut snapshot = mk_casper_snapshot(storage.get_representation().unwrap());
            assert_eq!(
                Validate::sequence_number(block, &mut snapshot),
                Either::Right(ValidBlock::Valid)
            );
            Validate::justification_regressions(block, &mut snapshot)
        };
        let regression = Either::Left(BlockError::Invalid(InvalidBlock::JustificationRegression));
        assert_eq!(
            check(&candidate, &storage),
            Either::Right(ValidBlock::Valid)
        );
        assert_eq!(check(&regressive, &storage), regression);

        let peer_later = message(&peer, 2, vec![(&peer, &peer_old), (&sender, &predecessor)]);
        let sender_later = message(&sender, 3, vec![
            (&sender, &candidate),
            (&peer, &peer_later),
        ]);
        // A node holds a sender's later block only with the chain below it,
        // the candidate included.
        for block in [&peer_later, &candidate, &sender_later] {
            storage.insert(block, InsertMode::Normal).unwrap();
        }
        assert_eq!(
            check(&candidate, &storage),
            Either::Right(ValidBlock::Valid)
        );
        assert_eq!(check(&regressive, &storage), regression);
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn justification_regressions_defer_when_predecessor_evidence_is_missing() {
    with_storage(|mut block_store, mut storage| async move {
        let sender = generate_validator(Some("Sender"));
        let peer = generate_validator(Some("Peer"));
        let genesis = create_genesis_block(
            &mut block_store,
            &mut storage,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let mut witness = genesis.clone();
        witness.sender = peer.clone();
        witness.seq_num = 1;
        witness.block_hash = proto_util::hash_block(&witness);
        let mut predecessor = genesis.clone();
        predecessor.sender = sender.clone();
        predecessor.seq_num = 1;
        predecessor.justifications = vec![Justification {
            validator: peer.clone(),
            latest_block_hash: witness.block_hash.clone(),
        }];
        predecessor.block_hash = proto_util::hash_block(&predecessor);
        let mut candidate = predecessor.clone();
        candidate.seq_num = 2;
        candidate.justifications = vec![
            Justification {
                validator: sender,
                latest_block_hash: predecessor.block_hash.clone(),
            },
            Justification {
                validator: peer,
                latest_block_hash: genesis.block_hash.clone(),
            },
        ];
        candidate.block_hash = proto_util::hash_block(&candidate);
        storage
            .insert(&predecessor, InsertMode::SettledHistory)
            .unwrap();
        let mut snapshot = mk_casper_snapshot(storage.get_representation().unwrap());
        assert!(matches!(
            Validate::justification_regressions(&candidate, &mut snapshot),
            Either::Left(BlockError::Undecidable(hash, _)) if hash == witness.block_hash
        ));
        storage
            .insert(&witness, InsertMode::SettledHistory)
            .unwrap();
        let mut snapshot = mk_casper_snapshot(storage.get_representation().unwrap());
        assert_eq!(
            Validate::justification_regressions(&candidate, &mut snapshot),
            Either::Left(BlockError::Invalid(InvalidBlock::JustificationRegression))
        );
    })
    .await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restored_node_judges_a_candidate_without_its_predecessors_own_witness() {
    with_storage(|mut block_store, mut storage| async move {
        let sender = generate_validator(Some("Sender"));
        let peer = generate_validator(Some("Peer"));
        let genesis = create_genesis_block(
            &mut block_store,
            &mut storage,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
            None,
        );
        let message = |author: &Bytes, seq, views: Vec<(&Bytes, &BlockMessage)>| {
            let mut block = build_block(
                views.iter().map(|(_, b)| b.block_hash.clone()).collect(),
                Some(author.clone()),
                seq as i64,
                None,
                Some(
                    views
                        .into_iter()
                        .map(|(v, b)| Justification {
                            validator: v.clone(),
                            latest_block_hash: b.block_hash.clone(),
                        })
                        .collect(),
                ),
                None,
                None,
                None,
                None,
                Some(seq),
            );
            block.block_hash = proto_util::hash_block(&block);
            block
        };
        let peer_old = message(&peer, 1, vec![(&peer, &genesis)]);
        let sender_old = message(&sender, 1, vec![(&sender, &genesis)]);
        let predecessor = message(&sender, 2, vec![(&sender, &sender_old), (&peer, &peer_old)]);
        let candidate = message(&sender, 3, vec![
            (&sender, &predecessor),
            (&peer, &peer_old),
        ]);
        let regressive = message(&sender, 3, vec![(&sender, &predecessor), (&peer, &genesis)]);
        for block in [&peer_old, &predecessor] {
            storage.insert(block, InsertMode::SettledHistory).unwrap();
        }
        assert!(!storage
            .get_representation()
            .unwrap()
            .contains(&sender_old.block_hash)
            .unwrap());
        let check = |block| {
            let mut snapshot = mk_casper_snapshot(storage.get_representation().unwrap());
            assert_eq!(
                Validate::sequence_number(block, &mut snapshot),
                Either::Right(ValidBlock::Valid)
            );
            Validate::justification_regressions(block, &mut snapshot)
        };
        assert_eq!(check(&candidate), Either::Right(ValidBlock::Valid));
        assert_eq!(
            check(&regressive),
            Either::Left(BlockError::Invalid(InvalidBlock::JustificationRegression))
        );
    })
    .await
}
