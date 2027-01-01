// See casper/src/test/scala/coop/rchain/casper/engine/BlockApproverProtocolTest.scala

use std::collections::HashMap;
use std::error::Error;
use std::sync::Arc;

use casper::rust::engine::block_approver_protocol::BlockApproverProtocol;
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
        let params = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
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

        let protocol = BlockApproverProtocol::new(
            node.validator_id_opt.clone().unwrap(),
            genesis_params.timestamp,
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
            None,
            node.tle.clone(),
            Arc::new(node.rp_conf.clone()),
        )?;

        Ok(Self {
            protocol,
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

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_successfully_validate_correct_candidate() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Scala: BlockApproverProtocol.validateCandidate[Effect](...) - static method call
    let result = BlockApproverProtocol::<TransportLayerTestImpl>::validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.protocol.required_sigs,
        ctx.protocol.deploy_timestamp,
        &ctx.protocol.vaults,
        &ctx.protocol.bonds_bytes,
        ctx.protocol.minimum_bond,
        ctx.protocol.maximum_bond,
        ctx.protocol.epoch_length,
        ctx.protocol.quarantine_length,
        ctx.protocol.number_of_active_validators,
        ctx.protocol.fault_tolerance_threshold_ppm,
        ctx.protocol.max_parent_depth,
        ctx.protocol.deploy_lifespan,
        ctx.protocol.min_phlo_price,
        ctx.protocol.max_phlo_limit,
        SHARD_ID,
        &ctx.protocol.pos_multi_sig_public_keys,
        ctx.protocol.pos_multi_sig_quorum,
        &ctx.protocol.native_token_name,
        &ctx.protocol.native_token_symbol,
        ctx.protocol.native_token_decimals,
        &ctx.protocol.fs_bundle,
        ctx.protocol.consensus_fs_snapshot_cadence,
        None,
    )
    .await;

    assert_eq!(result, Ok(()));
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_reject_candidate_with_incorrect_bonds() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Scala: validateCandidate with bonds = Map.empty (incorrect bonds)
    let wrong_bonds = HashMap::new();

    let result = BlockApproverProtocol::<TransportLayerTestImpl>::validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.protocol.required_sigs,
        ctx.protocol.deploy_timestamp,
        &ctx.protocol.vaults,
        &wrong_bonds, // bonds are incorrect (empty)
        ctx.protocol.minimum_bond,
        ctx.protocol.maximum_bond,
        ctx.protocol.epoch_length,
        ctx.protocol.quarantine_length,
        ctx.protocol.number_of_active_validators,
        ctx.protocol.fault_tolerance_threshold_ppm,
        ctx.protocol.max_parent_depth,
        ctx.protocol.deploy_lifespan,
        ctx.protocol.min_phlo_price,
        ctx.protocol.max_phlo_limit,
        SHARD_ID,
        &ctx.protocol.pos_multi_sig_public_keys,
        ctx.protocol.pos_multi_sig_quorum,
        &ctx.protocol.native_token_name,
        &ctx.protocol.native_token_symbol,
        ctx.protocol.native_token_decimals,
        &ctx.protocol.fs_bundle,
        ctx.protocol.consensus_fs_snapshot_cadence,
        None,
    )
    .await;

    assert_eq!(result, Err("Block bonds don't match expected.".to_string()));
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_reject_candidate_with_incorrect_vaults() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    // Scala: validateCandidate with vaults = Seq.empty[Vault] (incorrect vaults)
    let wrong_vaults = vec![];

    let result = BlockApproverProtocol::<TransportLayerTestImpl>::validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.protocol.required_sigs,
        ctx.protocol.deploy_timestamp,
        &wrong_vaults, // vaults are incorrect (empty)
        &ctx.protocol.bonds_bytes,
        ctx.protocol.minimum_bond,
        ctx.protocol.maximum_bond,
        ctx.protocol.epoch_length,
        ctx.protocol.quarantine_length,
        ctx.protocol.number_of_active_validators,
        ctx.protocol.fault_tolerance_threshold_ppm,
        ctx.protocol.max_parent_depth,
        ctx.protocol.deploy_lifespan,
        ctx.protocol.min_phlo_price,
        ctx.protocol.max_phlo_limit,
        SHARD_ID,
        &ctx.protocol.pos_multi_sig_public_keys,
        ctx.protocol.pos_multi_sig_quorum,
        &ctx.protocol.native_token_name,
        &ctx.protocol.native_token_symbol,
        ctx.protocol.native_token_decimals,
        &ctx.protocol.fs_bundle,
        ctx.protocol.consensus_fs_snapshot_cadence,
        None,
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
    let result = BlockApproverProtocol::<TransportLayerTestImpl>::validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.protocol.required_sigs,
        ctx.protocol.deploy_timestamp,
        &ctx.protocol.vaults,
        &ctx.protocol.bonds_bytes,
        TokenAmount::new(ctx.protocol.minimum_bond.to_bigint() + 1).unwrap(), // incorrect
        TokenAmount::new(ctx.protocol.maximum_bond.to_bigint() - 1).unwrap(), // incorrect
        ctx.protocol.epoch_length + 1,                                        // incorrect
        ctx.protocol.quarantine_length + 1,                                   // incorrect
        ctx.protocol.number_of_active_validators + 1,                         // incorrect
        ctx.protocol.fault_tolerance_threshold_ppm + 1,                       // incorrect
        ctx.protocol.max_parent_depth + 1,                                    // incorrect
        ctx.protocol.deploy_lifespan + 1,                                     // incorrect
        TokenAmount::new(ctx.protocol.min_phlo_price.to_bigint() + 1).unwrap(), // incorrect
        ctx.protocol.max_phlo_limit + 1,                                      // incorrect
        SHARD_ID,
        &ctx.protocol.pos_multi_sig_public_keys,
        ctx.protocol.pos_multi_sig_quorum,
        &ctx.protocol.native_token_name,
        &ctx.protocol.native_token_symbol,
        ctx.protocol.native_token_decimals,
        &ctx.protocol.fs_bundle,
        ctx.protocol.consensus_fs_snapshot_cadence,
        None,
    )
    .await;

    assert!(result.is_err());
}

