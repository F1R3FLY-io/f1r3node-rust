use std::sync::Arc;

use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
use casper::rust::v6::inclusion::{screen_offers, GateScreen};
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the pool holds v6.1
// envelopes, keyed by DeployIdV6. The replaced lines were
// `use casper::rust::util::construct_deploy;`, `use crypto::rust::signatures::signed::Signed;` and
// `use models::rust::casper::protocol::casper_message::{DeployData, ProcessedDeploy};`.
use models::rust::deploy_envelope::DeployEnvelope;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the offer is a v6.1
// envelope with the signed limit 1_000 and price 3. The replaced builder signed a legacy
// `construct_deploy::source_deploy` with them on the body.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 6; step 5): the gate commits the
// smaller of the signed limit and the estimate's bound, and `Nil` has bound 0, so its need is 0
// and the unfunded offer passed the screen (test-2). The term makes one COMM, so each offer needs
// REV. It was:
// fn offer(sk: &PrivateKey, ts: i64) -> DeployEnvelope { crate::v6::v6_envelope(sk, ts, "Nil", 1_000, 3) }
fn offer(sk: &PrivateKey, ts: i64) -> DeployEnvelope {
    crate::v6::v6_envelope(
        sk,
        ts,
        "new x in { x!(1) | for (_ <- x) { Nil } }",
        1_000,
        3,
    )
}

#[tokio::test]
async fn a_refused_offer_reports_rejected_and_leaves_the_pool() {
    let (rich_sk, rich_pk) = Secp256k1.new_key_pair();
    let (poor_sk, _) = Secp256k1.new_key_pair();
    let rm = mk_runtime_manager(
        "v6-offer-screen",
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.vaults = vec![Vault {
        vault_address: VaultAddress::from_public_key(&rich_pk).unwrap(),
        initial_balance: 100_000.into(),
    }];
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    let root = block.body.state.post_state_hash.clone();

    let mut kvm = InMemoryStoreManager::new();
    let pool = KeyValueDeployStorage::new(&mut kvm).await.unwrap();
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, B9, plan E.1): the screen
    // takes envelopes, and the pool and its rejection log are keyed by DeployIdV6. The replaced
    // lines added the signed deploys with `pool.add`, screened `ProcessedDeploy::empty` entries,
    // compared `kept[0].deploy.sig` and read `pool.contains_sig` and `pool.rejection` by signature.
    let (funded, unfunded) = (offer(&rich_sk, 1), offer(&poor_sk, 2));
    let (funded_id, unfunded_id) = (crate::v6::v6_id(&funded), crate::v6::v6_id(&unfunded));
    pool.add_envelopes(&[funded.clone(), unfunded.clone()])
        .expect("the pool takes the envelopes");

    let screen = GateScreen::new(Arc::new(rm));
    let kept = screen_offers(
        &screen,
        &pool,
        vec![funded.clone(), unfunded.clone()],
        &root,
        7,
        1,
    )
    .await
    .expect("the screen runs");

    assert_eq!(kept, vec![funded.clone()]);
    assert!(pool
        .contains_envelope_id(&funded_id)
        .expect("the pool reads"));
    assert!(pool.envelope_rejection(&funded_id).is_none());

    assert!(!pool
        .contains_envelope_id(&unfunded_id)
        .expect("the pool reads"));
    let rejection = pool
        .envelope_rejection(&unfunded_id)
        .expect("the refusal is recorded");
    assert_eq!(rejection.block_number, 7);
    assert_eq!(rejection.pre_state_root, Some(root.to_vec()));
    assert!(rejection.reason.contains("needs"), "{}", rejection.reason);
}
