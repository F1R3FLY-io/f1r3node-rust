// Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1): the block
// executor's replay classifies its error with `ReplayFailureV6::classify`. A record whose
// pre-state root this node does not hold is a `Fault`, which the engine retries, and a record
// that differs from the replay is `Differs` (design section 6; errors.rs `is_availability`).
use std::sync::Arc;

use casper::rust::util::construct_deploy::DEFAULT_SEC;
use casper::rust::v6::backend::{ExecutionBackend, ReplayFailureV6};
use casper::rust::v6::block_record::BlockRecord;
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::record::{ExecutionRecord, Prior};
use crypto::rust::private_key::PrivateKey;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use prost::bytes::Bytes;

use crate::util::rholang::resources::{mk_runtime_manager, with_runtime_manager};

fn envelope(term: &str, ts: i64, sec: &PrivateKey) -> ProcessedUserDeploy {
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(super::v6_envelope(sec, ts, term, 100_000, 1))
            .expect("an ordered body entry"),
    )
}

fn block(sender: Bytes, deploys: Vec<ProcessedUserDeploy>) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from_static(b"v6-replay-failure"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 1,
            },
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender,
        seq_num: 1,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
}

const ONE_COMM: &str = "new x in { x!(1) | for (_ <- x) { Nil } }";
const STORES_A_DATUM: &str = "@\"v6-replay-differs\"!(1)";

#[tokio::test]
async fn a_missing_pre_state_root_in_replay_is_a_fault() {
    with_runtime_manager(|runtime_manager, context, genesis| async move {
        let executor = BlockExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let sender = context.validator_key_pairs[0].1.bytes.clone();
        let played = block(sender, vec![envelope(ONE_COMM, 1, &DEFAULT_SEC)]);
        let record = executor
            .execute(&pre_root, &played)
            .await
            .expect("the block executes");
        assert_eq!(record.pre_root(), &pre_root);

        let elsewhere = mk_runtime_manager("v6-replay-elsewhere", None).await;
        elsewhere.set_protocol_v6(true);
        let elsewhere = BlockExecutor::new(Arc::new(elsewhere), 2);
        match elsewhere
            .replay_after(&record, &played, &Prior::new())
            .await
        {
            Err(ReplayFailureV6::Fault(error)) => assert!(error.is_availability(), "{error}"),
            other => panic!("a replay at a root that this node lacks is a fault: {other:?}"),
        }
    })
    .await
    .expect("the runtime manager is built");
}

#[tokio::test]
async fn a_differing_record_in_replay_differs() {
    with_runtime_manager(|runtime_manager, context, genesis| async move {
        let executor = BlockExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let sender = context.validator_key_pairs[0].1.bytes.clone();
        let played = block(sender, vec![envelope(STORES_A_DATUM, 1, &DEFAULT_SEC)]);
        let record = executor
            .execute(&pre_root, &played)
            .await
            .expect("the block executes");
        assert_ne!(
            record.mid_root(),
            record.pre_root(),
            "the user phase leaves a datum, so the forged root is the user-phase root"
        );

        let mut encoded = record.encode().to_vec();
        let mid = record.mid_root().clone();
        let at = encoded
            .windows(mid.len())
            .position(|window| window == mid.as_ref())
            .expect("the record holds its user-phase root");
        encoded[at] ^= 1;
        let forged = BlockRecord::decode(&encoded).expect("the forged record is well formed");
        assert_ne!(forged, record);
        match executor.replay_after(&forged, &played, &Prior::new()).await {
            Err(ReplayFailureV6::Differs(reason)) => assert!(!reason.is_empty()),
            other => panic!("a record that differs from its replay is a difference: {other:?}"),
        }
    })
    .await
    .expect("the runtime manager is built");
}
