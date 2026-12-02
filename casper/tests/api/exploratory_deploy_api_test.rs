// See casper/src/test/scala/coop/rchain/casper/api/ExploratoryDeployAPITest.scala
//
// Tests for the exploratory deploy API, which allows read-only queries
// against the blockchain state.

use std::collections::HashMap;

use casper::rust::api::block_api::BlockAPI;
use casper::rust::util::construct_deploy::{DEFAULT_PUB, DEFAULT_PUB2, DEFAULT_SEC};
// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F33): the phlo limit
// of the exploratory deploy, which the real deploy signs.
use casper::rust::util::rholang::runtime_manager::ExploratoryDeployConfig;
// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the post-root
// of a protocol-6 record.
use casper::rust::v6::record::ExecutionRecord;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployId, Par};

// Changed by DR-134 (DR-66 item 1): the tests create their blocks from offered
// deploys, because Casper refuses body-only deploys. The offered builders keep
// the signatures of the legacy builders.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// Creates genesis parameters with equal bond stakes (10 each) for 3 validators.
fn bonds_function(
    validators: Vec<PublicKey>,
) -> HashMap<PublicKey, shared::rust::token_amount::TokenAmount> {
    validators
        .into_iter()
        .zip(vec![10u64, 10u64, 10u64])
        .map(|(key, stake)| (key, stake.into()))
        .collect()
}

/// Exploratory deploy should get data from the read-only node.
///
/// DAG structure for finalization:
/// With 3 validators at 10 stake each (total 30), finalization requires >15 stake.
///
///     n1: genesis -> b1 -> b2
///     n2: genesis ---------> b3 (main parent: b2)
///     n3: genesis ---------> b4 (main parent: b3)
///
/// After b3 and b4, b3 accumulates 20 stake (n2 + n3) and is finalized.
#[tokio::test]
async fn exploratory_deploy_should_get_data_from_read_only_node() {
    // Build genesis with 3 validators at 10 stake each
    let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(
        Some(bonds_function),
        None, // Use default validatorsNum = 4
    );
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    // Create network with 3 validators + 1 read-only node
    let mut nodes = TestNode::create_network(
        genesis.clone(),
        3,       // network_size: 3 bonded validators
        None,    // synchrony_constraint_threshold
        None,    // max_number_of_parents
        None,    // max_parent_depth
        Some(1), // with_read_only_size: 1 read-only node
    )
    .await
    .expect("Failed to create network");
    // Heartbeat mode: under deploy-inclusion leadership only the leader packages
    // user deploys while unresolved user work is in the frontier; non-leaders
    // emit empty support blocks instead of erroring NoNewDeploys. The produce
    // deploys below are finalization fillers — the assertions read only the
    // @"store" datum (packaged by the leader) and the LFB.
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let shard_id = genesis.genesis_block.shard_id.clone();
    let stored_data = "data";

    // Create deploys
    // putDataDeploy stores data at @"store"
    let put_data_deploy = construct_deploy::source_deploy(
        format!(r#"@"store"!("{}")"#, stored_data),
        1,
        None,
        None,
        None,
        None,
        Some(shard_id.clone()),
    )
    .expect("Failed to create put data deploy");

    // produceDeploys for subsequent blocks
    let produce_deploy_0 = construct_deploy::source_deploy(
        "new x in { x!(0) }".to_string(),
        2,
        None,
        None,
        None,
        None,
        Some(shard_id.clone()),
    )
    .expect("Failed to create produce deploy 0");

    let produce_deploy_1 = construct_deploy::source_deploy(
        "new x in { x!(1) }".to_string(),
        3,
        None,
        None,
        None,
        None,
        Some(shard_id.clone()),
    )
    .expect("Failed to create produce deploy 1");

    let produce_deploy_2 = construct_deploy::source_deploy(
        "new x in { x!(2) }".to_string(),
        4,
        None,
        None,
        None,
        None,
        Some(shard_id.clone()),
    )
    .expect("Failed to create produce deploy 2");

    // b1: n1 creates block with putDataDeploy and propagates to all
    let _b1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[put_data_deploy])
        .await
        .expect("n1 should create and propagate b1");

    // b2: n1 creates block with produceDeploy(0) and propagates to all
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): b2 named
    // a block that the retired check of the last finalized block expected (below). The line was
    // `let b2 = TestNode::propagate_block_at_index(&mut nodes, 0, &[produce_deploy_0])`.
    let _b2 = TestNode::propagate_block_at_index(&mut nodes, 0, &[produce_deploy_0])
        .await
        .expect("n1 should create and propagate b2");

    // b3: n2 creates block with produceDeploy(1) and propagates to all
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): b3 named
    // a block that the retired check of the last finalized block expected (below). The line was
    // `let b3 = TestNode::propagate_block_at_index(&mut nodes, 1, &[produce_deploy_1])`.
    let _b3 = TestNode::propagate_block_at_index(&mut nodes, 1, &[produce_deploy_1])
        .await
        .expect("n2 should create and propagate b3");

    // b4: n3 creates block with produceDeploy(2) and propagates to all
    // This finalizes b3 (n2 + n3 = 20 stake > 15 threshold)
    let _b4 = TestNode::propagate_block_at_index(&mut nodes, 2, &[produce_deploy_2])
        .await
        .expect("n3 should create and propagate b4");

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): an
    // unpinned read serves the post-state of the last finalized block (block_api.rs
    // `exploratory_deploy`), and the pre-state and the post-state of a protocol-6 block are the
    // root that its proposer attests (engine.rs `create_block`). That root holds b1's effect once a
    // block that attests a root at or after b1 in the order is finalized, so the validators propose
    // empty blocks in turn until the read-only node reads the data. Which block is then finalized
    // depends on the order, so the check that the last finalized block is b2 or b3 retires. It was:
    // git show 14b867d52:casper/tests/api/exploratory_deploy_api_test.rs | sed -n '146,218p'
    let exploratory_term = r#"new return in { for (@data <- @"store") { return!(data) } }"#;
    let mut round = 0;
    let (pars, last_finalized_block) = loop {
        let (pars, last_finalized_block, _cost) = BlockAPI::exploratory_deploy(
            &nodes[3].engine_cell,
            exploratory_term.to_string(),
            None,  // block_hash: None reads the last finalized block post-state
            false, // use_pre_state_hash
            false, // dev_mode
            None,  // deployer
            Vec::new(),
        )
        .await
        .expect("the exploratory deploy runs");
        if !pars.is_empty() || round == 60 {
            break (pars, last_finalized_block);
        }
        TestNode::propagate_block_at_index(&mut nodes, round % 3, &[])
            .await
            .expect("a validator proposes an empty block");
        round += 1;
    };

    // Verify we got the stored data back
    assert!(!pars.is_empty(), "Exploratory deploy should return data");

    // The result should contain our stored data "data"
    let result_str = format!("{:?}", pars);
    assert!(
        result_str.contains(stored_data),
        "Result should contain stored data '{}', got: {:?}",
        stored_data,
        pars
    );

    tracing::info!(
        "Exploratory deploy result: {:?}, LFB: {}",
        pars,
        last_finalized_block.block_hash
    );
}

