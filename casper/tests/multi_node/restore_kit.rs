use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use casper::rust::block_status::ValidBlock;
use casper::rust::blocks::proposer::proposer::{new_proposer, ProposeReturnType};
use casper::rust::signing_record::SigningRecord;
use crypto::rust::public_key::PublicKey;
use models::rust::casper::protocol::casper_message::BlockMessage;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::token_amount::TokenAmount;

use crate::helper::test_node::TestNode;

/// Every validator holds an equal share of the stake: with four, a quarter,
/// more than the test shard's fault-tolerance threshold of 0.1 and less than
/// a finality quorum.
pub(super) fn equal_stakes(validators: Vec<PublicKey>) -> HashMap<PublicKey, TokenAmount> {
    validators
        .into_iter()
        .map(|validator| (validator, 10u64.into()))
        .collect()
}

pub(super) async fn admit(node: &mut TestNode, block: &BlockMessage) {
    let verdict = node.add_block(block.clone()).await.expect("process");
    assert!(
        matches!(verdict, Either::Right(ValidBlock::Valid)),
        "block #{} refused: {verdict:?}",
        block.body.state.block_number
    );
}

/// Proposes as `node`'s validator, keeping its signing record at `record`.
pub(super) async fn propose(node: &TestNode, record: &Path) -> ProposeReturnType {
    let identity = node.validator_id_opt.clone().expect("validator");
    let signing_record =
        Arc::new(SigningRecord::open(record, &identity.public_key.bytes).expect("signing record"));
    let mut proposer = new_proposer(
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
    proposer
        .propose(node.casper.clone(), true)
        .await
        .expect("propose")
}
