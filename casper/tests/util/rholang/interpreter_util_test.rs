// See casper/src/test/scala/coop/rchain/casper/util/rholang/InterpreterUtilTest.scala

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): the offered block step retires, so the tests insert no block. It was:
// git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '6,10p'
use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): the pending candidates, the block store and the indexed DAG of the offered
// block step, which retires. Restore:
// git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '11,15p'
use casper::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
use casper::rust::errors::CasperError;
use casper::rust::util::rholang::interpreter_util;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): the system deploys of the offered block step, which retires. Restore:
// git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '20,20p'
use casper::rust::util::{construct_deploy, proto_util, rspace_util};
// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5; plan
// section 8.4): the tests play and replay offers on the protocol-6 executor and read the records of
// protocol-6 blocks.
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome};
use casper::rust::v6::executor::{EnvelopeExecutor, ExecutedBlock};
use casper::rust::v6::record::ExecutionRecord;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use dashmap::{DashMap, DashSet};
use models::rhoapi::PCost;
use models::rust::block::state_hash::StateHash;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData, ProcessedDeploy};
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::history::Either;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the U256 price of the offered builders.
use shared::rust::u256::U256;

use crate::helper::block_dag_storage_fixture::{with_genesis, with_storage};
use crate::helper::block_generator;
// Added by DR-134 (DR-66 item 1): offered deploys. The legacy builder stays
// for the tests that need gap G2, the legacy-limit tests and the synthetic
// fixtures.
use crate::helper::offered_deploy;
use crate::helper::offered_deploy::OfferedDeploy;
use crate::helper::test_node::TestNode;
// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5; plan
// section 8.4): the records of protocol-6 blocks.
use crate::helper::v6_network;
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

    // Disabled by DR-134 (DR-65, gap G2): the tests of several deploys in one
    // block now build offers with `create_offered_deploys`,
    // `create_offered_deploys_now` and `create_offered_deploys_now_with_shard`
    // below. Protocol 6 refuses the body-only deploys that these three legacy
    // builders sign, and no other test calls them.
    // Unchanged by the dev merge of 2026-11-18 (DR-138, P-SEED): dev gives each
    // body-only deploy of `create_deploys` its own timestamp, because body-only
    // deploys with one key, timestamp and valid-after block share their names.
    // An offer seeds its names from its identity, so the offered builders below
    // keep the given timestamp.
    // // Helper function to create deploys from Rholang source code with timestamp and shard_id
    // // Note: Used in tests that need to create blocks with specific timestamps (e.g., Test #1)
    // // This wraps ConstructDeploy.sourceDeploy(..., timestamp, ..., shardId)
    // fn create_deploys(
    //     sources: Vec<&str>,
    //     timestamp: i64,
    //     shard_id: String,
    // ) -> Vec<Signed<DeployData>> {
    //     sources
    //         .into_iter()
    //         .map(|source| {
    //             construct_deploy::source_deploy(
    //                 source.to_string(),
    //                 timestamp,
    //                 None,
    //                 None,
    //                 Some(construct_deploy::DEFAULT_SEC.clone()),
    //                 None,
    //                 Some(shard_id.clone()),
    //             )
    //             .unwrap()
    //         })
    //         .collect()
    // }
    //
    // // Helper function to create deploys from Rholang source code without timestamp
    // // Note: Wraps ConstructDeploy.sourceDeployNow(source, sec) where sec defaults to DEFAULT_SEC if None
    // // Scala: def sourceDeployNow(source: String, sec: PrivateKey = defaultSec, ...)
    // fn create_deploys_now(sources: Vec<&str>, sec: Option<PrivateKey>) -> Vec<Signed<DeployData>> {
    //     sources
    //         .into_iter()
    //         .map(|source| {
    //             construct_deploy::source_deploy_now(
    //                 source.to_string(),
    //                 Some(
    //                     sec.clone()
    //                         .unwrap_or_else(|| construct_deploy::DEFAULT_SEC.clone()),
    //                 ),
    //                 None,
    //                 None,
    //             )
    //             .unwrap()
    //         })
    //         .collect()
    // }
    //
    // // Like `create_deploys_now`, but threads the genesis shard identifier
    // // through to each deploy. Required by tests that submit the deploys to
    // // the full block-production/validation path (`add_block_from_deploys`),
    // // which rejects blocks whose deploys do not carry the shard's root
    // // identifier (`Validate::shard_identifier`, InvalidShardId). The
    // // shard-less `create_deploys_now` is fine only for tests that feed the
    // // interpreter checkpoint directly (which does not run shard validation).
    // fn create_deploys_now_with_shard(
    //     sources: Vec<&str>,
    //     sec: Option<PrivateKey>,
    //     shard_id: String,
    // ) -> Vec<Signed<DeployData>> {
    //     sources
    //         .into_iter()
    //         .map(|source| {
    //             construct_deploy::source_deploy_now(
    //                 source.to_string(),
    //                 Some(
    //                     sec.clone()
    //                         .unwrap_or_else(|| construct_deploy::DEFAULT_SEC.clone()),
    //                 ),
    //                 None,
    //                 Some(shard_id.clone()),
    //             )
    //             .expect("failed to create deploy with shard")
    //         })
    //         .collect()
    // }

    // Added by DR-134 (DR-65, gap G2): `create_deploys` with offers. Every
    // offer of the list takes the given timestamp, as in `create_deploys`, so
    // two offers of one list must differ in their terms: an offer with the
    // signer, the term and the timestamp of another one is the same envelope.
    fn create_offered_deploys(
        sources: Vec<&str>,
        timestamp: i64,
        shard_id: String,
    ) -> Vec<OfferedDeploy> {
        sources
            .into_iter()
            .map(|source| {
                offered_deploy::source_deploy(
                    source.to_string(),
                    timestamp,
                    None,
                    None,
                    Some(offered_deploy::DEFAULT_SEC.clone()),
                    None,
                    Some(shard_id.clone()),
                )
                .expect("failed to create an offered deploy")
            })
            .collect()
    }

    // Added by DR-134 (DR-65, gap G2): `create_deploys_now_with_shard` with
    // offers.
    fn create_offered_deploys_now_with_shard(
        sources: Vec<&str>,
        sec: Option<PrivateKey>,
        shard_id: String,
    ) -> Vec<OfferedDeploy> {
        sources
            .into_iter()
            .map(|source| {
                offered_deploy::source_deploy_now(
                    source.to_string(),
                    Some(
                        sec.clone()
                            .unwrap_or_else(|| offered_deploy::DEFAULT_SEC.clone()),
                    ),
                    None,
                    Some(shard_id.clone()),
                )
                .expect("failed to create an offered deploy with shard")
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
                bonds_map: HashMap::new(),
                active_validators: Vec::new(),
            },
            chain_id: BlockHash::default(),
        }
    }

    // Added by DR-134 (DR-66 item 1): `create_deploys_now` with offered deploys.
    fn create_offered_deploys_now(
        sources: Vec<&str>,
        sec: Option<PrivateKey>,
    ) -> Vec<OfferedDeploy> {
        sources
            .into_iter()
            .map(|source| {
                offered_deploy::source_deploy_now(
                    source.to_string(),
                    Some(
                        sec.clone()
                            .unwrap_or_else(|| offered_deploy::DEFAULT_SEC.clone()),
                    ),
                    None,
                    None,
                )
                .expect("failed to create an offered deploy")
            })
            .collect()
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5
    // and Q5; plan section 8.4): `mk_offered_casper_snapshot` and `step_offered`, the offered
    // checkpoint of a block on its parents and its insert into the DAG. The multi-parent tests run
    // on a protocol-6 network. Restore:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '277,328p'

    // Scala: def computeDeployCosts(...): Task[Seq[PCost]] =
    //   for {
    //     computeResult <- computeDeploysCheckpoint[Task](Seq(genesis), deploy, dag, runtimeManager)
    //     Right((_, _, processedDeploys, _, _)) = computeResult
    //   } yield processedDeploys.map(_.cost)
    // Changed by DR-134 (DR-65, gap G2): the deploys are offers, which one
    // offered checkpoint runs as a batch. The cost of an offer is its native
    // cost (its COMMs and its stored bytes).
    // async fn compute_deploy_costs(
    //     &self,
    //     runtime_manager: &mut RuntimeManager,
    //     dag: KeyValueDagRepresentation,
    //     block_store: &mut KeyValueBlockStore,
    //     deploys: Vec<Signed<DeployData>>,
    // ) -> Result<Vec<PCost>, CasperError> {
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the offered checkpoint retires. One protocol-6 block on the executor runs
    // the offers on the genesis post-state (the seam), and the cost of an offer is the phlo of its
    // run, its COMMs and its stored bytes. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '345,371p'
    async fn compute_deploy_costs(
        &self,
        runtime_manager: &RuntimeManager,
        deploys: Vec<OfferedDeploy>,
    ) -> Result<Vec<PCost>, CasperError> {
        let played = self
            .execute_offers(runtime_manager, deploys, self.block_data(0, 0))
            .await?;
        let mut costs = Vec::with_capacity(played.runs.len());
        for run in &played.runs {
            costs.push(PCost {
                cost: run.phlo_used(),
            });
        }
        Ok(costs)
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the offered checkpoint of a batch of offers under the adopted policy of
    // the test genesis. The tests run their offers on the protocol-6 executor below. Restore:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '373,452p'

    // Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4; the user's ruling of 2026-11-29): the block data of a block of the first
    // validator; the play of offers as one protocol-6 block on a pre-state (the genesis post-state
    // unless one is named), which reads its meter policy at that state; the replay of a played
    // block from its recorded runs and gate entries; a chain of blocks, each played on the root
    // that the block before it settles at and replayed to the root of its play; and the record of a
    // protocol-6 block of a standalone node, which the node fixes after a finalizing stake orders
    // the block.
    fn block_data(&self, block_number: i64, seq_num: i32) -> BlockData {
        BlockData {
            time_stamp: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .expect("the clock is after the epoch")
                .as_millis() as i64,
            block_number,
            sender: self.genesis_context.validator_pks()[0].clone(),
            seq_num,
        }
    }

    async fn execute_offers(
        &self,
        runtime_manager: &RuntimeManager,
        deploys: Vec<OfferedDeploy>,
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        let pre_state = proto_util::post_state_hash(&self.genesis_context.genesis_block);
        self.execute_offers_on(runtime_manager, &pre_state, deploys, block_data)
            .await
    }

    async fn execute_offers_on(
        &self,
        runtime_manager: &RuntimeManager,
        pre_state: &StateHash,
        deploys: Vec<OfferedDeploy>,
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        let mut envelopes = Vec::with_capacity(deploys.len());
        envelopes.extend(deploys.into_iter().map(|deploy| deploy.envelope));
        EnvelopeExecutor::new(Arc::new(runtime_manager.clone()), 2)
            .execute(pre_state, envelopes, block_data)
            .await
    }

    async fn replay_offers(
        &self,
        runtime_manager: &RuntimeManager,
        played: &ExecutedBlock,
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        let pre_state = proto_util::post_state_hash(&self.genesis_context.genesis_block);
        self.replay_offers_on(runtime_manager, &pre_state, played, block_data)
            .await
    }

    async fn replay_offers_on(
        &self,
        runtime_manager: &RuntimeManager,
        pre_state: &StateHash,
        played: &ExecutedBlock,
        block_data: BlockData,
    ) -> Result<ExecutedBlock, CasperError> {
        EnvelopeExecutor::new(Arc::new(runtime_manager.clone()), 2)
            .replay(
                pre_state,
                played.processed.clone(),
                &played.gate.entries,
                block_data,
            )
            .await
    }

    async fn execute_chain(
        &self,
        runtime_manager: &RuntimeManager,
        blocks: Vec<Vec<OfferedDeploy>>,
        first_block_number: i64,
    ) -> Vec<ExecutedBlock> {
        let mut pre_state = proto_util::post_state_hash(&self.genesis_context.genesis_block);
        let mut played_blocks = Vec::with_capacity(blocks.len());
        for (block_number, deploys) in (first_block_number..).zip(blocks) {
            let seq_num = i32::try_from(block_number).expect("a test block number fits in i32");
            let block_data = self.block_data(block_number, seq_num);
            let played = self
                .execute_offers_on(runtime_manager, &pre_state, deploys, block_data.clone())
                .await
                .expect("the protocol-6 block executes");
            let replayed = self
                .replay_offers_on(runtime_manager, &pre_state, &played, block_data)
                .await
                .expect("the played block replays");
            assert_eq!(
                replayed.settled_root, played.settled_root,
                "State hash should match computed hash for block {}",
                block_number
            );
            pre_state = played.settled_root.clone();
            played_blocks.push(played);
        }
        played_blocks
    }

    async fn record_of(node: &mut TestNode, block: &BlockMessage) -> BlockRecord {
        v6_network::records_of(std::slice::from_mut(node), &block.block_hash)
            .await
            .into_iter()
            .next()
            .expect("a standalone node holds the record")
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_compute_the_final_post_state_of_a_chain_properly() {
    let time = 0i64;

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the standalone node builds protocol-6 blocks, and the record of a block,
    // which holds its post-state, exists only after a finalizing stake orders the block. So the
    // genesis bonds one validator, the node. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '459,459p'
    let ctx = TestContext::new_with_validators(1).await;
    let shard_id = ctx.genesis_context.genesis_block.shard_id.clone();

    let mut node = TestNode::standalone(ctx.genesis_context)
        .await
        .expect("Failed to create standalone node");

    // Changed by DR-134 (DR-65, gap G2): each block carries a batch of offers
    // of one signer (DEFAULT_SEC), as dev's blocks carry deploys of that
    // signer. Every COMM of the chain is between deploys of that signer. Each
    // block keeps dev's timestamp, and the terms of one block differ, so no
    // two offers are the same envelope.
    // let b0_deploys = TestContext::create_deploys(
    //     vec!["@1!(1)", "@2!(2)", "for(@a <- @1){ @123!(5 * a) }"],
    //     time + 1,
    //     shard_id.clone(),
    // );
    //
    // let b1_deploys = TestContext::create_deploys(
    //     vec!["@1!(1)", "for(@a <- @2){ @456!(5 * a) }"],
    //     time + 2,
    //     shard_id.clone(),
    // );
    //
    // let b2_deploys = TestContext::create_deploys(
    //     vec!["for(@a <- @123 & @b <- @456){ @1!(a + b) }"],
    //     time + 3,
    //     shard_id.clone(),
    // );
    //
    // let b3_deploys = TestContext::create_deploys(vec!["@7!(7)"], time + 4, shard_id.clone());
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): each run of a protocol-6 block runs on the pre-state of the block, so a
    // receive does not find a send of its own block, and the two clash. b0's receive moves to the
    // next block, b0_receive, with b0's timestamp, so each receive of the chain finds its send at
    // the pre-state of its block. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '490,494p'
    let b0_deploys =
        TestContext::create_offered_deploys(vec!["@1!(1)", "@2!(2)"], time + 1, shard_id.clone());

    let b0_receive_deploys = TestContext::create_offered_deploys(
        vec!["for(@a <- @1){ @123!(5 * a) }"],
        time + 1,
        shard_id.clone(),
    );

    let b1_deploys = TestContext::create_offered_deploys(
        vec!["@1!(1)", "for(@a <- @2){ @456!(5 * a) }"],
        time + 2,
        shard_id.clone(),
    );

    let b2_deploys = TestContext::create_offered_deploys(
        vec!["for(@a <- @123 & @b <- @456){ @1!(a + b) }"],
        time + 3,
        shard_id.clone(),
    );

    let b3_deploys =
        TestContext::create_offered_deploys(vec!["@7!(7)"], time + 4, shard_id.clone());

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): b0's receive is in the block b0_receive. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '511,523p'
    /*
     * DAG Looks like this:
     *
     *          b3
     *           |
     *          b2
     *           |
     *          b1
     *           |
     *      b0_receive
     *           |
     *          b0
     *           |
     *          genesis
     */

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the body of a protocol-6 block holds no post-state of its offers. The
    // post-state of a block is the post-root of its record, and b0's post-state is the one after
    // b0_receive, which holds b0's receive. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '525,546p'
    let _b0 = node
        .add_block_from_deploys(&b0_deploys)
        .await
        .expect("Failed to add b0");

    let b0_receive = node
        .add_block_from_deploys(&b0_receive_deploys)
        .await
        .expect("Failed to add b0_receive");

    let b1 = node
        .add_block_from_deploys(&b1_deploys)
        .await
        .expect("Failed to add b1");

    let _b2 = node
        .add_block_from_deploys(&b2_deploys)
        .await
        .expect("Failed to add b2");

    let b3 = node
        .add_block_from_deploys(&b3_deploys)
        .await
        .expect("Failed to add b3");

    let b3_hash = TestContext::record_of(&mut node, &b3)
        .await
        .post_root()
        .clone();
    let b0_hash = TestContext::record_of(&mut node, &b0_receive)
        .await
        .post_root()
        .clone();
    let b1_hash = TestContext::record_of(&mut node, &b1)
        .await
        .post_root()
        .clone();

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

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): no protocol-6 block merges the states of its parents. The test runs on a
// protocol-6 network, where the engine executes the envelopes of both parents before those of the
// child, and the join `for(@a <- @123 & @b <- @456)` of b3 fires across the effects of its two
// parents b1 and b2. It was:
// git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '577,580p'
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_merge_histories_in_case_of_multiple_parents() {
    // A full 2-validator network: both validators propose (b1, b2) before b3,
    // so under multi-parent merging b3's parents are exactly {b1, b2}. With the
    // default (4-validator) genesis, the two bonded-but-absent validators would
    // each contribute the genesis block, giving b3 a third parent.
    let ctx = TestContext::new_with_validators(2).await;
    let shard_id = ctx.genesis_context.genesis_block.shard_id.clone();

    // Changed by DR-134 (DR-65, gap G2): each block carries a batch of offers.
    // The signers stay dev's signers: b1 and b2 are siblings, and two sibling
    // offers of one signer share that signer's cost cursors (DR-119), so the
    // merge would keep only one of them. So the join of b3 (DEFAULT_SEC)
    // consumes the datum on @456 that a deploy of DEFAULT_SEC2 produced in b1.
    // That COMM needs the funding of the other signer, which is gap G3 (DR-68).
    // Until G3, the proposer rejects the offer of b3 ("measured funding case
    // has no feasible signed assignment", `family_selection.rs`), and the
    // creation of b3 returns `NoNewDeploys`.
    // Changed by G3 (DR-135): the owner purse of DEFAULT_SEC2 now funds the
    // share of its datum in that COMM, so b3 is created and merges both
    // histories, as on dev.
    // let b1_deploys = TestContext::create_deploys_now_with_shard(
    //     vec!["@5!(5)", "@2!(2)", "for(@a <- @2){ @456!(5 * a) }"],
    //     Some(construct_deploy::DEFAULT_SEC2.clone()),
    //     shard_id.clone(),
    // );
    //
    // let b2_deploys = TestContext::create_deploys_now_with_shard(
    //     vec!["@1!(1)", "for(@a <- @1){ @123!(5 * a) }"],
    //     None, // uses default key
    //     shard_id.clone(),
    // );
    //
    // let b3_deploys = TestContext::create_deploys_now_with_shard(
    //     vec!["for(@a <- @123 & @b <- @456){ @1!(a + b) }"],
    //     None, // uses default key
    //     shard_id.clone(),
    // );
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5
    // and Q5; plan section 8.4): each run of a protocol-6 block runs on the pre-state of the block,
    // so a receive does not find a send of its own block. The sends of b1 and b2 move to their
    // common parent b0, with their signers. The receive of b1 makes the datum on @456, the receive
    // of b2 makes the datum on @123, and the join of b3 receives both. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '619,629p'
    let mut b0_deploys = TestContext::create_offered_deploys_now_with_shard(
        vec!["@2!(2)"],
        Some(offered_deploy::DEFAULT_SEC2.clone()),
        shard_id.clone(),
    );
    let b0_default_key_deploys = TestContext::create_offered_deploys_now_with_shard(
        vec!["@1!(1)"],
        None, // uses default key
        shard_id.clone(),
    );
    b0_deploys.extend(b0_default_key_deploys);

    let b1_deploys = TestContext::create_offered_deploys_now_with_shard(
        vec!["@5!(5)", "for(@a <- @2){ @456!(5 * a) }"],
        Some(offered_deploy::DEFAULT_SEC2.clone()),
        shard_id.clone(),
    );

    let b2_deploys = TestContext::create_offered_deploys_now_with_shard(
        vec!["for(@a <- @1){ @123!(5 * a) }"],
        None, // uses default key
        shard_id.clone(),
    );

    let b3_deploys = TestContext::create_offered_deploys_now_with_shard(
        vec!["for(@a <- @123 & @b <- @456){ @1!(a + b) }"],
        None, // uses default key
        shard_id.clone(),
    );

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5
    // and Q5; plan section 8.4): the nodes run the protocol-6 engine. Node 0 proposes b0 to both
    // nodes. Node 0 proposes b1 and node 1 proposes b2 before either node holds the block of the
    // other, so b1 and b2 are siblings, and node 0 proposes b3 after every node holds both. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '637,657p'
    /*
     * DAG Looks like this:
     *
     *        b3
     *        |   \
     *        b1    b2
     *         \    /
     *          b0
     *           |
     *         genesis
     */

    let mut nodes = TestNode::create_network(ctx.genesis_context, 2, None, None, None, None)
        .await
        .expect("a two-node network starts");

    v6_network::propose_and_broadcast(&mut nodes, 0, &b0_deploys).await;
    let b1 = v6_network::propose(&nodes[0], &b1_deploys).await;
    let b2 = v6_network::propose(&nodes[1], &b2_deploys).await;
    v6_network::broadcast(&mut nodes, &b1).await;
    v6_network::broadcast(&mut nodes, &b2).await;
    let b3 = v6_network::propose_and_broadcast(&mut nodes, 0, &b3_deploys).await;

    let b3_parents: HashSet<_> = b3.header.parents_hash_list.iter().cloned().collect();
    let expected_parents: HashSet<_> = vec![b1.block_hash.clone(), b2.block_hash.clone()]
        .into_iter()
        .collect();
    assert_eq!(b3_parents, expected_parents);

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5
    // and Q5; plan section 8.4): the body of a protocol-6 block holds no post-state of its
    // envelopes. The post-state of b3 is the post-root of its record, which every node fixes after
    // a finalizing stake orders b3. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '665,665p'
    let records = v6_network::records_of(&mut nodes, &b3.block_hash).await;
    let b3_hash = records[0].post_root().clone();
    let b3_ch5 =
        rspace_util::get_data_at_public_channel(&b3_hash, 5, &nodes[0].runtime_manager).await;
    assert_eq!(b3_ch5, vec!["5"]);

    let b3_ch1 =
        rspace_util::get_data_at_public_channel(&b3_hash, 1, &nodes[0].runtime_manager).await;
    assert_eq!(b3_ch1, vec!["15"]);
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): the registry insert sends its URI on the public channel `uri_channel`, so
// the join of a child of two inserting blocks receives the effects of both parents. It was:
// git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '675,681p'
fn registry_insert(uri_channel: i64) -> String {
    format!(
        r#"
new ri(`rho:registry:insertArbitrary`) in {{
  new X, Y in {{
    ri!(*X, *Y) |
    for (@uri <- Y) {{ @{uri_channel}!(uri) }}
  }}
}}
"#
    )
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): no protocol-6 block merges the states of its parents, and no node
// validates a child by a merge of the histories of its parents. The test runs on a protocol-6
// network of the two validators. Node 0 proposes b1 and node 1 proposes b2 before either node holds
// the block of the other, so b1 and b2 are siblings, and node 0 proposes b3 after every node holds
// both. Each parent runs a registry insert that sends its URI on a public channel, and the join of
// b3 receives both URIs, because the engine executes the envelopes of both parents before those of
// the child. Every node fixes the same post-state of b3. It was:
// git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '683,834p'
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_merge_histories_in_case_of_multiple_parents_with_complex_contract(
) {
    let b1_deploy = offered_deploy::source_deploy_now(registry_insert(1), None, None, None)
        .expect("offer b1 builds");
    let b2_deploy = offered_deploy::source_deploy_now(
        registry_insert(2),
        Some(offered_deploy::DEFAULT_SEC2.clone()),
        None,
        None,
    )
    .expect("offer b2 builds");
    let b3_deploy = offered_deploy::source_deploy_now(
        "for(@left <- @1 & @right <- @2){ @3!(left != right) }".to_string(),
        None,
        None,
        None,
    )
    .expect("offer b3 builds");

    /*
     * DAG Looks like this:
     *
     *           b3
     *          /  \
     *        b1    b2
     *         \    /
     *         genesis
     */

    let ctx = TestContext::new_with_validators(2).await;
    let mut nodes = TestNode::create_network(ctx.genesis_context, 2, None, None, None, None)
        .await
        .expect("a two-node network starts");

    let b1 = v6_network::propose(&nodes[0], &[b1_deploy]).await;
    let b2 = v6_network::propose(&nodes[1], &[b2_deploy]).await;
    v6_network::broadcast(&mut nodes, &b1).await;
    v6_network::broadcast(&mut nodes, &b2).await;
    let b3 = v6_network::propose_and_broadcast(&mut nodes, 0, &[b3_deploy]).await;

    let b3_parents: HashSet<_> = b3.header.parents_hash_list.iter().cloned().collect();
    let expected_parents: HashSet<_> = vec![b1.block_hash.clone(), b2.block_hash.clone()]
        .into_iter()
        .collect();
    assert_eq!(b3_parents, expected_parents);

    let records = v6_network::records_of(&mut nodes, &b3.block_hash).await;
    let b3_hash = records[0].post_root().clone();
    assert!(
        records.iter().all(|record| record.post_root() == &b3_hash),
        "every node fixes the same post-state of b3"
    );
    let b3_ch3 =
        rspace_util::get_data_at_public_channel(&b3_hash, 3, &nodes[0].runtime_manager).await;
    assert_eq!(b3_ch3, vec!["true"]);
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5 and
// Q5; plan section 8.4): no protocol-6 block merges the states of its parents, and no node
// validates a child by a merge of the histories of its parents. The test runs on a protocol-6
// network of the two validators. Node 0 proposes b1 to both nodes. Then node 1 proposes b2, and
// node 0 proposes b3 and b4 before either node holds the blocks of the other, so the branches b2
// and b3-b4 have uneven lengths. After every node holds every block, node 0 proposes b5, the child
// of b2 and b4. Each of b1 to b4 runs a registry insert that sends its URI on a public channel, and
// the join of b5 receives the URIs of both parents, because the engine executes the envelopes of
// both branches before those of the child. The terms of the blocks differ, so no two blocks hold
// one envelope. Every node fixes the same post-state of b5. It was:
// git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '836,1076p'
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_block_checkpoint_should_merge_histories_in_case_of_multiple_parents_uneven_histories(
) {
    let b1_deploy = offered_deploy::source_deploy_now(registry_insert(1), None, None, None)
        .expect("offer b1 builds");
    let b2_deploy = offered_deploy::source_deploy_now(
        registry_insert(2),
        Some(offered_deploy::DEFAULT_SEC2.clone()),
        None,
        None,
    )
    .expect("offer b2 builds");
    let b3_deploy = offered_deploy::source_deploy_now(registry_insert(3), None, None, None)
        .expect("offer b3 builds");
    let b4_deploy = offered_deploy::source_deploy_now(registry_insert(4), None, None, None)
        .expect("offer b4 builds");
    let b5_deploy = offered_deploy::source_deploy_now(
        "for(@left <- @2 & @right <- @4){ @5!(left != right) }".to_string(),
        None,
        None,
        None,
    )
    .expect("offer b5 builds");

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

    let ctx = TestContext::new_with_validators(2).await;
    let mut nodes = TestNode::create_network(ctx.genesis_context, 2, None, None, None, None)
        .await
        .expect("a two-node network starts");

    v6_network::propose_and_broadcast(&mut nodes, 0, &[b1_deploy]).await;
    let b2 = v6_network::propose(&nodes[1], &[b2_deploy]).await;
    v6_network::broadcast(&mut nodes[1..], &b2).await;
    let b3 = v6_network::propose(&nodes[0], &[b3_deploy]).await;
    v6_network::broadcast(&mut nodes[..1], &b3).await;
    let b4 = v6_network::propose(&nodes[0], &[b4_deploy]).await;
    v6_network::broadcast(&mut nodes[..1], &b4).await;
    v6_network::broadcast(&mut nodes[..1], &b2).await;
    v6_network::broadcast(&mut nodes[1..], &b3).await;
    v6_network::broadcast(&mut nodes[1..], &b4).await;
    let b5 = v6_network::propose_and_broadcast(&mut nodes, 0, &[b5_deploy]).await;

    let b5_parents: HashSet<_> = b5.header.parents_hash_list.iter().cloned().collect();
    let expected_parents: HashSet<_> = vec![b2.block_hash.clone(), b4.block_hash.clone()]
        .into_iter()
        .collect();
    assert_eq!(b5_parents, expected_parents);

    let records = v6_network::records_of(&mut nodes, &b5.block_hash).await;
    let b5_hash = records[0].post_root().clone();
    assert!(
        records.iter().all(|record| record.post_root() == &b5_hash),
        "every node fixes the same post-state of b5"
    );
    let b5_ch5 =
        rspace_util::get_data_at_public_channel(&b5_hash, 5, &nodes[0].runtime_manager).await;
    assert_eq!(b5_ch5, vec!["true"]);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn compute_deploys_checkpoint_should_aggregate_cost_of_deploying_rholang_programs_within_the_block(
) {
    //reference costs
    //deploy each Rholang program separately and record its cost

    // Changed by DR-134 (DR-65, gap G2): offers of one signer (DEFAULT_SEC).
    // The offered builders sign the offer limit and the schedule price, so the
    // legacy limit and price arguments have no effect. The cost of each offer
    // is its native cost, its COMMs and its stored bytes.
    // let deploy1 = construct_deploy::source_deploy_now_full(
    let deploy1 = offered_deploy::source_deploy_now_full(
        "@1!(Nil)".to_string(),
        Some(1000000),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered helper takes a U256
        // price, the token amount of dev's builder (it was an integer).
        // Some((1).into()),
        Some(U256::ONE),
        None,
        None,
        None,
    )
    .expect("offer 1 builds");

    // Changed by DR-134 (DR-65, gap G2): an offer of the same signer.
    // let deploy2 = construct_deploy::source_deploy_now_full(
    let deploy2 = offered_deploy::source_deploy_now_full(
        "@3!([1,2,3,4])".to_string(),
        Some(1000000),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered helper takes a U256
        // price, the token amount of dev's builder (it was an integer).
        // Some((1).into()),
        Some(U256::ONE),
        None,
        None,
        None,
    )
    .expect("offer 2 builds");

    // Changed by DR-134 (DR-65, gap G2): an offer of the same signer.
    // let deploy3 = construct_deploy::source_deploy_now_full(
    let deploy3 = offered_deploy::source_deploy_now_full(
        "for(@x <- @0) { @4!(x.toByteArray()) }".to_string(),
        Some(1000000),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered helper takes a U256
        // price, the token amount of dev's builder (it was an integer).
        // Some((1).into()),
        Some(U256::ONE),
        None,
        None,
        None,
    )
    .expect("offer 3 builds");

    let ctx = TestContext::new().await;
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the costs come from the protocol-6 executor on the genesis post-state,
    // which reads no DAG and no block store; the node gives its runtime manager. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1133,1182p'
    let node = TestNode::standalone(ctx.genesis_context.clone())
        .await
        .expect("Failed to create standalone node");

    let cost1 = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy1.clone()])
        .await
        .expect("the cost of offer 1");

    let cost2 = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy2.clone()])
        .await
        .expect("the cost of offer 2");

    let cost3 = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy3.clone()])
        .await
        .expect("the cost of offer 3");

    let mut acc_costs_sep = Vec::new();
    acc_costs_sep.extend(cost1);
    acc_costs_sep.extend(cost2);
    acc_costs_sep.extend(cost3);

    let acc_cost_batch = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy1, deploy2, deploy3])
        .await
        .expect("the costs of the batch");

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
    // Changed by DR-134 (DR-65, gap G2): offers of one signer (DEFAULT_SEC).
    // let deploy1 =
    //     construct_deploy::source_deploy_now("@1!(Nil)".to_string(), None, None, None).unwrap();
    //
    // let deploy2 =
    //     construct_deploy::source_deploy_now("@2!([1,2,3,4])".to_string(), None, None, None)
    //         .unwrap();
    let deploy1 = offered_deploy::source_deploy_now("@1!(Nil)".to_string(), None, None, None)
        .expect("offer 1 builds");

    let deploy2 = offered_deploy::source_deploy_now("@2!([1,2,3,4])".to_string(), None, None, None)
        .expect("offer 2 builds");

    let ctx = TestContext::new().await;
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the costs come from the protocol-6 executor on the genesis post-state,
    // which reads no DAG and no block store; the node gives its runtime manager. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1227,1254p'
    let node = TestNode::standalone(ctx.genesis_context.clone())
        .await
        .expect("Failed to create standalone node");

    let cost1 = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy1.clone()])
        .await
        .expect("the cost of offer 1");

    let cost2 = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy2.clone()])
        .await
        .expect("the cost of offer 2");

    // A deploy whose program throws is still processed: it yields a
    // `ProcessedDeploy` with `is_failed = true` and a recorded cost (the
    // phlogiston consumed up to the point of the error). Therefore a batch of
    // three deploys — even when one of them throws — produces three cost
    // entries, and the failing deploy's cost is the same whether it runs alone
    // or alongside the others (the deploys act on independent channels). Include
    // the failing deploy's standalone cost in the reference set so the
    // batch-vs-separate comparison covers all three deploys.
    // Changed by DR-134 (DR-65, gap G2): an offer of the same signer. A user
    // failure of an offer stays in its batch as a charged failure.
    // let deploy_err =
    //     construct_deploy::source_deploy_now(r#"@3!("a" + 3)"#.to_string(), None, None, None)
    //         .expect("failed to create erroring deploy");
    let deploy_err =
        offered_deploy::source_deploy_now(r#"@3!("a" + 3)"#.to_string(), None, None, None)
            .expect("failed to create erroring deploy");

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the cost from the protocol-6 executor. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1273,1281p'
    let cost_err = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy_err.clone()])
        .await
        .expect("failed to compute standalone cost of erroring deploy");

    let mut acc_costs_sep = Vec::new();
    acc_costs_sep.extend(cost1);
    acc_costs_sep.extend(cost2);
    acc_costs_sep.extend(cost_err);

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the costs from the protocol-6 executor. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1288,1293p'
    let acc_cost_batch = ctx
        .compute_deploy_costs(&node.runtime_manager, vec![deploy1, deploy2, deploy_err])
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the test plays and replays the offers on the protocol-6 executor,
        // which reads its meter policy at the pre-state, so the test borrows only the runtime
        // manager and adopts no policy. It was:
        // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1376,1381p'
        |_block_store, _block_dag_storage, runtime_manager| async move {
            // Changed by DR-134 (DR-65, gap G2): a batch of eight offers of one
            // signer (DEFAULT_SEC), so every COMM of the block is between
            // deploys of that signer.
            // let deploys = TestContext::create_deploys_now(
            let deploys = TestContext::create_offered_deploys_now(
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

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4; the user's ruling of 2026-11-29): protocol 6 has no
            // offered checkpoint and no offered replay of a block. Each run of a protocol-6 block
            // runs on the block's pre-state, and the merge keeps a run only when its footprint
            // clashes with no run kept before it (executor.rs merge, footprint.rs), so a receive
            // that meets a send of its own block is conflicted. The sends go in one block, and each
            // receive goes in a later block of its own, so every run of the chain completes. Each
            // block replays to the root of its play. It was:
            // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1400,1525p'
            let mut sends = deploys;
            let second_receive = sends.pop().expect("the batch has eight offers");
            let first_receive = sends.pop().expect("the batch has eight offers");
            // Changed by the ca-canary merge of 2026-11-28 (D.1; window step 5, fix F26): each send
            // goes in a block of its own too. The merge of a protocol-6 block conflicts two sends
            // on one channel (four of the five sends on @2 were Conflicted), so only a chain of
            // one-offer blocks completes every run. It was:
            // let played = ctx
            //     .execute_chain(
            //         &runtime_manager,
            //         vec![sends, vec![first_receive], vec![second_receive]],
            //         0,
            //     )
            //     .await;
            let mut blocks = Vec::with_capacity(sends.len() + 2);
            blocks.extend(sends.into_iter().map(|send| vec![send]));
            blocks.push(vec![first_receive]);
            blocks.push(vec![second_receive]);
            let played = ctx.execute_chain(&runtime_manager, blocks, 0).await;
            assert_eq!(
                played
                    .iter()
                    .map(|block| block.processed.len())
                    .sum::<usize>(),
                8,
                "the chain keeps all eight offers"
            );
            for block in &played {
                assert!(
                    block
                        .outcomes
                        .iter()
                        .all(|outcome| *outcome == EnvelopeOutcome::Completed),
                    "every run of the chain completes: {:?}",
                    block.outcomes
                );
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the test plays and replays the offer on the protocol-6 executor,
        // which reads its meter policy at the pre-state, so the test borrows only the runtime
        // manager and adopts no policy. It was:
        // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1537,1542p'
        |_block_store, _block_dag_storage, runtime_manager| async move {
            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploys = TestContext::create_deploys_now(
            let deploys = TestContext::create_offered_deploys_now(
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

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): protocol 6 has no offered checkpoint and no offered
            // replay of a block. The test plays the offer as one protocol-6 block on the genesis
            // post-state and replays the played block from its recorded run and gate entry, and the
            // replay settles at the root of play. It was:
            // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1574,1692p'
            let block_data = ctx.block_data(0, 0);
            let played = ctx
                .execute_offers(&runtime_manager, deploys, block_data.clone())
                .await
                .expect("the protocol-6 block executes");
            let replayed = ctx
                .replay_offers(&runtime_manager, &played, block_data)
                .await
                .expect("the played block replays");
            assert_eq!(
                replayed.settled_root, played.settled_root,
                "State hash should match computed hash"
            );
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_persistent_produce_test_with_causality() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the test plays and replays the offer on the protocol-6 executor,
        // which reads its meter policy at the pre-state, so the test borrows only the runtime
        // manager and adopts no policy. It was:
        // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1704,1709p'
        |_block_store, _block_dag_storage, runtime_manager| async move {
            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploys = TestContext::create_deploys_now(
            let deploys = TestContext::create_offered_deploys_now(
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

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): protocol 6 has no offered checkpoint and no offered
            // replay of a block. The test plays the offer as one protocol-6 block on the genesis
            // post-state and replays the played block from its recorded run and gate entry, and the
            // replay settles at the root of play. It was:
            // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1745,1863p'
            let block_data = ctx.block_data(0, 0);
            let played = ctx
                .execute_offers(&runtime_manager, deploys, block_data.clone())
                .await
                .expect("the protocol-6 block executes");
            let replayed = ctx
                .replay_offers(&runtime_manager, &played, block_data)
                .await
                .expect("the played block replays");
            assert_eq!(
                replayed.settled_root, played.settled_root,
                "State hash should match computed hash"
            );
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_tests_involving_primitives() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the test plays and replays the offer on the protocol-6 executor,
        // which reads its meter policy at the pre-state, so the test borrows only the runtime
        // manager and adopts no policy. It was:
        // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1875,1880p'
        |_block_store, _block_dag_storage, runtime_manager| async move {
            // Changed by DR-134 (DR-66 item 1): an offered deploy.
            // let deploys = TestContext::create_deploys_now(
            let deploys = TestContext::create_offered_deploys_now(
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

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): protocol 6 has no offered checkpoint and no offered
            // replay of a block. The test plays the offer as one protocol-6 block on the genesis
            // post-state and replays the played block from its recorded run and gate entry, and the
            // replay settles at the root of play. It was:
            // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '1912,2030p'
            let block_data = ctx.block_data(0, 0);
            let played = ctx
                .execute_offers(&runtime_manager, deploys, block_data.clone())
                .await
                .expect("the protocol-6 block executes");
            let replayed = ctx
                .replay_offers(&runtime_manager, &played, block_data)
                .await
                .expect("the played block replays");
            assert_eq!(
                replayed.settled_root, played.settled_root,
                "State hash should match computed hash"
            );
        },
    )
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_pass_tests_involving_races() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the test plays and replays the offers on the protocol-6 executor,
        // which reads its meter policy at the pre-state, so the test borrows only the runtime
        // manager and adopts no policy. It was:
        // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2042,2047p'
        |_block_store, _block_dag_storage, runtime_manager| async move {
            for i in 0..=10 {
                // Changed by DR-134 (DR-66 item 1): an offered deploy. Each
                // iteration validates its own child of genesis, and no block
                // merges two of them.
                // let deploys = TestContext::create_deploys_now(
                let deploys = TestContext::create_offered_deploys_now(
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

                // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section
                // 1; review F5; plan section 8.4): protocol 6 has no offered checkpoint and no
                // offered replay of a block. Each iteration plays its offer as one protocol-6 block
                // on the genesis post-state and replays the played block from its recorded run and
                // gate entry, and the replay settles at the root of play, whichever send the race
                // gave to the receive. It was:
                // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2073,2196p'
                let block_data = ctx.block_data(i64::from(i + 1), i + 1);
                let played = ctx
                    .execute_offers(&runtime_manager, deploys, block_data.clone())
                    .await
                    .expect("the protocol-6 block executes");
                let replayed = ctx
                    .replay_offers(&runtime_manager, &played, block_data)
                    .await
                    .expect("the played block replays");
                assert_eq!(
                    replayed.settled_root, played.settled_root,
                    "State hash should match computed hash for iteration {}",
                    i
                );
            }
        },
    )
    .await;
}

// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5; plan
// section 8.4): the replay error of a recorded user log whose events differ from the journal of its
// run.
const RECORDED_LOG_DISCREPANCY: &str =
    "the recorded user log differs from the events of its journal";

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validate_block_checkpoint_should_return_none_for_logs_containing_extra_comm_events() {
    let ctx = TestContext::new().await;

    with_genesis(
        ctx.genesis_context.clone(),
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the test plays and replays the offers on the protocol-6 executor,
        // which reads its meter policy at the pre-state, so the test borrows only the runtime
        // manager and adopts no policy. It was:
        // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2209,2214p'
        |_block_store, _block_dag_storage, runtime_manager| async move {
            // Changed by DR-134 (DR-65, gap G2): two offers in place of one. Dev's
            // block carries one deploy twice, the second copy with the extra
            // events. Replay rejects a batch that repeats a member (O-9) before
            // it reads any deploy log, so that block would fail for the repeat
            // and not for the extra events. The two offers are distinct, and the
            // log of the first one carries the extra events of the second one,
            // as the comment below describes. Both offers have one signer
            // (DEFAULT_SEC).
            // let sources: Vec<String> = (0..1)
            //     .map(|i| format!("for(_ <- @{}){{{ } Nil }} | @{}!({})", i, "", i, i))
            //     .collect();
            // let deploys =
            //     TestContext::create_deploys_now(sources.iter().map(|s| s.as_str()).collect(), None);
            let sources: Vec<String> = (0..2)
                .map(|i| format!("for(_ <- @{}){{{ } Nil }} | @{}!({})", i, "", i, i))
                .collect();
            let deploys = TestContext::create_offered_deploys_now(
                sources.iter().map(|s| s.as_str()).collect(),
                None,
            );

            // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1;
            // review F5; plan section 8.4): protocol 6 has no offered checkpoint and no offered
            // replay of a block. The test plays the two offers as one protocol-6 block on the
            // genesis post-state, copies up to five events of the log of the last run into the
            // recorded log of the first run, and replays the block from its recorded runs and gate
            // entries. The replay compares each recorded log with the events of the journal of its
            // run, and it fails. It was:
            // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2236,2406p'
            let block_data = ctx.block_data(0, 0);
            let played = ctx
                .execute_offers(&runtime_manager, deploys, block_data.clone())
                .await
                .expect("the protocol-6 block executes");
            // Added by DR-134 (DR-65, gap G2).
            assert_eq!(played.processed.len(), 2, "the block keeps both offers");

            // create single deploy with log that includes excess comm events
            let mut tampered = played.clone();
            let extra_events = played
                .processed
                .last()
                .expect("the block has a last offer")
                .deploy_log
                .iter()
                .take(5)
                .cloned()
                .collect::<Vec<_>>();
            assert!(
                !extra_events.is_empty(),
                "the last offer has events to copy"
            );
            tampered.processed[0].deploy_log.extend(extra_events);

            let replayed = ctx
                .replay_offers(&runtime_manager, &tampered, block_data)
                .await;
            match replayed {
                Err(error) => assert!(
                    error.to_string().contains(RECORDED_LOG_DISCREPANCY),
                    "the replay fails for the extra events, got: {error}"
                ),
                Ok(_) => panic!("the replay of a log with extra COMM events must fail"),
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; plan section 8.4): the test plays and replays the offers on the protocol-6 executor
        // at the genesis post-state, which reads its meter policy at that state, so the test
        // borrows only the runtime manager, names no genesis block and adopts no policy. It was:
        // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2418,2425p'
        |_block_store, _block_dag_storage, runtime_manager| async move {
            for i in 0..=10 {
                // Changed by DR-134 (DR-65, gap G2): a batch of three offers of
                // one signer (DEFAULT_SEC), so the store contract, its map cell
                // and the two store calls belong to that signer.
                // let deploys = TestContext::create_deploys_now(
                let deploys = TestContext::create_offered_deploys_now(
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

                // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section
                // 1; review F5; plan section 8.4; the user's ruling of 2026-11-29): protocol 6 has
                // no offered checkpoint and no offered replay of a block. Each run of a protocol-6
                // block runs on the block's pre-state, and the merge keeps a run only when its
                // footprint clashes with no run kept before it (executor.rs merge, footprint.rs),
                // so a store call that meets the store contract of its own block, or the map that
                // the other store call writes, is conflicted. Each offer of an iteration goes in a
                // block of its own, in order from the genesis post-state, so each store call meets
                // the contract and the map that the block before it left, and every run completes.
                // Each block replays to the root of its play. It was:
                // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2453,2583p'
                let blocks = deploys.into_iter().map(|deploy| vec![deploy]).collect();
                let played = ctx
                    .execute_chain(&runtime_manager, blocks, i64::from(3 * i + 1))
                    .await;
                assert_eq!(
                    played
                        .iter()
                        .map(|block| block.processed.len())
                        .sum::<usize>(),
                    3,
                    "the chain keeps all three offers for iteration {}",
                    i
                );
                for block in &played {
                    assert!(
                        block
                            .outcomes
                            .iter()
                            .all(|outcome| *outcome == EnvelopeOutcome::Completed),
                        "every run of iteration {} completes: {:?}",
                        i,
                        block.outcomes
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
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the record of the block holds the run of the offer, and the record exists
    // only after a finalizing stake orders the block. So the genesis bonds one validator, the
    // standalone node. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2596,2596p'
    let ctx = TestContext::new_with_validators(1).await;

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

    // Changed by DR-134 (DR-66 item 1): an offered deploy signs its own phlo
    // limit. Under the native meter one COMM with its two introductions costs
    // about 3,100 phlo, so the estimate of the visible sends and receives of
    // this term passes the dev limit of 3,000. The check refuses an offer
    // whose estimate passes its signed limit before execution, and no block
    // holds it (`decide` in
    // casper/src/rust/util/rholang/costacc/direct_wallet_funding/execution/gate.rs,
    // P1:2210-2212). The signed limit of 20,000, the limit of
    // `replay_should_match_in_case_of_out_of_phlo_error` below, holds the
    // estimate. The registry lookup and the vault calls of the term cost more,
    // so the run exhausts the signed limit, which is a charged user failure
    // that stays in the block (DR-113).
    // let deploy = construct_deploy::source_deploy(
    //     sample_term.to_string(),
    //     timestamp,
    //     Some(3000),
    //     None,
    //     None,
    //     None,
    //     Some(ctx.genesis_context.genesis_block.shard_id.clone()),
    // )
    // .expect("Failed to create deploy");
    let phlo_limit = 20_000;
    let deploy = OfferedDeploy::from_proto(offered_deploy::owner_offer_limited(
        &(
            construct_deploy::DEFAULT_SEC.clone(),
            construct_deploy::DEFAULT_PUB.clone(),
        ),
        timestamp,
        sample_term.to_string(),
        0,
        ctx.genesis_context.genesis_block.shard_id.clone(),
        phlo_limit,
    ));

    let mut node = TestNode::standalone(ctx.genesis_context)
        .await
        .expect("Failed to create standalone node");

    let b = node
        .add_block_from_deploys(&[deploy])
        .await
        .expect("Failed to add block");

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the body of a protocol-6 block holds no result. The record of the block
    // holds the run of its one offer, and the cost of the offer is the COMM and stored-byte phlo of
    // the record's entry. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2668,2674p'
    let record = TestContext::record_of(&mut node, &b).await;
    assert_eq!(
        record.entries().len(),
        1,
        "Block should have exactly 1 deploy"
    );

    let entry = &record.entries()[0].executed;
    let deploy_cost = entry.comm_phlo + entry.byte_phlo;
    // Changed by DR-134 (DR-66 item 1): the native meter grants each charge
    // that fits the signed limit and denies the first charge that does not
    // (`reserve_native_usage` in
    // rholang/src/rust/interpreter/accounting/native_phlo_rules/execution.rs).
    // The exhausted deploy is published as failed and pays the work granted
    // up to the limit, as the receipt of
    // `signed_limit_exhaustion_is_published_as_a_charged_user_failure`
    // (casper/tests/api/offered_funded_api_test.rs) shows.
    // assert_eq!(deploy_cost, 3000, "Deploy should consume all phlos (3000)");
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the outcome of the record's entry. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2684,2687p'
    assert_eq!(
        entry.outcome,
        EnvelopeOutcome::Exhausted,
        "Deploy should exhaust its signed phlo limit"
    );
    assert!(
        deploy_cost > 0 && deploy_cost <= phlo_limit,
        "Deploy should consume its phlos up to the signed limit ({phlo_limit}), got {deploy_cost}"
    );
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

    // Changed by DR-134 (DR-66 item 1): an offered deploy that signs the dev
    // limit. The limit holds the estimate of the visible sends and receives of
    // the term. The seven calls of the contract start seven registry lookups,
    // which together cost more than the limit, so the run exhausts the signed
    // limit, a charged user failure that stays in the block (DR-113). The
    // `add_block_from_deploys` call validates the block, so its replay must
    // match play.
    // let deploy = construct_deploy::source_deploy(
    //     MULTI_BRANCH_SAMPLE_TERM_WITH_ERROR.to_string(),
    //     timestamp,
    //     Some(20000), // Not enough phlo
    //     None,
    //     None,
    //     None,
    //     Some(ctx.genesis_context.genesis_block.shard_id.clone()),
    // )
    // .expect("Failed to create deploy");
    let phlo_limit = 20_000; // Not enough phlo
    let deploy = OfferedDeploy::from_proto(offered_deploy::owner_offer_limited(
        &(
            construct_deploy::DEFAULT_SEC.clone(),
            construct_deploy::DEFAULT_PUB.clone(),
        ),
        timestamp,
        MULTI_BRANCH_SAMPLE_TERM_WITH_ERROR.to_string(),
        0,
        ctx.genesis_context.genesis_block.shard_id.clone(),
        phlo_limit,
    ));

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): a protocol-6 node does not replay a block on the consensus path, and the
    // body of a protocol-6 block holds no result. So the test plays the offer as one protocol-6
    // block on the executor at the genesis post-state and replays the played block from its
    // recorded run and gate entry; the node gives its runtime manager. The replay settles at the
    // root of play with the run of play, and the cost of the offer is the phlo of its run. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2749,2764p'
    let node = TestNode::standalone(ctx.genesis_context.clone())
        .await
        .expect("Failed to create standalone node");

    let block_data = ctx.block_data(1, 1);
    let played = ctx
        .execute_offers(&node.runtime_manager, vec![deploy], block_data.clone())
        .await
        .expect("the protocol-6 block executes");
    let replayed = ctx
        .replay_offers(&node.runtime_manager, &played, block_data)
        .await
        .expect("the played block replays");
    assert_eq!(
        replayed.settled_root, played.settled_root,
        "the replay settles at the root of play"
    );
    assert_eq!(played.runs.len(), 1, "Block should have exactly 1 deploy");
    assert_eq!(
        played.runs[0].recorded().mismatch(&replayed.runs[0]),
        None,
        "the replay measures the run of play"
    );

    let deploy_cost = played.runs[0].phlo_used();
    // Changed by DR-134 (DR-66 item 1): the native meter denies the first
    // charge that does not fit the signed limit, so the failed deploy pays
    // the work granted up to the limit, as in
    // `used_deploy_with_insufficient_phlos_should_be_added_to_a_block_with_all_phlos_consumed`
    // above.
    // assert_eq!(
    //     deploy_cost, 20000,
    //     "Deploy should consume all phlos (20000)"
    // );
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // plan section 8.4): the outcome of the played run. It was:
    // git show 14b867d52:casper/tests/util/rholang/interpreter_util_test.rs | sed -n '2774,2777p'
    assert_eq!(
        played.outcomes[0],
        EnvelopeOutcome::Exhausted,
        "Deploy should exhaust its signed phlo limit"
    );
    assert!(
        deploy_cost > 0 && deploy_cost <= phlo_limit,
        "Deploy should consume its phlos up to the signed limit ({phlo_limit}), got {deploy_cost}"
    );
}

// Disabled by I6 (epic 8946, D3): legacy accounting is forbidden under v6.
// This test asserted the legacy charge of all phlo for a user error in a
// legacy body-only deploy. The offered form is
// `a_user_error_in_one_branch_is_published_as_a_charged_user_failure` in
// `casper/tests/api/offered_funded_api_test.rs`. It checks the adopted policy
// (economic-failure-policy-decisions.md:84) and one equal receipt on every node.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn replay_should_match_in_case_of_user_execution_error() {
//     let ctx = TestContext::new().await;
//
//     let timestamp = std::time::SystemTime::now()
//         .duration_since(std::time::UNIX_EPOCH)
//         .unwrap()
//         .as_millis() as i64;
//
//     let deploy = construct_deploy::source_deploy(
//         MULTI_BRANCH_SAMPLE_TERM_WITH_ERROR.to_string(),
//         timestamp,
//         Some(300000), //Enough phlo
//         None,
//         None,
//         None,
//         Some(ctx.genesis_context.genesis_block.shard_id.clone()),
//     )
//     .expect("Failed to create deploy");
//
//     let mut node = TestNode::standalone(ctx.genesis_context)
//         .await
//         .expect("Failed to create standalone node");
//
//     let b = node
//         .add_block_from_deploys(&[deploy])
//         .await
//         .expect("Failed to add block");
//
//     assert_eq!(
//         b.body.deploys.len(),
//         1,
//         "Block should have exactly 1 deploy"
//     );
//
//     let deploy_cost = b.body.deploys[0].cost().cost;
//     assert_eq!(
//         deploy_cost, 300000,
//         "Deploy should consume all phlos (300000)"
//     );
// }
