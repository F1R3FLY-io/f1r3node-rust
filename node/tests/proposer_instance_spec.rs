use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Duration;

use casper::rust::blocks::proposer::propose_result::{ProposeFailure, ProposeStatus};
use casper::rust::blocks::proposer::proposer::{new_proposer, ProposerResult};
use casper::rust::casper::Casper;
use casper::rust::signing_record::SigningRecord;
use casper::rust::state::instances::ProposerState;
use casper::rust::util::construct_deploy;
use node::rust::instances::proposer_instance::ProposerInstance;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use tokio::sync::{mpsc, oneshot, Mutex, RwLock};
use tokio::time::timeout;

#[path = "../../casper/tests/helper"]
pub mod helper {
    pub mod inline_ingest;
    pub mod missing_payment_reply;
    pub mod test_node;
}

#[path = "../../casper/tests/util"]
pub mod util {
    pub mod comm {
        pub mod transport_layer_test_impl;
    }
    pub mod genesis_builder;
    pub mod rholang {
        pub mod resources;
    }
}

pub fn init_logger() { shared::rust::tracing_init::init_for_tests(); }

#[tokio::test]
async fn proposer_handles_heartbeat_after_missing_precharge_reply() {
    let node = helper::missing_payment_reply::node_without_payment_reply("chargeDeploy").await;
    let deploy =
        construct_deploy::basic_deploy_data(41, None, Some(node.genesis.shard_id.clone())).unwrap();
    let sig = deploy.sig.clone();
    assert!(matches!(
        node.casper.deploy(deploy, None).unwrap(),
        Either::Right(_)
    ));
    let identity = node.validator_id_opt.clone().unwrap();
    let record_dir = tempfile::tempdir().unwrap();
    let signing_record = Arc::new(
        SigningRecord::open(
            &record_dir.path().join("record"),
            &identity.public_key.bytes,
        )
        .unwrap(),
    );
    let proposer = new_proposer(
        identity,
        None,
        node.runtime_manager.clone(),
        node.block_store.clone(),
        node.deploy_storage.clone(),
        node.rejected_deploy_buffer.clone(),
        node.tle.clone(),
        node.connections_cell.clone(),
        node.rp_conf.clone(),
        F1r3flyEvents::new(),
        true,
        signing_record,
    );
    let (tx, rx) = mpsc::channel(2);
    let worker = ProposerInstance::new(
        (rx, tx.clone()),
        Arc::new(Mutex::new(proposer)),
        Arc::new(RwLock::new(ProposerState {
            latest_propose_result: None,
            curr_propose_result: None,
        })),
        Arc::new(AtomicUsize::new(0)),
        2,
    );
    let _results = worker.create().unwrap();
    let propose = async |is_async| {
        let (reply, result) = oneshot::channel();
        tx.send((node.casper.clone(), is_async, reply, 0))
            .await
            .unwrap();
        result.await.expect("proposer dropped the request")
    };
    let deadline = Duration::from_secs(30);
    let first = timeout(deadline, propose(false)).await.unwrap();
    assert!(matches!(
        first,
        ProposerResult::Failure(ProposeStatus::Failure(ProposeFailure::NoNewDeploys), _)
    ));
    assert!(!node.deploy_storage.contains_sig(&sig).unwrap());
    let second = timeout(deadline, propose(true)).await.unwrap();
    assert!(matches!(second, ProposerResult::Success(_, block) if block.body.deploys.is_empty()));
}