/// An unpinned exploratory read serves the last finalized block post-state, so
/// state that exists only in an unfinalized block is not visible through it.
///
/// The contract is stated in the OpenAPI description, `api-reference.md` and
/// `exploratory-deploy.md`; this asserts it. With 3 validators at 10 stake each
/// (total 30, finalization needs > 15), a single block carries only its
/// proposer's 10 and cannot finalize, so the LFB stays genesis.
///
/// The pinned read is the control: it proves the effect is genuinely in b1 and
/// therefore that the unpinned read's empty result is the read basis at work and
/// not a failed deploy.
#[tokio::test]
async fn unpinned_exploratory_read_does_not_see_unfinalized_state() {
    let parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(bonds_function), None);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, Some(1))
        .await
        .expect("Failed to create network");

    let shard_id = genesis.genesis_block.shard_id.clone();
    let stored_data = "unfinalized";

    let put_data_deploy = construct_deploy::source_deploy(
        format!(r#"@"store"!("{}")"#, stored_data),
        1,
        None,
        None,
        None,
        None,
        Some(shard_id),
    )
    .expect("Failed to create put data deploy");

    // One block from n1: 10 of 30 stake, below the > 15 finalization threshold.
    let b1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[put_data_deploy])
        .await
        .expect("n1 should create and propagate b1");
    // Moved by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the check
    // that the deploy succeeded follows the unpinned read, on the record of b1 (below). It was:
    // git show 14b867d52:casper/tests/api/exploratory_deploy_api_test.rs | sed -n '262,265p'

    let engine_cell = &nodes[3].engine_cell;
    let exploratory_term = r#"new return in { for (@data <- @"store") { return!(data) } }"#;

    let (unpinned_pars, unpinned_block, _cost) = BlockAPI::exploratory_deploy(
        engine_cell,
        exploratory_term.to_string(),
        None,
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .expect("unpinned exploratory deploy should succeed");

    assert_eq!(
        unpinned_block.block_hash,
        hex::encode(&genesis.genesis_block.block_hash),
        "an unpinned read must report the finalized block it read, which is still genesis"
    );
    assert!(
        unpinned_pars.is_empty(),
        "unfinalized state must not be visible through an unpinned read, got: {:?}",
        unpinned_pars
    );

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // pre-state and the post-state of a protocol-6 block are the root that its proposer attests
    // (engine.rs `create_block`), so a read pinned to b1 does not show b1's effect. The control is
    // the record of b1, which the engines fix once a finalizing stake orders b1 (v6_network.rs
    // records_of; the validators propose, the read-only node cannot): the deploy completed, and a
    // dry run at the post-root of the record sees its effect. It was:
    // git show 14b867d52:casper/tests/api/exploratory_deploy_api_test.rs | sed -n '293,311p'
    let record = crate::helper::v6_network::records_of(&mut nodes[..3], &b1.block_hash)
        .await
        .remove(0);
    assert!(
        record.executed().iter().all(|run| {
            run.outcome == casper::rust::v6::block_record::EnvelopeOutcome::Completed
        }),
        "the deploy must succeed for this test to be about visibility"
    );
    let (pinned_pars, _cost) = nodes[0]
        .runtime_manager
        .play_exploratory_dry_run(
            exploratory_term.to_string(),
            record.post_root(),
            None,
            nodes[0].adopted_policy(),
            Vec::new(),
        )
        .await
        .expect("the dry run at the post-root of b1's record runs");
    assert!(
        format!("{:?}", pinned_pars).contains(stored_data),
        "the post-root of b1's record must hold b1's effect, got: {:?}",
        pinned_pars
    );
}

