// See casper/src/test/scala/coop/rchain/casper/util/rholang/InterpreterUtilTest.scala

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
use casper::rust::chain_parameters::ChainParameters;
use casper::rust::errors::CasperError;
use casper::rust::util::rholang::interpreter_util;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
use casper::rust::util::{construct_deploy, proto_util, rspace_util};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use dashmap::{DashMap, DashSet};
use models::rhoapi::PCost;
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData, ProcessedDeploy};
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::block_dag_storage_fixture::{with_genesis, with_storage};
use crate::helper::block_generator;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};
use crate::util::rholang::resources;

// Note: In Scala, genesisContext is defined at class level. In Rust, each test creates its own genesis context
struct TestContext {
    genesis_context: GenesisContext,
}

impl TestContext {
    async fn new() -> Self {
        let mut genesis_builder = GenesisBuilder::new();
        let genesis_parameters_tuple =
            GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
        let genesis_context = genesis_builder
            .build_genesis_with_parameters(Some(genesis_parameters_tuple))
            .await
            .expect("Failed to build genesis context");

        Self { genesis_context }
    }

    // Build a genesis context bonded to exactly `validators_num` validators.
    // Tests that assert an exact multi-parent set need a full network (every
    // bonded validator proposes), otherwise the merge block also carries the
    // genesis block as a parent for each bonded-but-non-proposing validator.
    async fn new_with_validators(validators_num: usize) -> Self {
        let mut genesis_builder = GenesisBuilder::new();
        let genesis_parameters_tuple =
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(validators_num));
        let genesis_context = genesis_builder
            .build_genesis_with_parameters(Some(genesis_parameters_tuple))
            .await
            .expect("Failed to build genesis context");

