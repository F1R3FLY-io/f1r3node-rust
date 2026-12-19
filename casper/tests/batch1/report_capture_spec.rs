use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::casper::Casper;
use casper::rust::reporting_casper::{self, ReplayResult};
use casper::rust::util::rholang::interpreter_util;
use casper::rust::util::{construct_deploy, proto_util};
use models::rust::casper::protocol::casper_message::{BlockMessage, ProcessedDeploy};
use prost::bytes::Bytes;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::block_util::resign_block;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_test_rnode_store_manager_shared;

const TRANSFER_TERM: &str = r#"
    new
        rl(`rho:registry:lookup`), SystemVaultCh,
        deployerId(`rho:system:deployerId`),
        vaultAddressOps(`rho:vault:address`),
        vaultAddrCh, vaultCh, targetVaultCh, authKeyCh, ret
    in {
        rl!(`rho:vault:system`, *SystemVaultCh) |
        for (@(_, SystemVault) <- SystemVaultCh) {
            vaultAddressOps!("fromDeployerId", *deployerId, *vaultAddrCh) |
            for (@vaultAddr <- vaultAddrCh) {
                @SystemVault!("findOrCreate", vaultAddr, *vaultCh) |
                @SystemVault!("findOrCreate", "1111111111111111111111111111111111111111111111111111", *targetVaultCh) |
                @SystemVault!("deployerAuthKey", *deployerId, *authKeyCh) |
                for (@(true, vault) <- vaultCh & @(true, _) <- targetVaultCh & key <- authKeyCh) {
                    @vault!("transfer", "1111111111111111111111111111111111111111111111111111", 100, *key, *ret)
                }
            }
        }
    }
"#;

async fn capture_during_validation(node: &TestNode, block: &BlockMessage) -> ReplayResult {
    let invalid_blocks = proto_util::slash_evidence_senders(proto_util::slash_evidence(block));
    let (post_state, captured) = node
        .runtime_manager
        .replay_compute_state_capturing_report(
            &proto_util::pre_state_hash(block),
            block.body.deploys.clone(),
            block.body.system_deploys.clone(),
            &BlockData::from_block(block),
            Some(invalid_blocks),
            false,
        )
        .await
        .expect("validation replay with report capture failed");
    assert_eq!(post_state, proto_util::post_state_hash(block));
    captured.expect("validation replay produced no captured report")
}

async fn replay_for_report(
    node: &TestNode,
    genesis_scope: String,
    block: &BlockMessage,
) -> ReplayResult {
    let mut store_manager = mk_test_rnode_store_manager_shared(genesis_scope);
    let store = store_manager.r_space_stores().await.unwrap();
    let reporter = reporting_casper::rho_reporter(
        &store,
        node.runtime_manager.replay_lock(),
        ExternalServices::noop(),
    );
    reporter.trace(block, false).await.unwrap()
}

fn assert_same_encoded_report(replayed: &ReplayResult, captured: &ReplayResult) {
    let encoded = reporting_casper::encode_captured_report(captured);
    let decoded = <models::casper::BlockEventInfo as prost::Message>::decode(encoded.as_slice())
        .expect("captured report decodes");
    assert_eq!(
        decoded.post_state_hash.as_ref(),
        replayed.post_state_hash.as_slice()
    );
    let deploys = reporting_casper::deploy_reports_to_proto(&replayed.deploy_report_result);
    assert_eq!(deploys.len(), decoded.deploys.len());
    for (index, (left, right)) in deploys.iter().zip(decoded.deploys.iter()).enumerate() {
        assert_eq!(
            left.deploy_info, right.deploy_info,
            "encoded deploy {index}"
        );
        assert!(
            reporting_casper::same_single_reports(&left.report, &right.report),
            "encoded deploy {index} events"
        );
    }
    let system =
        reporting_casper::system_deploy_reports_to_proto(&replayed.system_deploy_report_result);
    assert_eq!(system.len(), decoded.system_deploys.len());
    for (index, (left, right)) in system.iter().zip(decoded.system_deploys.iter()).enumerate() {
        assert_eq!(
            left.system_deploy, right.system_deploy,
            "encoded system deploy {index}"
        );
        assert!(
            reporting_casper::same_single_reports(&left.report, &right.report),
            "encoded system deploy {index} events"
        );
    }
}

