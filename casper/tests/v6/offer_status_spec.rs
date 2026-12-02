// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the offer is a v6.1
// envelope and its rejection is an entry of the branch's EnvelopeRejectionLog. The replaced lines
// were:
// use block_storage::rust::deploy::offer_rejection::OfferRejection;
// use casper::rust::casper::Casper;
// use casper::rust::util::construct_deploy;
use block_storage::rust::deploy::key_value_deploy_storage::EnvelopeRejection;
use casper::rust::api::block_api::BlockAPI;
use casper::rust::v6::receipt::OfferedStatus;
use models::rust::deploy_id::DeployIdV6;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::offered_deploy::{basic_deploy_data, OfferedDeploy};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

async fn status(node: &TestNode, id: &[u8]) -> OfferedStatus {
    BlockAPI::offered_status(&node.engine_cell, id)
        .await
        .expect("an offered status")
}

async fn standalone() -> TestNode {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, None),
        ))
        .await
        .expect("genesis");
    TestNode::standalone(genesis)
        .await
        .expect("standalone node")
}

#[tokio::test]
async fn an_offer_reports_unknown_pending_rejected_pending_then_ordered() {
    let mut node = standalone().await;
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the offer is a
    // v6.1 envelope, its id is its DeployIdV6, the rejection is quarantined in the branch's
    // EnvelopeRejectionLog, and the block entry is found by its identity. The replaced lines were:
    // let offer = construct_deploy::basic_deploy_data(1, None, Some(node.genesis.shard_id.clone()))
    //     .expect("an offer");
    // let id = offer.sig.to_vec();
    // node.casper.deploy(offer.clone()).unwrap(),
    // let rejection = OfferRejection {
    //     deploy_id: id.clone(),
    // assert!(node
    //     .deploy_storage
    //     .record_rejection(rejection.clone())
    //     .unwrap());
    // assert!(!node.deploy_storage.contains_sig(&id).unwrap());
    //     .add_block_from_deploys(&[])
    //     .any(|deploy| deploy.deploy.sig == offer.sig));
    let offer = basic_deploy_data(1, None, Some(node.genesis.shard_id.clone())).expect("an offer");
    let id = offer.sig.to_vec();
    let deploy_id = DeployIdV6::try_from(id.as_slice()).expect("a v6.1 offer has a DeployIdV6");

    assert_eq!(status(&node, &id).await, OfferedStatus::Unknown);
    assert!(matches!(
        node.deploy(offer.clone()).expect("the offer is admitted"),
        Either::Right(_)
    ));
    assert_eq!(status(&node, &id).await, OfferedStatus::Pending);

    let rejection = EnvelopeRejection {
        deploy_id,
        pre_state_root: Some(vec![3; 32]),
        block_number: 1,
        reason: "refused by the gate".to_string(),
    };
    assert!(node
        .deploy_storage
        .quarantine_envelope(rejection.clone())
        .expect("the rejection is recorded"));
    assert!(!node
        .deploy_storage
        .contains_envelope_id(&deploy_id)
        .expect("the pool is readable"));
    assert_eq!(status(&node, &id).await, OfferedStatus::Rejected(rejection));

    assert!(matches!(
        node.deploy(offer.clone())
            .expect("the offer is admitted again"),
        Either::Right(_)
    ));
    assert_eq!(status(&node, &id).await, OfferedStatus::Pending);

    let block = node
        .add_block_from_deploys(&Vec::<OfferedDeploy>::new())
        .await
        .expect("a block with the offer");
    assert!(block
        .body
        .deploys
        .iter()
        .any(|deploy| deploy.identity_bytes() == offer.sig.as_ref()));
    assert_eq!(status(&node, &id).await, OfferedStatus::Ordered {
        block_hash: block.block_hash.clone(),
    });
}

#[tokio::test]
async fn an_empty_offer_id_is_refused() {
    let node = standalone().await;
    assert!(BlockAPI::offered_status(&node.engine_cell, &[])
        .await
        .is_err());
}

// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5): an
// envelope of an inactive authorization format, for the port below.
fn inactive_envelope(shard_id: &str) -> models::rust::deploy_envelope::DeployEnvelope {
    use crypto::rust::private_key::PrivateKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signed::Cosigned;
    use models::rust::cost_deploy_data::DeployData;
    use models::rust::deploy_envelope::DeployEnvelope;

    DeployEnvelope::from_body_envelope(
        Cosigned::create_single_envelope(
            DeployData {
                parameters: Vec::new(),
                term: "Nil".to_owned(),
                language: "rholang".to_owned(),
                time_stamp: 1,
                valid_after_block_number: 0,
                shard_id: shard_id.to_owned(),
                expiration_timestamp: None,
                authority_presentations: Vec::new(),
            },
            Box::new(Secp256k1),
            PrivateKey::from_bytes(&[4; 32]),
        )
        .expect("the body envelope signs"),
    )
    .expect("the body envelope builds")
}

// Added by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// ported from the creator tests
// `active_funding_selects_offered_on_every_block_and_ignores_legacy_pending` and
// `inactive_pending_envelope_is_quarantined_without_stopping_selection`, which retire with the
// offered selection of the creator. On protocol 6 the engine orders only offered envelopes: a
// body-only deploy and an envelope of an inactive format in the pool do not stop the block, and
// neither is ordered.
#[tokio::test]
async fn a_block_orders_only_offers_and_skips_body_only_deploys_and_inactive_envelopes() {
    let mut node = standalone().await;
    let shard_id = node.genesis.shard_id.clone();
    let body_only =
        casper::rust::util::construct_deploy::basic_deploy_data(73, None, Some(shard_id.clone()))
            .expect("a body-only deploy");
    let body_only_sig = body_only.sig.clone();
    node.deploy_storage
        .add(vec![body_only])
        .expect("the pool takes the body-only deploy");
    let inactive = inactive_envelope(&shard_id);
    let inactive_id = inactive.identity().as_bytes().to_vec();
    node.deploy_storage
        .add_envelope_if_absent(&inactive)
        .expect("the pool takes the inactive envelope");
    let offer = basic_deploy_data(1, None, Some(shard_id)).expect("an offer");
    assert!(matches!(
        node.deploy(offer.clone()).expect("the offer is admitted"),
        Either::Right(_)
    ));

    let block = node
        .add_block_from_deploys(&Vec::<OfferedDeploy>::new())
        .await
        .expect("a block with the offer");
    let ordered: Vec<&[u8]> = block
        .body
        .deploys
        .iter()
        .map(|deploy| deploy.identity_bytes())
        .collect();
    assert!(ordered.contains(&offer.sig.as_ref()));
    assert!(!ordered.contains(&body_only_sig.as_ref()));
    assert!(!ordered.contains(&inactive_id.as_slice()));
}
