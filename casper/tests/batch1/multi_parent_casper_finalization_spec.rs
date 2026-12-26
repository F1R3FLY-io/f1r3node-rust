// See casper/src/test/scala/coop/rchain/casper/batch1/MultiParentCasperFinalizationSpec.scala

use std::collections::HashMap;

use casper::rust::util::construct_deploy;
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::BlockMessage;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

// Round-robin block production still exercises finalization advancement under multi-parent
// merging in the Rust port: propagating blocks round-robin finalizes block1..block4 in order
// as later blocks accrue witnessing quorums. (Scala deleted this in PR #288; the Rust
// finalizer reproduces the expected advancement, so it is restored as real coverage — the
// sibling `..._advance_finalization_monotonically_in_round_robin` already runs.)
#[tokio::test]
async fn multi_parent_casper_should_increment_last_finalized_block_as_appropriate_in_round_robin() {
    fn assert_finalized_block(node: &TestNode, expected: &BlockMessage) {
        let last_finalized_block_hash = node
            .block_dag_storage
            .get_representation()
            .expect("dag representation")
            .last_finalized_block();

        assert_eq!(
            last_finalized_block_hash,
            expected.block_hash,
            "Last finalized block mismatch\nExpected: {}\nGot: {}",
            hex::encode(&expected.block_hash),
            hex::encode(&last_finalized_block_hash)
        );
    }

    // Bonds function: _.map(pk => pk -> 10L).toMap
    fn bonds_function(
        validators: Vec<PublicKey>,
    ) -> HashMap<PublicKey, shared::rust::token_amount::TokenAmount> {
        validators
            .into_iter()
            .map(|pk| (pk, 10u64))
            .map(|(key, stake)| (key, stake.into()))
            .collect()
    }

    let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(
        Some(bonds_function),
        None, // Use default validatorsNum = 4
    );

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();

    let deploy_datas: Vec<_> = (0..=7)
        .map(|i| {
            construct_deploy::basic_deploy_data(
                i,
                None,
                Some(genesis.genesis_block.shard_id.clone()),
            )
            .unwrap()
        })
        .collect();

    let _block1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[deploy_datas[0].clone()])
        .await
        .unwrap();

    let _block2 = TestNode::propagate_block_at_index(&mut nodes, 1, &[deploy_datas[1].clone()])
        .await
        .unwrap();

    let block3 = TestNode::propagate_block_at_index(&mut nodes, 2, &[deploy_datas[2].clone()])
        .await
        .unwrap();

    let block4 = TestNode::propagate_block_at_index(&mut nodes, 0, &[deploy_datas[3].clone()])
        .await
        .unwrap();

    // One clock: the LFB is the floor of the live view, whose per-parent
    // frontier witnesses one round EARLIER than the retired Finalizer's
    // agreement aggregation did. The two-sided disagreement walk moved the
    // pins one further block ahead: a round-robin chain's one-round-stale
    // windows visit the target's own below-target ancestry, which used to
    // veto the certification edge for a round and no longer does (ignorance
    // of settled ancestry is not disagreement). Verified by probing the
    // clocks over this exact staging at each change.
    let block5 = TestNode::propagate_block_at_index(&mut nodes, 1, &[deploy_datas[4].clone()])
        .await
        .unwrap();

    assert_finalized_block(&nodes[0], &block3);

    let block6 = TestNode::propagate_block_at_index(&mut nodes, 2, &[deploy_datas[5].clone()])
        .await
        .unwrap();

    assert_finalized_block(&nodes[0], &block4);

    let _block7 = TestNode::propagate_block_at_index(&mut nodes, 0, &[deploy_datas[6].clone()])
        .await
        .unwrap();

    assert_finalized_block(&nodes[0], &block5);

    let _block8 = TestNode::propagate_block_at_index(&mut nodes, 1, &[deploy_datas[7].clone()])
        .await
        .unwrap();

    assert_finalized_block(&nodes[0], &block6);
}