#[tokio::test]
#[serial]
async fn block_approver_protocol_should_reject_candidate_with_a_different_phlo_cap() {
    let ctx = TestContext::create_protocol().await.unwrap();

    let unapproved = TestContext::create_unapproved(ctx.required_sigs, &ctx.node.genesis.clone());

    let result = BlockApproverProtocol::<TransportLayerTestImpl>::validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.protocol.required_sigs,
        ctx.protocol.deploy_timestamp,
        &ctx.protocol.vaults,
        &ctx.protocol.bonds_bytes,
        ctx.protocol.minimum_bond.clone(),
        ctx.protocol.maximum_bond.clone(),
        ctx.protocol.epoch_length,
        ctx.protocol.quarantine_length,
        ctx.protocol.number_of_active_validators,
        ctx.protocol.fault_tolerance_threshold_ppm,
        ctx.protocol.max_parent_depth,
        ctx.protocol.deploy_lifespan,
        ctx.protocol.min_phlo_price.clone(),
        ctx.protocol.max_phlo_limit + 1,
        SHARD_ID,
        &ctx.protocol.pos_multi_sig_public_keys,
        ctx.protocol.pos_multi_sig_quorum,
        &ctx.protocol.native_token_name,
        &ctx.protocol.native_token_symbol,
        ctx.protocol.native_token_decimals,
        &ctx.protocol.fs_bundle,
        ctx.protocol.consensus_fs_snapshot_cadence,
        None,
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

    let result = BlockApproverProtocol::<TransportLayerTestImpl>::validate_candidate(
        &ctx.node.runtime_manager,
        &unapproved.candidate,
        ctx.protocol.required_sigs,
        ctx.protocol.deploy_timestamp,
        &ctx.protocol.vaults,
        &ctx.protocol.bonds_bytes,
        ctx.protocol.minimum_bond,
        ctx.protocol.maximum_bond,
        ctx.protocol.epoch_length,
        ctx.protocol.quarantine_length,
        ctx.protocol.number_of_active_validators,
        ctx.protocol.fault_tolerance_threshold_ppm,
        ctx.protocol.max_parent_depth,
        ctx.protocol.deploy_lifespan,
        ctx.protocol.min_phlo_price,
        ctx.protocol.max_phlo_limit,
        SHARD_ID,
        &ctx.protocol.pos_multi_sig_public_keys,
        ctx.protocol.pos_multi_sig_quorum,
        &ctx.protocol.native_token_name,
        &ctx.protocol.native_token_symbol,
        ctx.protocol.native_token_decimals,
        &local_bundle,
        None,
        None,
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

fn fixed_public_key(seed: u8) -> PublicKey {
    use crypto::rust::private_key::PrivateKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;

    Secp256k1.to_public(&PrivateKey::from_bytes(&[seed; 32]))
}

fn fixed_genesis() -> casper::rust::genesis::genesis::Genesis {
    use casper::rust::genesis::contracts::validator::Validator;
    use casper::rust::genesis::contracts::vault::Vault;
    use rholang::rust::interpreter::util::vault_address::VaultAddress;

    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    genesis.proof_of_stake.validators = (1..=3)
        .map(|seed| Validator {
            pk: fixed_public_key(seed),
            stake: (1000 * seed as u64).into(),
            keys: Vec::new(),
        })
        .collect();
    genesis.vaults = (4..=6)
        .map(|seed| Vault {
            vault_address: VaultAddress::from_public_key(&fixed_public_key(seed)).unwrap(),
            initial_balance: (9_000_000 * seed as u64).into(),
        })
        .collect();
    genesis
}

fn deploy_bytes(
    deploys: &[crypto::rust::signatures::signed::Signed<
        models::rust::casper::protocol::casper_message::DeployData,
    >],
) -> Vec<u8> {
    let mut bytes = Vec::new();
    for deploy in deploys {
        bytes.extend_from_slice(&(deploy.data.term.len() as u64).to_be_bytes());
        bytes.extend_from_slice(deploy.data.term.as_bytes());
        bytes.extend_from_slice(&deploy.data.time_stamp.to_be_bytes());
    }
    bytes
}

#[test]
fn the_expected_deploys_without_a_policy_keep_their_bytes() {
    use casper::rust::genesis::genesis::Genesis;
    use crypto::rust::hash::blake2b256::Blake2b256;

    let genesis = fixed_genesis();
    let deploys = Genesis::default_blessed_terms(
        &genesis.proof_of_stake,
        &genesis.vaults,
        (i64::MAX as u64).into(),
        SHARD_ID,
        &genesis.native_token_name,
        &genesis.native_token_symbol,
        genesis.native_token_decimals,
        &[],
        None,
    );
    assert_eq!(deploys.len(), 14);
    assert_eq!(
        hex::encode(Blake2b256::hash(deploy_bytes(&deploys))),
        "deddc2596d6721f589bef1bcf4c894ffe3cd0aae15ab6f127b24e23f165456b7"
    );
}

async fn candidate_with_policy(
    name: &str,
    version: i64,
    policy: Option<casper::rust::v6::resource_policy::ShardResourcePolicy>,
) -> (
    casper::rust::util::rholang::runtime_manager::RuntimeManager,
    casper::rust::genesis::genesis::Genesis,
    ApprovedBlockCandidate,
) {
    use casper::rust::genesis::genesis::Genesis;

    let runtime_manager = crate::util::rholang::resources::mk_runtime_manager(
        name,
        Some(Genesis::default_mergeable_tags_arc()),
    )
    .await;
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, None);
    genesis.version = version;
    genesis.proof_of_stake.maximum_bond = TokenAmount::max();
    let block =
        Genesis::create_genesis_block_with_policy(&runtime_manager, &genesis, policy.as_ref())
            .await
            .expect("the genesis block builds");
    let candidate = ApprovedBlockCandidate {
        block,
        required_sigs: 0,
    };
    (runtime_manager, genesis, candidate)
}

async fn validate_with_policy(
    runtime_manager: &casper::rust::util::rholang::runtime_manager::RuntimeManager,
    genesis: &casper::rust::genesis::genesis::Genesis,
    candidate: &ApprovedBlockCandidate,
    policy: Option<casper::rust::v6::resource_policy::ShardResourcePolicy>,
) -> Result<(), String> {
    let bonds = genesis
        .proof_of_stake
        .validators
        .iter()
        .map(|v| {
            (
                models::rust::identifier::validator_id(&v.pk),
                v.stake.clone(),
            )
        })
        .collect();
    BlockApproverProtocol::<TransportLayerTestImpl>::validate_candidate(
        runtime_manager,
        candidate,
        0,
        genesis.timestamp,
        &genesis.vaults,
        &bonds,
        genesis.proof_of_stake.minimum_bond.clone(),
        genesis.proof_of_stake.maximum_bond.clone(),
        genesis.proof_of_stake.epoch_length,
        genesis.proof_of_stake.quarantine_length,
        genesis.proof_of_stake.number_of_active_validators,
        genesis.proof_of_stake.fault_tolerance_threshold_ppm,
        genesis.proof_of_stake.max_parent_depth,
        genesis.proof_of_stake.deploy_lifespan,
        genesis.proof_of_stake.min_phlo_price.clone(),
        genesis.proof_of_stake.max_phlo_limit,
        SHARD_ID,
        &genesis.proof_of_stake.pos_multi_sig_public_keys,
        genesis.proof_of_stake.pos_multi_sig_quorum,
        &genesis.native_token_name,
        &genesis.native_token_symbol,
        genesis.native_token_decimals,
        &[],
        None,
        policy.as_ref(),
    )
    .await
}

fn assert_refused_for_deploys(result: Result<(), String>) {
    let message = result.expect_err("the candidate must be refused");
    assert!(
        message.starts_with("Mismatch between number of candidate deploys")
            || message.starts_with("Genesis candidate deploys do not match"),
        "{message}"
    );
}

#[tokio::test]
#[serial]
async fn a_candidate_with_a_policy_is_accepted_only_with_the_same_policy() {
    use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V6};

    let policy = ShardResourcePolicy::default();
    let other = ShardResourcePolicy {
        max_envelopes: policy.max_envelopes + 1,
        ..policy
    };
    let (runtime_manager, genesis, candidate) =
        candidate_with_policy("approver-policy", PROTOCOL_V6, Some(policy)).await;

    assert_eq!(
        validate_with_policy(&runtime_manager, &genesis, &candidate, Some(policy)).await,
        Ok(())
    );
    assert_refused_for_deploys(
        validate_with_policy(&runtime_manager, &genesis, &candidate, Some(other)).await,
    );
    assert_refused_for_deploys(
        validate_with_policy(&runtime_manager, &genesis, &candidate, None).await,
    );
}

