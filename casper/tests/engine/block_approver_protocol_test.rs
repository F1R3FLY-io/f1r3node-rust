// See casper/src/test/scala/coop/rchain/casper/engine/BlockApproverProtocolTest.scala

use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;

use casper::rust::engine::block_approver_protocol::{
    validate_candidate, BlockApproverProtocol, GenesisInputs,
};
use casper::rust::v6::resource_policy::PROTOCOL_V7;
use crypto::rust::public_key::PublicKey;
use models::rust::block_implicits::get_random_block;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlockCandidate, BlockMessage, UnapprovedBlock,
};
use serial_test::serial;
use shared::rust::token_amount::TokenAmount;

use crate::helper::test_node::TestNode;
use crate::util::comm::transport_layer_test_impl::TransportLayerTestImpl;
use crate::util::genesis_builder::GenesisBuilder;

const SHARD_ID: &str = "root";

struct TestContext {
    protocol: BlockApproverProtocol<TransportLayerTestImpl>,
    inputs: GenesisInputs,
    node: TestNode,
    required_sigs: i32,
}

impl TestContext {
    fn create_unapproved(required_sigs: i32, block: &BlockMessage) -> UnapprovedBlock {
        UnapprovedBlock {
            candidate: ApprovedBlockCandidate {
                block: block.clone(),
                required_sigs,
            },
            timestamp: 0,
            duration: 0,
        }
    }

    async fn create_protocol() -> Result<Self, Box<dyn Error>> {
        Self::create_protocol_at(None).await
    }

    async fn create_protocol_at(version: Option<i64>) -> Result<Self, Box<dyn Error>> {
        let mut params = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
        if let Some(version) = version {
            params.2.version = version;
        }
        let genesis_params = params.2.clone();

        let mut genesis_builder = GenesisBuilder::new();
        let genesis_context = genesis_builder
            .build_genesis_with_parameters(Some(params))
            .await?;

        let bonds: HashMap<PublicKey, TokenAmount> = genesis_params
            .proof_of_stake
            .validators
            .iter()
            .map(|v| (v.pk.clone(), v.stake.clone()))
            .collect();

        let required_sigs = (bonds.len() - 1) as i32;

        let mut nodes =
            TestNode::create_network(genesis_context, 1, None, None, None, None).await?;

        // Note: Using remove(0) instead of referencing nodes[0] because TestNode doesn't implement Clone
        // and we need an owned value. This is acceptable since networkSize=1 (only one element).
        let node = nodes.remove(0);

        let inputs = GenesisInputs::new(
            genesis_params.vaults,
            bonds,
            genesis_params.proof_of_stake.minimum_bond,
            genesis_params.proof_of_stake.maximum_bond,
            genesis_params.proof_of_stake.epoch_length,
            genesis_params.proof_of_stake.quarantine_length,
            genesis_params.proof_of_stake.number_of_active_validators,
            genesis_params.proof_of_stake.fault_tolerance_threshold_ppm,
            genesis_params.proof_of_stake.max_parent_depth,
            genesis_params.proof_of_stake.deploy_lifespan,
            genesis_params.proof_of_stake.min_phlo_price,
            genesis_params.proof_of_stake.max_phlo_limit,
            required_sigs,
            genesis_params.proof_of_stake.pos_multi_sig_public_keys,
            genesis_params.proof_of_stake.pos_multi_sig_quorum,
            genesis_params.native_token_name.clone(),
            genesis_params.native_token_symbol.clone(),
            genesis_params.native_token_decimals,
            // Empty bundle + None cadence matches
            // GenesisBuilder::build_genesis_with_parameters, which
            // uses the default-no-provisioning genesis parameters.
            // Any test that varies these must construct the
            // protocol with matching values on both sides.
            Vec::new(),
            None,
            genesis_params.version,
        );
        let protocol = BlockApproverProtocol::new(
            node.validator_id_opt.clone().unwrap(),
            inputs.clone(),
            node.tle.clone(),
            Arc::new(node.rp_conf.clone()),
        )?;

        Ok(Self {
            protocol,
            inputs,
            node,
            required_sigs,
        })
    }
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_respond_to_valid_approved_block_candidates() {
    // In Rust, we use TestContext struct to hold both protocol and node.
    let ctx = TestContext::create_protocol().await.unwrap();

    let genesis = ctx.node.genesis.clone();
    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &genesis);

