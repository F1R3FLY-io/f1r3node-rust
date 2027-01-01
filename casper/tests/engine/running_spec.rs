// See casper/src/test/scala/coop/rchain/casper/engine/RunningSpec.scala

use std::collections::HashSet;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::blocks::ingest::block_ingest::Stores;
use casper::rust::blocks::ingest::ingest_state::{IngestInput, IngestState, Refusal, Refused};
use casper::rust::blocks::ingest::peer_reputation::STRIKE_THRESHOLD;
use casper::rust::casper::{
    Casper, CasperShardConf, CasperSnapshot, DeployError, IncomingValidation, MultiParentCasper,
};
use casper::rust::engine::casper_launch::CasperLaunchImpl;
use casper::rust::engine::engine::Engine;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::running::{
    sync_state_if_below_horizon, update_fork_choice_tips_if_stuck, Running,
};
use casper::rust::errors::CasperError;
use casper::rust::validate::Validate;
use casper::rust::validator_identity::ValidatorIdentity;
use comm::rust::peer_node::PeerNode;
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::test_instances::TransportLayerStub;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::casper::ApprovedBlockRequestProto;
use models::routing::protocol::Message as ProtocolMessage;
use models::rust::block_hash::BlockHash;
use models::rust::block_implicits::get_random_block;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, BlockMessage, BlockPrunedResponse, BlockRequest,
    CasperMessage, DeployData, FinalizedFloor, ForkChoiceTipRequest, HasBlock,
    StoreItemsPrunedResponse,
};
use prost::bytes::Bytes;
use prost::Message;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;

