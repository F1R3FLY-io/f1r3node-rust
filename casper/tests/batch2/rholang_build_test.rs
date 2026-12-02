// See casper/src/test/scala/coop/rchain/casper/batch2/RholangBuildTest.scala

use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::util::rholang::tools::Tools;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::{construct_deploy, rspace_util};
use casper::rust::util::rspace_util;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::deploy_envelope::DeployEnvelope;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

// Unchanged by the dev merge of 2026-11-18 (DR-138, P-SEED): dev derives a
// body-only deploy's names with `Tools::deploy_name_rng` (its name seed, PR
// #1025). An offered deploy seeds its names from its identity, so this
// derivation stays.
// Changed by DR-134 (DR-66 item 1): an offered deploy seeds its names from its
// identity (`Tools::user_envelope_rng`).
// fn calculate_unforgeable_name(timestamp: i64) -> String {
//     let secp256k1 = Secp256k1;
//     let public_key = secp256k1.to_public(&construct_deploy::DEFAULT_SEC);
//     let unforgeable_id = Tools::unforgeable_name_rng(&public_key, timestamp).next();
fn calculate_unforgeable_name(deploy: &DeployEnvelope) -> String {
    let unforgeable_id = Tools::user_envelope_rng(deploy).next();
    let unforgeable_id_u8: Vec<u8> = unforgeable_id.iter().map(|&b| b as u8).collect();
    hex::encode(unforgeable_id_u8)
}

#[tokio::test]
async fn our_build_system_should_allow_import_of_rholang_sources_into_scala_code() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P7): the charge and
    // the effect of the deploy are in the record of its block, and the node alone fixes a record only
    // when the genesis bonds one validator (window fix F22). It was
    // `.build_genesis_with_parameters(None)`.
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1)),
        ))
        .await
        .expect("Failed to build genesis");

    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();

    let code = r#"
new testRet, double, rl(`rho:registry:lookup`), ListOpsCh, getBlockData(`rho:block:data`),
    timeRtn, stdout(`rho:io:stdout`), doubleRet
in {
  contract double(@x, ret) = { ret!(2 * x) } |
  rl!(`rho:lang:listOps`, *ListOpsCh) |
  for(@(_, ListOps) <- ListOpsCh) {
    @ListOps!("map", [2, 3, 5, 7], *double, *doubleRet)
  } |
  getBlockData!(*timeRtn) |
  for (@_, @timestamp, @_ <- timeRtn & @doubles <- doubleRet) {
    testRet!((doubles, "The timestamp is ${timestamp}" %% {"timestamp" : timestamp}))
  }
}
"#;

    let deploy = construct_deploy::source_deploy_now(
        code.to_string(),
        None,
        None,
        Some(genesis.genesis_block.shard_id.clone()),
    )
    .unwrap();

    let signed_block = node
        .add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .unwrap();

    assert_eq!(signed_block.body.deploys.len(), 1);
    assert!(!signed_block.body.deploys[0].is_failed());
    // Changed by DR-134 (DR-66 item 1): the native meter's measured phlo of the
    // offer (COMMs and bytes), in place of the legacy charge.
    // assert_eq!(signed_block.body.deploys[0].cost().cost, 52_835);
    // Changed by G3 (DR-135): stored seals carry the region price, so every
    // seal that the offer measures holds one more field, and the measured
    // phlo grows from 199_102 to 199_154 (measured on 2026-10-19).
    // assert_eq!(signed_block.body.deploys[0].cost().cost, 199_102);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): every stored price has exactly 32
    // bytes (D4), so each price field of a measured seal has 34 bytes. A zero price, which the old
    // uint64 field left out, adds 34 bytes, and a price below 128 adds 32 bytes. The measured phlo
    // grows from 199_154 to 207_348 (measured on 2026-11-24).
    // assert_eq!(signed_block.body.deploys[0].cost().cost, 199_154);
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P7): the body entry
    // of an offer is always ordered, with cost 0 (OfferedProcessedDeploy::ordered), and the record
    // entry holds the COMM and stored-byte phlo of the run (v6_network::executed_entry). It was
    // `assert_eq!(signed_block.body.deploys[0].cost().cost, 207_348);`.
    let executed = crate::helper::v6_network::executed_entry(
        std::slice::from_mut(&mut node),
        &signed_block.block_hash,
        deploy.sig.as_ref(),
    )
    .await;
    assert_eq!(
        executed.outcome,
        casper::rust::v6::block_record::EnvelopeOutcome::Completed
    );
    // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the pin is the
    // measured COMM and stored-byte phlo of the record entry on protocol 6, 174,429. It was:
    // assert_eq!(executed.comm_phlo + executed.byte_phlo, 207_348);
    assert_eq!(executed.comm_phlo + executed.byte_phlo, 174_429);

    let expected_timestamp = signed_block.header.timestamp;
    let expected = format!(
        r#"([4, 6, 10, 14], "The timestamp is {}")"#,
        expected_timestamp
    );

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P7): the read is at
    // the post-state root of the block's record. It was:
    // let data = rspace_util::get_data_at_private_channel(
    //     &signed_block,
    //     // Changed by DR-134 (DR-66 item 1).
    //     // &calculate_unforgeable_name(deploy.data.time_stamp),
    //     &calculate_unforgeable_name(&deploy.envelope),
    //     &node.runtime_manager,
    // )
    // .await;
    let block_root = crate::helper::v6_network::record_post_root(
        std::slice::from_mut(&mut node),
        &signed_block.block_hash,
    )
    .await;
    let data = rspace_util::get_data_at(
        &block_root,
        &crate::helper::v6_network::private_channel(&calculate_unforgeable_name(&deploy.envelope)),
        &node.runtime_manager,
    )
    .await;

    assert_eq!(data, vec![expected]);
}