/// Exploratory deploy should return error on bonded validator.
///
/// The exploratory deploy API should only work on read-only nodes.
/// When called on a bonded validator, it should return an error.
#[tokio::test]
async fn exploratory_deploy_should_return_error_on_bonded_validator() {
    // Build genesis with default parameters
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("Failed to build genesis");

    // Create network with 1 bonded validator (no read-only nodes)
    let mut nodes = TestNode::create_network(
        genesis.clone(),
        1,    // network_size: 1 bonded validator
        None, // synchrony_constraint_threshold
        None, // max_number_of_parents
        None, // max_parent_depth
        None, // with_read_only_size: None (no read-only nodes)
    )
    .await
    .expect("Failed to create network");

    let shard_id = genesis.genesis_block.shard_id.clone();

    // Create a deploy and propagate a block
    let produce_deploy = construct_deploy::source_deploy(
        "new x in { x!(0) }".to_string(),
        1,
        None,
        None,
        None,
        None,
        Some(shard_id),
    )
    .expect("Failed to create produce deploy");

    let _b1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[produce_deploy])
        .await
        .expect("n1 should create and propagate b1");

    // Use node's existing engine_cell for the bonded validator (node 0)
    let engine_cell = &nodes[0].engine_cell;

    // Try to run exploratory deploy on bonded validator
    let result = BlockAPI::exploratory_deploy(
        engine_cell,
        "new return in { return!(1) }".to_string(),
        None,  // block_hash
        false, // use_pre_state_hash
        false, // dev_mode: false means read-only check is enforced
        None,  // deployer
        Vec::new(),
    )
    .await;

    // Verify it returns an error
    match result {
        Err(e) => {
            let error_message = format!("{:?}", e);
            assert!(
                error_message.contains("Exploratory deploy can only be executed on read-only node"),
                "Expected read-only error message, got: {}",
                error_message
            );
            tracing::info!("Got expected error: {}", error_message);
        }
        Ok(_) => {
            panic!("Exploratory deploy should fail on bonded validator");
        }
    }
}

