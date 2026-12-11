use casper::rust::reporting_casper::{self, ReplayResult};
use casper::rust::util::{construct_deploy, proto_util};
use models::rust::casper::protocol::casper_message::BlockMessage;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::system_processes::BlockData;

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
