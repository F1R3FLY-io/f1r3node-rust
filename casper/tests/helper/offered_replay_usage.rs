//! DR-102: an offered block replays on its producer and on every validator.
//! Changed by DR-131: the replays no longer charge host work, so the helper
//! checks the replay records and the stored mergeable entries.
//! Changed by the ca-canary merge of 2026-11-28 (D.1, review F5; decision Q2): the helper
//! checks the records that every node fixes on protocol 6.

use casper::rust::api::block_api::BlockAPI;
// Retired by the ca-canary merge of 2026-11-28 (D.1, review F5; decision Q2): the usage kinds of
// the branch offered replay. Restore:
// git show 14b867d52:casper/tests/helper/offered_replay_usage.rs | sed -n '6,6p'
use models::rust::casper::protocol::casper_message::BlockMessage;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::TestNode;
// Added by the ca-canary merge of 2026-11-28 (D.1, review F5; decision Q2): the wait for the record
// of a block.
use crate::helper::v6_network::records_of;

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
// decision Q2): the count of the usage records of the branch offered replay, which retire with the
// offered batch play. Restore:
// git show 14b867d52:casper/tests/helper/offered_replay_usage.rs | sed -n '12,27p'

/// Proposes `offer` on node 0 and decodes the block from its wire form, as a
/// peer receives it. Every other node processes the block first, then node 0.
/// The function checks that:
/// - every node accepts the block;
/// - every node fixes the same record for the block.
// Changed by the ca-canary merge of 2026-11-28 (D.1, review F5; decision Q2): the checks of the
// protocol-6 records. It was:
// git show 14b867d52:casper/tests/helper/offered_replay_usage.rs | sed -n '31,35p'
pub async fn propose_offer_replayed_by_every_role(
    nodes: &mut [TestNode],
    offer: models::casper::DeployDataProto,
    stage: &str,
) -> BlockMessage {
    // Changed by the ca-canary merge of 2026-11-28 (D.1, review F5; decision Q2): the usage records
    // that read the deploy id retire. It was `let deploy_id = offer.deploy_id.to_vec();`.
    BlockAPI::deploy_offered(&nodes[0].engine_cell, offer, &None, false, "root")
        .await
        .unwrap_or_else(|error| panic!("{stage} admission: {error}"));
    let block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .unwrap_or_else(|error| panic!("{stage} proposal: {error}"));
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // decision Q2): the producer's mergeable entry and the pre-state root of the usage records
    // retire with the offered batch play. It was:
    // git show 14b867d52:casper/tests/helper/offered_replay_usage.rs | sed -n '49,54p'
    let wire = BlockMessage::from_proto(block.to_proto()).expect("an offered block decodes");
    for (index, node) in nodes.iter_mut().enumerate().skip(1) {
        assert!(
            matches!(
                node.process_block(wire.clone()).await.unwrap(),
                Either::Right(_)
            ),
            "{stage}: node {index} accepts the block"
        );
        // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
        // F5; decision Q2): a protocol-6 block stores no mergeable entry of the branch offered
        // play. It was:
        // git show 14b867d52:casper/tests/helper/offered_replay_usage.rs | sed -n '64,72p'
    }
    assert!(
        matches!(
            nodes[0].process_block(wire.clone()).await.unwrap(),
            Either::Right(_)
        ),
        "{stage}: the producer accepts its own block"
    );

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // decision Q2): on protocol 6 every node executes the ordered block and fixes one record for
    // it, so every role's replay is the equal record that every node fixes. The usage records of
    // the branch offered replay (producer self-replay, validator replay) retire with the offered
    // batch play. It was:
    // git show 14b867d52:casper/tests/helper/offered_replay_usage.rs | sed -n '82,120p'
    let records = records_of(nodes, &wire.block_hash).await;
    assert!(
        records.windows(2).all(|pair| pair[0] == pair[1]),
        "{stage}: every node fixes the same record"
    );
    wire
}