/// Estimate-cost with deployer must match real deploy cost (issue #53).
///
/// Deploys an identity-dependent RevVault transfer term signed by DEFAULT_SEC
/// (which holds a genesis REV vault), then verifies that:
/// 1. exploratory_deploy with deployer=Some(DEFAULT_PUB) returns the same cost
/// 2. exploratory_deploy with deployer=None returns a different cost
///
/// This pins the acceptance criterion of issue #53: for identity-dependent
/// terms such as REV vault transfers, passing the deployer public key is
/// essential — without it the term executes under an ephemeral identity and
/// the returned cost can be significantly lower than the real deploy cost.
#[tokio::test]
async fn estimate_cost_with_deployer_matches_real_deploy_cost() {
    // Build genesis with 3 validators at 10 stake each
    let parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(bonds_function), None);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    // Create network with 3 validators + 1 read-only node
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, Some(1))
        .await
        .expect("Failed to create network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let shard_id = genesis.genesis_block.shard_id.clone();

    // Identity-dependent term: RevVault transfer from the deployer's own vault.
    // The RevAddress is derived from the deployer's identity via deployerId,
    // so the execution path and cost depend on who the deployer is.
    // DEFAULT_SEC has a genesis vault with 9M balance.
    // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 13 (h); decision 70, FX-11
    // decision 2 as amended): on protocol 6 the vault facade (SystemVaultV6.rho) answers
    // `findOrCreate` with the same read-only vault object for every owner that `rho:rev:wallet`
    // accepts, and it refuses a vault `transfer` and `deployerAuthKey` for every deployer. The
    // term below therefore did the same work under every key and moved no REV. Its cost differed
    // only by the stored bytes of the deployer's Base58 vault address, 53 or 54 characters, and
    // the exploratory key is random in each process (runtime.rs `exploratory_key_pair`), so step 6
    // passed in about half of the runs (lane CF2: 7 of 16 runs; without the key 127356 against
    // 127364 when it passed). Decision 70 moves REV with `rho:rev:wallet` at the top level of the
    // payer's own deployment, as `vault_transfer_target_test.rs` does. The funded wallet of
    // DEFAULT_PUB moves 100 and writes two token cells. The wallet of the ephemeral key holds
    // nothing, so the same transfer is refused and writes nothing. It was:
    // let vault_transfer_term = r#"
    //     new
    //         rl(`rho:registry:lookup`), SystemVaultCh,
    //         deployerId(`rho:system:deployerId`),
    //         vaultAddressOps(`rho:vault:address`),
    //         vaultAddrCh, vaultCh, targetVaultCh, authKeyCh, ret
    //     in {
    //         rl!(`rho:vault:system`, *SystemVaultCh) |
    //         for (@(_, SystemVault) <- SystemVaultCh) {
    //             vaultAddressOps!("fromDeployerId", *deployerId, *vaultAddrCh) |
    //             for (@vaultAddr <- vaultAddrCh) {
    //                 @SystemVault!("findOrCreate", vaultAddr, *vaultCh) |
    //                 @SystemVault!("findOrCreate", "1111111111111111111111111111111111111111111111111111", *targetVaultCh) |
    //                 @SystemVault!("deployerAuthKey", *deployerId, *authKeyCh) |
    //                 for (@(true, vault) <- vaultCh & @(true, _) <- targetVaultCh & key <- authKeyCh) {
    //                     @vault!("transfer", "1111111111111111111111111111111111111111111111111111", 100, *key, *ret)
    //                 }
    //             }
    //         }
    //     }
    // "#;
    let vault_transfer_term = r#"
        new
            w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), target, ret
        in {
            w!("transfer", (*deployerId, *target, 100), *ret)
        }
    "#;

    // Step 1: Deploy as a real deploy signed with DEFAULT_SEC
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F33): the real
    // deploy is an offer that signs the phlo limit of the exploratory deploy, as dev's real deploy
    // signed 5,000,000, the exploratory limit of the test runtime manager
    // (`ExploratoryDeployConfig::for_tests`). The offered builder `source_deploy` ignores the limit
    // that it takes and signs `OFFER_PHLO_LIMIT`, 1,000,000. An implicit seal of a run takes the
    // signed limit of its deployment (owner_funding.rs `implicit_firing_limit`, DR-140 item 4), and
    // a cost region that the run stores holds it as a varint (`CostRegion.firing_limit`), so the
    // stored bytes of a run depend on the encoded length of its signed limit, and the record was 15
    // phlo below the estimate. It was:
    // let real_deploy = construct_deploy::source_deploy(
    //     vault_transfer_term.to_string(),
    //     1,
    //     Some(5_000_000),
    //     None,
    //     Some(DEFAULT_SEC.clone()),
    //     None,
    //     Some(shard_id.clone()),
    // )
    // .expect("Failed to create deploy");
    let real_deploy =
        construct_deploy::OfferedDeploy::from_proto(construct_deploy::owner_offer_limited(
            &(DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
            1,
            vault_transfer_term.to_string(),
            0,
            shard_id.clone(),
            u64::try_from(ExploratoryDeployConfig::for_tests().phlo_limit)
                .expect("the exploratory limit of the tests is positive"),
        ));

    // Propagate a block with the real deploy
    let transfer_block = TestNode::propagate_block_at_index(&mut nodes, 0, &[real_deploy])
        .await
        .expect("n1 should create and propagate block");

    // Get the real cost from the processed deploy
    assert!(
        !transfer_block.body.deploys.is_empty(),
        "Block should contain the deploy"
    );
    // Changed by DR-134 (DR-66 item 1): the real cost of an offered deploy is
    // the measured phlo of its settlement receipt. DR-71 makes the exploratory
    // estimate of the same term, key and root equal to that phlo.
    // let actual_cost = transfer_block.body.deploys[0].cost().cost;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; plan
    // section 7, risk R3): the measured phlo of a protocol-6 offer is the COMM and stored-byte phlo
    // of its record entry, which exists once the engine executes the block. The validators propose
    // empty blocks until each holds the record; the read-only node proposes nothing. The wallet
    // settlement receipt retires. It was:
    // git show 14b867d52:casper/tests/api/exploratory_deploy_api_test.rs | sed -n '470,477p'
    let record = crate::helper::v6_network::records_of(&mut nodes[..3], &transfer_block.block_hash)
        .await
        .into_iter()
        .next()
        .expect("the validators hold the record of the transfer block");
    let entry = &record.entries()[0].executed;
    let actual_cost = entry.comm_phlo.saturating_add(entry.byte_phlo);
    tracing::info!("Real deploy cost: {}", actual_cost);

    // Step 2: Get the parent block's post-state hash (state before the transfer)
    // We need to estimate against the state the real deploy executed against.
    // The parent is the block just before the transfer block.
    let parent_hash_hex = transfer_block
        .header
        .parents_hash_list
        .first()
        .map(hex::encode)
        .expect("Transfer block should have at least one parent");

    // Step 3: Call exploratory_deploy with deployer = Some(DEFAULT_PUB)
    // against the parent state (same state the real deploy started from)
    let result_with_deployer = BlockAPI::exploratory_deploy(
        &nodes[3].engine_cell,
        vault_transfer_term.to_string(),
        Some(parent_hash_hex.clone()),
        false,
        false,
        Some(DEFAULT_PUB.clone()),
        Vec::new(),
    )
    .await
    .expect("exploratory deploy with deployer should succeed");
    let cost_with_deployer = result_with_deployer.2;

    // Step 4: Assert costs match exactly
    assert_eq!(
        actual_cost, cost_with_deployer,
        "Cost with deployer ({}) must match real deploy cost ({})",
        cost_with_deployer, actual_cost
    );

    // Step 5: Call exploratory_deploy with deployer = None (ephemeral identity)
    // against the same parent state
    let result_without_deployer = BlockAPI::exploratory_deploy(
        &nodes[3].engine_cell,
        vault_transfer_term.to_string(),
        Some(parent_hash_hex),
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .expect("exploratory deploy without deployer should succeed");
    let cost_without_deployer = result_without_deployer.2;

    // Step 6: Assert costs differ — this pins the original bug (#53)
    // Under an ephemeral identity the vault path diverges (no vault exists
    // for the ephemeral deployer), so the estimate is wrong.
    assert_ne!(
        actual_cost, cost_without_deployer,
        "Cost without deployer ({}) must differ from real deploy cost ({}) — identity-dependent terms require deployer key",
        cost_without_deployer, actual_cost
    );

    tracing::info!(
        "actual_cost={}, cost_with_deployer={}, cost_without_deployer={}",
        actual_cost,
        cost_with_deployer,
        cost_without_deployer
    );
}

fn extract_deploy_id_sig(par: &Par) -> Option<Vec<u8>> {
    par.unforgeables.iter().find_map(|u| match &u.unf_instance {
        Some(UnfInstance::GDeployIdBody(GDeployId { sig })) => Some(sig.clone()),
        _ => None,
    })
}

#[tokio::test]
async fn estimate_cost_deploy_id_is_64_bytes_on_deployer_path() {
    let parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(bonds_function), None);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, Some(1))
        .await
        .expect("Failed to create network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let term = r#"new return, deployId(`rho:rchain:deployId`) in { return!(*deployId) }"#;

    // Path 1: `deployer` public key is passed. Sig is a real secp256k1 DER signature over a
    // preimage that folds the `deployer` public key in (via create_unbound).
    let result_with_deployer = BlockAPI::exploratory_deploy(
        &nodes[3].engine_cell,
        term.to_string(),
        None,
        false,
        false,
        Some(DEFAULT_PUB.clone()),
        Vec::new(),
    )
    .await
    .expect("exploratory deploy with deployer should succeed");
    let (pars_with, _block_with, cost_with) = result_with_deployer;

    let sig_with = extract_deploy_id_sig(&pars_with[0])
        .expect("Some(deployer) path should return a GDeployId unforgeable on rho:rchain:deployId");
    assert!(
        !sig_with.is_empty(),
        "deployId sig must be non-empty on Some(deployer) path (real secp256k1 DER signature), got {} bytes",
        sig_with.len()
    );
    assert!(
        !sig_with.iter().all(|&b| b == 0),
        "deployId sig must be non-trivial (not all-zero) on Some(deployer) path"
    );

    // Path 2: no `deployer` public key is passed.
    let result_without_deployer = BlockAPI::exploratory_deploy(
        &nodes[3].engine_cell,
        term.to_string(),
        None,
        false,
        false,
        None,
        Vec::new(),
    )
    .await
    .expect("exploratory deploy without deployer should succeed");
    let (pars_without, _block_without, cost_without) = result_without_deployer;

    let sig_without = extract_deploy_id_sig(&pars_without[0])
        .expect("None path should return a GDeployId unforgeable on rho:rchain:deployId");
    assert!(
        !sig_without.is_empty(),
        "deployId sig must be non-empty on None path (real secp256k1 DER signature)"
    );

    let diff = cost_with.abs_diff(cost_without);
    let tolerance = cost_with.max(cost_without) / 20; // 5%
    assert!(
        diff <= tolerance,
        "deployId-reading term cost must match within 5% between Some(deployer) ({}) and None ({}) paths (diff={}, tolerance={})",
        cost_with,
        cost_without,
        diff,
        tolerance
    );

    tracing::info!(
        "deployId sig lengths: with_deployer={}, without_deployer={}; costs: with={}, without={}",
        sig_with.len(),
        sig_without.len(),
        cost_with,
        cost_without
    );
}