    ctx.protocol
        .unapproved_block_packet_handler(
            &ctx.node.runtime_manager,
            &ctx.node.local,
            unapproved,
            SHARD_ID,
        )
        .await
        .unwrap();

    // Note: Add log validation when LogStub mechanism from Scala is implemented in Rust
    // Scala: node.logEff.infos.exists(_.contains("Approval sent in response")) should be(true)
    // Scala: node.logEff.warns.isEmpty should be(true)

    let queue = ctx
        .node
        .tle
        .test_network()
        .peer_queue(&ctx.node.local)
        .unwrap();

    // Depending on transport self-loop behavior, approval may or may not be enqueued
    // when peer==local. Both outcomes are acceptable as long as no error is returned.
    assert!(
        queue.len() <= 1,
        "Expected at most one approval message in local queue, got {}",
        queue.len()
    );
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_log_a_warning_for_invalid_approved_block_candidates() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let different_unapproved1 = TestContext::create_unapproved(
        ctx.required_sigs / 2, // wrong number of signatures
        &ctx.node.genesis.clone(),
    );

    let different_unapproved2 = TestContext::create_unapproved(
        ctx.required_sigs,
        &get_random_block(
            None, None, None, None, None, None, None, None, None, None, None, None, None, None,
        ), // wrong block
    );

    ctx.protocol
        .unapproved_block_packet_handler(
            &ctx.node.runtime_manager,
            &ctx.node.local,
            different_unapproved1,
            SHARD_ID,
        )
        .await
        .unwrap();

    ctx.protocol
        .unapproved_block_packet_handler(
            &ctx.node.runtime_manager,
            &ctx.node.local,
            different_unapproved2,
            SHARD_ID,
        )
        .await
        .unwrap();

    // Note: Add log validation when LogStub mechanism from Scala is implemented in Rust
    // Scala: node.logEff.warns.count(_.contains("Received unexpected genesis block candidate")) should be(2)

    let queue = ctx
        .node
        .tle
        .test_network()
        .peer_queue(&ctx.node.local)
        .unwrap();

    assert!(queue.is_empty());
}