fn assert_same_report(replayed: &ReplayResult, captured: &ReplayResult) {
    assert_same_encoded_report(replayed, captured);
    assert_eq!(replayed.post_state_hash, captured.post_state_hash);
    assert_eq!(
        replayed.deploy_report_result.len(),
        captured.deploy_report_result.len()
    );
    for (index, (left, right)) in replayed
        .deploy_report_result
        .iter()
        .zip(captured.deploy_report_result.iter())
        .enumerate()
    {
        assert_eq!(
            left.processed_deploy, right.processed_deploy,
            "deploy {index}"
        );
        assert!(
            reporting_casper::same_report_events(&left.events, &right.events),
            "deploy {index} events"
        );
    }
    assert_eq!(
        replayed.system_deploy_report_result.len(),
        captured.system_deploy_report_result.len()
    );
    for (index, (left, right)) in replayed
        .system_deploy_report_result
        .iter()
        .zip(captured.system_deploy_report_result.iter())
        .enumerate()
    {
        assert_eq!(
            left.processed_system_deploy, right.processed_system_deploy,
            "system deploy {index}"
        );
        assert!(
            reporting_casper::same_report_events(&left.events, &right.events),
            "system deploy {index} events"
        );
    }
}

fn consumes_on(report: &[models::casper::SingleReport], channel: &str) -> usize {
    let needle = format!("GString(\"{}\")", channel);
    report
        .iter()
        .flat_map(|batch| batch.events.iter())
        .filter(|event| match &event.report {
            Some(models::casper::report_proto::Report::Consume(consume)) => {
                format!("{:?}", consume.channels).contains(&needle)
            }
            _ => false,
        })
        .count()
}

