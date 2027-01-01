use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::api::block_api::BlockAPI;
use casper::rust::api::deploy_finalization_status::DeployFinalizationState;
use casper::rust::casper::MultiParentCasper;
use casper::rust::util::construct_deploy;
use casper::rust::util::rspace_history_gc::prune_history_once;
use casper::rust::v6::receipt::OfferedStatus;
use casper::rust::v6::record::ExecutionRecord;
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::DeployData;

use crate::helper::test_node::{ShardOverrides, TestNode, V6TestConfig};
use crate::helper::v6_network::{
    broadcast, cited_records, engine, propose, propose_and_broadcast, tick_until_idle,
    wait_for_finality, wait_for_order, wake_until,
};
use crate::util::genesis_builder::GenesisContext;

async fn genesis() -> GenesisContext { crate::helper::v6_network::v6_genesis().await }

struct Deploys {
    shard_id: String,
    now: i64,
    offset: i64,
}

impl Deploys {
    fn new(genesis: &GenesisContext) -> Self {
        Deploys {
            shard_id: genesis.genesis_block.shard_id.clone(),
            now: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64,
            offset: 0,
        }
    }

    fn deploy(&mut self, source: &str, key: usize) -> Signed<DeployData> {
        let keys = [
            construct_deploy::DEFAULT_SEC.clone(),
            construct_deploy::DEFAULT_SEC2.clone(),
        ];
        self.offset += 1;
        construct_deploy::source_deploy(
            source.to_string(),
            self.now + self.offset,
            Some(500_000),
            None,
            Some(keys[key].clone()),
            None,
            Some(self.shard_id.clone()),
        )
        .unwrap()
    }
}

fn executed_roots(
    nodes: &[TestNode],
    blocks: &[BlockHash],
) -> Vec<HashMap<BlockHash, prost::bytes::Bytes>> {
    nodes
        .iter()
        .map(|n| {
            blocks
                .iter()
                .filter_map(|b| engine(n).executed(b).map(|r| (b.clone(), r)))
                .collect()
        })
        .collect()
}