/// This test verifies that finalization advances monotonically (block number never
/// decreases) during round-robin block production with multi-parent merging, and
/// that all validators agree on the last finalized block at the end.
#[tokio::test]
async fn multi_parent_casper_should_advance_finalization_monotonically_in_round_robin() {
    fn bonds_function(
        validators: Vec<PublicKey>,
    ) -> HashMap<PublicKey, shared::rust::token_amount::TokenAmount> {
        validators
            .into_iter()
            .map(|pk| (pk, 10u64))
            .map(|(key, stake)| (key, stake.into()))
            .collect()
    }

    let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(
        Some(bonds_function),
        None, // Use default validatorsNum = 4
    );

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    // Heartbeat mode: under deploy-inclusion leadership only the leader packages
    // user deploys while unresolved user work is in the frontier; non-leaders
    // emit empty support blocks instead of erroring NoNewDeploys. The
    // assertions below concern LFB monotonicity, not deploy inclusion.
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let shard_id = genesis.genesis_block.shard_id.clone();

    let deploy_datas: Vec<_> = (0..=20)
        .map(|i| construct_deploy::basic_deploy_data(i, None, Some(shard_id.clone())).unwrap())
        .collect();

    // Round-robin block production across 3 validators with propagation.
    // With multi-parent merging, each block may have multiple parents
    // (one from each validator's latest message).
    let _block1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[deploy_datas[0].clone()])
        .await
        .unwrap();

    let _block2 = TestNode::propagate_block_at_index(&mut nodes, 1, &[deploy_datas[1].clone()])
        .await
        .unwrap();

    let _block3 = TestNode::propagate_block_at_index(&mut nodes, 2, &[deploy_datas[2].clone()])
        .await
        .unwrap();

    let _block4 = TestNode::propagate_block_at_index(&mut nodes, 0, &[deploy_datas[3].clone()])
        .await
        .unwrap();

    let _block5 = TestNode::propagate_block_at_index(&mut nodes, 1, &[deploy_datas[4].clone()])
        .await
        .unwrap();

    // After 5 blocks in round-robin with 3 validators (equal bonds),
    // finalization should have advanced past genesis.
    let lfb_after5 = nodes[0].casper.finalize().await.unwrap();

    let _block6 = TestNode::propagate_block_at_index(&mut nodes, 2, &[deploy_datas[5].clone()])
        .await
        .unwrap();

    let lfb_after6 = nodes[0].casper.finalize().await.unwrap();

    let _block7 = TestNode::propagate_block_at_index(&mut nodes, 0, &[deploy_datas[6].clone()])
        .await
        .unwrap();

    let lfb_after7 = nodes[0].casper.finalize().await.unwrap();

    let _block8 = TestNode::propagate_block_at_index(&mut nodes, 1, &[deploy_datas[7].clone()])
        .await
        .unwrap();

    let lfb_after8 = nodes[0].casper.finalize().await.unwrap();

    // Verify finalization advances monotonically (block number never decreases)
    assert!(
        lfb_after6.body.state.block_number >= lfb_after5.body.state.block_number,
        "LFB block number should not decrease: after6={} < after5={}",
        lfb_after6.body.state.block_number,
        lfb_after5.body.state.block_number
    );
    assert!(
        lfb_after7.body.state.block_number >= lfb_after6.body.state.block_number,
        "LFB block number should not decrease: after7={} < after6={}",
        lfb_after7.body.state.block_number,
        lfb_after6.body.state.block_number
    );
    assert!(
        lfb_after8.body.state.block_number >= lfb_after7.body.state.block_number,
        "LFB block number should not decrease: after8={} < after7={}",
        lfb_after8.body.state.block_number,
        lfb_after7.body.state.block_number
    );

    // Finalization progression can be delayed under high merge pressure.
    // Continue producing in round-robin and require eventual advancement
    // while preserving monotonic LFB movement.
    let mut latest_lfb = lfb_after8.clone();
    for step in 0..=12 {
        if latest_lfb.block_hash != genesis.genesis_block.block_hash {
            break;
        }
        let producer_idx = ((step + 2) % 3) as usize;
        let deploy_idx = 8 + step as usize;
        let _ = TestNode::propagate_block_at_index(&mut nodes, producer_idx, &[deploy_datas
            [deploy_idx]
            .clone()])
        .await
        .unwrap();
        let next_lfb = nodes[0].casper.finalize().await.unwrap();
        assert!(
            next_lfb.body.state.block_number >= latest_lfb.body.state.block_number,
            "LFB block number should not decrease during extended round-robin: next={} < prev={}",
            next_lfb.body.state.block_number,
            latest_lfb.body.state.block_number
        );
        latest_lfb = next_lfb;
    }

    assert!(
        latest_lfb.block_hash != genesis.genesis_block.block_hash,
        "LFB remained at genesis after extended round-robin production"
    );

    // Verify all validators agree on finalization
    let lfb_node1 = nodes[1].casper.finalize().await.unwrap();
    let lfb_node2 = nodes[2].casper.finalize().await.unwrap();
    assert_eq!(
        lfb_node1.block_hash, latest_lfb.block_hash,
        "Node1 LFB should match Node0 LFB"
    );
    assert_eq!(
        lfb_node2.block_hash, latest_lfb.block_hash,
        "Node2 LFB should match Node0 LFB"
    );
}