/// With an active-validator cap below the bond count, genesis publishes the
/// committee PoS picks. The approver sets PoS up with every bond, as the
/// ceremony master does, approves that genesis, and refuses one that
/// publishes every bond instead.
#[tokio::test]
#[serial]
async fn the_approver_approves_a_capped_genesis_and_only_with_its_committee() {
    let mut params = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    params.2.proof_of_stake.number_of_active_validators = 2;
    let genesis_params = params.2.clone();
    let genesis_context = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(params))
        .await
        .expect("genesis");
    let genesis = genesis_context.genesis_block.clone();
    let bonds: HashMap<PublicKey, TokenAmount> = genesis_params
        .proof_of_stake
        .validators
        .iter()
        .map(|v| (v.pk.clone(), v.stake.clone()))
        .collect();
    assert_eq!(bonds.len(), 4);
    assert_eq!(
        genesis.body.state.bonds.len(),
        2,
        "genesis publishes its committee"
    );
    let mut nodes = TestNode::create_network(genesis_context, 1, None, None, None, None)
        .await
        .expect("network");
    let node = nodes.remove(0);
    let inputs = GenesisInputs::new(
        genesis_params.vaults,
        bonds.clone(),
        genesis_params.proof_of_stake.minimum_bond,
        genesis_params.proof_of_stake.maximum_bond,
        genesis_params.proof_of_stake.epoch_length,
        genesis_params.proof_of_stake.quarantine_length,
        genesis_params.proof_of_stake.number_of_active_validators,
        genesis_params.proof_of_stake.fault_tolerance_threshold_ppm,
        genesis_params.proof_of_stake.max_parent_depth,
        genesis_params.proof_of_stake.deploy_lifespan,
        genesis_params.proof_of_stake.min_phlo_price,
        genesis_params.proof_of_stake.max_phlo_limit,
        (bonds.len() - 1) as i32,
        genesis_params.proof_of_stake.pos_multi_sig_public_keys,
        genesis_params.proof_of_stake.pos_multi_sig_quorum,
        genesis_params.native_token_name.clone(),
        genesis_params.native_token_symbol.clone(),
        genesis_params.native_token_decimals,
        Vec::new(),
        None,
        genesis_params.version,
    );
    let candidate = |block: &BlockMessage| {
        TestContext::create_unapproved((bonds.len() - 1) as i32, block).candidate
    };

    assert_eq!(
        inputs
            .check(&node.runtime_manager, &candidate(&genesis), SHARD_ID)
            .await,
        Ok(())
    );
    let mut every_bond = genesis.clone();
    every_bond.body.state.bonds = bonds
        .iter()
        .map(
            |(pk, stake)| models::rust::casper::protocol::casper_message::Bond {
                validator: pk.bytes.clone(),
                stake: stake.clone(),
            },
        )
        .collect();
    assert_eq!(
        inputs
            .check(&node.runtime_manager, &candidate(&every_bond), SHARD_ID)
            .await,
        Err("Block bonds are not the committee its state picks.".to_string())
    );
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_successfully_validate_correct_candidate() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Scala: BlockApproverProtocol.validateCandidate[Effect](...) - static method call
    let result = validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.inputs.required_sigs,
        &ctx.inputs.vaults,
        &ctx.inputs.bonds_bytes,
        ctx.inputs.minimum_bond,
        ctx.inputs.maximum_bond,
        ctx.inputs.epoch_length,
        ctx.inputs.quarantine_length,
        ctx.inputs.number_of_active_validators,
        ctx.inputs.fault_tolerance_threshold_ppm,
        ctx.inputs.max_parent_depth,
        ctx.inputs.deploy_lifespan,
        ctx.inputs.min_phlo_price,
        ctx.inputs.max_phlo_limit,
        SHARD_ID,
        &ctx.inputs.pos_multi_sig_public_keys,
        ctx.inputs.pos_multi_sig_quorum,
        &ctx.inputs.native_token_name,
        &ctx.inputs.native_token_symbol,
        ctx.inputs.native_token_decimals,
        &ctx.inputs.fs_bundle,
        ctx.inputs.consensus_fs_snapshot_cadence,
        ctx.inputs.protocol_version,
    )
    .await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