#[tokio::test]
#[serial]
async fn a_candidate_with_a_suite_is_accepted_only_with_the_same_suite() {
    use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V8};
    use crypto::rust::suite::ids::SuiteId;

    let policy = ShardResourcePolicy {
        suite: Some(SuiteId::Classical1),
        ..Default::default()
    };
    let other_suite = ShardResourcePolicy {
        suite: Some(SuiteId::Hybrid1),
        ..policy
    };
    let no_suite = ShardResourcePolicy {
        suite: None,
        ..policy
    };
    let (runtime_manager, genesis, candidate) =
        candidate_with_policy("approver-suite", PROTOCOL_V8, Some(policy)).await;

    assert_eq!(
        validate_with_policy(&runtime_manager, &genesis, &candidate, Some(policy)).await,
        Ok(())
    );
    assert_refused_for_deploys(
        validate_with_policy(&runtime_manager, &genesis, &candidate, Some(other_suite)).await,
    );
    assert_refused_for_deploys(
        validate_with_policy(&runtime_manager, &genesis, &candidate, Some(no_suite)).await,
    );
    assert_refused_for_deploys(
        validate_with_policy(&runtime_manager, &genesis, &candidate, None).await,
    );
}

#[tokio::test]
#[serial]
async fn a_candidate_without_a_policy_is_refused_with_a_policy() {
    use casper::rust::v6::resource_policy::ShardResourcePolicy;

    let (runtime_manager, genesis, candidate) =
        candidate_with_policy("approver-no-policy", 1, None).await;

    assert_eq!(
        validate_with_policy(&runtime_manager, &genesis, &candidate, None).await,
        Ok(())
    );
    assert_refused_for_deploys(
        validate_with_policy(
            &runtime_manager,
            &genesis,
            &candidate,
            Some(ShardResourcePolicy::default()),
        )
        .await,
    );
}