fn assert_roots_agree(nodes: &[TestNode], blocks: &[BlockHash]) {
    let roots = executed_roots(nodes, blocks);
    for other in &roots[1..] {
        for (block, root) in other {
            if let Some(mine) = roots[0].get(block) {
                assert_eq!(mine, root, "validators disagree on an executed root");
            }
        }
    }
    for node in nodes {
        assert!(
            engine(node).evidence().is_empty(),
            "honest validators produced evidence"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path() {
    let genesis = genesis().await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_v6_network(genesis, 3).await.unwrap();

    let racing = vec![
        deploys.deploy(r#"@"race"!(1)"#, 0),
        deploys.deploy(r#"@"race"!(2)"#, 1),
        deploys.deploy(r#"for (@v <- @"race") { @"won"!(v) }"#, 0),
        deploys.deploy(r#"for (@v <- @"race") { @"second"!(v) }"#, 1),
    ];
    let mut blocks = Vec::new();
    let first = propose(&nodes[0], &racing).await;
    assert_eq!(first.body.deploys.len(), 4);
    assert!(first.body.deploys.iter().all(|d| d.deploy_log.is_empty()));
    assert!(first.body.rejected_deploys.is_empty());
    broadcast(&mut nodes, &first).await;
    blocks.push(first.block_hash.clone());

    for round in 1..24 {
        let proposer = round % nodes.len();
        let extra = if round % 4 == 0 {
            vec![deploys.deploy(&format!(r#"@"tick"!({})"#, round), round % 2)]
        } else {
            vec![]
        };
        let block = propose_and_broadcast(&mut nodes, proposer, &extra).await;
        blocks.push(block.block_hash.clone());
    }

    assert!(
        wait_canonical(&nodes, 4).await,
        "the executors did not fix canonical records"
    );
    assert!(
        engine(&nodes[0]).executed(&first.block_hash).is_some(),
        "the racing block has no canonical root"
    );
    assert_roots_agree(&nodes, &blocks);

    let cited = blocks.iter().any(|hash| {
        cited_records(&nodes[0], hash)
            .iter()
            .any(|record| record.target() == &first.block_hash)
    });
    assert!(cited, "no block carried a record of the racing block");
}

async fn wait_canonical(nodes: &[TestNode], target: usize) -> bool {
    wait_until(nodes, |node| engine(node).canonical_len() >= target).await
}

async fn wait_until<F: Fn(&TestNode) -> bool>(nodes: &[TestNode], done: F) -> bool {
    wake_until(nodes, 600, done).await
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn driven_engines_advance_only_when_the_test_ticks_them() {
    let genesis = genesis().await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_v6_network_driven(genesis, 3, None)
        .await
        .unwrap();

    let mut blocks = Vec::new();
    for round in 0..9 {
        let extra = vec![deploys.deploy(&format!(r#"@"driven"!({})"#, round), round % 2)];
        let block = propose_and_broadcast(&mut nodes, round % 3, &extra).await;
        blocks.push(block.block_hash.clone());
    }
    assert!(
        wait_for_order(&nodes, 600).await,
        "the shard did not order a block"
    );
    for node in &nodes {
        assert_eq!(
            node.block_dag_storage
                .get_representation()
                .unwrap()
                .last_finalized_block(),
            node.genesis.block_hash,
            "no block is state-final before it is executed and attested"
        );
        assert_eq!(
            engine(node).canonical_len(),
            1,
            "a driven engine ran on its own"
        );
        assert!(
            tick_until_idle(node, 1_000).await > 0,
            "the first tick did no work"
        );
        assert_eq!(
            engine(node).canonical_len(),
            1,
            "nothing is fixed before a citation"
        );
    }

    let mut round = 0;
    while !nodes
        .iter()
        .all(|node| engine(node).executed(&blocks[0]).is_some())
    {
        assert!(round < 60, "the driven engines never fixed the first block");
        let block = propose_and_broadcast(&mut nodes, round % 3, &[]).await;
        blocks.push(block.block_hash.clone());
        for node in &nodes {
            tick_until_idle(node, 1_000).await;
        }
        round += 1;
    }
    assert_roots_agree(&nodes, &blocks);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_executed_offer_reports_its_receipt_on_every_validator() {
    let genesis = genesis().await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_v6_network(genesis, 3).await.unwrap();
    let offer = deploys.deploy(r#"new x in { x!(1) | for (_ <- x) { Nil } }"#, 0);
    let id = offer.sig.to_vec();

    let status = |node: &TestNode| {
        let engine_cell = node.engine_cell.clone();
        let id = id.clone();
        async move {
            BlockAPI::offered_status(&engine_cell, &id)
                .await
                .expect("an offered status")
        }
    };
    assert_eq!(status(&nodes[0]).await, OfferedStatus::Unknown);

    let block = propose_and_broadcast(&mut nodes, 0, &[offer]).await;
    assert!(matches!(
        status(&nodes[1]).await,
        OfferedStatus::Ordered { .. } | OfferedStatus::Executed(_)
    ));

    let retained = |node: &TestNode| engine(node).record(&block.block_hash).is_some();
    let mut round = 0;
    while !wake_until(&nodes, 5, retained).await {
        assert!(
            round < 120,
            "the offer's block was never fixed with a record"
        );
        round += 1;
        propose_and_broadcast(&mut nodes, round % 3, &[]).await;
    }

    for node in &nodes {
        let record = engine(node)
            .record(&block.block_hash)
            .expect("the record is retained");
        let entry = &record.entries()[0].executed;
        let OfferedStatus::Executed(receipt) = status(node).await else {
            panic!("expected a receipt");
        };
        assert_eq!(receipt.block_hash, block.block_hash);
        assert_eq!(receipt.outcome, entry.outcome);
        assert_eq!(receipt.comm_phlo, entry.comm_phlo);
        assert_eq!(receipt.compute_phlo, entry.compute_phlo);
        assert_eq!(receipt.event_count, entry.user_log.len());
        assert_eq!(receipt.comm_phlo, 1, "the offer fires one COMM");
        assert!(receipt.compute_phlo > 0);
    }
}

#[tokio::test]
async fn offers_are_refused_once_the_pool_is_full() {
    use casper::rust::casper::{Casper, DeployError, DEPLOY_POOL_BLOCKS_OF_BACKLOG_DEFAULT};
    use rspace_plus_plus::rspace::history::Either;

    let genesis = genesis().await;
    let mut deploys = Deploys::new(&genesis);
    let node = TestNode::create_v6_network_with_block_deploys(genesis, 1, 1)
        .await
        .unwrap()
        .remove(0);
    for index in 0..DEPLOY_POOL_BLOCKS_OF_BACKLOG_DEFAULT {
        let offer = deploys.deploy(&format!(r#"@"pool"!({})"#, index), index % 2);
        assert!(matches!(
            node.casper.deploy(offer, None).unwrap(),
            Either::Right(_)
        ));
    }
    let overflow = deploys.deploy(r#"@"pool"!(-1)"#, 0);
    match node.casper.deploy(overflow, None).unwrap() {
        Either::Left(DeployError::PoolFull { pending, cap }) => {
            assert_eq!(cap, DEPLOY_POOL_BLOCKS_OF_BACKLOG_DEFAULT);
            assert_eq!(pending, cap);
        }
        other => panic!("expected the pool to be full, got {:?}", other),
    }
}

#[tokio::test]
async fn a_deploy_above_the_block_demand_cap_is_refused_at_admission() {
    use casper::rust::casper::{Casper, DeployError, MultiParentCasper};
    use casper::rust::v6::resource_policy::DEFAULT_DEMAND_CAP;
    use rspace_plus_plus::rspace::history::Either;

    let genesis = genesis().await;
    let deploys = Deploys::new(&genesis);
    let node = TestNode::create_v6_network_with_block_deploys(genesis, 1, 1)
        .await
        .unwrap()
        .remove(0);
    assert_eq!(
        node.casper.casper_shard_conf().max_phlo_limit,
        DEFAULT_DEMAND_CAP
    );

    let offer = |offset: i64, phlo_limit: i64| {
        construct_deploy::source_deploy(
            "Nil".to_string(),
            deploys.now + offset,
            Some(phlo_limit),
            None,
            None,
            None,
            Some(deploys.shard_id.clone()),
        )
        .unwrap()
    };
    match node
        .casper
        .deploy(offer(1, DEFAULT_DEMAND_CAP + 1), None)
        .unwrap()
    {
        Either::Left(DeployError::PhloLimitAboveCap {
            phlo_limit,
            max_phlo_limit,
        }) => {
            assert_eq!(phlo_limit, DEFAULT_DEMAND_CAP + 1);
            assert_eq!(max_phlo_limit, DEFAULT_DEMAND_CAP);
        }
        other => panic!(
            "expected the demand cap to refuse the offer, got {:?}",
            other
        ),
    }
    assert!(matches!(
        node.casper
            .deploy(offer(2, DEFAULT_DEMAND_CAP), None)
            .unwrap(),
        Either::Right(_)
    ));
}

#[tokio::test]
async fn a_deploy_that_cannot_pay_for_parsing_its_term_is_refused_at_admission() {
    use casper::rust::casper::{Casper, DeployError};
    use casper::rust::v6::resource_policy::DEFAULT_DEMAND_CAP;
    use rspace_plus_plus::rspace::history::Either;

    let genesis = genesis().await;
    let deploys = Deploys::new(&genesis);
    let node = TestNode::create_v6_network_with_block_deploys(genesis, 1, 1)
        .await
        .unwrap()
        .remove(0);

    let offer = |offset: i64, term: String, phlo_limit: i64| {
        construct_deploy::source_deploy(
            term,
            deploys.now + offset,
            Some(phlo_limit),
            None,
            None,
            None,
            Some(deploys.shard_id.clone()),
        )
        .unwrap()
    };
    let padded = |len: usize| {
        let term = format!("Nil // {}", "x".repeat(len - 7));
        assert_eq!(term.len(), len);
        term
    };
    let refusal = |result: Either<DeployError, _>| match result {
        Either::Left(DeployError::ParsingError(reason)) => reason,
        other => panic!("expected a parsing-cost refusal, got {:?}", other),
    };

    let reason = refusal(
        node.casper
            .deploy(offer(1, padded(2_000), 1_999), None)
            .unwrap(),
    );
    assert!(
        reason.starts_with("phlo_limit_below_parsing_cost:"),
        "{reason}"
    );

    let over_cap = DEFAULT_DEMAND_CAP as usize + 1;
    let reason = refusal(
        node.casper
            .deploy(offer(2, padded(over_cap), DEFAULT_DEMAND_CAP), None)
            .unwrap(),
    );
    assert!(reason.contains("split it"), "{reason}");

    let at_cap = padded(DEFAULT_DEMAND_CAP as usize);
    let reason = refusal(
        node.casper
            .deploy(offer(4, at_cap.clone(), DEFAULT_DEMAND_CAP - 1), None)
            .unwrap(),
    );
    assert!(reason.contains("leaves no phlo for execution"), "{reason}");
    assert!(matches!(
        node.casper
            .deploy(offer(5, at_cap, DEFAULT_DEMAND_CAP), None)
            .unwrap(),
        Either::Right(_)
    ));

    assert!(matches!(
        node.casper
            .deploy(offer(3, padded(2_000), 100_000), None)
            .unwrap(),
        Either::Right(_)
    ));
}

#[tokio::test]
async fn a_known_deploy_that_cannot_pay_for_parsing_keeps_its_duplicate_and_eviction_answers() {
    use block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction;
    use casper::rust::casper::{Casper, DeployError, MultiParentCasper};
    use rspace_plus_plus::rspace::history::Either;

    let genesis = genesis().await;
    let deploys = Deploys::new(&genesis);
    let node = TestNode::create_v6_network_with_block_deploys(genesis, 1, 1)
        .await
        .unwrap()
        .remove(0);
    let term = "Nil // accepted before the parsing-cost check".to_string();
    let phlo_limit = term.len() as i64 - 1;
    let known = construct_deploy::source_deploy(
        term,
        deploys.now + 1,
        Some(phlo_limit),
        None,
        None,
        None,
        Some(deploys.shard_id.clone()),
    )
    .unwrap();

    assert!(matches!(
        node.casper.deploy(known.clone(), None).unwrap(),
        Either::Left(DeployError::ParsingError(_))
    ));
    node.deploy_storage.add(vec![known.clone()]).unwrap();
    assert!(matches!(
        node.casper.deploy(known.clone(), None).unwrap(),
        Either::Left(DeployError::DuplicateDeploy(id)) if id == known.sig.to_vec()
    ));
    assert_eq!(
        node.casper.evict_pending_deploy(&known.sig, None).unwrap(),
        MempoolEviction::Removed
    );
    assert!(matches!(
        node.casper.deploy(known, None).unwrap(),
        Either::Left(DeployError::Evicted)
    ));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_lfb_follows_the_attested_canonical_roots_below_the_order_floor() {
    let genesis = crate::helper::v6_network::v6_genesis_with(Some(3)).await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_v6_network(genesis, 3).await.unwrap();
    let mut finalized = false;
    for round in 0..60 {
        let extra = vec![deploys.deploy(&format!(r#"@"p5"!({})"#, round), round % 2)];
        propose_and_broadcast(&mut nodes, round % 3, &extra).await;
        if wait_for_finality(&nodes, 20).await {
            finalized = true;
            break;
        }
    }
    assert!(finalized, "no block became state-final");
    for node in &nodes {
        let dag = node.block_dag_storage.get_representation().unwrap();
        let lfb = dag.last_finalized_block();
        let order = node.block_dag_storage.order_floor().unwrap();
        assert!(
            dag.block_number(&lfb).unwrap().unwrap() <= dag.block_number(&order).unwrap().unwrap()
        );
        assert!(dag.is_in_main_chain(&lfb, &order).unwrap());
        assert!(
            engine(node).executed(&lfb).is_some(),
            "the LFB has a canonical root"
        );
        node.block_dag_storage.check_floor_order().unwrap();
    }
}

#[tokio::test]
async fn an_unreadable_ancestor_refuses_the_state_floor_and_the_order_still_advances() {
    use metrics_util::debugging::{DebugValue, DebuggingRecorder};

    use crate::helper::test_node::{ShardOverrides, V6TestConfig};

    let genesis = crate::helper::v6_network::v6_genesis_with(Some(3)).await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_network_with_overrides(genesis, 3, ShardOverrides {
        v6: Some(V6TestConfig::default()),
        finalization_rate: Some(0),
        ..Default::default()
    })
    .await
    .unwrap();
    let height = |node: &TestNode, hash: &BlockHash| {
        node.block_dag_storage
            .get_representation()
            .unwrap()
            .block_number(hash)
            .unwrap()
            .expect("a block in the DAG")
    };

    let mut state = None;
    for round in 0..60 {
        let extra = vec![deploys.deploy(&format!(r#"@"held"!({})"#, round), round % 2)];
        propose_and_broadcast(&mut nodes, round % 3, &extra).await;
        for node in &nodes[1..] {
            node.casper.finalize().await.expect("finalizer cycle");
        }
        wake_until(&nodes, 5, |_| false).await;
        let order = nodes[0].block_dag_storage.order_floor().unwrap();
        let peer_order = nodes[1].block_dag_storage.order_floor().unwrap();
        let lfb = nodes[0]
            .block_dag_storage
            .get_representation()
            .unwrap()
            .last_finalized_block();
        if let Some(candidate) = engine(&nodes[0]).state_floor().await.unwrap() {
            if height(&nodes[0], &candidate) >= height(&nodes[0], &lfb) + 2
                && height(&nodes[1], &peer_order) > height(&nodes[0], &order)
            {
                state = Some(candidate);
                break;
            }
        }
        nodes[0].casper.finalize().await.expect("finalizer cycle");
    }
    let state = state.expect("node 0 never had a state floor candidate two blocks above its LFB");

    let node = &nodes[0];
    let dag = node.block_dag_storage.get_representation().unwrap();
    let lfb_before = dag.last_finalized_block();
    let order_before = node.block_dag_storage.order_floor().unwrap();
    let ancestor = dag.lookup_unsafe(&state).unwrap().parents[0].clone();
    assert!(
        !dag.is_finalized(&ancestor).unwrap(),
        "fixture: the candidate finalizes its main parent"
    );
    node.block_dag_storage
        .remove_block_metadata_row_for_tests(&ancestor)
        .expect("remove metadata row");

    let recorder = DebuggingRecorder::new();
    let snapshotter = recorder.snapshotter();
    {
        let _guard = metrics::set_default_local_recorder(&recorder);
        node.casper.finalize().await.expect("finalizer cycle");
    }

    let dag = node.block_dag_storage.get_representation().unwrap();
    assert_eq!(
        dag.last_finalized_block(),
        lfb_before,
        "the state floor stays put"
    );
    let order_after = node.block_dag_storage.order_floor().unwrap();
    assert!(
        height(node, &order_after) > height(node, &order_before),
        "the order floor advances past the held candidate"
    );
    let mut state_changed = 0;
    for (key, (_, _, value)) in snapshotter.snapshot().into_hashmap() {
        let refusal = key.key().name()
            == casper::rust::metrics_constants::COMMIT_LFB_REFUSALS_METRIC
            && key
                .key()
                .labels()
                .any(|label| label.key() == "kind" && label.value() == "state_changed");
        if let (true, DebugValue::Counter(count)) = (refusal, value) {
            state_changed += count;
        }
    }
    assert!(
        state_changed >= 1,
        "the refusal is counted as state_changed"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn protocol_7_exposes_attested_data_continuations_and_a_completed_verdict() {
    let genesis = crate::helper::v6_network::v6_genesis_with(Some(3)).await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_v6_network(genesis, 3).await.unwrap();
    let deploy = deploys.deploy(r#"@71!(42) | for (_ <- @72) { @73!(1) }"#, 0);
    let sig = deploy.sig.clone();
    propose_and_broadcast(&mut nodes, 0, &[deploy]).await;

    let mut attesting_block = None;
    for round in 1..=40 {
        let block = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            propose_and_broadcast(&mut nodes, round % 3, &[]),
        )
        .await
        .expect("the next block was proposed and accepted");
        let attestation = block
            .body
            .v6
            .as_ref()
            .unwrap()
            .attestation
            .as_ref()
            .unwrap();
        let data = engine(&nodes[0]).execution_fact(&sig, &attestation.block_hash);
        if data == casper::rust::finality::deploy_lifecycle::ExecutionFact::Completed {
            attesting_block = Some(block);
        }
        let status = BlockAPI::deploy_finalization_status(&nodes[0].engine_cell, &sig)
            .await
            .unwrap();
        if status.state == DeployFinalizationState::Finalized && attesting_block.is_some() {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }

    let node = &nodes[0];
    let block =
        attesting_block.expect("a block attests a canonical state with the completed deploy");
    assert!(block.body.deploys.iter().all(|d| d.deploy_log.is_empty()));
    let int = |n| models::rust::utils::new_gint_par(n, Vec::new(), false);
    let hash = hex::encode(&block.block_hash);
    for use_pre_state in [false, true] {
        let (data, _) =
            BlockAPI::get_data_at_par(&node.engine_cell, &int(71), hash.clone(), use_pre_state)
                .await
                .unwrap();
        assert_eq!(data, vec![int(42)]);
    }
    let (results, _) =
        BlockAPI::get_listening_name_continuation_response(&node.engine_cell, 64, &[int(72)], 64)
            .await
            .unwrap();
    let at_block = results
        .iter()
        .find(|result| {
            result
                .block
                .as_ref()
                .is_some_and(|info| info.block_hash == hash)
        })
        .expect("the query includes the attesting block");
    assert_eq!(at_block.post_block_continuations.len(), 1);
    let status = BlockAPI::deploy_finalization_status(&node.engine_cell, &sig)
        .await
        .unwrap();
    assert_eq!(status.state, DeployFinalizationState::Finalized);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn history_gc_keeps_the_state_the_protocol_7_executor_runs_on() {
    let genesis = genesis().await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_network_with_overrides(genesis, 3, ShardOverrides {
        v6: Some(V6TestConfig {
            start_engine: false,
            ..V6TestConfig::default()
        }),
        own_rspace: true,
        ..Default::default()
    })
    .await
    .unwrap();

    let mut blocks = Vec::new();
    for round in 0..3 {
        let extra = vec![deploys.deploy(&format!(r#"@"gc"!({})"#, round), round % 2)];
        let block = propose_and_broadcast(&mut nodes, round % 3, &extra).await;
        blocks.push(block.block_hash.clone());
    }
    let mut round = 0;
    while !nodes
        .iter()
        .all(|node| engine(node).executed(&blocks[0]).is_some())
    {
        assert!(round < 60, "the engines never executed the first block");
        let block = propose_and_broadcast(&mut nodes, round % 3, &[]).await;
        blocks.push(block.block_hash.clone());
        for node in &nodes {
            tick_until_idle(node, 1_000).await;
        }
        round += 1;
    }
    let executed_before: Vec<usize> = nodes
        .iter()
        .map(|node| engine(node).canonical_len())
        .collect();

    for node in &nodes {
        let dag = node.block_dag_storage.get_representation().unwrap();
        let runtime_manager = Arc::new(node.runtime_manager.clone());
        let mut conf = node.casper.casper_shard_conf().clone();
        conf.enable_history_pruning = true;
        conf.max_parent_depth = 0;
        conf.mergeable_channels_gc_depth_buffer = 0;
        for _ in 0..3 {
            prune_history_once(&dag, &node.block_store, &runtime_manager, &conf)
                .expect("a history GC pass");
        }
    }

    let mut round = 0;
    while nodes
        .iter()
        .zip(&executed_before)
        .any(|(node, before)| engine(node).canonical_len() < before + 2)
    {
        assert!(
            round < 60,
            "the engines stopped executing after the history GC passes"
        );
        let extra = vec![deploys.deploy(&format!(r#"@"after-gc"!({})"#, round), round % 2)];
        let block = propose_and_broadcast(&mut nodes, round % 3, &extra).await;
        blocks.push(block.block_hash.clone());
        for node in &nodes {
            tick_until_idle(node, 1_000).await;
        }
        round += 1;
    }
    assert_roots_agree(&nodes, &blocks);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn history_gc_stops_when_a_root_of_the_executor_suffix_cannot_be_read() {
    use casper::rust::v6::genesis_policy::read_genesis_policy;

    let genesis = genesis().await;
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_network_with_overrides(genesis, 3, ShardOverrides {
        v6: Some(V6TestConfig {
            start_engine: false,
            ..V6TestConfig::default()
        }),
        own_rspace: true,
        ..Default::default()
    })
    .await
    .unwrap();

    let mut blocks = Vec::new();
    let mut round = 0;
    while engine(&nodes[0]).canonical_len() < 6 {
        assert!(round < 60, "the engine never fixed enough blocks");
        let extra = vec![deploys.deploy(&format!(r#"@"lost"!({})"#, round), round % 2)];
        let block = propose_and_broadcast(&mut nodes, round % 3, &extra).await;
        blocks.push(block);
        for node in &nodes {
            tick_until_idle(node, 1_000).await;
        }
        round += 1;
    }

    let node = &nodes[0];
    let lfb = node.block_dag_storage.last_finalized_block().unwrap();
    let lfb_number = node
        .block_store
        .get(&lfb)
        .unwrap()
        .unwrap()
        .body
        .state
        .block_number;
    let db = node.block_dag_storage.v6_executor_state();
    let (lost, root, row) = blocks
        .iter()
        .rev()
        .filter(|block| block.body.state.block_number > lfb_number)
        .find_map(|block| {
            let root = engine(node).executed(&block.block_hash)?;
            let row = db.to_map().unwrap().into_iter().find(|(key, value)| {
                key.ends_with(&block.block_hash) && value.as_slice() == root.as_ref()
            })?;
            db.delete(vec![row.0.clone()]).unwrap();
            if engine(node).executed(&block.block_hash).is_some() {
                db.put(vec![row]).unwrap();
                return None;
            }
            Some((block.block_hash.clone(), root, row))
        })
        .expect("a fixed block between the LFB and the last canonical block");
    assert!(engine(node).executed(&lost).is_none());

    let dag = node.block_dag_storage.get_representation().unwrap();
    let runtime_manager = Arc::new(node.runtime_manager.clone());
    let mut conf = node.casper.casper_shard_conf().clone();
    conf.enable_history_pruning = true;
    conf.max_parent_depth = 0;
    conf.mergeable_channels_gc_depth_buffer = 0;
    for _ in 0..3 {
        let error = prune_history_once(&dag, &node.block_store, &runtime_manager, &conf)
            .expect_err("the pass stops when a live root is unknown");
        assert!(error.to_string().contains("live executor roots"), "{error}");
    }
    assert!(
        read_genesis_policy(&runtime_manager, &root).await.is_ok(),
        "the root of the lost row is still readable"
    );

    let truncated = (row.0.clone(), row.1[..row.1.len() - 1].to_vec());
    db.put(vec![truncated]).unwrap();
    assert_eq!(
        engine(node).executed(&lost).map(|root| root.len()),
        Some(31)
    );
    for _ in 0..3 {
        let error = prune_history_once(&dag, &node.block_store, &runtime_manager, &conf)
            .expect_err("the pass stops when a live root is malformed");
        assert!(error.to_string().contains("live executor roots"), "{error}");
    }
    assert!(
        read_genesis_policy(&runtime_manager, &root).await.is_ok(),
        "the root of the truncated row is still readable"
    );

    db.put(vec![row]).unwrap();
    for _ in 0..3 {
        prune_history_once(&dag, &node.block_store, &runtime_manager, &conf)
            .expect("a history GC pass");
    }
    assert!(read_genesis_policy(&runtime_manager, &root).await.is_ok());
}

#[tokio::test]
async fn a_protocol_7_node_restarts_after_history_gc_swept_its_stored_approved_state() {
    use casper::rust::casper::hash_set_casper;
    use casper::rust::estimator::Estimator;
    use casper::rust::heartbeat_signal::new_heartbeat_signal_ref;
    use casper::rust::v6::genesis_policy::read_genesis_policy;
    use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};
    use shared::rust::shared::f1r3fly_events::F1r3flyEvents;

    let custom = ShardResourcePolicy {
        demand_cap: 2_000_000,
        max_envelopes: 7,
        ..ShardResourcePolicy::default()
    };
    custom.check().unwrap();
    let mut parameters =
        crate::util::genesis_builder::GenesisBuilder::build_genesis_parameters_with_defaults(
            None,
            Some(3),
        );
    parameters.2.version = PROTOCOL_V7;
    let genesis = crate::util::genesis_builder::GenesisBuilder::new()
        .with_policy(custom)
        .build_genesis_in_own_scope(parameters)
        .await
        .expect("a protocol-7 genesis with a custom policy");
    let approved = genesis.genesis_block.clone();
    let mut deploys = Deploys::new(&genesis);
    let mut nodes = TestNode::create_network_with_overrides(genesis, 3, ShardOverrides {
        v6: Some(V6TestConfig {
            start_engine: false,
            ..V6TestConfig::default()
        }),
        own_rspace: true,
        ..Default::default()
    })
    .await
    .unwrap();

    let mut round = 0;
    while engine(&nodes[0]).canonical_len() < 4
        || nodes[0]
            .block_store
            .get(&nodes[0].block_dag_storage.last_finalized_block().unwrap())
            .unwrap()
            .unwrap()
            .body
            .state
            .post_state_hash
            == approved.body.state.post_state_hash
    {
        assert!(round < 60, "the finalized state never left genesis");
        let extra = vec![deploys.deploy(&format!(r#"@"restart"!({})"#, round), round % 2)];
        propose_and_broadcast(&mut nodes, round % 3, &extra).await;
        for node in &nodes {
            tick_until_idle(node, 1_000).await;
        }
        round += 1;
    }

    let node = &nodes[0];
    let approved_state = &approved.body.state.post_state_hash;
    let runtime_manager = Arc::new(node.runtime_manager.clone());
    let shard_conf = node.casper.casper_shard_conf().clone();
    let policy = read_genesis_policy(&runtime_manager, approved_state)
        .await
        .expect("the approved state answers before the GC runs");
    let dag = node.block_dag_storage.get_representation().unwrap();
    let mut gc_conf = shard_conf.clone();
    gc_conf.enable_history_pruning = true;
    gc_conf.max_parent_depth = 0;
    gc_conf.mergeable_channels_gc_depth_buffer = 0;
    for _ in 0..3 {
        prune_history_once(&dag, &node.block_store, &runtime_manager, &gc_conf)
            .expect("a history GC pass");
    }
    assert!(
        read_genesis_policy(&runtime_manager, approved_state)
            .await
            .is_err(),
        "the GC swept the approved state"
    );

    let mut restart_conf = shard_conf.clone();
    restart_conf.max_phlo_limit = 50_000_000;
    restart_conf.max_user_deploys_per_block = 500;
    let ingest = node.ingest.lock().await.handle();
    let restarted = hash_set_casper(
        ingest,
        F1r3flyEvents::new(),
        runtime_manager,
        Estimator::apply(),
        node.block_store.clone(),
        node.block_dag_storage.clone(),
        (*node.deploy_storage).clone(),
        node.rejected_deploy_buffer.clone(),
        None,
        None,
        restart_conf,
        approved,
        new_heartbeat_signal_ref(),
    )
    .await
    .expect("the node restarts from its stored approved block");
    assert_eq!(policy, Some(custom), "the genesis holds the custom policy");
    assert!(custom.demand_cap < ShardResourcePolicy::default().demand_cap);
    assert_eq!(
        restarted.casper_shard_conf().max_phlo_limit,
        custom.demand_cap
    );
    assert_eq!(
        restarted.casper_shard_conf().max_user_deploys_per_block,
        custom.max_envelopes as u32
    );
    let resumed = restarted.v6.expect("the protocol 7 executor runs");
    assert_eq!(resumed.canonical_len(), engine(node).canonical_len());
}

#[tokio::test]
async fn the_genesis_cache_keeps_a_custom_policy_apart_from_the_default_one() {
    use casper::rust::v6::genesis_policy::read_genesis_policy;
    use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};

    use crate::util::genesis_builder::GenesisBuilder;

    let custom = ShardResourcePolicy {
        demand_cap: 3_000_000,
        max_envelopes: 9,
        ..ShardResourcePolicy::default()
    };
    custom.check().unwrap();
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(2));
    parameters.2.version = PROTOCOL_V7;
    let default = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters.clone()))
        .await
        .expect("a protocol-7 genesis with the default policy");
    let customized = GenesisBuilder::new()
        .with_policy(custom)
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("a protocol-7 genesis with a custom policy");

    for (genesis, expected) in [
        (default, ShardResourcePolicy::default()),
        (customized, custom),
    ] {
        let state = genesis.genesis_block.body.state.post_state_hash.clone();
        let nodes = TestNode::create_network_with_overrides(genesis, 1, ShardOverrides {
            v6: Some(V6TestConfig {
                start_engine: false,
                ..V6TestConfig::default()
            }),
            ..Default::default()
        })
        .await
        .unwrap();
        assert_eq!(
            read_genesis_policy(&nodes[0].runtime_manager, &state)
                .await
                .expect("the genesis state answers"),
            Some(expected)
        );
    }
}
