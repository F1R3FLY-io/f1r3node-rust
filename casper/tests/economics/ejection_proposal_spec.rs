use casper::rust::economics::bucket_view::LeakyBucketProposal;
use models::rust::casper::protocol::casper_message::{BlockMessage, ClaimFamily};
use models::rust::validator::Validator;

use super::support::{
    admit_everywhere, create, create_by_own_view, fund_validators, identity, network,
    open_ejection, request_ejections, state_of,
};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// A block from `node` carrying its request to eject one of `targets`.
async fn create_offering(node: &mut TestNode, targets: &[Validator]) -> BlockMessage {
    request_ejections(node, targets).await;
    create(node, LeakyBucketProposal::abstaining().fixed()).await
}

/// The targets of the ejection claims `block` opened, in identity order.
async fn ejections(node: &TestNode, block: &BlockMessage) -> Vec<Validator> {
    let mut opened: Vec<Validator> = state_of(node, block)
        .await
        .claims
        .iter()
        .filter(|record| {
            record.claim.family == ClaimFamily::Eject
                && record.claim.opened_at == block.body.state.block_number
        })
        .map(|record| record.claim.target.clone())
        .collect();
    opened.sort();
    opened
}

/// The ejection requests waiting in `node`'s pool.
fn pooled_requests(node: &TestNode) -> usize {
    node.deploy_storage
        .read_all()
        .expect("pool")
        .into_iter()
        .filter(|deploy| deploy.data.term.contains("\"ejectValidator\""))
        .count()
}

/// A node asks once for each target while its request waits, and withdraws
/// the request once its floor holds another validator's claim against the
/// target open.
#[tokio::test]
async fn a_waiting_request_is_not_repeated_and_is_withdrawn_once_a_claim_opens() {
    let mut nodes = network(3, |_| {}).await;
    let target = identity(&nodes[2]);

    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(pooled_requests(&nodes[0]), 1, "asked once");

    open_ejection(&mut nodes, 1, std::slice::from_ref(&target)).await;
    let mut rounds = 0;
    while !nodes[0].casper.bucket_view.ejection_claim_open(&target) {
        assert!(rounds < 12, "the floor comes to hold the claim");
        let block = create_by_own_view(&mut nodes[1 + rounds % 2]).await;
        admit_everywhere(&mut nodes, &block).await;
        rounds += 1;
    }

    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(
        pooled_requests(&nodes[0]),
        0,
        "the waiting request is withdrawn"
    );
}

/// A request waiting in the pool survives a restart, and the restarted node
/// does not ask for the same ejection again.
#[tokio::test]
async fn a_restarted_node_does_not_repeat_a_waiting_request() {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(3));
    fund_validators(&mut parameters.2);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("genesis");
    let mut nodes = TestNode::create_network(genesis.clone(), 3, Some(0.0), None, None, None)
        .await
        .expect("network");
    let target = identity(&nodes[2]);
    request_ejections(&nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(pooled_requests(&nodes[0]), 1);

    let restarted = nodes.remove(0).reopen(&genesis).await;
    request_ejections(&restarted, std::slice::from_ref(&target)).await;
    assert_eq!(
        pooled_requests(&restarted),
        1,
        "asked once across the restart"
    );
}

/// A view can be stale, so a request the contract refuses opens nothing, and
/// the requester takes its targets in turn, so a refused one does not hold
/// back an acceptable one.
#[tokio::test]
async fn refused_ejection_requests_open_nothing() {
    let mut nodes = network(3, |_| {}).await;

    let stranger: Validator = prost::bytes::Bytes::from(vec![9u8; 65]);
    let first = create_offering(&mut nodes[0], std::slice::from_ref(&stranger)).await;
    assert!(
        ejections(&nodes[0], &first).await.is_empty(),
        "an unseated target is refused"
    );
    admit_everywhere(&mut nodes, &first).await;

    let target = identity(&nodes[2]);
    let opening = create_offering(&mut nodes[0], std::slice::from_ref(&target)).await;
    assert_eq!(ejections(&nodes[0], &opening).await, vec![target.clone()]);
    admit_everywhere(&mut nodes, &opening).await;

    // An unseated target, one already under proceedings, an acceptable one
    // and the requester itself: one request a block, in turn, and only the
    // acceptable one opens.
    let other = identity(&nodes[0]);
    let own = identity(&nodes[1]);
    let offered = [stranger, target, other.clone(), own];
    let mut opened = Vec::new();
    for _ in 0..3 {
        let block = create_offering(&mut nodes[1], &offered).await;
        opened.extend(ejections(&nodes[1], &block).await);
        admit_everywhere(&mut nodes, &block).await;
    }
    assert_eq!(opened, vec![other]);
}