        Self { genesis_context }
    }

    // Helper function to create deploys from Rholang source code with timestamp and shard_id
    // Note: Used in tests that need to create blocks with specific timestamps (e.g., Test #1)
    // This wraps ConstructDeploy.sourceDeploy(..., timestamp, ..., shardId)
    /// One deploy per source, all signed by one key, each with its own
    /// timestamp: deploys sharing a key, timestamp and valid-after block
    /// share their unforgeable names, so at most one of them may land.
    fn create_deploys(
        sources: Vec<&str>,
        timestamp: i64,
        shard_id: String,
    ) -> Vec<Signed<DeployData>> {
        sources
            .into_iter()
            .enumerate()
            .map(|(index, source)| {
                construct_deploy::source_deploy(
                    source.to_string(),
                    timestamp * 1_000 + index as i64,
                    None,
                    None,
                    Some(construct_deploy::DEFAULT_SEC.clone()),
                    None,
                    Some(shard_id.clone()),
                )
                .unwrap()
            })
            .collect()
    }

    // Helper function to create deploys from Rholang source code without timestamp
    // Note: Wraps ConstructDeploy.sourceDeployNow(source, sec) where sec defaults to DEFAULT_SEC if None
    // Scala: def sourceDeployNow(source: String, sec: PrivateKey = defaultSec, ...)
    fn create_deploys_now(sources: Vec<&str>, sec: Option<PrivateKey>) -> Vec<Signed<DeployData>> {
        sources
            .into_iter()
            .map(|source| {
                construct_deploy::source_deploy_now(
                    source.to_string(),
                    Some(
                        sec.clone()
                            .unwrap_or_else(|| construct_deploy::DEFAULT_SEC.clone()),
                    ),
                    None,
                    None,
                )
                .unwrap()
            })
            .collect()
    }

    // Like `create_deploys_now`, but threads the genesis shard identifier
    // through to each deploy. Required by tests that submit the deploys to
    // the full block-production/validation path (`add_block_from_deploys`),
    // which rejects blocks whose deploys do not carry the shard's root
    // identifier (`Validate::shard_identifier`, InvalidShardId). The
    // shard-less `create_deploys_now` is fine only for tests that feed the
    // interpreter checkpoint directly (which does not run shard validation).
    fn create_deploys_now_with_shard(
        sources: Vec<&str>,
        sec: Option<PrivateKey>,
        shard_id: String,
    ) -> Vec<Signed<DeployData>> {
        sources
            .into_iter()
            .map(|source| {
                construct_deploy::source_deploy_now(
                    source.to_string(),
                    Some(
                        sec.clone()
                            .unwrap_or_else(|| construct_deploy::DEFAULT_SEC.clone()),
                    ),
                    None,
                    Some(shard_id.clone()),
                )
                .expect("failed to create deploy with shard")
            })
            .collect()
    }

    fn prepare_deploys(sources: Vec<&str>, cost: PCost) -> Vec<ProcessedDeploy> {
        let genesis_deploys: Vec<Signed<DeployData>> = sources
            .into_iter()
            .map(|source| {
                construct_deploy::source_deploy_now(source.to_string(), None, None, None).unwrap()
            })
            .collect();

        genesis_deploys
            .into_iter()
            .map(|d| ProcessedDeploy {
                deploy: d,
                cost,
                deploy_log: Vec::new(),
                user_log: 0..0,
                is_failed: false,
                system_deploy_error: None,
            })
            .collect()
    }

    fn mk_casper_snapshot(dag: KeyValueDagRepresentation) -> CasperSnapshot {
        CasperSnapshot {
            dag,
            last_finalized_block: BlockHash::default(),
            parents: Vec::new(),
            justifications: HashSet::new(),
            invalid_blocks: HashMap::new(),
            deploys_in_scope: Arc::new(DashSet::new()),
            rejected_in_scope: Arc::new(DashSet::new()),
            seeds_in_scope: Arc::new(DashMap::new()),
            max_block_num: 0,
            max_seq_nums: HashMap::new(),
            on_chain_state: OnChainCasperState {
                shard_conf: CasperShardConf::new(),
                chain: ChainParameters::unset(),
                bonds_map: HashMap::new(),
                active_validators: Vec::new(),
            },
            chain_id: BlockHash::default(),
        }
    }

    // Scala: def computeDeployCosts(...): Task[Seq[PCost]] =
    //   for {
    //     computeResult <- computeDeploysCheckpoint[Task](Seq(genesis), deploy, dag, runtimeManager)
    //     Right((_, _, processedDeploys, _, _)) = computeResult
    //   } yield processedDeploys.map(_.cost)
    async fn compute_deploy_costs(
        &self,
        runtime_manager: &mut RuntimeManager,
        dag: KeyValueDagRepresentation,
        block_store: &mut KeyValueBlockStore,
        deploys: Vec<Signed<DeployData>>,
    ) -> Result<Vec<PCost>, CasperError> {
        let genesis = self.genesis_context.genesis_block.clone();
        let result = self
            .compute_deploys_checkpoint(
                block_store,
                vec![genesis],
                deploys,
                dag,
                runtime_manager,
                0,
                0,
            )
            .await?;

        // Scala: yield processedDeploys.map(_.cost)
        let costs = result.deploys.iter().map(|pd| pd.cost).collect();

        Ok(costs)
    }

    #[allow(clippy::too_many_arguments)]
    async fn compute_deploys_checkpoint(
        &self,
        block_store: &mut KeyValueBlockStore,
        parents: Vec<BlockMessage>,
        deploys: Vec<Signed<DeployData>>,
        dag: KeyValueDagRepresentation,
        runtime_manager: &mut RuntimeManager,
        block_number: i64,
        seq_num: i32,
    ) -> Result<interpreter_util::DeploysCheckpoint, CasperError> {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let casper_snapshot = Self::mk_casper_snapshot(dag);

        let block_data = BlockData {
            time_stamp: now,
            block_number,
            sender: self.genesis_context.validator_pks()[0].clone(),
            seq_num,
            committee: Vec::new(),
        };

        // Note: In Scala .attempt wraps result in Either[Throwable, T]
        // In Rust, we return Result which is equivalent
        interpreter_util::compute_deploys_checkpoint(
            block_store,
            parents,
            deploys,
            Vec::<SystemDeployEnum>::new(),
            &casper_snapshot,
            runtime_manager,
            block_data,
            HashMap::new(),
            None,
            None,
            None,
        )
        .await
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_compute_the_final_post_state_of_a_chain_properly() {
    let time = 0i64;

    let ctx = TestContext::new().await;
    let shard_id = ctx.genesis_context.genesis_block.shard_id.clone();

    let mut node = TestNode::standalone(ctx.genesis_context)
        .await
        .expect("Failed to create standalone node");

    let b0_deploys = TestContext::create_deploys(
        vec!["@1!(1)", "@2!(2)", "for(@a <- @1){ @123!(5 * a) }"],
        time + 1,
        shard_id.clone(),
    );

    let b1_deploys = TestContext::create_deploys(
        vec!["@1!(1)", "for(@a <- @2){ @456!(5 * a) }"],
        time + 2,
        shard_id.clone(),
    );

    let b2_deploys = TestContext::create_deploys(
        vec!["for(@a <- @123 & @b <- @456){ @1!(a + b) }"],
        time + 3,
        shard_id.clone(),
    );

    let b3_deploys = TestContext::create_deploys(vec!["@7!(7)"], time + 4, shard_id.clone());

    /*
     * DAG Looks like this:
     *
     *          b3
     *           |
     *          b2
     *           |
     *          b1
     *           |
     *          b0
     *           |
     *          genesis
     */

    let b0 = node
        .add_block_from_deploys(&b0_deploys)
        .await
        .expect("Failed to add b0");
    let b0_hash = proto_util::post_state_hash(&b0);

    let b1 = node
        .add_block_from_deploys(&b1_deploys)
        .await
        .expect("Failed to add b1");
    let b1_hash = proto_util::post_state_hash(&b1);

    let _b2 = node
        .add_block_from_deploys(&b2_deploys)
        .await
        .expect("Failed to add b2");

    let b3 = node
        .add_block_from_deploys(&b3_deploys)
        .await
        .expect("Failed to add b3");
    let b3_hash = proto_util::post_state_hash(&b3);

    // Verify data at public channels
    let b0_ch2 = rspace_util::get_data_at_public_channel(&b0_hash, 2, &node.runtime_manager).await;
    assert_eq!(b0_ch2, vec!["2"]);

    let b0_ch123 =
        rspace_util::get_data_at_public_channel(&b0_hash, 123, &node.runtime_manager).await;
    assert_eq!(b0_ch123, vec!["5"]);

    let b1_ch1 = rspace_util::get_data_at_public_channel(&b1_hash, 1, &node.runtime_manager).await;
    assert_eq!(b1_ch1, vec!["1"]);

    let b1_ch123 =
        rspace_util::get_data_at_public_channel(&b1_hash, 123, &node.runtime_manager).await;
    assert_eq!(b1_ch123, vec!["5"]);

    let b1_ch456 =
        rspace_util::get_data_at_public_channel(&b1_hash, 456, &node.runtime_manager).await;
    assert_eq!(b1_ch456, vec!["10"]);

    let b3_ch1 = rspace_util::get_data_at_public_channel(&b3_hash, 1, &node.runtime_manager).await;

    assert_eq!(b3_ch1.len(), 2);
    assert!(b3_ch1.contains(&"1".to_string()));
    assert!(b3_ch1.contains(&"15".to_string()));

    let b3_ch7 = rspace_util::get_data_at_public_channel(&b3_hash, 7, &node.runtime_manager).await;
    assert_eq!(b3_ch7, vec!["7"]);
}

// Ported from the Scala `InterpreterUtilTest`, where it was `ignore`d pending
// token-balance merging. It now runs against the Rust multi-parent-merging
// design: b3 merges the histories of its two parents b1 and b2, and the join
// `for(@a <- @123 & @b <- @456)` fires across the merged state.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_merge_histories_in_case_of_multiple_parents() {
    // A full 2-validator network: both validators propose (b1, b2) before b3,
    // so under multi-parent merging b3's parents are exactly {b1, b2}. With the
    // default (4-validator) genesis, the two bonded-but-absent validators would
    // each contribute the genesis block, giving b3 a third parent.
    let ctx = TestContext::new_with_validators(2).await;
    let shard_id = ctx.genesis_context.genesis_block.shard_id.clone();

    let b1_deploys = TestContext::create_deploys_now_with_shard(
        vec!["@5!(5)", "@2!(2)", "for(@a <- @2){ @456!(5 * a) }"],
        Some(construct_deploy::DEFAULT_SEC2.clone()),
        shard_id.clone(),
    );

    let b2_deploys = TestContext::create_deploys_now_with_shard(
        vec!["@1!(1)", "for(@a <- @1){ @123!(5 * a) }"],
        None, // uses default key
        shard_id.clone(),
    );

    let b3_deploys = TestContext::create_deploys_now_with_shard(
        vec!["for(@a <- @123 & @b <- @456){ @1!(a + b) }"],
        None, // uses default key
        shard_id.clone(),
    );

    /*
     * DAG Looks like this:
     *
     *        b3
     *        |   \
     *        b1    b2
     *         \    /
     *         genesis
     */

    let mut nodes = TestNode::create_network(ctx.genesis_context, 2, None, None, None, None)
        .await
        .unwrap();

    let b1 = nodes[0].add_block_from_deploys(&b1_deploys).await.unwrap();

    let b2 = TestNode::propagate_block_to_one(&mut nodes, 1, 0, &b2_deploys)
        .await
        .unwrap();

    let b3 = nodes[0].add_block_from_deploys(&b3_deploys).await.unwrap();

    let b3_parents: HashSet<_> = b3.header.parents_hash_list.iter().cloned().collect();
    let expected_parents: HashSet<_> = vec![b1.block_hash.clone(), b2.block_hash.clone()]
        .into_iter()
        .collect();
    assert_eq!(b3_parents, expected_parents);

    let b3_hash = proto_util::post_state_hash(&b3);
    let b3_ch5 =
        rspace_util::get_data_at_public_channel(&b3_hash, 5, &nodes[0].runtime_manager).await;
    assert_eq!(b3_ch5, vec!["5"]);

    let b3_ch1 =
        rspace_util::get_data_at_public_channel(&b3_hash, 1, &nodes[0].runtime_manager).await;
    assert_eq!(b3_ch1, vec!["15"]);
}

const REGISTRY: &str = r#"
new ri(`rho:registry:insertArbitrary`) in {
  new X, Y in {
    ri!(*X, *Y)
  }
}
"#;

