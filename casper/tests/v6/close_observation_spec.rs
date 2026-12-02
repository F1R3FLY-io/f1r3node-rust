// Added by the ca-canary merge of 2026-11-25 (DR-139 items 1, 6 and 16; step 5): the close of a
// block runs metered in the owner-only mode, as the Unit signature, under a binding with no client
// lane, so the close's phlo counts the close's own work and no work of the block's users (S7,
// S7b; meter.rs unit test `the_close_binding_has_no_client_lane`).
use std::sync::Arc;

use casper::rust::util::construct_deploy::DEFAULT_SEC;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::executor::BlockExecutor;
use crypto::rust::private_key::PrivateKey;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedUserDeploy,
};
use models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
use prost::bytes::Bytes;

use crate::util::rholang::resources::with_runtime_manager;

fn envelope(term: &str, ts: i64, sec: &PrivateKey) -> ProcessedUserDeploy {
    ProcessedUserDeploy::Offered(
        OfferedProcessedDeploy::ordered(super::v6_envelope(sec, ts, term, 100_000, 1))
            .expect("an ordered body entry"),
    )
}

fn block(sender: Bytes, deploys: Vec<ProcessedUserDeploy>) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from_static(b"v6-close-observation"),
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

const TWO_COMMS: &str = "new x in { x!(1) | for (_ <- x) { Nil } | x!(2) | for (_ <- x) { Nil } }";

#[tokio::test]
async fn the_close_phlo_counts_the_closes_own_work_and_no_user_work() {
    with_runtime_manager(|runtime_manager, context, genesis| async move {
        let executor = BlockExecutor::new(Arc::new(runtime_manager), 2);
        let pre_root = genesis.body.state.post_state_hash.clone();
        let sender = context.validator_key_pairs[0].1.bytes.clone();
        let empty = executor
            .execute(&pre_root, &block(sender.clone(), vec![]))
            .await
            .expect("the empty block executes");
        assert!(
            empty.close_phlo() > 0,
            "the close's own COMMs run as the Unit signature and count"
        );
        let busy = executor
            .execute(
                &pre_root,
                &block(sender, vec![envelope(TWO_COMMS, 1, &DEFAULT_SEC)]),
            )
            .await
            .expect("the block executes");
        assert!(busy.executed()[0].comm_phlo > 0, "the user's run did work");
        assert_eq!(
            busy.close_phlo(),
            empty.close_phlo(),
            "no work of the block's users counts in the close"
        );
    })
    .await
    .expect("the runtime manager is built");
}