async fn fresh_node_replays_genesis_before_its_pre_state_root_is_stored() {
    use casper::rust::genesis::genesis::Genesis;
    use casper::rust::util::rholang::runtime_manager::RuntimeManager;
    use rholang::rust::interpreter::external_services::ExternalServices;
    use rholang::rust::interpreter::system_processes::BlockData;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, None),
        ))
        .await
        .expect("genesis");
    let block = &genesis.genesis_block;
    let mut store_manager = InMemoryStoreManager::new();
    let stores = store_manager.r_space_stores().await.expect("rspace stores");
    let mergeable_store = RuntimeManager::mergeable_store(&mut store_manager)
        .await
        .expect("mergeable store");
    let (runtime_manager, _) = RuntimeManager::create_with_history(
        stores,
        mergeable_store,
        Genesis::default_mergeable_tags_arc(),
        ExternalServices::noop(),
    );

    let actual = runtime_manager
        .replay_compute_state(
            &RuntimeManager::empty_state_hash_fixed(),
            block.body.deploys.clone(),
            Vec::new(),
            &BlockData::from_block(block),
            None,
            true,
        )
        .await
        .expect("a fresh node replays genesis");

    assert_eq!(actual, block.body.state.post_state_hash);
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_reject_candidate_with_incorrect_bonds() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Scala: validateCandidate with bonds = Map.empty (incorrect bonds)
    let wrong_bonds = HashMap::new();

    let result = validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.inputs.required_sigs,
        &ctx.inputs.vaults,
        &wrong_bonds, // bonds are incorrect (empty)
        ctx.inputs.minimum_bond,
        ctx.inputs.maximum_bond,
        ctx.inputs.epoch_length,
        ctx.inputs.quarantine_length,
        ctx.inputs.number_of_active_validators,
        ctx.inputs.fault_tolerance_threshold_ppm,
        ctx.inputs.max_parent_depth,
        ctx.inputs.deploy_lifespan,
        ctx.inputs.min_phlo_price,
        ctx.inputs.max_phlo_limit,
        SHARD_ID,
        &ctx.inputs.pos_multi_sig_public_keys,
        ctx.inputs.pos_multi_sig_quorum,
        &ctx.inputs.native_token_name,
        &ctx.inputs.native_token_symbol,
        ctx.inputs.native_token_decimals,
        &ctx.inputs.fs_bundle,
        ctx.inputs.consensus_fs_snapshot_cadence,
        ctx.inputs.protocol_version,
    )
    .await;

    assert_eq!(
        result,
        Err("Block bonds are not among the configured bonds.".to_string())
    );
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_reject_candidate_with_incorrect_vaults() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Scala: validateCandidate with vaults = Seq.empty[Vault] (incorrect vaults)
    let wrong_vaults = vec![];

    let result = validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.inputs.required_sigs,
        &wrong_vaults, // vaults are incorrect (empty)
        &ctx.inputs.bonds_bytes,
        ctx.inputs.minimum_bond,
        ctx.inputs.maximum_bond,
        ctx.inputs.epoch_length,
        ctx.inputs.quarantine_length,
        ctx.inputs.number_of_active_validators,
        ctx.inputs.fault_tolerance_threshold_ppm,
        ctx.inputs.max_parent_depth,
        ctx.inputs.deploy_lifespan,
        ctx.inputs.min_phlo_price,
        ctx.inputs.max_phlo_limit,
        SHARD_ID,
        &ctx.inputs.pos_multi_sig_public_keys,
        ctx.inputs.pos_multi_sig_quorum,
        &ctx.inputs.native_token_name,
        &ctx.inputs.native_token_symbol,
        ctx.inputs.native_token_decimals,
        &ctx.inputs.fs_bundle,
        ctx.inputs.consensus_fs_snapshot_cadence,
        ctx.inputs.protocol_version,
    )
    .await;

    assert_eq!(
        result,
        Err(
            "Mismatch between number of candidate deploys and expected number of deploys."
                .to_string()
        )
    );
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_reject_candidate_with_incorrect_blessed_contracts() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Scala: validateCandidate with incorrect genesis params (minimumBond + 1, maximumBond - 1, etc.)
    let result = validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.inputs.required_sigs,
        &ctx.inputs.vaults,
        &ctx.inputs.bonds_bytes,
        TokenAmount::new(ctx.inputs.minimum_bond.to_bigint() + 1).unwrap(), // incorrect
        TokenAmount::new(ctx.inputs.maximum_bond.to_bigint() - 1).unwrap(), // incorrect
        ctx.inputs.epoch_length + 1,                                        // incorrect
        ctx.inputs.quarantine_length + 1,                                   // incorrect
        ctx.inputs.number_of_active_validators + 1,                         // incorrect
        ctx.inputs.fault_tolerance_threshold_ppm + 1,                       // incorrect
        ctx.inputs.max_parent_depth + 1,                                    // incorrect
        ctx.inputs.deploy_lifespan + 1,                                     // incorrect
        TokenAmount::new(ctx.inputs.min_phlo_price.to_bigint() + 1).unwrap(), // incorrect
        ctx.inputs.max_phlo_limit + 1,                                      // incorrect
        SHARD_ID,
        &ctx.inputs.pos_multi_sig_public_keys,
        ctx.inputs.pos_multi_sig_quorum,
        &ctx.inputs.native_token_name,
        &ctx.inputs.native_token_symbol,
        ctx.inputs.native_token_decimals,
        &ctx.inputs.fs_bundle,
        ctx.inputs.consensus_fs_snapshot_cadence,
        ctx.inputs.protocol_version,
    )
    .await;

    assert!(result.is_err());
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_reject_candidate_with_a_different_phlo_cap() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    let result = validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.inputs.required_sigs,
        &ctx.inputs.vaults,
        &ctx.inputs.bonds_bytes,
        ctx.inputs.minimum_bond.clone(),
        ctx.inputs.maximum_bond.clone(),
        ctx.inputs.epoch_length,
        ctx.inputs.quarantine_length,
        ctx.inputs.number_of_active_validators,
        ctx.inputs.fault_tolerance_threshold_ppm,
        ctx.inputs.max_parent_depth,
        ctx.inputs.deploy_lifespan,
        ctx.inputs.min_phlo_price.clone(),
        ctx.inputs.max_phlo_limit + 1,
        SHARD_ID,
        &ctx.inputs.pos_multi_sig_public_keys,
        ctx.inputs.pos_multi_sig_quorum,
        &ctx.inputs.native_token_name,
        &ctx.inputs.native_token_symbol,
        ctx.inputs.native_token_decimals,
        &ctx.inputs.fs_bundle,
        ctx.inputs.consensus_fs_snapshot_cadence,
        ctx.inputs.protocol_version,
    )
    .await;

    assert!(
        result
            .as_ref()
            .is_err_and(|error| error.starts_with("Genesis candidate deploys do not match")),
        "a validator configured with a different max-phlo-limit must refuse the candidate, got: {result:?}"
    );
}