use crate::engine::setup::{
    launcher, peer_node, stored_approved_block, to_casper_message, TestFixture,
};

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone)]
    struct ValidatorAwareNoOpsCasper {
        inner: crate::helper::no_ops_casper_effect::NoOpsCasperEffect,
        validator_id: ValidatorIdentity,
    }

    #[async_trait]
    impl MultiParentCasper for ValidatorAwareNoOpsCasper {
        fn recovery_intent(
            &self,
        ) -> Result<
            Option<models::rust::casper::protocol::casper_message::RecoveryIntent>,
            CasperError,
        > {
            self.inner.recovery_intent()
        }

        fn note_recovery_intent(
            &self,
            intent: models::rust::casper::protocol::casper_message::RecoveryIntent,
        ) -> Result<bool, CasperError> {
            self.inner.note_recovery_intent(intent)
        }

        async fn recovery_progress(
            &self,
        ) -> Result<
            Option<(
                models::rust::casper::protocol::casper_message::RecoveryState,
                casper::rust::recovery::RecoveryProgress,
            )>,
            CasperError,
        > {
            self.inner.recovery_progress().await
        }

        fn normalized_initial_fault(
            &self,
            weights: std::collections::HashMap<
                models::rust::validator::Validator,
                num_bigint::BigInt,
            >,
        ) -> Result<f32, CasperError> {
            self.inner.normalized_initial_fault(weights)
        }

        async fn last_finalized_block(&self) -> Result<BlockMessage, CasperError> {
            self.inner.last_finalized_block().await
        }

        async fn block_dag(
            &self,
        ) -> Result<
            block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
            CasperError,
        > {
            self.inner.block_dag().await
        }

        fn block_store(&self) -> &block_storage::rust::key_value_block_store::KeyValueBlockStore {
            self.inner.block_store()
        }

        fn casper_shard_conf(&self) -> &CasperShardConf { self.inner.casper_shard_conf() }

        fn chain_parameters(&self) -> &casper::rust::chain_parameters::ChainParameters {
            self.inner.chain_parameters()
        }

        fn genesis_block_hash(&self) -> Result<Option<BlockHash>, CasperError> {
            self.inner.genesis_block_hash()
        }

        fn get_validator(&self) -> Option<ValidatorIdentity> { Some(self.validator_id.clone()) }

        fn is_local_validator_bonded(&self) -> bool { self.inner.is_local_validator_bonded() }

        async fn get_history_exporter(&self) -> Arc<dyn RSpaceExporter> {
            self.inner.get_history_exporter().await
        }

        fn runtime_manager(
            &self,
        ) -> Arc<casper::rust::util::rholang::runtime_manager::RuntimeManager> {
            self.inner.runtime_manager()
        }

        async fn has_pending_deploys_in_storage(&self) -> Result<bool, CasperError> {
            self.inner.has_pending_deploys_in_storage().await
        }

        fn evict_pending_deploy(
            &self,
            sig: &[u8],
            owner: Option<[u8; 32]>,
        ) -> Result<
            block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction,
            CasperError,
        > {
            self.inner.evict_pending_deploy(sig, owner)
        }
    }

    #[async_trait]
    impl Casper for ValidatorAwareNoOpsCasper {
        async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError> {
            self.inner.get_snapshot().await
        }

        fn bucket_view(&self) -> std::sync::Arc<casper::rust::economics::bucket_view::BucketView> {
            self.inner.bucket_view()
        }

        fn dag_contains(&self, hash: &BlockHash) -> Result<bool, CasperError> {
            self.inner.dag_contains(hash)
        }

        fn state_root_recorded(
            &self,
            root: &rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash,
        ) -> Result<bool, CasperError> {
            self.inner.state_root_recorded(root)
        }

        fn signed_heights(&self) -> Vec<(models::rust::validator::Validator, i64)> {
            self.inner.signed_heights()
        }

        fn get_approved_block(&self) -> Result<&BlockMessage, CasperError> {
            self.inner.get_approved_block()
        }

        fn deploy(
            &self,
            deploy: crypto::rust::signatures::signed::Signed<DeployData>,
            owner: Option<[u8; 32]>,
        ) -> Result<
            Either<DeployError, block_storage::rust::dag::block_dag_key_value_storage::DeployId>,
            CasperError,
        > {
            self.inner.deploy(deploy, owner)
        }

        async fn estimator(
            &self,
            dag: &mut block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
        ) -> Result<Vec<BlockHash>, CasperError> {
            self.inner.estimator(dag).await
        }

        fn get_version(&self) -> i64 { self.inner.get_version() }

        async fn validate(&self, block: &BlockMessage) -> Result<IncomingValidation, CasperError> {
            self.inner.validate(block).await
        }

        async fn validate_self_created(
            &self,
            block: &BlockMessage,
            snapshot: &mut CasperSnapshot,
            pre_state_hash: Bytes,
            post_state_hash: Bytes,
        ) -> Result<Either<BlockError, ValidBlock>, CasperError> {
            self.inner
                .validate_self_created(block, snapshot, pre_state_hash, post_state_hash)
                .await
        }

        async fn handle_valid_block(
            &self,
            block: &BlockMessage,
        ) -> Result<
            block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
            CasperError,
        > {
            self.inner.handle_valid_block(block).await
        }

        fn handle_invalid_block(
            &self,
            block: &BlockMessage,
            status: &InvalidBlock,
            dag: &block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
        ) -> Result<
            block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
            CasperError,
        > {
            self.inner.handle_invalid_block(block, status, dag)
        }
    }

    #[tokio::test]
    async fn engine_should_hand_a_block_message_to_block_ingest() {
        let fixture = TestFixture::new().await;
        let block_message = get_random_block(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        );

        let signed_block = fixture.validator_id.sign_block(&block_message);

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::BlockMessage(signed_block.clone()),
            )
            .await
            .unwrap();

        assert!(
            fixture
                .was_delivered_to_ingest(&signed_block.block_hash)
                .await,
            "a handled block message must be delivered to block ingest"
        );
    }

    #[tokio::test]
    async fn engine_should_respond_to_block_request() {
        let fixture = TestFixture::new().await;

        // Scala: blockStore.put(genesis.blockHash, genesis) (line 79)
        // Insert genesis block into store before testing BlockRequest response
        let genesis = fixture.genesis.clone();
        fixture
            .block_store
            .put(genesis.block_hash.clone(), &genesis)
            .expect("Failed to put genesis block");

        let block_request = BlockRequest {
            hash: genesis.block_hash.clone(),
        };

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::BlockRequest(block_request),
            )
            .await
            .unwrap();

        assert_eq!(fixture.transport_layer.request_count(), 1);
        let sent_request = fixture.transport_layer.pop_request().unwrap();
        assert_eq!(sent_request.peer, fixture.local);
        if let CasperMessage::BlockMessage(sent_msg) = to_casper_message(sent_request.msg) {
            assert_eq!(sent_msg, genesis);
        } else {
            panic!("Expected BlockMessage");
        }
    }

    #[tokio::test]
    async fn engine_should_respond_to_approved_block_request() {
        let fixture = TestFixture::new().await;

        // Scala: Similar to BlockRequest test, genesis needs to be in store
        // Insert genesis block into store before testing ApprovedBlockRequest response
        let genesis_block = fixture.genesis.clone();
        fixture
            .block_store
            .put(genesis_block.block_hash.clone(), &genesis_block)
            .expect("Failed to put genesis block");

        let approved_block_request =
            models::rust::casper::protocol::casper_message::ApprovedBlockRequest {
                identifier: "test".to_string(),
                trim_state: false,
            };
        let expected_approved_block =
            models::rust::casper::protocol::casper_message::ApprovedBlock {
                candidate: models::rust::casper::protocol::casper_message::ApprovedBlockCandidate {
                    block: genesis_block,
                    required_sigs: 0,
                },
                sigs: Vec::new(),
                anchor_proof: None,
            };

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::ApprovedBlockRequest(approved_block_request),
            )
            .await
            .unwrap();

        assert_eq!(fixture.transport_layer.request_count(), 1);
        let sent_request = fixture.transport_layer.pop_request().unwrap();
        assert_eq!(sent_request.peer, fixture.local);
        if let CasperMessage::ApprovedBlock(sent_msg) = to_casper_message(sent_request.msg) {
            assert_eq!(sent_msg, expected_approved_block);
        } else {
            panic!("Expected ApprovedBlock");
        }
    }

    #[tokio::test]
    async fn engine_should_respond_to_fork_choice_tip_request() {
        let mut fixture = TestFixture::new().await;

        // Step 1: Create a request object
        let request = ForkChoiceTipRequest::default();

        // Step 2: Create 2 blocks with distinct senders so both can be tips.
        let mut block1 = get_random_block(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        );
        block1.sender = Bytes::from_static(b"sender-1");

        let mut block2 = get_random_block(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        );
        block2.sender = Bytes::from_static(b"sender-2");

        // Step 3: Insert blocks in blockDagStorage (following Scala implementation)
        // This matches the Scala pattern: blockDagStorage.insert(block1, false)
        fixture.casper.insert_block(block1.clone(), false);
        fixture.casper.insert_block(block2.clone(), false);

        // Step 5: Call engine.handle with local peer and request object
        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::ForkChoiceTipRequest(request),
            )
            .await
            .unwrap();

        let engine_casper = fixture
            .engine
            .with_casper()
            .expect("Running engine should expose a casper instance");
        let expected_tips: HashSet<Bytes> = engine_casper
            .block_dag()
            .await
            .expect("Failed to load block DAG")
            .latest_message_hashes()
            .into_iter()
            .map(|(_, hash)| hash)
            .collect();

        // Step 6: Get requests from transportLayer
        let requests = fixture.transport_layer.get_all_requests();
        assert_eq!(
            requests.len(),
            expected_tips.len(),
            "Expected one HasBlock response per fork-choice tip"
        );

        // Step 8: Assert all transport-layer requests target local peer.
        for request in &requests {
            assert_eq!(request.peer, fixture.local);
        }

        // Step 9: Assert all responses are HasBlock messages with at least one tip hash.
        let mut received_tips: HashSet<Bytes> = HashSet::new();
        let mut has_block_count = 0usize;
        for request in &requests {
            if let CasperMessage::HasBlock(HasBlock { hash }) =
                to_casper_message(request.msg.clone())
            {
                has_block_count += 1;
                received_tips.insert(hash);
            } else {
                panic!("Expected HasBlock response for fork-choice tip request");
            }
        }

        assert_eq!(has_block_count, requests.len());
        assert_eq!(received_tips, expected_tips);
    }

    #[tokio::test]
    async fn stale_validator_should_stay_running_and_request_fork_choice_tips() {
        let fixture = TestFixture::new().await;
        let engine_cell = Arc::new(EngineCell::init());

        fixture.transport_layer.reset();
        fixture
            .transport_layer
            .set_responses(|_peer, _protocol| Ok(()));

        let mut stale_block = fixture.genesis.clone();
        stale_block.block_hash = Bytes::from_static(b"stale-validator-block");
        stale_block.sender = fixture.validator_id.public_key.bytes.clone();
        stale_block.header.timestamp = 0;

        let mut casper = fixture.casper.clone();
        casper.insert_block(stale_block, false);

        let approved_block = ApprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: fixture.genesis.clone(),
                required_sigs: 0,
            },
            sigs: Vec::new(),
            anchor_proof: None,
        };

        let running = Running::new(
            fixture.ingest.clone(),
            Arc::new(ValidatorAwareNoOpsCasper {
                inner: casper,
                validator_id: fixture.validator_id.clone(),
            }) as Arc<dyn MultiParentCasper + Send + Sync>,
            approved_block,
            Arc::new(|| {
                Box::pin(async { Ok(()) })
                    as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
            }),
            false,
            fixture.transport_layer.clone(),
            fixture.rp_conf_ask.clone(),
            None,
        );
        engine_cell.set(Arc::new(running)).await;

        tokio::time::sleep(Duration::from_millis(1_100)).await;

        update_fork_choice_tips_if_stuck(
            &engine_cell,
            &fixture.transport_layer,
            &fixture.connections_cell,
            &fixture.rp_conf_ask,
            Duration::from_secs(1),
        )
        .await
        .unwrap();

        let engine = engine_cell.get().await;
        assert!(
            engine.with_casper().is_some(),
            "stale validator should remain Running while requesting peer tips"
        );

        let expected_proto = ApprovedBlockRequestProto {
            identifier: "".to_string(),
            trim_state: true,
        };
        let expected_content = Bytes::from(expected_proto.encode_to_vec());
        let requests = fixture.transport_layer.get_all_requests();
        let found_approved_block_request = requests.iter().any(|req| {
            if let Some(ProtocolMessage::Packet(packet)) = &req.msg.message {
                packet.content == expected_content
            } else {
                false
            }
        });

        assert!(
            !found_approved_block_request,
            "stale validator should not request an approved block; requests: {:?}",
            requests.iter().map(|r| &r.msg).collect::<Vec<_>>()
        );
        assert!(
            !requests.is_empty(),
            "stale validator should request fork-choice tips"
        );
    }

    #[tokio::test]
    async fn fresh_validator_should_stay_running_without_approved_block_request() {
        let fixture = TestFixture::new().await;
        let engine_cell = Arc::new(EngineCell::init());

        fixture.transport_layer.reset();
        fixture
            .transport_layer
            .set_responses(|_peer, _protocol| Ok(()));

        let mut fresh_block = fixture.genesis.clone();
        fresh_block.block_hash = Bytes::from_static(b"fresh-validator-block");
        fresh_block.sender = fixture.validator_id.public_key.bytes.clone();
        fresh_block.header.timestamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64;

        let mut casper = fixture.casper.clone();
        casper.insert_block(fresh_block, false);

        let approved_block = ApprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: fixture.genesis.clone(),
                required_sigs: 0,
            },
            sigs: Vec::new(),
            anchor_proof: None,
        };

        let running = Running::new(
            fixture.ingest.clone(),
            Arc::new(ValidatorAwareNoOpsCasper {
                inner: casper,
                validator_id: fixture.validator_id.clone(),
            }) as Arc<dyn MultiParentCasper + Send + Sync>,
            approved_block,
            Arc::new(|| {
                Box::pin(async { Ok(()) })
                    as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
            }),
            false,
            fixture.transport_layer.clone(),
            fixture.rp_conf_ask.clone(),
            None,
        );
        engine_cell.set(Arc::new(running)).await;

        update_fork_choice_tips_if_stuck(
            &engine_cell,
            &fixture.transport_layer,
            &fixture.connections_cell,
            &fixture.rp_conf_ask,
            Duration::from_secs(60),
        )
        .await
        .unwrap();

        let engine = engine_cell.get().await;
        assert!(
            engine.with_casper().is_some(),
            "fresh validator should remain in Running"
        );

        let expected_proto = ApprovedBlockRequestProto {
            identifier: "".to_string(),
            trim_state: true,
        };
        let expected_content = Bytes::from(expected_proto.encode_to_vec());
        let requests = fixture.transport_layer.get_all_requests();
        let found_approved_block_request = requests.iter().any(|req| {
            if let Some(ProtocolMessage::Packet(packet)) = &req.msg.message {
                packet.content == expected_content
            } else {
                false
            }
        });

        assert!(
            !found_approved_block_request,
            "fresh validator should not request an approved block; requests: {:?}",
            requests.iter().map(|r| &r.msg).collect::<Vec<_>>()
        );
    }

    struct BootstrapRunning {
        engine_cell: Arc<EngineCell>,
        launch: CasperLaunchImpl<TransportLayerStub>,
        rp_conf: RPConf,
    }

    impl BootstrapRunning {
        async fn new(fixture: &TestFixture) -> Self {
            let (engine_cell, launch, rp_conf) = running_with_a_bootstrap_peer(fixture).await;
            Self {
                engine_cell,
                launch,
                rp_conf,
            }
        }

        async fn check_horizon(&self, fixture: &TestFixture) -> bool {
            tokio::time::timeout(
                Duration::from_secs(60),
                sync_state_if_below_horizon(
                    &self.engine_cell,
                    &fixture.ingest,
                    &self.launch,
                    &fixture.transport_layer,
                    &self.rp_conf,
                ),
            )
            .await
            .expect("the check returns")
            .expect("the check succeeds")
        }

        async fn receive(&self, peer: PeerNode, msg: CasperMessage) {
            self.engine_cell
                .get()
                .await
                .handle(peer, msg)
                .await
                .unwrap();
        }

        async fn is_running(&self) -> bool { self.engine_cell.get().await.with_casper().is_some() }
    }

    fn bootstrap() -> PeerNode { peer_node("bootstrap", 40400) }

    fn approved_block_with_floor(fixture: &TestFixture, floor_number: i64) -> CasperMessage {
        let mut block = fixture.genesis.clone();
        block.header.parents_hash_list = vec![fixture.genesis.block_hash.clone()];
        block.header.chain_id = fixture.genesis.block_hash.clone();
        block.body.state.block_number = floor_number + 1;
        block.body.state.floor = Some(FinalizedFloor {
            floor_hash: fixture.genesis.block_hash.clone(),
            floor_number,
            frontier_hash: fixture.genesis.block_hash.clone(),
            frontier_number: floor_number,
        });
        CasperMessage::ApprovedBlock(ApprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: fixture.validator_id.sign_block(&block),
                required_sigs: 0,
            },
            sigs: Vec::new(),
            anchor_proof: None,
        })
    }

    const FAR_PAST_THE_WINDOW: i64 = 1_000_000_000_000;

    async fn running_with_a_bootstrap_peer(
        fixture: &TestFixture,
    ) -> (
        Arc<EngineCell>,
        CasperLaunchImpl<TransportLayerStub>,
        RPConf,
    ) {
        stored_approved_block(fixture);
        let mut rp_conf = fixture.rp_conf_ask.clone();
        rp_conf.bootstrap = Some(peer_node("bootstrap", 40400));
        let engine_cell = Arc::new(EngineCell::init());
        let approved_block = ApprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: fixture.genesis.clone(),
                required_sigs: 0,
            },
            sigs: Vec::new(),
            anchor_proof: None,
        };
        let running = Running::new(
            fixture.ingest.clone(),
            Arc::new(ValidatorAwareNoOpsCasper {
                inner: fixture.casper.clone(),
                validator_id: fixture.validator_id.clone(),
            }) as Arc<dyn MultiParentCasper + Send + Sync>,
            approved_block,
            Arc::new(|| {
                Box::pin(async { Ok(()) })
                    as Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>>
            }),
            false,
            fixture.transport_layer.clone(),
            rp_conf.clone(),
            None,
        );
        engine_cell.set(Arc::new(running)).await;
        fixture.transport_layer.reset();
        fixture
            .transport_layer
            .set_responses(|_peer, _protocol| Ok(()));
        let launch = launcher(fixture, rp_conf.clone(), engine_cell.clone());
        (engine_cell, launch, rp_conf)
    }

    fn approved_state_requests(fixture: &TestFixture) -> usize {
        let expected = Bytes::from(
            ApprovedBlockRequestProto {
                identifier: "".to_string(),
                trim_state: true,
            }
            .encode_to_vec(),
        );
        fixture
            .transport_layer
            .get_all_requests()
            .iter()
            .filter(|request| {
                matches!(
                    &request.msg.message,
                    Some(ProtocolMessage::Packet(packet)) if packet.content == expected
                )
            })
            .count()
    }

    #[tokio::test]
    async fn a_node_the_bootstrap_confirms_below_the_horizon_starts_state_sync_without_a_restart() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;

        fixture
            .ingest
            .view()
            .record_below_horizon(FAR_PAST_THE_WINDOW);
        assert!(!node.check_horizon(&fixture).await);
        assert_eq!(
            approved_state_requests(&fixture),
            1,
            "the bootstrap is asked"
        );
        assert!(node.is_running().await);

        node.receive(
            bootstrap(),
            approved_block_with_floor(&fixture, FAR_PAST_THE_WINDOW),
        )
        .await;
        assert!(node.check_horizon(&fixture).await);
        assert!(
            !node.is_running().await,
            "the node left Running to sync the finalized state"
        );
        assert!(approved_state_requests(&fixture) > 1);
    }

    #[tokio::test]
    async fn a_running_node_with_no_reported_floor_is_not_relaunched() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;

        assert!(!node.check_horizon(&fixture).await);
        assert!(node.is_running().await);
        assert_eq!(approved_state_requests(&fixture), 0);
    }

    #[tokio::test]
    async fn a_pruned_answer_from_a_peer_that_is_not_the_bootstrap_leaves_the_node_running() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;
        let mut owner = Owner::new(&fixture);
        let stranger = peer_node("stranger", 40400);
        let hash = Bytes::from(vec![0x5a; 32]);

        node.receive(
            stranger.clone(),
            CasperMessage::HasBlock(HasBlock { hash: hash.clone() }),
        )
        .await;
        owner.absorb(&fixture).await;
        assert!(fixture.ingest.view().is_awaited(&hash));

        node.receive(
            stranger,
            CasperMessage::BlockPrunedResponse(BlockPrunedResponse {
                hash,
                block_height: 1,
                prune_floor: FAR_PAST_THE_WINDOW,
            }),
        )
        .await;
        owner.absorb(&fixture).await;
        assert!(fixture.ingest.view().below_horizon_floor().is_some());

        for _ in 0..3 {
            assert!(
                !node.check_horizon(&fixture).await,
                "one peer's answer must not relaunch the node"
            );
        }
        assert!(node.is_running().await);
        assert_eq!(
            approved_state_requests(&fixture),
            1,
            "the bootstrap is asked once until the question is resent"
        );
    }

    #[tokio::test]
    async fn a_bootstrap_floor_within_the_window_releases_the_held_back_blocks() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;
        let mut owner = Owner::new(&fixture);
        let hash = Bytes::from(vec![0x5b; 32]);
        owner.need(&fixture, &hash);
        owner.handle(&fixture, IngestInput::BlockPruned {
            hash: hash.clone(),
            block_height: 1,
            prune_floor: FAR_PAST_THE_WINDOW,
            peer: peer_node("stranger", 40400),
        });
        owner.need(&fixture, &hash);
        assert!(!fixture.ingest.view().is_awaited(&hash));

        assert!(!node.check_horizon(&fixture).await);
        node.receive(bootstrap(), approved_block_with_floor(&fixture, 0))
            .await;
        owner.absorb(&fixture).await;

        assert_eq!(fixture.ingest.view().below_horizon_floor(), None);
        assert!(!node.check_horizon(&fixture).await);
        assert!(node.is_running().await);
        owner.need(&fixture, &hash);
        assert!(fixture.ingest.view().is_awaited(&hash));
    }

    #[tokio::test]
    async fn a_reported_floor_at_this_nodes_latest_block_is_refuted_without_asking() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;
        let mut owner = Owner::new(&fixture);

        fixture.ingest.view().record_below_horizon(0);
        assert!(!node.check_horizon(&fixture).await);
        owner.absorb(&fixture).await;

        assert_eq!(fixture.ingest.view().below_horizon_floor(), None);
        assert_eq!(approved_state_requests(&fixture), 0);
        assert!(node.is_running().await);
    }

    #[tokio::test]
    async fn a_reported_floor_just_above_this_nodes_latest_block_asks_the_bootstrap() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;

        fixture.ingest.view().record_below_horizon(1);
        assert!(!node.check_horizon(&fixture).await);

        assert_eq!(fixture.ingest.view().below_horizon_floor(), Some(1));
        assert_eq!(approved_state_requests(&fixture), 1);
        assert!(node.is_running().await);
    }

    #[tokio::test]
    async fn an_approved_block_the_node_did_not_ask_the_bootstrap_for_confirms_nothing() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;

        node.receive(
            bootstrap(),
            approved_block_with_floor(&fixture, FAR_PAST_THE_WINDOW),
        )
        .await;
        assert!(!fixture.ingest.view().below_horizon_confirmed());

        fixture
            .ingest
            .view()
            .record_below_horizon(FAR_PAST_THE_WINDOW);
        assert!(!node.check_horizon(&fixture).await);
        node.receive(
            peer_node("stranger", 40400),
            approved_block_with_floor(&fixture, FAR_PAST_THE_WINDOW),
        )
        .await;
        assert!(!fixture.ingest.view().below_horizon_confirmed());
        assert!(!node.check_horizon(&fixture).await);
        assert!(node.is_running().await);
    }

    fn pruned_state(retention_floor: i64) -> CasperMessage {
        CasperMessage::StoreItemsPrunedResponse(StoreItemsPrunedResponse {
            start_path: vec![(
                rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash::from_bytes(
                    vec![7; 32],
                ),
                None,
            )],
            retention_floor,
        })
    }

    #[tokio::test]
    async fn a_bootstrap_that_pruned_the_requested_state_reports_a_floor() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;

        node.receive(bootstrap(), pruned_state(585)).await;

        assert_eq!(fixture.ingest.view().below_horizon_floor(), Some(585));
    }

    #[tokio::test]
    async fn a_pruned_state_answer_from_a_peer_this_node_did_not_ask_is_ignored() {
        let fixture = TestFixture::new().await;
        let node = BootstrapRunning::new(&fixture).await;

        node.receive(peer_node("stranger", 40400), pruned_state(585))
            .await;

        assert_eq!(fixture.ingest.view().below_horizon_floor(), None);
    }

    #[tokio::test]
    async fn a_forged_copy_never_reaches_block_ingest_and_the_honest_block_still_does() {
        let fixture = TestFixture::new().await;
        let block_message = get_random_block(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        );
        let honest = fixture.validator_id.sign_block(&block_message);

        let (sk, _pk) = Secp256k1.new_key_pair();
        let attacker = ValidatorIdentity::new(&sk);
        let mut forged = attacker.sign_block(&honest);
        forged.seq_num = honest.seq_num + 1;
        forged.block_hash = honest.block_hash.clone();
        forged.sig = attacker.signature(honest.block_hash.as_ref()).sig;
        assert!(Validate::block_signature(&forged));

        for block in [forged, honest.clone()] {
            fixture
                .engine
                .handle(fixture.local.clone(), CasperMessage::BlockMessage(block))
                .await
                .unwrap();
        }

        assert_eq!(drain_deliveries(&fixture).await, vec![honest]);
    }

    #[tokio::test]
    async fn block_request_for_an_absent_block_sends_no_response() {
        let fixture = TestFixture::new().await;
        let block_request = BlockRequest {
            hash: Bytes::from_static(b"absent-block-hash"),
        };

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::BlockRequest(block_request),
            )
            .await
            .unwrap();

        assert_eq!(
            fixture.transport_layer.request_count(),
            0,
            "an absent block yields silence, not an error response"
        );
    }

    #[tokio::test]
    async fn store_items_request_distinguishes_missing_root_from_malformed_path() {
        use models::rust::casper::protocol::casper_message::StoreItemsMessageRequest;
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

        let fixture = TestFixture::new().await;
        let root = Blake2b256Hash::from_bytes_prost(&fixture.genesis.body.state.post_state_hash);
        let filled = |b: u8| Blake2b256Hash::from_bytes(vec![b; 32]);
        let request = |start_path: Vec<(Blake2b256Hash, Option<u8>)>| {
            CasperMessage::StoreItemsMessageRequest(StoreItemsMessageRequest {
                start_path,
                skip: 0,
                take: 750,
                max_bytes: 0,
                ..Default::default()
            })
        };

        fixture
            .engine
            .handle(fixture.local.clone(), request(vec![(root.clone(), None)]))
            .await
            .unwrap();
        assert_eq!(
            fixture.transport_layer.request_count(),
            1,
            "an honest root request is answered"
        );
        fixture.transport_layer.pop_request().unwrap();

        let missing_path = vec![(filled(0x42), None)];
        fixture
            .engine
            .handle(fixture.local.clone(), request(missing_path.clone()))
            .await
            .unwrap();
        assert_eq!(fixture.transport_layer.request_count(), 1);
        let sent = fixture.transport_layer.pop_request().unwrap();
        let Some(ProtocolMessage::Packet(packet)) = sent.msg.message else {
            panic!("Expected a packet");
        };
        let proto = casper::rust::protocol::to_casper_message_proto(&packet)
            .get()
            .unwrap();
        match casper::rust::protocol::casper_message_from_proto(proto).unwrap() {
            CasperMessage::StoreItemsPrunedResponse(reply) => {
                assert_eq!(reply.start_path, missing_path);
            }
            other => panic!("Expected StoreItemsPrunedResponse, got {other:?}"),
        }

        let mut prefix_size = vec![32u8];
        prefix_size.extend(vec![0u8; 31]);
        let malformed = [
            vec![],
            vec![(root.clone(), None), (filled(1), None), (filled(2), None)],
            vec![
                (root.clone(), None),
                (Blake2b256Hash::from_bytes(prefix_size), None),
                (filled(0xFF), None),
                (filled(0), None),
                (filled(0), None),
                (filled(0), None),
            ],
            vec![(Blake2b256Hash::from_bytes(vec![1, 2, 3]), None)],
            vec![
                (root.clone(), None),
                (Blake2b256Hash::from_bytes(vec![]), None),
                (filled(0), None),
                (filled(0), None),
                (filled(0), None),
                (filled(0), None),
            ],
        ];
        for start_path in malformed {
            let len = start_path.len();
            fixture
                .engine
                .handle(fixture.local.clone(), request(start_path))
                .await
                .unwrap();
            assert_eq!(
                fixture.transport_layer.request_count(),
                0,
                "a {len}-element bad start path must not panic or produce a response"
            );
        }
    }

    /// A request for handoff records is answered from the last finalized
    /// state with a page, empty when none is left; one asking for no epochs
    /// is not answered.
    #[tokio::test]
    async fn a_handoff_records_request_is_answered_with_a_page() {
        use models::rust::casper::protocol::casper_message::HandoffRecordsRequest;

        let fixture = TestFixture::new().await;
        let genesis_block = fixture.genesis.clone();
        fixture
            .block_store
            .put(genesis_block.block_hash.clone(), &genesis_block)
            .expect("Failed to put genesis block");

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::HandoffRecordsRequest(HandoffRecordsRequest {
                    after_epoch: 0,
                    up_to_epoch: 5,
                }),
            )
            .await
            .unwrap();
        assert_eq!(fixture.transport_layer.request_count(), 1);
        let sent_request = fixture.transport_layer.pop_request().unwrap();
        assert_eq!(sent_request.peer, fixture.local);
        let Some(models::routing::protocol::Message::Packet(packet)) = sent_request.msg.message
        else {
            panic!("Expected a packet");
        };
        assert_eq!(packet.type_id, "HandoffRecordsResponse");
        let page = models::casper::HandoffRecordsResponseProto::decode(packet.content.as_ref())
            .expect("HandoffRecordsResponse");
        assert_eq!(page.records, vec![], "genesis's state holds no record");

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::HandoffRecordsRequest(HandoffRecordsRequest {
                    after_epoch: 5,
                    up_to_epoch: 5,
                }),
            )
            .await
            .unwrap();
        assert_eq!(fixture.transport_layer.request_count(), 0);
    }

    #[tokio::test]
    async fn store_items_request_with_a_byte_limit_gets_a_truncated_page() {
        use models::rust::casper::protocol::casper_message::{
            StoreItemsMessage, StoreItemsMessageRequest,
        };
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

        let fixture = TestFixture::new().await;
        let root = Blake2b256Hash::from_bytes_prost(&fixture.genesis.body.state.post_state_hash);
        let reply_to = |max_bytes: u64| {
            let fixture = &fixture;
            let root = root.clone();
            async move {
                fixture
                    .engine
                    .handle(
                        fixture.local.clone(),
                        CasperMessage::StoreItemsMessageRequest(StoreItemsMessageRequest {
                            start_path: vec![(root, None)],
                            skip: 0,
                            take: 750,
                            max_bytes,
                            ..Default::default()
                        }),
                    )
                    .await
                    .unwrap();
                assert_eq!(fixture.transport_layer.request_count(), 1);
                let sent = fixture.transport_layer.pop_request().unwrap();
                let Some(ProtocolMessage::Packet(packet)) = sent.msg.message else {
                    panic!("Expected a packet");
                };
                let proto = casper::rust::protocol::to_casper_message_proto(&packet)
                    .get()
                    .unwrap();
                match casper::rust::protocol::casper_message_from_proto(proto).unwrap() {
                    CasperMessage::StoreItemsMessage(page) => page,
                    other => panic!("Expected StoreItemsMessage, got {other:?}"),
                }
            }
        };
        let bytes = |page: &StoreItemsMessage| -> usize {
            page.history_items
                .iter()
                .chain(&page.data_items)
                .map(|(_, value)| value.len())
                .sum()
        };

        let unbounded = reply_to(0).await;
        assert_eq!(unbounded.page_take, 0);
        let max_bytes = (bytes(&unbounded) / 4) as u64;

        let bounded = reply_to(max_bytes).await;
        assert!(
            (1..750).contains(&bounded.page_take),
            "page_take {}",
            bounded.page_take
        );
        assert!(bounded.history_items.len() <= bounded.page_take as usize);
        assert!(bytes(&bounded) < bytes(&unbounded));
        assert_ne!(
            bounded.last_path.len(),
            1,
            "a truncated page is not the last one"
        );
    }

    #[tokio::test]
    async fn trimmed_approved_block_request_serves_the_last_finalized_block() {
        let fixture = TestFixture::new().await;
        let genesis_block = fixture.genesis.clone();
        fixture
            .block_store
            .put(genesis_block.block_hash.clone(), &genesis_block)
            .expect("Failed to put genesis block");

        let approved_block_request =
            models::rust::casper::protocol::casper_message::ApprovedBlockRequest {
                identifier: "test".to_string(),
                trim_state: true,
            };

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::ApprovedBlockRequest(approved_block_request),
            )
            .await
            .unwrap();

        assert_eq!(fixture.transport_layer.request_count(), 1);
        let sent_request = fixture.transport_layer.pop_request().unwrap();
        if let CasperMessage::ApprovedBlock(sent_msg) = to_casper_message(sent_request.msg) {
            assert_eq!(
                sent_msg.candidate.block, genesis_block,
                "the trimmed response anchors on the last finalized block"
            );
        } else {
            panic!("Expected ApprovedBlock");
        }
    }

    #[tokio::test]
    async fn no_approved_block_available_and_unrouted_store_items_are_accepted() {
        let fixture = TestFixture::new().await;

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::NoApprovedBlockAvailable(
                    models::rust::casper::protocol::casper_message::NoApprovedBlockAvailable {
                        identifier: "test".to_string(),
                        node_identifier: "peer".to_string(),
                    },
                ),
            )
            .await
            .unwrap();

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::StoreItemsMessage(
                    models::rust::casper::protocol::casper_message::StoreItemsMessage {
                        start_path: vec![],
                        last_path: vec![],
                        history_items: vec![],
                        data_items: vec![],
                        page_take: 0,
                        ..Default::default()
                    },
                ),
            )
            .await
            .unwrap();

        assert_eq!(
            fixture.transport_layer.request_count(),
            0,
            "neither message produces an outbound request"
        );
    }

    #[tokio::test]
    async fn store_items_request_outside_the_page_bounds_is_ignored() {
        use casper::rust::engine::lfs_tuple_space_requester::PAGE_SIZE;
        use casper::rust::engine::running::STORE_ITEMS_REQUEST_MAX_PAGE;
        use models::rust::casper::protocol::casper_message::StoreItemsMessageRequest;
        use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;

        let fixture = TestFixture::new().await;
        let root = Blake2b256Hash::from_bytes_prost(&fixture.genesis.body.state.post_state_hash);
        let request = |skip: i32, take: i32| {
            CasperMessage::StoreItemsMessageRequest(StoreItemsMessageRequest {
                start_path: vec![(root.clone(), None)],
                skip,
                take,
                max_bytes: 0,
                ..Default::default()
            })
        };

        fixture
            .engine
            .handle(fixture.local.clone(), request(0, PAGE_SIZE))
            .await
            .unwrap();
        assert_eq!(
            fixture.transport_layer.request_count(),
            1,
            "an honest page request is answered"
        );
        let sent = fixture.transport_layer.pop_request().unwrap();
        let Some(ProtocolMessage::Packet(packet)) = sent.msg.message else {
            panic!("Expected a packet");
        };
        let proto = casper::rust::protocol::to_casper_message_proto(&packet)
            .get()
            .unwrap();
        match casper::rust::protocol::casper_message_from_proto(proto).unwrap() {
            CasperMessage::StoreItemsMessage(items) => assert!(
                !items.history_items.is_empty(),
                "the answer carries the exported trie page"
            ),
            other => panic!("Expected StoreItemsMessage, got {other:?}"),
        }

        let over = STORE_ITEMS_REQUEST_MAX_PAGE + 1;
        for (skip, take) in [
            (0, 0),
            (5, 0),
            (0, -1),
            (0, over),
            (0, i32::MAX),
            (-1, PAGE_SIZE),
            (over, PAGE_SIZE),
        ] {
            fixture
                .engine
                .handle(fixture.local.clone(), request(skip, take))
                .await
                .unwrap();
            assert_eq!(
                fixture.transport_layer.request_count(),
                0,
                "skip={skip} take={take} must not become a trie export or a response"
            );
        }
    }

    #[tokio::test]
    async fn init_can_only_run_once() {
        let fixture = TestFixture::new().await;

        fixture
            .engine
            .init()
            .await
            .expect("first init must succeed");
        let second = fixture.engine.init().await;
        assert!(second.is_err(), "a second init call must be rejected");
    }

    #[tokio::test]
    async fn tips_update_is_a_no_op_without_a_casper_engine() {
        let fixture = TestFixture::new().await;
        let engine_cell = Arc::new(EngineCell::init());

        update_fork_choice_tips_if_stuck(
            &engine_cell,
            &fixture.transport_layer,
            &fixture.connections_cell,
            &fixture.rp_conf_ask,
            Duration::from_secs(1),
        )
        .await
        .unwrap();

        assert_eq!(fixture.transport_layer.request_count(), 0);
    }

    /// Block ingest's state over the fixture's view: what the engine reads
    /// when it decides whether to ignore a peer or a block.
    struct Owner {
        state: IngestState,
    }

    impl Owner {
        fn new(fixture: &TestFixture) -> Self {
            Self {
                state: IngestState::new(fixture.ingest.view().clone()),
            }
        }

        fn handle(&mut self, fixture: &TestFixture, input: IngestInput) {
            let stores = Stores {
                dag: &fixture.block_dag_storage,
                block_store: &fixture.block_store,
            };
            self.state
                .handle(input, fixture.ingest.view().now_ms(), &stores);
        }

        fn need(&mut self, fixture: &TestFixture, hash: &BlockHash) {
            self.handle(fixture, IngestInput::Need { hash: hash.clone() });
        }

        /// Take what the engine sent block ingest's owner.
        async fn absorb(&mut self, fixture: &TestFixture) {
            let inputs: Vec<IngestInput> = {
                let mut ports = fixture.ingest_ports.lock().await;
                std::iter::from_fn(|| ports.inputs.try_recv().ok()).collect()
            };
            for input in inputs {
                self.handle(fixture, input);
            }
        }

        /// Intake refuses `block` from `peer` as having an unauthorized
        /// sender; a delivery is unsolicited unless the node asked for it.
        fn refuse_unauthorized(
            &mut self,
            fixture: &TestFixture,
            block: &BlockMessage,
            peer: &PeerNode,
        ) {
            let unsolicited = !fixture.ingest.view().is_solicited(&block.block_hash);
            self.handle(
                fixture,
                IngestInput::IntakeRefused(Refused {
                    hash: block.block_hash.clone(),
                    from: Some(peer.clone()),
                    unsolicited,
                    size: 0,
                    sender: block.sender.clone(),
                    height: block.body.state.block_number,
                    reason: Refusal::Unauthorized,
                }),
            );
        }
    }

    async fn drain_deliveries(fixture: &TestFixture) -> Vec<BlockMessage> {
        let mut ports = fixture.ingest_ports.lock().await;
        let mut blocks = Vec::new();
        while let Ok(delivery) = ports.awaited.try_recv() {
            blocks.push(delivery.block.into_block());
        }
        while let Ok(delivery) = ports.unsolicited.try_recv() {
            blocks.push(delivery.block.into_block());
        }
        blocks
    }

    async fn drain_announcements(fixture: &TestFixture) -> Vec<(BlockHash, PeerNode)> {
        let mut ports = fixture.ingest_ports.lock().await;
        let mut announced = Vec::new();
        while let Ok(input) = ports.inputs.try_recv() {
            if let IngestInput::Announced { hash, peer } = input {
                announced.push((hash, peer));
            }
        }
        announced
    }

    fn signed_random_block(fixture: &TestFixture) -> BlockMessage {
        fixture.validator_id.sign_block(&get_random_block(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        ))
    }

    async fn push_refused_blocks(
        fixture: &TestFixture,
        owner: &mut Owner,
        peer: &PeerNode,
        count: usize,
    ) {
        for _ in 0..count {
            let block = signed_random_block(fixture);
            fixture
                .engine
                .handle(peer.clone(), CasperMessage::BlockMessage(block.clone()))
                .await
                .unwrap();
            assert_eq!(drain_deliveries(fixture).await, vec![block.clone()]);
            owner.refuse_unauthorized(fixture, &block, peer);
        }
    }

    #[tokio::test]
    async fn engine_should_ignore_block_traffic_from_a_peer_with_too_many_invalid_pushes() {
        let fixture = TestFixture::new().await;
        let mut owner = Owner::new(&fixture);
        let attacker = peer_node("attacker", 40400);
        push_refused_blocks(&fixture, &mut owner, &attacker, STRIKE_THRESHOLD).await;

        let dropped = signed_random_block(&fixture);
        fixture
            .engine
            .handle(attacker.clone(), CasperMessage::BlockMessage(dropped))
            .await
            .unwrap();
        assert!(drain_deliveries(&fixture).await.is_empty());

        fixture
            .engine
            .handle(
                attacker.clone(),
                CasperMessage::HasBlock(HasBlock {
                    hash: Bytes::from(vec![7u8; 32]),
                }),
            )
            .await
            .unwrap();
        assert!(drain_announcements(&fixture).await.is_empty());

        let honest = signed_random_block(&fixture);
        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::BlockMessage(honest.clone()),
            )
            .await
            .unwrap();
        assert_eq!(drain_deliveries(&fixture).await, vec![honest]);
    }

    #[tokio::test]
    async fn engine_should_score_out_a_peer_that_pushes_forged_blocks() {
        let fixture = TestFixture::new().await;
        let mut owner = Owner::new(&fixture);
        let forger_peer = peer_node("forger", 40400);
        let honest = signed_random_block(&fixture);
        let (sk, _pk) = Secp256k1.new_key_pair();
        let forger = ValidatorIdentity::new(&sk);
        for _ in 0..STRIKE_THRESHOLD {
            let mut forged = forger.sign_block(&signed_random_block(&fixture));
            forged.block_hash = honest.block_hash.clone();
            forged.sig = forger.signature(honest.block_hash.as_ref()).sig;
            fixture
                .engine
                .handle(forger_peer.clone(), CasperMessage::BlockMessage(forged))
                .await
                .unwrap();
        }
        owner.absorb(&fixture).await;
        assert!(drain_deliveries(&fixture).await.is_empty());
        assert!(fixture.ingest.view().is_ignored(&forger_peer));

        fixture
            .engine
            .handle(
                fixture.local.clone(),
                CasperMessage::BlockMessage(honest.clone()),
            )
            .await
            .unwrap();
        assert_eq!(drain_deliveries(&fixture).await, vec![honest]);
        assert!(!fixture.ingest.view().is_ignored(&fixture.local));
    }

    /// A message that fails the integrity check never reaches block ingest,
    /// so the need for the hash it claims stays outstanding.
    async fn refuse_without_touching_the_claimed_hash(foreign_hash: bool) {
        let fixture = TestFixture::new().await;
        let mut owner = Owner::new(&fixture);
        let honest = signed_random_block(&fixture);
        owner.need(&fixture, &honest.block_hash);

        let mut refused = signed_random_block(&fixture);
        if foreign_hash {
            let (sk, _pk) = Secp256k1.new_key_pair();
            let other = ValidatorIdentity::new(&sk);
            refused.block_hash = honest.block_hash.clone();
            refused.sig = other.signature(honest.block_hash.as_ref()).sig;
            refused.sender = other.public_key.bytes.clone();
        } else {
            refused = honest.clone();
            refused.sig = Bytes::from(vec![0u8; honest.sig.len()]);
        }
        fixture
            .engine
            .handle(
                peer_node("sender", 40400),
                CasperMessage::BlockMessage(refused),
            )
            .await
            .unwrap();
        owner.absorb(&fixture).await;

        assert!(drain_deliveries(&fixture).await.is_empty());
        assert!(
            fixture.ingest.view().is_awaited(&honest.block_hash),
            "a refused message must not end the need for the hash it claims"
        );
    }

    #[tokio::test]
    async fn a_body_signed_under_a_foreign_hash_does_not_touch_that_hash() {
        refuse_without_touching_the_claimed_hash(true).await;
    }

    #[tokio::test]
    async fn a_badly_signed_message_does_not_touch_the_hash_that_it_claims() {
        refuse_without_touching_the_claimed_hash(false).await;
    }

    #[tokio::test]
    async fn engine_should_not_strike_a_peer_for_a_block_requested_as_a_dependency() {
        let fixture = TestFixture::new().await;
        let mut owner = Owner::new(&fixture);
        let server = peer_node("server", 40400);
        for _ in 0..STRIKE_THRESHOLD {
            let block = signed_random_block(&fixture);
            owner.need(&fixture, &block.block_hash);
            fixture
                .engine
                .handle(server.clone(), CasperMessage::BlockMessage(block.clone()))
                .await
                .unwrap();
            assert_eq!(drain_deliveries(&fixture).await, vec![block.clone()]);
            owner.refuse_unauthorized(&fixture, &block, &server);
        }

        let next = signed_random_block(&fixture);
        fixture
            .engine
            .handle(server, CasperMessage::BlockMessage(next.clone()))
            .await
            .unwrap();
        assert_eq!(drain_deliveries(&fixture).await, vec![next]);
    }

    #[tokio::test]
    async fn engine_should_accept_a_requested_block_from_an_ignored_peer() {
        let fixture = TestFixture::new().await;
        let mut owner = Owner::new(&fixture);
        let peer = peer_node("only-holder", 40400);
        push_refused_blocks(&fixture, &mut owner, &peer, STRIKE_THRESHOLD).await;
        assert!(fixture.ingest.view().is_ignored(&peer));

        let announced = Bytes::from(vec![9u8; 32]);
        owner.need(&fixture, &announced);
        fixture
            .engine
            .handle(
                peer.clone(),
                CasperMessage::HasBlock(HasBlock {
                    hash: announced.clone(),
                }),
            )
            .await
            .unwrap();
        assert_eq!(drain_announcements(&fixture).await, vec![(
            announced,
            peer.clone()
        )]);

        let requested = signed_random_block(&fixture);
        owner.need(&fixture, &requested.block_hash);
        fixture
            .engine
            .handle(peer, CasperMessage::BlockMessage(requested.clone()))
            .await
            .unwrap();
        assert_eq!(drain_deliveries(&fixture).await, vec![requested]);
    }
}