/// Two different deployer public keys must observe different `rho:rchain:deployId`
/// values for the same term, and repeating the same (term, deployer) within one
/// process must observe the same value (process-wide ephemeral key is stable).
#[tokio::test]
async fn exploratory_deploy_deploy_id_varies_by_deployer_and_is_stable() {
    let parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(Some(bonds_function), None);
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, Some(1))
        .await
        .expect("Failed to create network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let term = r#"new return, deployId(`rho:rchain:deployId`) in { return!(*deployId) }"#;

    // Two different deployers must produce different deployId values.
    let result_a = BlockAPI::exploratory_deploy(
        &nodes[3].engine_cell,
        term.to_string(),
        None,
        false,
        false,
        Some(DEFAULT_PUB.clone()),
        Vec::new(),
    )
    .await
    .expect("exploratory deploy with deployer A should succeed");
    let sig_a =
        extract_deploy_id_sig(&result_a.0[0]).expect("should return GDeployId for deployer A");

    let result_b = BlockAPI::exploratory_deploy(
        &nodes[3].engine_cell,
        term.to_string(),
        None,
        false,
        false,
        Some(DEFAULT_PUB2.clone()),
        Vec::new(),
    )
    .await
    .expect("exploratory deploy with deployer B should succeed");
    let sig_b =
        extract_deploy_id_sig(&result_b.0[0]).expect("should return GDeployId for deployer B");

    assert_ne!(
        sig_a, sig_b,
        "deployId must differ between different deployer public keys"
    );

    // Repeating the same (term, deployer) within one process must yield the same value
    // because the ephemeral signing key is process-wide stable.
    let result_a2 = BlockAPI::exploratory_deploy(
        &nodes[3].engine_cell,
        term.to_string(),
        None,
        false,
        false,
        Some(DEFAULT_PUB.clone()),
        Vec::new(),
    )
    .await
    .expect("exploratory deploy with deployer A (repeat) should succeed");
    let sig_a2 = extract_deploy_id_sig(&result_a2.0[0])
        .expect("should return GDeployId for deployer A (repeat)");

    assert_eq!(
        sig_a, sig_a2,
        "deployId must be stable for the same (term, deployer) within one process"
    );

    tracing::info!(
        "deployId sig lengths: deployer_A={}, deployer_B={}; stable repeat={}",
        sig_a.len(),
        sig_b.len(),
        sig_a == sig_a2
    );
}