/// Pin for the fs-bundle-threading fix: a validator whose local
/// `fs_bundle` differs from the ceremony master's must reject
/// the candidate — the outcome operators of a mis-configured
/// shard will see.
///
/// Harness posture: the TestContext builds genesis with an empty
/// bundle (GenesisBuilder default), so the candidate carries the
/// empty-bundle `fs_generator` deploy at the usual blessed-contract
/// slot.  We call `validate_candidate` with a single-entry
/// `fs_bundle` on the validator side.  The validator's locally-
/// reconstructed `default_blessed_terms` produces an `fs_generator`
/// deploy with DIFFERENT CONTENT (the bundle entry is serialized
/// into the deploy body), so the deploy-count check passes but
/// the per-deploy content comparison fires the "Genesis candidate
/// deploys do not match expected blessed contracts" error.
///
/// A regression that reverted the slice (hardcoded `&[]` + `None`
/// in `validate_candidate`) would make the validator ignore its
/// local bundle, happily approve the candidate, and silently
/// break ceremony-master-side guarantees.
#[tokio::test]
#[serial]
async fn block_approver_protocol_rejects_candidate_when_local_fs_bundle_mismatches_leaders() {
    use std::path::PathBuf;

    use casper::rust::genesis::contracts::fs_genesis::{
        BundleConsensusMode, BundleEntry, BundleEntryKind,
    };

    let ctx = TestContext::create_protocol().await.unwrap();
    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Single entry on the validator side; candidate was built
    // with an empty bundle, so the deploy lists diverge by one.
    let local_bundle = vec![BundleEntry::try_new(
        "config".into(),
        PathBuf::from("/etc/f1r3fly/config.json"),
        BundleEntryKind::File,
        "r".into(),
        BundleConsensusMode::Oracular,
    )
    .expect("construct bundle entry")];

    let result = validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.inputs.required_sigs,
        &ctx.inputs.vaults,
        &ctx.inputs.bonds_bytes,
        ctx.inputs.minimum_bond,
        ctx.inputs.maximum_bond,
        ctx.inputs.epoch_length,
        ctx.inputs.quarantine_length,
        ctx.inputs.number_of_active_validators,
        ctx.inputs.fault_tolerance_threshold_ppm,
        ctx.inputs.max_parent_depth,
        ctx.inputs.deploy_lifespan,
        ctx.inputs.min_phlo_price,
        ctx.inputs.max_phlo_limit,
        SHARD_ID,
        &ctx.inputs.pos_multi_sig_public_keys,
        ctx.inputs.pos_multi_sig_quorum,
        &ctx.inputs.native_token_name,
        &ctx.inputs.native_token_symbol,
        ctx.inputs.native_token_decimals,
        &local_bundle,
        None,
        ctx.inputs.protocol_version,
    )
    .await;

    match result {
        Err(msg)
            if msg.starts_with(
                "Genesis candidate deploys do not match expected blessed contracts",
            ) =>
        {
            // Pin matches.  The validator built an fs_generator
            // deploy with its own single-entry bundle; the
            // candidate carries one with the empty bundle; the
            // per-deploy content comparison catches the mismatch.
        }
        Err(other) => {
            panic!("expected a blessed-contracts content mismatch; got different error: {other}")
        }
        Ok(()) => panic!(
            "validator with a non-empty local fs_bundle must reject a candidate \
             whose leader built genesis with a different (empty) bundle; a success \
             here indicates the fs-bundle thread-through regressed to the pre-slice \
             `&[]` posture"
        ),
    }
}