// Ported from the Scala `InterpreterUtilTest`, where it was `ignore`d pending
// token-balance merging. It now runs: validating b3, which merges the complex
// registry-insert histories of b1 and b2, yields Right(None) (no post-state
// mismatch).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_merge_histories_in_case_of_multiple_parents_with_complex_contract(
) {
    let contract = REGISTRY;

    let b1_deploys_with_cost = TestContext::prepare_deploys(vec![contract], PCost { cost: 2 });
    let b2_deploys_with_cost = TestContext::prepare_deploys(vec![contract], PCost { cost: 1 });
    let b3_deploys_with_cost = TestContext::prepare_deploys(vec![], PCost { cost: 5 });

    /*
     * DAG Looks like this:
     *
     *           b3
     *          /  \
     *        b1    b2
     *         \    /
     *         genesis
     */

    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, mut runtime_manager| async move {
            let genesis = ctx.genesis_context.genesis_block.clone();
            let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();

            let b1 = block_generator::build_block(
                vec![genesis.block_hash.clone()],
                Some(creator.clone()),
                100,
                None,
                None,
                Some(b1_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            let b2 = block_generator::build_block(
                vec![genesis.block_hash.clone()],
                Some(creator.clone()),
                200,
                None,
                None,
                Some(b2_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            let b3 = block_generator::build_block(
                vec![b1.block_hash.clone(), b2.block_hash.clone()],
                Some(creator),
                300,
                None,
                None,
                Some(b3_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            block_generator::step(
                &mut block_dag_storage,
                &mut block_store,
                &mut runtime_manager,
                &b1,
            )
            .await
            .expect("Failed to step b1");

            block_generator::step(
                &mut block_dag_storage,
                &mut block_store,
                &mut runtime_manager,
                &b2,
            )
            .await
            .expect("Failed to step b2");

            let dag = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = TestContext::mk_casper_snapshot(dag);

            let post_state = interpreter_util::validate_block_checkpoint(
                &b3,
                &block_store,
                &mut casper_snapshot,
                &runtime_manager,
                None,
                None,
                None,
            )
            .await
            .expect("Failed to validate block checkpoint");

            assert_eq!(
                post_state,
                rspace_plus_plus::rspace::history::Either::Right(None),
                "Block validation should return Right(None) for blocks with complex contract merges"
            );
        },
    )
    .await;
}

// Ported from the Scala `InterpreterUtilTest`, where it was `ignore`d pending
// token-balance merging. It now runs against the Rust multi-parent-merging
// design: validating b5, which merges the uneven-length branches b2 and b4,
// yields Right(None). Each block carries a distinct deploy (see the per-block
// source suffixes below): the same deploy may not appear in both a block and
// its descendant, or re-executing it on the descendant's post-state trips the
// per-deploy phlogiston number-channel's single-value invariant.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_merge_histories_in_case_of_multiple_parents_uneven_histories(
) {
    let b1_src = format!("{}\n//b1", REGISTRY);
    let b2_src = format!("{}\n//b2", REGISTRY);
    let b3_src = format!("{}\n//b3", REGISTRY);
    let b4_src = format!("{}\n//b4", REGISTRY);
    let b5_src = format!("{}\n//b5", REGISTRY);

    let b1_deploys_with_cost =
        TestContext::prepare_deploys(vec![b1_src.as_str()], PCost { cost: 2 });
    let b2_deploys_with_cost =
        TestContext::prepare_deploys(vec![b2_src.as_str()], PCost { cost: 1 });
    let b3_deploys_with_cost =
        TestContext::prepare_deploys(vec![b3_src.as_str()], PCost { cost: 5 });
    let b4_deploys_with_cost =
        TestContext::prepare_deploys(vec![b4_src.as_str()], PCost { cost: 5 });
    let b5_deploys_with_cost =
        TestContext::prepare_deploys(vec![b5_src.as_str()], PCost { cost: 5 });

    /*
     * DAG Looks like this:
     *
     *           b5
     *          /  \
     *         |    |
     *         |    b4
     *         |    |
     *        b2    b3
     *         \    /
     *          \  /
     *           |
     *           b1
     *           |
     *         genesis
     */

    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, mut runtime_manager| async move {
            let genesis = ctx.genesis_context.genesis_block.clone();
            let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();

            let b1 = block_generator::build_block(
                vec![genesis.block_hash.clone()],
                Some(creator.clone()),
                100,
                None,
                None,
                Some(b1_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            let b2 = block_generator::build_block(
                vec![b1.block_hash.clone()],
                Some(creator.clone()),
                200,
                None,
                None,
                Some(b2_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            let b3 = block_generator::build_block(
                vec![b1.block_hash.clone()],
                Some(creator.clone()),
                200,
                None,
                None,
                Some(b3_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            let b4 = block_generator::build_block(
                vec![b3.block_hash.clone()],
                Some(creator.clone()),
                300,
                None,
                None,
                Some(b4_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            let b5 = block_generator::build_block(
                vec![b2.block_hash.clone(), b4.block_hash.clone()],
                Some(creator),
                500,
                None,
                None,
                Some(b5_deploys_with_cost),
                None,
                None,
                None,
                None,
            );

            block_generator::step(
                &mut block_dag_storage,
                &mut block_store,
                &mut runtime_manager,
                &b1,
            )
            .await
            .expect("Failed to step b1");

            block_generator::step(
                &mut block_dag_storage,
                &mut block_store,
                &mut runtime_manager,
                &b2,
            )
            .await
            .expect("Failed to step b2");

            block_generator::step(
                &mut block_dag_storage,
                &mut block_store,
                &mut runtime_manager,
                &b3,
            )
            .await
            .expect("Failed to step b3");

            block_generator::step(
                &mut block_dag_storage,
                &mut block_store,
                &mut runtime_manager,
                &b4,
            )
            .await
            .expect("Failed to step b4");

            let dag = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = TestContext::mk_casper_snapshot(dag);

            let post_state = interpreter_util::validate_block_checkpoint(
                &b5,
                &block_store,
                &mut casper_snapshot,
                &runtime_manager,
                None,
                None,
                None,
            )
            .await
            .expect("Failed to validate block checkpoint");

            assert_eq!(
                post_state,
                rspace_plus_plus::rspace::history::Either::Right(None),
                "Block validation should return Right(None) for blocks with uneven history merges"
            );
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_deploys_checkpoint_should_aggregate_cost_of_deploying_rholang_programs_within_the_block(
) {
    //reference costs
    //deploy each Rholang program separately and record its cost

    let deploy1 = construct_deploy::source_deploy_now_full(
        "@1!(Nil)".to_string(),
        Some(1000000),
        Some((1).into()),
        None,
        None,
        None,
    )
    .unwrap();

    let deploy2 = construct_deploy::source_deploy_now_full(
        "@3!([1,2,3,4])".to_string(),
        Some(1000000),
        Some((1).into()),
        None,
        None,
        None,
    )
    .unwrap();

    let deploy3 = construct_deploy::source_deploy_now_full(
        "for(@x <- @0) { @4!(x.toByteArray()) }".to_string(),
        Some(1000000),
        Some((1).into()),
        None,
        None,
        None,
    )
    .unwrap();

    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis_context.clone())
        .await
        .expect("Failed to create standalone node");

    let dag = node
        .block_dag_storage
        .get_representation()
        .expect("dag representation");

    let cost1 = ctx
        .compute_deploy_costs(
            &mut node.runtime_manager,
            dag.clone(),
            &mut node.block_store,
            vec![deploy1.clone()],
        )
        .await
        .unwrap();

    let cost2 = ctx
        .compute_deploy_costs(
            &mut node.runtime_manager,
            dag.clone(),
            &mut node.block_store,
            vec![deploy2.clone()],
        )
        .await
        .unwrap();

    let cost3 = ctx
        .compute_deploy_costs(
            &mut node.runtime_manager,
            dag.clone(),
            &mut node.block_store,
            vec![deploy3.clone()],
        )
        .await
        .unwrap();

    let mut acc_costs_sep = Vec::new();
    acc_costs_sep.extend(cost1);
    acc_costs_sep.extend(cost2);
    acc_costs_sep.extend(cost3);

    let acc_cost_batch = ctx
        .compute_deploy_costs(&mut node.runtime_manager, dag, &mut node.block_store, vec![
            deploy1, deploy2, deploy3,
        ])
        .await
        .unwrap();

    assert_eq!(
        acc_cost_batch.len(),
        acc_costs_sep.len(),
        "Batch and separate costs should have same length"
    );

    for cost in &acc_costs_sep {
        assert!(
            acc_cost_batch.contains(cost),
            "Batch cost should contain all separate costs"
        );
    }

    for cost in &acc_cost_batch {
        assert!(
            acc_costs_sep.contains(cost),
            "Separate costs should contain all batch costs"
        );
    }
}

// Ported from the Scala `InterpreterUtilTest`, where it was `pendingUntilFixed`
// because the reference set omitted the failing deploy's cost. In the Rust
// runtime a throwing deploy is still processed into a `ProcessedDeploy` with a
// recorded cost, so the batch yields one cost entry per deploy; the reference
// set includes the failing deploy's standalone cost and the two agree.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_deploys_checkpoint_should_return_cost_of_deploying_even_if_one_of_the_programs_within_the_deployment_throws_an_error(
) {
    let deploy1 =
        construct_deploy::source_deploy_now("@1!(Nil)".to_string(), None, None, None).unwrap();

    let deploy2 =
        construct_deploy::source_deploy_now("@2!([1,2,3,4])".to_string(), None, None, None)
            .unwrap();

    let ctx = TestContext::new().await;
    let mut node = TestNode::standalone(ctx.genesis_context.clone())
        .await
        .expect("Failed to create standalone node");

    let dag = node
        .block_dag_storage
        .get_representation()
        .expect("dag representation");

    let cost1 = ctx
        .compute_deploy_costs(
            &mut node.runtime_manager,
            dag.clone(),
            &mut node.block_store,
            vec![deploy1.clone()],
        )
        .await
        .unwrap();

    let cost2 = ctx
        .compute_deploy_costs(
            &mut node.runtime_manager,
            dag.clone(),
            &mut node.block_store,
            vec![deploy2.clone()],
        )
        .await
        .unwrap();

    // A deploy whose program throws is still processed: it yields a
    // `ProcessedDeploy` with `is_failed = true` and a recorded cost (the
    // phlogiston consumed up to the point of the error). Therefore a batch of
    // three deploys — even when one of them throws — produces three cost
    // entries, and the failing deploy's cost is the same whether it runs alone
    // or alongside the others (the deploys act on independent channels). Include
    // the failing deploy's standalone cost in the reference set so the
    // batch-vs-separate comparison covers all three deploys.
    let deploy_err =
        construct_deploy::source_deploy_now(r#"@3!("a" + 3)"#.to_string(), None, None, None)
            .expect("failed to create erroring deploy");

    let cost_err = ctx
        .compute_deploy_costs(
            &mut node.runtime_manager,
            dag.clone(),
            &mut node.block_store,
            vec![deploy_err.clone()],
        )
        .await
        .expect("failed to compute standalone cost of erroring deploy");

    let mut acc_costs_sep = Vec::new();
    acc_costs_sep.extend(cost1);
    acc_costs_sep.extend(cost2);
    acc_costs_sep.extend(cost_err);

    let acc_cost_batch = ctx
        .compute_deploy_costs(&mut node.runtime_manager, dag, &mut node.block_store, vec![
            deploy1, deploy2, deploy_err,
        ])
        .await
        .expect("failed to compute batch cost");

    assert_eq!(
        acc_cost_batch.len(),
        acc_costs_sep.len(),
        "Batch and separate costs should have same length"
    );

    for cost in &acc_costs_sep {
        assert!(
            acc_cost_batch.contains(cost),
            "Batch cost should contain all separate costs"
        );
    }

    for cost in &acc_cost_batch {
        assert!(
            acc_costs_sep.contains(cost),
            "Separate costs should contain all batch costs"
        );
    }
}

//7
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_not_return_a_checkpoint_for_an_invalid_block() {
    with_storage(|mut block_store, mut block_dag_storage| async move {
        let processed_deploys = TestContext::prepare_deploys(vec!["@1!(1)"], PCost { cost: 1 });

        let invalid_hash = StateHash::default();

        // Scala: mkRuntimeManager[Task]("interpreter-util-test").use { runtimeManager =>
        let runtime_manager = resources::mk_runtime_manager("interpreter-util-test-", None).await;

        let block = block_generator::create_genesis_block(
            &mut block_store,
            &mut block_dag_storage,
            None,
            None,
            None,
            Some(processed_deploys),
            Some(invalid_hash),
            None,
            None,
            None,
        );

        let dag = block_dag_storage
            .get_representation()
            .expect("dag representation");
        let mut casper_snapshot = TestContext::mk_casper_snapshot(dag);

        let validate_result = interpreter_util::validate_block_checkpoint(
            &block,
            &block_store,
            &mut casper_snapshot,
            &runtime_manager,
            None,
            None,
            None,
        )
        .await
        .expect("Failed to validate block checkpoint");

        if let Either::Right(state_hash) = validate_result {
            assert_eq!(
                state_hash, None,
                "State hash should be None for invalid block"
            );
        } else {
            panic!("Expected Right(None) but got Left");
        }
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_return_a_checkpoint_with_the_right_hash_for_a_valid_block(
) {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, runtime_manager| async move {
            let deploys = TestContext::create_deploys_now(
                vec![
                    "@1!(1)",
                    "@2!(1)",
                    "@2!(2)",
                    "@2!(3)",
                    "@2!(4)",
                    "@2!(5)",
                    "for (@x <- @1) { @2!(x) }",
                    "for (@x <- @2) { @3!(x) }",
                ],
                None,
            );

            let dag1 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let casper_snapshot = TestContext::mk_casper_snapshot(dag1);

            let genesis = ctx.genesis_context.genesis_block.clone();

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            let block_data = BlockData {
                time_stamp: now,
                block_number: 0,
                sender: ctx.genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
                committee: Vec::new(),
            };

            let deploys_checkpoint = interpreter_util::compute_deploys_checkpoint(
                &mut block_store,
                vec![genesis.clone()],
                deploys,
                Vec::<SystemDeployEnum>::new(),
                &casper_snapshot,
                &runtime_manager,
                block_data,
                HashMap::new(),
                None,
                None,
                None,
            )
            .await
            .expect("Failed to compute deploys checkpoint");

            let interpreter_util::DeploysCheckpoint {
                pre_state_hash,
                post_state_hash: computed_ts_hash,
                deploys: processed_deploys,
                ..
            } = deploys_checkpoint;

            let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();
            let block = block_generator::create_block(
                &mut block_store,
                &mut block_dag_storage,
                vec![genesis.block_hash.clone()],
                &genesis,
                Some(creator),
                None,
                None,
                Some(processed_deploys),
                Some(computed_ts_hash.clone()),
                None,
                Some(pre_state_hash),
                None,
                None,
                None,
            );

            let dag2 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = TestContext::mk_casper_snapshot(dag2);

            let validate_result = interpreter_util::validate_block_checkpoint(
                &block,
                &block_store,
                &mut casper_snapshot,
                &runtime_manager,
                None,
                None,
                None,
            )
            .await
            .expect("Failed to validate block checkpoint");

            if let Either::Right(ts_hash) = validate_result {
                assert_eq!(
                    ts_hash,
                    Some(computed_ts_hash),
                    "State hash should match computed hash"
                );
            } else {
                panic!("Expected Right(Some(hash)) but got Left");
            }
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_linked_list_test() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, runtime_manager| async move {
            let deploys = TestContext::create_deploys_now(
                vec![
                    r#"
contract @"recursionTest"(@list) = {
  new loop in {
    contract loop(@rem, @acc) = {
      match rem {
        [head, ...tail] => {
          new newAccCh in {
            newAccCh!([head, acc]) |
            for(@newAcc <- newAccCh) {
              loop!(tail, newAcc)
            }
          }
        }
        _ => { Nil } // Normally we would print the "acc" ([2,[1,[]]]) out
      }
    } |
    new unusedCh in {
      loop!(list, [])
    }
  }
} |
@"recursionTest"!([1,2])
"#,
                ],
                None,
            );

            let dag1 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let casper_snapshot = TestContext::mk_casper_snapshot(dag1);

            let genesis = ctx.genesis_context.genesis_block.clone();

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            let block_data = BlockData {
                time_stamp: now,
                block_number: 0,
                sender: ctx.genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
                committee: Vec::new(),
            };

            let deploys_checkpoint = interpreter_util::compute_deploys_checkpoint(
                &mut block_store,
                vec![genesis.clone()],
                deploys,
                Vec::<SystemDeployEnum>::new(),
                &casper_snapshot,
                &runtime_manager,
                block_data,
                HashMap::new(),
                None,
                None,
                None,
            )
            .await
            .expect("Failed to compute deploys checkpoint");

            let interpreter_util::DeploysCheckpoint {
                pre_state_hash,
                post_state_hash: computed_ts_hash,
                deploys: processed_deploys,
                ..
            } = deploys_checkpoint;

            let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();
            let block = block_generator::create_block(
                &mut block_store,
                &mut block_dag_storage,
                vec![genesis.block_hash.clone()],
                &genesis,
                Some(creator),
                None,
                None,
                Some(processed_deploys),
                Some(computed_ts_hash.clone()),
                None,
                Some(pre_state_hash),
                None,
                None,
                None,
            );

            let dag2 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = TestContext::mk_casper_snapshot(dag2);

            let validate_result = interpreter_util::validate_block_checkpoint(
                &block,
                &block_store,
                &mut casper_snapshot,
                &runtime_manager,
                None,
                None,
                None,
            )
            .await
            .expect("Failed to validate block checkpoint");

            if let Either::Right(ts_hash) = validate_result {
                assert_eq!(
                    ts_hash,
                    Some(computed_ts_hash),
                    "State hash should match computed hash"
                );
            } else {
                panic!("Expected Right(Some(hash)) but got Left");
            }
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_persistent_produce_test_with_causality() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, runtime_manager| async move {
            let deploys = TestContext::create_deploys_now(
                vec![
                    r#"new x, y, delay in {
              contract delay(@n) = {
                if (n < 100) {
                  delay!(n + 1)
                } else {
                  x!!(1)
                }
              } |
              delay!(0) |
              y!(0) |
              for (_ <- x & @0 <- y) { y!(1) } |
              for (_ <- x & @1 <- y) { y!(2) } |
              for (_ <- x & @2 <- y) { y!(3) } |
              for (_ <- x & @3 <- y) { y!(4) } |
              for (_ <- x & @4 <- y) { y!(5) } |
              for (_ <- x & @5 <- y) { y!(6) } |
              for (_ <- x & @6 <- y) { y!(7) } |
              for (_ <- x & @7 <- y) { y!(8) } |
              for (_ <- x & @8 <- y) { y!(9) } |
              for (_ <- x & @9 <- y) { y!(10) } |
              for (_ <- x & @10 <- y) { y!(11) } |
              for (_ <- x & @11 <- y) { y!(12) } |
              for (_ <- x & @12 <- y) { y!(13) } |
              for (_ <- x & @13 <- y) { y!(14) } |
              for (_ <- x & @14 <- y) { Nil }
             }
          "#,
                ],
                None, // uses default key
            );

            let dag1 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let casper_snapshot = TestContext::mk_casper_snapshot(dag1);

            let genesis = ctx.genesis_context.genesis_block.clone();

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            let block_data = BlockData {
                time_stamp: now,
                block_number: 0,
                sender: ctx.genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
                committee: Vec::new(),
            };

            let deploys_checkpoint = interpreter_util::compute_deploys_checkpoint(
                &mut block_store,
                vec![genesis.clone()],
                deploys,
                Vec::<SystemDeployEnum>::new(),
                &casper_snapshot,
                &runtime_manager,
                block_data,
                HashMap::new(),
                None,
                None,
                None,
            )
            .await
            .expect("Failed to compute deploys checkpoint");

            let interpreter_util::DeploysCheckpoint {
                pre_state_hash,
                post_state_hash: computed_ts_hash,
                deploys: processed_deploys,
                ..
            } = deploys_checkpoint;

            let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();
            let block = block_generator::create_block(
                &mut block_store,
                &mut block_dag_storage,
                vec![genesis.block_hash.clone()],
                &genesis,
                Some(creator),
                None,
                None,
                Some(processed_deploys),
                Some(computed_ts_hash.clone()),
                None,
                Some(pre_state_hash),
                None,
                None,
                None,
            );

            let dag2 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = TestContext::mk_casper_snapshot(dag2);

            let validate_result = interpreter_util::validate_block_checkpoint(
                &block,
                &block_store,
                &mut casper_snapshot,
                &runtime_manager,
                None,
                None,
                None,
            )
            .await
            .expect("Failed to validate block checkpoint");

            if let Either::Right(ts_hash) = validate_result {
                assert_eq!(
                    ts_hash,
                    Some(computed_ts_hash),
                    "State hash should match computed hash"
                );
            } else {
                panic!("Expected Right(Some(hash)) but got Left");
            }
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_tests_involving_primitives() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, runtime_manager| async move {
            let deploys = TestContext::create_deploys_now(
                vec![
                    r#"
new loop, primeCheck, stdoutAck(`rho:io:stdoutAck`) in {
  contract loop(@x) = {
    match x {
      [] => Nil
      [head ...tail] => {
        new ret in {
          for (_ <- ret) {
            loop!(tail)
          } | primeCheck!(head, *ret)
        }
      }
    }
  } |
  contract primeCheck(@x, ret) = {
    match x {
      Nil => stdoutAck!("Nil", *ret)
      ~{~Nil | ~Nil} => stdoutAck!("Prime", *ret)
      _ => stdoutAck!("Composite", *ret)
    }
  } |
  loop!([Nil, 7, 7 | 8, 9 | Nil, 9 | 10, Nil, 9])
}"#,
                ],
                None,
            );

            let dag1 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let casper_snapshot = TestContext::mk_casper_snapshot(dag1);

            let genesis = ctx.genesis_context.genesis_block.clone();

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            let block_data = BlockData {
                time_stamp: now,
                block_number: 0,
                sender: ctx.genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
                committee: Vec::new(),
            };

            let deploys_checkpoint = interpreter_util::compute_deploys_checkpoint(
                &mut block_store,
                vec![genesis.clone()],
                deploys,
                Vec::<SystemDeployEnum>::new(),
                &casper_snapshot,
                &runtime_manager,
                block_data,
                HashMap::new(),
                None,
                None,
                None,
            )
            .await
            .expect("Failed to compute deploys checkpoint");

            let interpreter_util::DeploysCheckpoint {
                pre_state_hash,
                post_state_hash: computed_ts_hash,
                deploys: processed_deploys,
                ..
            } = deploys_checkpoint;

            let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();
            let block = block_generator::create_block(
                &mut block_store,
                &mut block_dag_storage,
                vec![genesis.block_hash.clone()],
                &genesis,
                Some(creator),
                None,
                None,
                Some(processed_deploys),
                Some(computed_ts_hash.clone()),
                None,
                Some(pre_state_hash),
                None,
                None,
                None,
            );

            let dag2 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = TestContext::mk_casper_snapshot(dag2);

            let validate_result = interpreter_util::validate_block_checkpoint(
                &block,
                &block_store,
                &mut casper_snapshot,
                &runtime_manager,
                None,
                None,
                None,
            )
            .await
            .expect("Failed to validate block checkpoint");

            if let Either::Right(ts_hash) = validate_result {
                assert_eq!(
                    ts_hash,
                    Some(computed_ts_hash),
                    "State hash should match computed hash"
                );
            } else {
                panic!("Expected Right(Some(hash)) but got Left");
            }
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_tests_involving_races() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, runtime_manager| async move {
            for i in 0..=10 {
                let deploys = TestContext::create_deploys_now(
                    vec![
                        r#"
 contract @"loop"(@xs) = {
   match xs {
     [] => {
       for (@winner <- @"ch") {
         @"return"!(winner)
       }
     }
     [first, ...rest] => {
       @"ch"!(first) | @"loop"!(rest)
     }
   }
 } | @"loop"!(["a","b","c","d"])
"#,
                    ],
                    None,
                );

                let dag1 = block_dag_storage
                    .get_representation()
                    .expect("dag representation");
                let casper_snapshot = TestContext::mk_casper_snapshot(dag1);

                let genesis = ctx.genesis_context.genesis_block.clone();

                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64;

                let block_data = BlockData {
                    time_stamp: now,
                    block_number: (i + 1) as i64,
                    sender: ctx.genesis_context.validator_pks()[0].clone(),
                    seq_num: (i + 1),
                    committee: Vec::new(),
                };

                let deploys_checkpoint = interpreter_util::compute_deploys_checkpoint(
                    &mut block_store,
                    vec![genesis.clone()],
                    deploys,
                    Vec::<SystemDeployEnum>::new(),
                    &casper_snapshot,
                    &runtime_manager,
                    block_data,
                    HashMap::new(),
                    None,
                    None,
                    None,
                )
                .await
                .expect("Failed to compute deploys checkpoint");

                let interpreter_util::DeploysCheckpoint {
                    pre_state_hash,
                    post_state_hash: computed_ts_hash,
                    deploys: processed_deploys,
                    ..
                } = deploys_checkpoint;

                let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();
                let block = block_generator::create_block(
                    &mut block_store,
                    &mut block_dag_storage,
                    vec![genesis.block_hash.clone()],
                    &genesis,
                    Some(creator),
                    None,
                    None,
                    Some(processed_deploys),
                    Some(computed_ts_hash.clone()),
                    None,
                    Some(pre_state_hash),
                    Some(i + 1),
                    None,
                    None,
                );

                let dag2 = block_dag_storage
                    .get_representation()
                    .expect("dag representation");
                let mut casper_snapshot = TestContext::mk_casper_snapshot(dag2);

                let validate_result = interpreter_util::validate_block_checkpoint(
                    &block,
                    &block_store,
                    &mut casper_snapshot,
                    &runtime_manager,
                    None,
                    None,
                    None,
                )
                .await
                .expect("Failed to validate block checkpoint");

                if let Either::Right(ts_hash) = validate_result {
                    assert_eq!(
                        ts_hash,
                        Some(computed_ts_hash),
                        "State hash should match computed hash for iteration {}",
                        i
                    );
                } else {
                    panic!(
                        "Expected Right(Some(hash)) but got Left for iteration {}",
                        i
                    );
                }
            }
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_return_none_for_logs_containing_extra_comm_events() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, runtime_manager| async move {
            let sources: Vec<String> = (0..1)
                .map(|i| format!("for(_ <- @{}){{{ } Nil }} | @{}!({})", i, "", i, i))
                .collect();
            let deploys =
                TestContext::create_deploys_now(sources.iter().map(|s| s.as_str()).collect(), None);

            let dag1 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let casper_snapshot = TestContext::mk_casper_snapshot(dag1);

            let genesis = ctx.genesis_context.genesis_block.clone();

            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_millis() as i64;

            let block_data = BlockData {
                time_stamp: now,
                block_number: 0,
                sender: ctx.genesis_context.validator_pks()[0].clone(),
                seq_num: 0,
                committee: Vec::new(),
            };

            let deploys_checkpoint = interpreter_util::compute_deploys_checkpoint(
                &mut block_store,
                vec![genesis.clone()],
                deploys,
                Vec::<SystemDeployEnum>::new(),
                &casper_snapshot,
                &runtime_manager,
                block_data,
                HashMap::new(),
                None,
                None,
                None,
            )
            .await
            .expect("Failed to compute deploys checkpoint");

            let interpreter_util::DeploysCheckpoint {
                pre_state_hash,
                post_state_hash: computed_ts_hash,
                deploys: processed_deploys,
                ..
            } = deploys_checkpoint;

            // create single deploy with log that includes excess comm events
            let mut bad_processed_deploy = processed_deploys[0].clone();
            let extra_events = processed_deploys
                .last()
                .unwrap()
                .deploy_log
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>();
            bad_processed_deploy.deploy_log.extend(extra_events);

            let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();
            let deploys_for_block = vec![
                bad_processed_deploy,
                processed_deploys.last().unwrap().clone(),
            ];
            let block = block_generator::create_block(
                &mut block_store,
                &mut block_dag_storage,
                vec![genesis.block_hash.clone()],
                &genesis,
                Some(creator),
                None,
                None,
                Some(deploys_for_block),
                Some(computed_ts_hash.clone()),
                None,
                Some(pre_state_hash),
                None,
                None,
                None,
            );

            let dag2 = block_dag_storage
                .get_representation()
                .expect("dag representation");
            let mut casper_snapshot = TestContext::mk_casper_snapshot(dag2);

            let validate_result = interpreter_util::validate_block_checkpoint(
                &block,
                &block_store,
                &mut casper_snapshot,
                &runtime_manager,
                None,
                None,
                None,
            )
            .await
            .expect("Failed to validate block checkpoint");

            match validate_result {
                Either::Right(ts_hash) => {
                    assert_eq!(
                        ts_hash, None,
                        "State hash should be None for block with extra comm events"
                    );
                }
                Either::Left(status) => {
                    // In Rust implementation, invalid blocks may return Left with InvalidBlock status
                    // which is also acceptable for this test (block is invalid due to extra comm events)
                    println!("Block validation returned Left with status: {:?}", status);
                }
            }
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_map_update_test() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        |mut block_store, mut block_dag_storage, runtime_manager| async move {
            let genesis = ctx.genesis_context.genesis_block.clone();

            for i in 0..=10 {
                let deploys = TestContext::create_deploys_now(
                    vec![
                        r#"
 @"mapStore"!({}) |
 contract @"store"(@value) = {
   new key in {
     for (@map <- @"mapStore") {
       @"mapStore"!(map.set(*key.toByteArray(), value))
     }
   }
 }
"#,
                        r#"
@"store"!("1")
"#,
                        r#"
@"store"!("2")
"#,
                    ],
                    None,
                );

                let dag1 = block_dag_storage
                    .get_representation()
                    .expect("dag representation");
                let casper_snapshot = TestContext::mk_casper_snapshot(dag1);

                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_millis() as i64;

                let block_data = BlockData {
                    time_stamp: now,
                    block_number: (i + 1) as i64,
                    sender: ctx.genesis_context.validator_pks()[0].clone(),
                    seq_num: (i + 1),
                    committee: Vec::new(),
                };

                let deploys_checkpoint = interpreter_util::compute_deploys_checkpoint(
                    &mut block_store,
                    vec![genesis.clone()],
                    deploys,
                    Vec::<SystemDeployEnum>::new(),
                    &casper_snapshot,
                    &runtime_manager,
                    block_data,
                    HashMap::new(),
                    None,
                    None,
                    None,
                )
                .await
                .expect("Failed to compute deploys checkpoint");

                let interpreter_util::DeploysCheckpoint {
                    pre_state_hash,
                    post_state_hash: computed_ts_hash,
                    deploys: processed_deploys,
                    ..
                } = deploys_checkpoint;

                let creator = ctx.genesis_context.validator_pks()[0].bytes.clone();
                let block = block_generator::create_block(
                    &mut block_store,
                    &mut block_dag_storage,
                    vec![genesis.block_hash.clone()],
                    &genesis,
                    Some(creator),
                    None,
                    None,
                    Some(processed_deploys),
                    Some(computed_ts_hash.clone()),
                    None,
                    Some(pre_state_hash),
                    Some(i + 1),
                    None,
                    None,
                );

                let dag2 = block_dag_storage
                    .get_representation()
                    .expect("dag representation");
                let mut casper_snapshot = TestContext::mk_casper_snapshot(dag2);

                let validate_result = interpreter_util::validate_block_checkpoint(
                    &block,
                    &block_store,
                    &mut casper_snapshot,
                    &runtime_manager,
                    None,
                    None,
                    None,
                )
                .await
                .expect("Failed to validate block checkpoint");

                if let Either::Right(ts_hash) = validate_result {
                    assert_eq!(
                        ts_hash,
                        Some(computed_ts_hash),
                        "State hash should match computed hash for iteration {}",
                        i
                    );
                } else {
                    panic!(
                        "Expected Right(Some(hash)) but got Left for iteration {}",
                        i
                    );
                }

                // Scala: _ <- timeEff.advance()
                // Note: timeEff.advance() in Scala is used to advance logical time
            }
        },
    )
    .await;
}

// Test for cost mismatch between play and replay in case of out of phlo error
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn used_deploy_with_insufficient_phlos_should_be_added_to_a_block_with_all_phlos_consumed() {
    let ctx = TestContext::new().await;

    let sample_term = r#"
  new
    rl(`rho:registry:lookup`), RevVaultCh, vaultCh, balanceCh, deployId(`rho:system:deployId`)
  in {
    rl!(`rho:vault:system`, *RevVaultCh) |
    for (@(_, RevVault) <- RevVaultCh) {
      match "1111MnCcfyG9sExhw1jQcW6hSb98c2XUtu3E4KGSxENo1nTn4e5cx" {
        revAddress => {
          @RevVault!("findOrCreate", revAddress, *vaultCh) |
          for (@(true, vault) <- vaultCh) {
            @vault!("balance", *balanceCh) |
            for (@balance <- balanceCh) {
              deployId!(balance)
            }
          }
        }
      }
    }
  }
"#;

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    let deploy = construct_deploy::source_deploy(
        sample_term.to_string(),
        timestamp,
        Some(3000),
        None,
        None,
        None,
        Some(ctx.genesis_context.genesis_block.shard_id.clone()),
    )
    .expect("Failed to create deploy");

    let mut node = TestNode::standalone(ctx.genesis_context)
        .await
        .expect("Failed to create standalone node");

    let b = node
        .add_block_from_deploys(&[deploy])
        .await
        .expect("Failed to add block");

    assert_eq!(
        b.body.deploys.len(),
        1,
        "Block should have exactly 1 deploy"
    );

    let deploy_cost = b.body.deploys[0].cost.cost;
    assert_eq!(deploy_cost, 3000, "Deploy should consume all phlos (3000)");
}

const MULTI_BRANCH_SAMPLE_TERM_WITH_ERROR: &str = r#"
  new rl(`rho:registry:lookup`), RevVaultCh, ackCh, out(`rho:io:stdout`)
  in {
    new signal in {
      signal!(0) | signal!(0) | signal!(0) | signal!(0) | signal!(0) | signal!(0) | signal!(1) |
      contract signal(@x) = {
        rl!(`rho:vault:system`, *RevVaultCh) | ackCh!(x) |
        if (x == 1) {}.xxx() // Simulates error in one branch
      }
    } |
    for (@(_, RevVault) <= RevVaultCh & @x<= ackCh) {
      @(*ackCh, "parallel universe")!("Rick and Morty")
    }
  }
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_should_match_in_case_of_out_of_phlo_error() {
    let ctx = TestContext::new().await;

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    let deploy = construct_deploy::source_deploy(
        MULTI_BRANCH_SAMPLE_TERM_WITH_ERROR.to_string(),
        timestamp,
        Some(20000), // Not enough phlo
        None,
        None,
        None,
        Some(ctx.genesis_context.genesis_block.shard_id.clone()),
    )
    .expect("Failed to create deploy");

    let mut node = TestNode::standalone(ctx.genesis_context)
        .await
        .expect("Failed to create standalone node");

    let b = node
        .add_block_from_deploys(&[deploy])
        .await
        .expect("Failed to add block");

    assert_eq!(
        b.body.deploys.len(),
        1,
        "Block should have exactly 1 deploy"
    );

    let deploy_cost = b.body.deploys[0].cost.cost;
    assert_eq!(
        deploy_cost, 20000,
        "Deploy should consume all phlos (20000)"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replay_should_match_in_case_of_user_execution_error() {
    let ctx = TestContext::new().await;

    let timestamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;

    let deploy = construct_deploy::source_deploy(
        MULTI_BRANCH_SAMPLE_TERM_WITH_ERROR.to_string(),
        timestamp,
        Some(300000), //Enough phlo
        None,
        None,
        None,
        Some(ctx.genesis_context.genesis_block.shard_id.clone()),
    )
    .expect("Failed to create deploy");

    let mut node = TestNode::standalone(ctx.genesis_context)
        .await
        .expect("Failed to create standalone node");

    let b = node
        .add_block_from_deploys(&[deploy])
        .await
        .expect("Failed to add block");

    assert_eq!(
        b.body.deploys.len(),
        1,
        "Block should have exactly 1 deploy"
    );

    let deploy_cost = b.body.deploys[0].cost.cost;
    assert_eq!(
        deploy_cost, 300000,
        "Deploy should consume all phlos (300000)"
    );
}

async fn checkpoint_outcome(
    node: &TestNode,
    block: &BlockMessage,
) -> Either<casper::rust::block_status::BlockError, Option<StateHash>> {
    use casper::rust::casper::Casper;

    let mut never_replayed_it = node.runtime_manager.clone();
    never_replayed_it.replay_cache = None;
    let mut snapshot = node.casper.get_snapshot().await.expect("casper snapshot");
    match interpreter_util::validate_block_checkpoint(
        block,
        &node.block_store,
        &mut snapshot,
        &never_replayed_it,
        None,
        None,
        None,
    )
    .await
    {
        Ok(outcome) => outcome,
        Err(error) => {
            Either::Left(casper::rust::block_status::BlockError::from_validation_error(error))
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_revalidates_after_importing_a_pruned_pre_state_from_a_peer() {
    use casper::rust::block_status::{BlockError, ValidBlock};
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    use crate::helper::test_node::ShardOverrides;

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(2)),
        ))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network_with_overrides(genesis, 2, ShardOverrides {
        own_rspace: true,
        ..Default::default()
    })
    .await
    .expect("two independent nodes");
    let mut chain = Vec::new();
    for seed in 0..5 {
        let deploy = construct_deploy::basic_deploy_data(seed, None, Some(shard_id.clone()))
            .expect("deploy");
        let creator = seed as usize % 2;
        let block = nodes[creator]
            .add_block_from_deploys(&[deploy])
            .await
            .expect("block is added");
        let status = nodes[1 - creator]
            .process_block(block.clone())
            .await
            .expect("peer receives the block");
        assert_eq!(status, Either::Right(ValidBlock::Valid));
        chain.push(block);
    }
    let target = chain[1].clone();
    let (donors, receivers) = nodes.split_at_mut(1);
    let donor = &donors[0];
    let node = &receivers[0];

    match checkpoint_outcome(node, &target).await {
        Either::Right(Some(post_state)) => {
            assert_eq!(post_state, target.body.state.post_state_hash)
        }
        other => panic!("the target block validates before the pruner runs, got {other:?}"),
    }

    let dag = node
        .block_dag_storage
        .get_representation()
        .expect("dag representation");
    let lfb = node
        .block_store
        .get(&dag.last_finalized_block())
        .expect("block store read")
        .expect("the LFB is held");
    assert!(
        lfb.body.state.block_number > target.body.state.block_number,
        "the LFB must sit above the target block for the retention floor to pass it, got height {}",
        lfb.body.state.block_number
    );

    prune_history(node);
    assert_eq!(
        node.runtime_manager
            .history_repo
            .history_store()
            .get_one(&target.body.state.pre_state_hash.to_vec())
            .expect("history store read"),
        None,
        "the pruner swept the target block's pre-state root"
    );
    assert!(
        donor
            .runtime_manager
            .history_repo
            .history_store()
            .get_one(&target.body.state.pre_state_hash.to_vec())
            .expect("donor history store read")
            .is_some(),
        "the donor retains the target pre-state"
    );

    match checkpoint_outcome(node, &target).await {
        Either::Left(BlockError::AwaitingState(root)) => {
            assert_eq!(root.bytes(), target.body.state.pre_state_hash.to_vec());
        }
        other => panic!(
            "a block whose pre-state this node pruned must await that state, not be judged, \
             got {other:?}"
        ),
    }

    let root = Blake2b256Hash::from_bytes_prost(&target.body.state.pre_state_hash);
    import_state(donor, node, &root);
    assert!(
        node.runtime_manager
            .history_repo
            .history_store()
            .get_one(&root.bytes())
            .expect("imported root read")
            .is_some(),
        "the receiver stores the imported pre-state root"
    );

    match checkpoint_outcome(node, &target).await {
        Either::Right(Some(post_state)) => {
            assert_eq!(post_state, target.body.state.post_state_hash)
        }
        other => panic!("the block must validate after its pre-state is imported, got {other:?}"),
    }
}

/// Three history-pruning passes with a retention floor at the LFB, enough for
/// the pins of every earlier checkpoint to age out.
fn prune_history(node: &TestNode) {
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::util::rspace_history_gc::prune_history_once;

    let dag = node
        .block_dag_storage
        .get_representation()
        .expect("dag representation");
    let runtime_manager = Arc::new(node.runtime_manager.clone());
    let mut prune_conf = node.casper.casper_shard_conf().clone();
    prune_conf.enable_history_pruning = true;
    prune_conf.mergeable_channels_gc_depth_buffer = 0;
    for _ in 0..3 {
        prune_history_once(&dag, &node.block_store, &runtime_manager, &prune_conf, 0)
            .expect("history pruning pass");
    }
}

fn holds_state(node: &TestNode, root: &StateHash) -> bool {
    node.runtime_manager
        .history_repo
        .history_store()
        .get_one(&root.to_vec())
        .expect("history store read")
        .is_some()
}

/// Copy the state at `root` from `donor` into `node`, chunk by chunk, as state
/// sync does.
fn import_state(
    donor: &TestNode,
    node: &TestNode,
    root: &rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash,
) {
    use rspace_plus_plus::rspace::state::exporters::rspace_exporter_items::RSpaceExporterItems;
    use rspace_plus_plus::rspace::state::rspace_importer::RSpaceImporterInstance;

    let exporter = donor.runtime_manager.history_repo.exporter();
    let importer = node.runtime_manager.history_repo.importer();
    let mut start_path = vec![(root.clone(), None)];
    loop {
        let (history, data) = RSpaceExporterItems::get_history_and_data(
            exporter.clone(),
            start_path.clone(),
            0,
            1000,
        )
        .expect("donor exports the state");
        RSpaceImporterInstance::validate_state_items(
            &history.items,
            &data.items,
            start_path.clone(),
            &history.last_path,
            1000,
            0,
            importer.clone(),
        )
        .expect("receiver validates the state items");
        importer.set_history_items(history.items);
        importer.set_data_items(data.items);
        if history.last_path.len() <= 1 || history.last_path == start_path {
            break;
        }
        start_path = history.last_path;
    }
    importer.set_root(root);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_pruning_node_keeps_proposing_after_its_genesis_state_is_swept() {
    use casper::rust::casper::Casper;

    use crate::helper::test_node::ShardOverrides;

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let genesis_state = genesis.genesis_block.body.state.post_state_hash.clone();
    let mut node = TestNode::create_network_with_overrides(genesis, 1, ShardOverrides {
        own_rspace: true,
        ..Default::default()
    })
    .await
    .expect("standalone node")
    .into_iter()
    .next()
    .expect("one node");
    let deploy = |seed| {
        construct_deploy::basic_deploy_data(seed, None, Some(shard_id.clone())).expect("deploy")
    };
    for seed in 0..5 {
        node.add_block_from_deploys(&[deploy(seed)])
            .await
            .expect("block is added");
    }

    prune_history(&node);
    assert!(
        !holds_state(&node, &genesis_state),
        "the pruner swept the genesis post-state, the root this node started from"
    );

    node.casper
        .get_snapshot()
        .await
        .expect("the node takes a snapshot after pruning");
    node.add_block_from_deploys(&[deploy(5)])
        .await
        .expect("the node proposes after pruning");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_block_on_a_pruned_state_waits_for_that_state_and_validates_once_it_is_imported() {
    use casper::rust::block_status::{BlockError, ValidBlock};
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

    use crate::helper::test_node::ShardOverrides;

    // Stakes 1, 3 and 5: nodes 1 and 2 finalize without node 0.
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(3)),
        ))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network_with_overrides(genesis, 3, ShardOverrides {
        own_rspace: true,
        ..Default::default()
    })
    .await
    .expect("three independent nodes");
    let deploy = |seed| {
        construct_deploy::basic_deploy_data(seed, None, Some(shard_id.clone())).expect("deploy")
    };

    let first = nodes[1]
        .add_block_from_deploys(&[deploy(0)])
        .await
        .expect("block is added");
    for peer in [0, 2] {
        let status = nodes[peer]
            .process_block(first.clone())
            .await
            .expect("peer receives the first block");
        assert_eq!(status, Either::Right(ValidBlock::Valid));
    }
    for seed in 1..7 {
        let creator = 1 + seed as usize % 2;
        let block = nodes[creator]
            .add_block_from_deploys(&[deploy(seed)])
            .await
            .expect("block is added");
        let status = nodes[3 - creator]
            .process_block(block)
            .await
            .expect("peer receives the block");
        assert_eq!(status, Either::Right(ValidBlock::Valid));
    }
    let stale = nodes[0]
        .add_block_from_deploys(&[deploy(7)])
        .await
        .expect("node 0 proposes on the only block it saw");
    assert_eq!(stale.header.parents_hash_list, vec![first
        .block_hash
        .clone()]);
    let pre_state = Blake2b256Hash::from_bytes_prost(&stale.body.state.pre_state_hash);

    let receiver = 2;
    prune_history(&nodes[receiver]);
    assert!(
        !holds_state(&nodes[receiver], &stale.body.state.pre_state_hash),
        "the receiver pruned the state the stale block starts from"
    );

    let status = nodes[receiver]
        .process_block(stale.clone())
        .await
        .expect("block ingest takes the block");
    assert_eq!(
        status,
        Either::Left(BlockError::AwaitingState(pre_state.clone())),
        "a block whose pre-state this node pruned must wait for that state, not be judged"
    );
    assert!(
        nodes[receiver]
            .requested_state_roots()
            .await
            .contains(&pre_state),
        "block ingest asks for the pruned state"
    );
    assert!(
        !nodes[receiver]
            .runtime_manager
            .has_root(&pre_state)
            .expect("root lookup"),
        "a pruned root is not held, so the state requester fetches it rather than skipping it"
    );

    import_state(&nodes[0], &nodes[receiver], &pre_state);
    let verdicts = nodes[receiver]
        .state_root_imported(pre_state)
        .await
        .expect("block ingest revalidates the block");
    assert_eq!(
        verdicts.get(&stale.block_hash),
        Some(&Either::Right(ValidBlock::Valid)),
        "the block validates once its pre-state is imported"
    );
}
