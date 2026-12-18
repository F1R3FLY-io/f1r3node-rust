use std::collections::HashSet;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::{DeployId, KeyValueDagRepresentation};
use block_storage::rust::deploy::key_value_deploy_storage::{
    KeyValueDeployStorage, KeyValueRejectedDeployBuffer,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use casper::rust::blocks::proposer::propose_result::{ProposeFailure, ProposeStatus};
use casper::rust::blocks::proposer::proposer::{new_proposer, ProposerResult};
use casper::rust::casper::test_helpers::TestCasperWithSnapshot;
use casper::rust::casper::{Casper, CasperSnapshot, DeployError, IncomingValidation};
use casper::rust::errors::CasperError;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::state::instances::ProposerState;
use casper::rust::util::rholang::runtime_manager::{
    ExploratoryDeployConfig, ReplayLock, RuntimeManager,
};
use casper::rust::util::rholang::system_deploy_user_error::SystemDeployPlatformFailure;
use casper::rust::validator_identity::ValidatorIdentity;
use comm::rust::errors::CommError;
use comm::rust::peer_node::{NodeIdentifier, PeerNode};
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::test_instances::create_rp_conf_ask;
use comm::rust::transport::transport_layer::{Blob, TransportLayer};
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::signatures::signed::Signed;
use models::routing::Protocol;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::validator::Validator;
use node::rust::instances::proposer_instance::ProposerInstance;
use prost::bytes::Bytes;
use rholang::rust::interpreter::external_services::ExternalServices;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use tokio::sync::{mpsc, oneshot};

struct FailingCasper {
    calls: AtomicUsize,
}

#[async_trait::async_trait]
impl Casper for FailingCasper {
    async fn get_snapshot(&self) -> Result<CasperSnapshot, CasperError> {
        if self.calls.fetch_add(1, Ordering::SeqCst) == 0 {
            Err(CasperError::SystemRuntimeError(
                SystemDeployPlatformFailure::ConsumeFailed,
            ))
        } else {
            Ok(TestCasperWithSnapshot::create_empty_snapshot())
        }
    }

    fn dag_contains(&self, _: &BlockHash) -> Result<bool, CasperError> { Ok(false) }

    fn state_root_recorded(&self, _: &Blake2b256Hash) -> Result<bool, CasperError> { Ok(false) }

    fn signed_heights(&self) -> Vec<(Validator, i64)> { Vec::new() }

    fn get_approved_block(&self) -> Result<&BlockMessage, CasperError> {
        Err(CasperError::RuntimeError("no approved block".into()))
    }

    fn deploy(
        &self,
        _: Signed<DeployData>,
        _: Option<[u8; 32]>,
    ) -> Result<Either<DeployError, DeployId>, CasperError> {
        Ok(Either::Right(Default::default()))
    }

    async fn estimator(
        &self,
        _: &mut KeyValueDagRepresentation,
    ) -> Result<Vec<BlockHash>, CasperError> {
        Ok(Vec::new())
    }

    fn get_version(&self) -> i64 { 1 }

    async fn validate(&self, _: &BlockMessage) -> Result<IncomingValidation, CasperError> {
        Err(CasperError::RuntimeError("no validation".into()))
    }

    async fn validate_self_created(
        &self,
        _: &BlockMessage,
        _: &mut CasperSnapshot,
        _: Bytes,
        _: Bytes,
    ) -> Result<Either<BlockError, ValidBlock>, CasperError> {
        Err(CasperError::RuntimeError("no validation".into()))
    }

    async fn handle_valid_block(
        &self,
        _: &BlockMessage,
    ) -> Result<KeyValueDagRepresentation, CasperError> {
        Err(CasperError::RuntimeError("no validation".into()))
    }

    fn handle_invalid_block(
        &self,
        _: &BlockMessage,
        _: &InvalidBlock,
        _: &KeyValueDagRepresentation,
    ) -> Result<KeyValueDagRepresentation, CasperError> {
        Err(CasperError::RuntimeError("no validation".into()))
    }
}

struct NoopTransport;

#[async_trait::async_trait]
impl TransportLayer for NoopTransport {
    fn queued_stream_bytes(&self) -> usize { 0 }

    async fn send(&self, _: &PeerNode, _: &Protocol) -> Result<(), CommError> { Ok(()) }

    async fn broadcast(&self, _: &[PeerNode], _: &Protocol) -> Result<(), CommError> { Ok(()) }

    async fn stream(&self, _: &PeerNode, _: &Blob) -> Result<(), CommError> { Ok(()) }

    async fn stream_mult(&self, _: &[PeerNode], _: &Blob) -> Result<(), CommError> { Ok(()) }

    async fn disconnect(&self, _: &PeerNode) -> Result<(), CommError> { Ok(()) }

    async fn get_channeled_peers(&self) -> Result<HashSet<PeerNode>, CommError> {
        Ok(HashSet::new())
    }
}

#[tokio::test]
async fn proposer_worker_survives_failed_propose_and_handles_next_request() {
    let validator = ValidatorIdentity::new(&Secp256k1.new_key_pair().0);
    let mut manager = InMemoryStoreManager::new();
    let (runtime_manager, _) = RuntimeManager::create_with_history_config(
        manager.r_space_stores().await.unwrap(),
        RuntimeManager::mergeable_store(&mut manager).await.unwrap(),
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
        ExploratoryDeployConfig::for_tests(),
        Arc::new(ReplayLock::with_permits(4)),
    );
    let block_store = KeyValueBlockStore::new(
        Arc::new(InMemoryKeyValueStore::new()),
        Arc::new(InMemoryKeyValueStore::new()),
    );
    let deploy_storage = Arc::new(KeyValueDeployStorage::new(&mut manager).await.unwrap());
    let rejected = Arc::new(std::sync::Mutex::new(
        KeyValueRejectedDeployBuffer::new(&mut manager)
            .await
            .unwrap(),
    ));
    let conf = create_rp_conf_ask(
        PeerNode::new(
            NodeIdentifier::new("0a0b0c0d00000000000000000000000000000000").unwrap(),
            "localhost".into(),
            40400,
            40404,
        ),
        None,
        None,
    );
    let proposer = new_proposer(
        validator,
        None,
        runtime_manager,
        block_store,
        deploy_storage,
        rejected,
        Arc::new(NoopTransport),
        ConnectionsCell::new(),
        conf,
        F1r3flyEvents::new(),
        false,
    );
    let (tx, rx) = mpsc::channel(4);
    let proposer = Arc::new(tokio::sync::Mutex::new(proposer));
    let state = Arc::new(tokio::sync::RwLock::new(ProposerState {
        latest_propose_result: None,
        curr_propose_result: None,
    }));
    let pending = Arc::new(AtomicUsize::new(0));
    let instance = ProposerInstance::new((rx, tx.clone()), proposer, state, pending, 4);
    let _results = instance.create().expect("proposer worker starts");
    let casper: Arc<dyn Casper + Send + Sync> = Arc::new(FailingCasper {
        calls: AtomicUsize::new(0),
    });

    let (first_tx, first_rx) = oneshot::channel();
    tx.send((casper.clone(), false, first_tx, 0)).await.unwrap();
    let first = first_rx.await.unwrap();
    assert!(matches!(
        first,
        ProposerResult::Failure(ProposeStatus::Failure(ProposeFailure::BugError), _)
    ));

    let (second_tx, second_rx) = oneshot::channel();
    tx.send((casper, false, second_tx, 1)).await.unwrap();
    let second = second_rx.await.unwrap();
    assert!(matches!(second, ProposerResult::Failure(_, _)));
    assert!(!matches!(
        second,
        ProposerResult::Failure(ProposeStatus::Failure(ProposeFailure::BugError), _)
    ));
}