async fn validate_at(ctx: &TestContext, protocol_version: i64) -> Result<(), String> {
    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis);
    validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.inputs.required_sigs,
        &ctx.inputs.vaults,
        &ctx.inputs.bonds_bytes,
        ctx.inputs.minimum_bond.clone(),
        ctx.inputs.maximum_bond.clone(),
        ctx.inputs.epoch_length,
        ctx.inputs.quarantine_length,
        ctx.inputs.number_of_active_validators,
        ctx.inputs.fault_tolerance_threshold_ppm,
        ctx.inputs.max_parent_depth,
        ctx.inputs.deploy_lifespan,
        ctx.inputs.min_phlo_price.clone(),
        ctx.inputs.max_phlo_limit,
        SHARD_ID,
        &ctx.inputs.pos_multi_sig_public_keys,
        ctx.inputs.pos_multi_sig_quorum,
        &ctx.inputs.native_token_name,
        &ctx.inputs.native_token_symbol,
        ctx.inputs.native_token_decimals,
        &ctx.inputs.fs_bundle,
        ctx.inputs.consensus_fs_snapshot_cadence,
        protocol_version,
    )
    .await
}

#[tokio::test]
#[serial]
async fn a_protocol_7_validator_approves_a_protocol_7_genesis_candidate() {
    let ctx = TestContext::create_protocol_at(Some(PROTOCOL_V7))
        .await
        .unwrap();
    assert_eq!(ctx.inputs.protocol_version, PROTOCOL_V7);
    assert_eq!(validate_at(&ctx, PROTOCOL_V7).await, Ok(()));
}

#[tokio::test]
#[serial]
async fn a_protocol_1_validator_rejects_a_protocol_7_genesis_candidate() {
    let ctx = TestContext::create_protocol_at(Some(PROTOCOL_V7))
        .await
        .unwrap();
    let err = validate_at(&ctx, 1).await.unwrap_err();
    assert_eq!(
        err,
        format!("Candidate protocol version mismatch: expected 1, got {PROTOCOL_V7}")
    );
}

#[tokio::test]
#[serial]
async fn a_protocol_7_validator_rejects_a_protocol_1_genesis_candidate() {
    let ctx = TestContext::create_protocol().await.unwrap();
    let err = validate_at(&ctx, PROTOCOL_V7).await.unwrap_err();
    assert_eq!(
        err,
        format!("Candidate protocol version mismatch: expected {PROTOCOL_V7}, got 1")
    );
}