// Builds genesis with a LARGE REV-vault set and executes it — a genesis-scale smoke test that a
// many-wallet genesis assembles and runs without error (the Scala original used 16,000 addresses and
// asserted no genesis-log warnings; Rust has no in-test log-warning capture, so this checks the
// genesis builds + a standalone node stands up without panicking). The Scala 16,000 count does NOT
// finish in practical time in the Rust port (genesis vault creation is ~linear at ~tens of ms per
// vault → >20 min at 16k), so the count is reduced to 1,000 — still an order of magnitude beyond the
// ordinary genesis specs (which use a handful of vaults) while completing in a bounded time. Kept
// ignored (run explicitly with --ignored) because it is still heavy (~minute+) and its assertion is a
// weak smoke check; correct per-vault issuance is covered with real balance assertions by
// `genesis::contracts::vault_issuance_test` and `genesis::genesis_from_input_files_...rev_vaults`.
#[tokio::test]
#[ignore = "heavy: 1,000-vault genesis-scale smoke test (~minute+); run explicitly with --ignored"]
async fn our_build_system_should_execute_the_genesis_block() {
    const REV_ADDRESS_COUNT: i32 = 1000;

    let mut vaults = Vec::new();
    let secp256k1 = Secp256k1;

    for i in 1..=REV_ADDRESS_COUNT {
        let (_, public_key) = secp256k1.new_key_pair();
        let rev_address =
            rholang::rust::interpreter::util::vault_address::VaultAddress::from_public_key(
                &public_key,
            )
            .expect("Failed to create RevAddress from public key");

        vaults.push(Vault {
            vault_address: rev_address,
            initial_balance: (i as u64).into(),
        });
    }

    let genesis = GenesisBuilder::new()
        .with_vaults(vaults)
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis with vaults");

    let _node = TestNode::standalone(genesis.clone()).await.unwrap();

    // Scala: (logEff.warns should be(Nil)).pure[Effect]
    // Note: In Rust we don't have direct access to log warnings in tests like in Scala
    // If we got here without panicking, the genesis was successfully created
}