async fn unfinalized_standalone_chain() -> (TestNode, Vec<BlockMessage>) {
    use crate::helper::test_node::ShardOverrides;

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("genesis");
    let genesis_hash = genesis.genesis_block.block_hash.clone();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut node = TestNode::create_network_with_overrides(genesis, 1, ShardOverrides {
        finalization_rate: Some(0),
        ..Default::default()
    })
    .await
    .expect("standalone node")
    .remove(0);
    let mut chain = Vec::new();
    for seed in 0..4 {
        let deploy = construct_deploy::basic_deploy_data(seed, None, Some(shard_id.clone()))
            .expect("deploy");
        chain.push(
            node.add_block_from_deploys(&[deploy])
                .await
                .expect("block is added"),
        );
    }
    assert_eq!(
        node.block_dag_storage
            .get_representation()
            .expect("dag representation")
            .last_finalized_block(),
        genesis_hash,
        "no block is finalized before the finalizer runs"
    );
    (node, chain)
}

#[tokio::test]
async fn finalization_passes_a_block_below_the_effective_anchor_whose_body_is_not_held() {
    use std::sync::atomic::Ordering;

    use casper::rust::casper::Casper;

    let (node, chain) = unfinalized_standalone_chain().await;
    let below_anchor = &chain[0];
    node.casper
        .effective_anchor_handle()
        .store(chain[1].body.state.block_number, Ordering::Release);
    assert!(
        node.block_store
            .remove_if_matches(below_anchor)
            .expect("block store delete"),
        "the block below the anchor keeps its metadata but loses its body"
    );

    let lfb = node
        .casper
        .finalize()
        .await
        .expect("the finalizer settles history below the effective anchor without its bodies");
    assert!(
        lfb.body.state.block_number > below_anchor.body.state.block_number,
        "the LFB moves past the block below the anchor, got height {}",
        lfb.body.state.block_number
    );
    assert!(
        node.block_dag_storage
            .get_representation()
            .expect("dag representation")
            .is_finalized(&below_anchor.block_hash)
            .expect("finalized lookup"),
        "the block below the anchor is recorded as finalized"
    );
}

#[tokio::test]
async fn finalization_does_not_pass_a_block_above_the_effective_anchor_whose_body_is_not_held() {
    let (node, chain) = unfinalized_standalone_chain().await;
    let above_anchor = &chain[0];
    assert!(
        node.block_store
            .remove_if_matches(above_anchor)
            .expect("block store delete"),
        "the block above the anchor keeps its metadata but loses its body"
    );

    let lfb = node.casper.finalize().await.expect("finalizer cycle");
    assert!(
        lfb.body.state.block_number < above_anchor.body.state.block_number,
        "the LFB stays below a finalized block whose body is missing above the anchor, got height {}",
        lfb.body.state.block_number
    );
}

#[tokio::test]
async fn finalization_does_not_pass_a_directly_finalized_block_above_the_effective_anchor_whose_body_is_not_held(
) {
    let (node, chain) = unfinalized_standalone_chain().await;
    let candidate = chain.last().expect("chain tip");
    assert!(
        node.block_store
            .remove_if_matches(candidate)
            .expect("block store delete"),
        "the directly finalized block keeps its metadata but loses its body"
    );

    let lfb = node.casper.finalize().await.expect("finalizer cycle");
    assert!(
        lfb.body.state.block_number < candidate.body.state.block_number,
        "the LFB stays below a directly finalized block whose body is missing above the anchor, got height {}",
        lfb.body.state.block_number
    );
}

#[tokio::test]
async fn a_missing_body_above_the_effective_anchor_is_counted_as_its_own_refusal_kind() {
    use metrics_util::debugging::{DebugValue, DebuggingRecorder};

    let (node, chain) = unfinalized_standalone_chain().await;
    assert!(
        node.block_store
            .remove_if_matches(&chain[0])
            .expect("block store delete"),
        "the block above the anchor keeps its metadata but loses its body"
    );

    let recorder = DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    let _guard = metrics::set_default_local_recorder(&recorder);
    node.casper.finalize().await.expect("finalizer cycle");

    let mut refusals: HashMap<String, u64> = HashMap::new();
    for (key, (_, _, value)) in snapshotter.snapshot().into_hashmap() {
        if key.key().name() != casper::rust::metrics_constants::COMMIT_LFB_REFUSALS_METRIC {
            continue;
        }
        let kind = key
            .key()
            .labels()
            .find(|label| label.key() == "kind")
            .map(|label| label.value().to_owned())
            .expect("a refusal carries its kind");
        if let DebugValue::Counter(count) = value {
            *refusals.entry(kind).or_default() += count;
        }
    }
    assert!(
        refusals.get("body_not_held").copied().unwrap_or(0) >= 1,
        "the missing body is counted as body_not_held, got {refusals:?}"
    );
    assert_eq!(
        refusals.get("state_changed").copied().unwrap_or(0),
        0,
        "the missing body is not counted as a state change, got {refusals:?}"
    );
}