fn without_event(
    report: &[models::casper::SingleReport],
    keep: impl Fn(&models::casper::ReportProto) -> bool,
) -> Vec<models::casper::SingleReport> {
    let mut removed = false;
    report
        .iter()
        .map(|batch| models::casper::SingleReport {
            phase: batch.phase,
            events: batch
                .events
                .iter()
                .filter(|event| {
                    if !removed && !keep(event) {
                        removed = true;
                        false
                    } else {
                        true
                    }
                })
                .cloned()
                .collect(),
        })
        .collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn contract_installed_after_its_call_reports_a_repeated_consume() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    node.runtime_manager.replay_cache = None;
    let shard_id = genesis.genesis_block.shard_id.clone();
    let deploy = |term: &str, timestamp: i64| {
        construct_deploy::source_deploy(
            term.to_string(),
            timestamp,
            Some(5_000_000),
            Some(1u64.into()),
            Some(construct_deploy::DEFAULT_SEC.clone()),
            None,
            Some(shard_id.clone()),
        )
        .unwrap()
    };

    let mut reports = Vec::new();
    for (index, term) in [
        r#"@"rcap-call-first"!(1)"#,
        r#"contract @"rcap-call-first"(@value) = { Nil }"#,
        r#"contract @"rcap-install-first"(@value) = { Nil }"#,
        r#"@"rcap-install-first"!(1)"#,
    ]
    .into_iter()
    .enumerate()
    {
        let block = node
            .add_block_from_deploys(&[deploy(term, 20 + index as i64)])
            .await
            .unwrap();
        let replayed = replay_for_report(&node, genesis.rspace_scope_id.clone(), &block).await;
        let proto = reporting_casper::deploy_reports_to_proto(&replayed.deploy_report_result);
        assert_eq!(proto.len(), 1);
        reports.push(proto[0].report.clone());
    }

    let call_first: usize = reports[..2]
        .iter()
        .map(|report| consumes_on(report, "rcap-call-first"))
        .sum();
    let install_first: usize = reports[2..]
        .iter()
        .map(|report| consumes_on(report, "rcap-install-first"))
        .sum();
    assert_eq!(install_first, 1);
    assert_eq!(call_first, 2);
    assert_eq!(consumes_on(&reports[1], "rcap-call-first"), 2);

    let installed = &reports[1];
    let is_install = |event: &models::casper::ReportProto| match &event.report {
        Some(models::casper::report_proto::Report::Consume(consume)) => {
            format!("{:?}", consume.channels).contains("GString(\"rcap-call-first\")")
        }
        _ => false,
    };
    let one_install = without_event(installed, |event| !is_install(event));
    assert_eq!(consumes_on(&one_install, "rcap-call-first"), 1);
    assert!(!reporting_casper::same_single_reports(
        installed,
        &one_install
    ));
    assert!(reporting_casper::equivalent_single_reports(
        installed,
        &one_install
    ));

    let without_comm = without_event(installed, |event| {
        !matches!(
            event.report,
            Some(models::casper::report_proto::Report::Comm(_))
        )
    });
    assert!(!reporting_casper::equivalent_single_reports(
        installed,
        &without_comm
    ));

    let no_install = without_event(&one_install, |event| !is_install(event));
    assert_eq!(consumes_on(&no_install, "rcap-call-first"), 0);
    assert!(!reporting_casper::equivalent_single_reports(
        installed,
        &no_install
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn report_captured_during_validation_equals_report_replay() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    node.runtime_manager.replay_cache = None;
    let shard_id = genesis.genesis_block.shard_id.clone();

    let deploys: Vec<_> = (0..3)
        .map(|index| {
            construct_deploy::source_deploy(
                TRANSFER_TERM.to_string(),
                1 + index,
                Some(5_000_000),
                Some(1u64.into()),
                Some(construct_deploy::DEFAULT_SEC.clone()),
                None,
                Some(shard_id.clone()),
            )
            .unwrap()
        })
        .collect();
    let block = node.add_block_from_deploys(&deploys).await.unwrap();
    assert_eq!(block.body.deploys.len(), 3);

    let replayed = replay_for_report(&node, genesis.rspace_scope_id.clone(), &block).await;
    let replayed_again = replay_for_report(&node, genesis.rspace_scope_id.clone(), &block).await;
    assert_same_report(&replayed, &replayed_again);
    let captured = capture_during_validation(&node, &block).await;
    assert_same_report(&replayed, &captured);

    let next_deploy = construct_deploy::source_deploy(
        TRANSFER_TERM.to_string(),
        10,
        Some(5_000_000),
        Some(1u64.into()),
        Some(construct_deploy::DEFAULT_SEC.clone()),
        None,
        Some(shard_id.clone()),
    )
    .unwrap();
    let child_block = node.add_block_from_deploys(&[next_deploy]).await.unwrap();
    let replayed = replay_for_report(&node, genesis.rspace_scope_id.clone(), &child_block).await;
    let captured = capture_during_validation(&node, &child_block).await;
    assert_same_report(&replayed, &captured);
}

struct ReplayOutcome {
    post_state: Result<prost::bytes::Bytes, String>,
    mergeable: Option<String>,
    captured: bool,
}

async fn replay_outcome(
    node: &TestNode,
    block: &BlockMessage,
    deploys: Vec<ProcessedDeploy>,
    capture: bool,
) -> ReplayOutcome {
    let pre_state = proto_util::pre_state_hash(block);
    let invalid_blocks = proto_util::slash_evidence_senders(proto_util::slash_evidence(block));
    let block_data = BlockData::from_block(block);
    let runtime_manager = &node.runtime_manager;
    runtime_manager
        .delete_mergeable_channels(
            &proto_util::post_state_hash(block),
            block.sender.clone(),
            block.seq_num,
        )
        .unwrap();
    let (post_state, captured) = if capture {
        match runtime_manager
            .replay_compute_state_capturing_report(
                &pre_state,
                deploys,
                block.body.system_deploys.clone(),
                &block_data,
                Some(invalid_blocks),
                false,
            )
            .await
        {
            Ok((post_state, captured)) => (Ok(post_state), captured.is_some()),
            Err(error) => (Err(format!("{:?}", error)), false),
        }
    } else {
        let result = runtime_manager
            .replay_compute_state(
                &pre_state,
                deploys,
                block.body.system_deploys.clone(),
                &block_data,
                Some(invalid_blocks),
                false,
            )
            .await;
        (result.map_err(|error| format!("{:?}", error)), false)
    };
    let mergeable = post_state.as_ref().ok().map(|post_state| {
        format!(
            "{:?}",
            runtime_manager
                .load_mergeable_channels(post_state, block.sender.clone(), block.seq_num)
                .unwrap()
        )
    });
    ReplayOutcome {
        post_state,
        mergeable,
        captured,
    }
}

async fn validation_verdict(node: &TestNode, block: &BlockMessage) -> String {
    let mut snapshot = node.casper.get_snapshot().await.unwrap();
    let verdict = interpreter_util::validate_block_checkpoint(
        block,
        &node.block_store,
        &mut snapshot,
        &node.runtime_manager,
        None,
        None,
        None,
    )
    .await
    .unwrap();
    format!("{:?}", verdict)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validation_replay_gives_the_same_result_with_and_without_report_capture() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    node.runtime_manager.replay_cache = None;
    let shard_id = genesis.genesis_block.shard_id.clone();
    let deploy = |term: &str, timestamp: i64| {
        construct_deploy::source_deploy(
            term.to_string(),
            timestamp,
            Some(5_000_000),
            Some(1u64.into()),
            Some(construct_deploy::DEFAULT_SEC.clone()),
            None,
            Some(shard_id.clone()),
        )
        .unwrap()
    };

    let transfers = node
        .add_block_from_deploys(&[
            deploy(TRANSFER_TERM, 1),
            deploy(TRANSFER_TERM, 2),
            deploy(TRANSFER_TERM, 3),
        ])
        .await
        .unwrap();
    let failing = node
        .add_block_from_deploys(&[deploy("@0!(1 / 0)", 4), deploy(TRANSFER_TERM, 5)])
        .await
        .unwrap();
    assert!(failing.body.deploys.iter().any(|deploy| deploy.is_failed));

    for block in [&transfers, &failing] {
        let deploys = block.body.deploys.clone();
        let off = replay_outcome(&node, block, deploys.clone(), false).await;
        let on = replay_outcome(&node, block, deploys.clone(), true).await;
        assert_eq!(off.post_state, Ok(proto_util::post_state_hash(block)));
        assert_eq!(on.post_state, off.post_state);
        assert!(off.mergeable.is_some());
        assert_eq!(on.mergeable, off.mergeable);
        assert!(on.captured);

        let mut tampered = deploys;
        tampered[0].cost.cost += 1;
        let off = replay_outcome(&node, block, tampered.clone(), false).await;
        let on = replay_outcome(&node, block, tampered, true).await;
        assert!(
            off.post_state.is_err() || off.post_state != Ok(proto_util::post_state_hash(block))
        );
        assert_eq!(on.post_state, off.post_state);
        assert_eq!(on.mergeable, off.mergeable);
    }

    let mut forged = failing.clone();
    forged.body.state.post_state_hash = transfers.body.state.post_state_hash.clone();
    let valid_off = validation_verdict(&node, &failing).await;
    let forged_off = validation_verdict(&node, &forged).await;

    let buffer = reporting_casper::ReportCaptureBuffer::new(8, 1 << 30);
    node.runtime_manager.set_report_capture(buffer.clone());
    let valid_on = validation_verdict(&node, &failing).await;
    let forged_on = validation_verdict(&node, &forged).await;

    assert!(valid_off.starts_with("Right(Some("), "{valid_off}");
    assert_eq!(forged_off, "Right(None)");
    assert_eq!(valid_on, valid_off);
    assert_eq!(forged_on, forged_off);
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while buffer.take(&failing.block_hash).is_none() {
        assert!(
            std::time::Instant::now() < deadline,
            "the valid block left no captured report"
        );
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }
}

#[test]
fn capture_buffer_evicts_the_oldest_blocks_beyond_its_capacity() {
    let buffer = reporting_casper::ReportCaptureBuffer::new(3, 1 << 30);
    let hash = |index: u8| prost::bytes::Bytes::from(vec![index; 32]);
    for index in 0..5u8 {
        buffer.insert(hash(index), vec![index; 10]);
    }
    assert_eq!(buffer.len(), 3);
    assert_eq!(buffer.take(&hash(0)), None);
    assert_eq!(buffer.take(&hash(1)), None);
    assert_eq!(buffer.take(&hash(4)), Some(vec![4; 10]));
    assert_eq!(buffer.take(&hash(4)), None);
    assert_eq!(buffer.len(), 2);

    buffer.insert(hash(2), vec![7; 4]);
    assert_eq!(buffer.len(), 2);
    assert_eq!(buffer.take(&hash(2)), Some(vec![7; 4]));
    assert_eq!(buffer.take(&hash(3)), Some(vec![3; 10]));
    assert!(buffer.is_empty());
}

#[test]
fn capture_buffer_evicts_the_oldest_blocks_beyond_its_byte_limit() {
    let buffer = reporting_casper::ReportCaptureBuffer::new(8, 25);
    let hash = |index: u8| prost::bytes::Bytes::from(vec![index; 32]);
    for index in 0..3u8 {
        buffer.insert(hash(index), vec![index; 10]);
    }
    assert_eq!(buffer.len(), 2);
    assert_eq!(buffer.bytes(), 20);
    assert_eq!(buffer.take(&hash(0)), None);

    buffer.insert(hash(3), vec![3; 26]);
    assert_eq!(buffer.len(), 2);
    assert_eq!(buffer.bytes(), 20);
    assert_eq!(buffer.take(&hash(3)), None);
    assert_eq!(buffer.take(&hash(1)), Some(vec![1; 10]));
    assert_eq!(buffer.take(&hash(2)), Some(vec![2; 10]));
    assert_eq!(buffer.bytes(), 0);
}

#[test]
fn capture_buffer_evicts_by_the_latest_insertion_of_a_taken_block() {
    let buffer = reporting_casper::ReportCaptureBuffer::new(2, 1 << 30);
    let hash = |index: u8| prost::bytes::Bytes::from(vec![index; 32]);
    buffer.insert(hash(0), vec![0; 4]);
    assert_eq!(buffer.take(&hash(0)), Some(vec![0; 4]));
    buffer.insert(hash(1), vec![1; 4]);
    buffer.insert(hash(0), vec![5; 4]);
    buffer.insert(hash(2), vec![2; 4]);
    assert_eq!(buffer.take(&hash(1)), None);
    assert_eq!(buffer.take(&hash(0)), Some(vec![5; 4]));
    assert_eq!(buffer.take(&hash(2)), Some(vec![2; 4]));
}

#[test]
fn capture_buffer_refuses_an_encode_beyond_its_pending_limit() {
    let buffer = reporting_casper::ReportCaptureBuffer::new(8, 1 << 30);
    let permits: Vec<_> = (0..reporting_casper::ReportCaptureBuffer::MAX_PENDING_ENCODES)
        .map(|_| buffer.try_reserve_encode().expect("free encode slot"))
        .collect();
    assert!(buffer.try_reserve_encode().is_none());
    drop(permits);
    assert!(buffer.try_reserve_encode().is_some());
}

async fn captured_post_state(
    buffer: &reporting_casper::ReportCaptureBuffer,
    block: &BlockMessage,
) -> Option<Vec<u8>> {
    for _ in 0..100 {
        if let Some(encoded) = buffer.take(&block.block_hash) {
            let decoded =
                <models::casper::BlockEventInfo as prost::Message>::decode(encoded.as_slice())
                    .expect("captured report decodes");
            return Some(decoded.post_state_hash.to_vec());
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    None
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validation_keeps_a_captured_report_only_for_the_post_state_of_the_block() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network(genesis, 2, None, None, None, None)
        .await
        .unwrap();
    let buffer = reporting_casper::ReportCaptureBuffer::new(16, 1 << 30);
    nodes[1].runtime_manager.set_report_capture(buffer.clone());
    let key = nodes[0]
        .validator_id_opt
        .as_ref()
        .unwrap()
        .private_key
        .clone();
    let deploy = construct_deploy::source_deploy(
        TRANSFER_TERM.to_string(),
        1,
        Some(5_000_000),
        Some(1u64.into()),
        Some(construct_deploy::DEFAULT_SEC.clone()),
        None,
        Some(shard_id),
    )
    .unwrap();
    let block = nodes[0].create_block_unsafe(&[deploy]).await.unwrap();

    let mut forged = block.clone();
    forged.body.state.post_state_hash = Bytes::from(vec![7u8; 32]);
    let forged = resign_block(&forged, &key);
    let status = nodes[1].process_block(forged.clone()).await.unwrap();
    assert_eq!(
        status,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidTransaction))
    );
    assert_eq!(captured_post_state(&buffer, &forged).await, None);
    assert!(buffer.is_empty());

    let status = nodes[1].process_block(block.clone()).await.unwrap();
    assert_eq!(status, Either::Right(ValidBlock::Valid));
    assert_eq!(
        captured_post_state(&buffer, &block).await,
        Some(block.body.state.post_state_hash.to_vec())
    );
}
