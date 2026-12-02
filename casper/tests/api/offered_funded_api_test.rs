use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::api::block_api::BlockAPI;
use casper::rust::api::block_report_api::BlockReportAPI;
use casper::rust::block_status::BlockError;
// Changed by the ca-canary merge of 2026-11-28 (D.1; window gate 4.1): `MultiParentCasper` loses its
// last uses (`block_dag`, `casper_shard_conf`) with the tests that the change retires or ports. It
// was `use casper::rust::casper::{Casper, MultiParentCasper};`.
use casper::rust::casper::Casper;
use casper::rust::report_store::ReportStore;
use casper::rust::safety_oracle::CliqueOracleImpl;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review F5):
// direct wallet funding, which retires. Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '11,13p'
use casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review F5):
// the vault balance query and the vault payer, which retire with vault custody. Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '15,15p'
// Added by the ca-canary merge of 2026-11-28 (D.3, review F5): the outcome of a protocol-6 run and
// the roots of its record.
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::record::ExecutionRecord;
use comm::rust::discovery::node_discovery::NodeDiscovery;
use comm::rust::errors::CommError;
use comm::rust::peer_node::PeerNode;
use comm::rust::rp::rp_conf::RPConfCell;
use crypto::rust::signatures::secp256k1::Secp256k1;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '21,21p'
use models::casper::v1::deploy_response::Message as DeployResponseMessage;
use models::casper::v1::deploy_service_server::DeployService;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '24,25p'
use models::rust::casper::protocol::casper_message::ProcessedUserDeploy;
use models::rust::cost_deploy_data::DeployData;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '29,46p'
use node::rust::api::deploy_grpc_service_v1::DeployGrpcServiceV1Impl;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '48,48p'
use prost::Message;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '50,50p'
// Changed by DR-116 (gap G6): unused after the port to offered envelopes.
// use rholang::rust::interpreter::accounting::native_phlo_rules::{
//     native_resource_compatibility_rule, NativePhloDimension,
// };
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '55,57p'
use rholang::rust::interpreter::util::vault_address::VaultAddress;
// Retired by the ca-canary merge of 2026-11-28 (D.3, review F5): imports whose only users retire.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '59,59p'
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token amounts of the offers, the
// receipts and the vault balances.
use shared::rust::u256::U256;

use crate::helper::block_util::resign_block;
// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review F5):
// the cost-cursor signer search, whose callers retire with the branch merge rule and the cost
// cursors (helper/cursor_signers.rs retires). Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '67,71p'
// Added by DR-116 (gap G6): the offer builder and the schedule moved to the
// shared offered test module.
// Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the schedule's only user retires.
// It was `use crate::helper::offered_deploy::{owner_direct_offer, selected_schedule};`.
// Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19): the offer
// builder that names the valid-after block, and the test shard. It was
// `use crate::helper::offered_deploy::owner_direct_offer;`.
use crate::helper::offered_deploy::{owner_direct_offer, owner_offer, TEST_SHARD};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

struct EmptyDiscovery;

#[async_trait::async_trait]
impl NodeDiscovery for EmptyDiscovery {
    async fn discover(&self) -> Result<(), CommError> { Ok(()) }

    fn peers(&self) -> Result<Vec<PeerNode>, CommError> { Ok(Vec::new()) }

    fn remove_peer(&self, _peer: &PeerNode) -> Result<(), CommError> { Ok(()) }
}

fn report_api(node: &TestNode) -> BlockReportAPI {
    let block_store = || {
        KeyValueBlockStore::new(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
    };
    BlockReportAPI::new(
        casper::rust::reporting_casper::noop(),
        ReportStore::new(Arc::new(InMemoryKeyValueStore::new())),
        node.engine_cell.clone(),
        block_store(),
        CliqueOracleImpl,
        false,
    )
}

fn offered_grpc_service(node: &TestNode) -> DeployGrpcServiceV1Impl {
    DeployGrpcServiceV1Impl::new(
        10,
        None,
        false,
        "test".to_string(),
        "root".to_string(),
        1.into(),
        "F1R3".to_string(),
        "F1R3".to_string(),
        8,
        false,
        false,
        node.engine_cell.clone(),
        report_api(node),
        models::rhoapi::Par::default(),
        KeyValueBlockStore::new(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        ),
        RPConfCell::new(node.rp_conf.clone()),
        node.connections_cell.clone(),
        Arc::new(EmptyDiscovery),
        100,
        Arc::new(AtomicBool::new(true)),
    )
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review F5):
// `offered_web_api`, whose only caller retires, and the direct-wallet offer builders `signed_offer`
// and `signed_offer_at`, which retire with direct wallet funding (their callers take the exact
// intent of `owner_direct_offer`). Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '134,250p'

async fn offered_v6_genesis(validators: usize) -> crate::util::genesis_builder::GenesisContext {
    // Changed by DR-116 (gap G6): the shared offered genesis builder.
    // let mut parameters =
    //     GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(validators));
    // parameters.2.version = 6;
    // parameters.2.proof_of_stake.min_phlo_price = 1;
    // let policy = PhloGenesisPolicy::from_schedule(&selected_schedule())
    //     .expect("selected schedule forms a genesis policy")
    //     .with_offered_funded_v6_active();
    // GenesisBuilder::new()
    //     .with_resource_policy(policy)
    //     .build_genesis_with_parameters(Some(parameters))
    //     .await
    //     .expect("offered v6 genesis builds")
    GenesisBuilder::offered_v6()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(validators)),
        ))
        .await
        .expect("offered v6 genesis builds")
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review F5):
// the quarantine of an unfundable offer at the head of the queue by the branch's attempt loop,
// which retires. On protocol 6 the offer screen refuses an unfunded offer, records its rejection
// with the block number and the pre-state root, removes it from the pool and keeps the funded
// offer: offer_screen_spec::a_refused_offer_reports_rejected_and_leaves_the_pool. Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '274,325p'

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn active_validator_rejects_a_block_with_a_body_only_deploy() {
    let genesis = offered_v6_genesis(2).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .expect("two-node network starts");
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review
    // F5): the offer is the exact protocol-6 intent of the test helper; the direct-wallet builder
    // `signed_offer` retires with direct wallet funding. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '333,336p'
    let offer = owner_direct_offer(
        &genesis.genesis_vaults[0],
        1,
        "new x in { x!(0) }".to_string(),
    );
    BlockAPI::deploy_offered(&nodes[0].engine_cell, offer, &None, false, "root")
        .await
        .expect("well-formed offer is admitted");
    let block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("the offered block is created");
    let mut forged = block.clone();
    forged.body.deploys.push(ProcessedUserDeploy::Legacy(
        casper::rust::util::construct_deploy::basic_processed_deploy(0, Some("root".to_string()))
            .expect("body-only deploy builds"),
    ));
    let forged = resign_block(
        &forged,
        &nodes[0]
            .validator_id_opt
            .as_ref()
            .expect("node 0 is a validator")
            .private_key,
    );
    let status = nodes[1]
        .process_block(forged.clone())
        .await
        .expect("validation completes");
    assert!(
        matches!(
            status,
            Either::Left(BlockError::Invalid(
                casper::rust::block_status::InvalidBlock::InvalidTransaction
            ))
        ),
        "unexpected status {status:?}"
    );
    assert!(!nodes[1]
        .casper
        .dag_contains(&forged.block_hash)
        .expect("the DAG lookup succeeds"));
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.2 and 10;
// review F5): the API test of a direct-wallet offer through gRPC and the web API, with the
// settlement receipt of the branch vault settlement and its JSON. Direct wallet funding and the
// branch receipt retire. Protocol-6 tests keep its other properties:
// a_cli_owner_direct_offer_is_admitted_proposed_and_replayed (an offer through gRPC doDeploy is
// proposed and replayed) and
// v6_order_then_execute::an_executed_offer_reports_its_receipt_on_every_validator (every validator
// reports the receipt). Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '376,693p'

/// DR-99 (bug 9954): a node that joins a policy chain after genesis restores
/// from a post-genesis anchor. Its approved block is the anchor, it holds the
/// anchor state and a copy of genesis, and it must adopt the genesis resource
/// policy. Before DR-99 the node did not start, because the policy load took
/// the approved block as the genesis block.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_node_restored_from_a_post_genesis_anchor_adopts_the_genesis_resource_policy() {
    use casper::rust::casper::hash_set_casper;
    use casper::rust::util::rholang::costacc::genesis_resource_policy::GenesisResourcePolicy;
    use models::rust::deploy_envelope::DeployEnvelope;

    let genesis = offered_v6_genesis(1).await;
    let genesis_block = genesis.genesis_block.clone();
    let mut nodes = TestNode::create_network(genesis.clone(), 1, None, None, None, None)
        .await
        .expect("single-node network starts");
    // The anchor carries an offer, so its post-state differs from the
    // genesis post-state (an empty block keeps the genesis post-state).
    BlockAPI::deploy_offered(
        &nodes[0].engine_cell,
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2;
        // review F5): the offer is the exact protocol-6 intent of the test helper; the
        // direct-wallet builder `signed_offer` retires with direct wallet funding. It was:
        // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '715,718p'
        owner_direct_offer(
            &genesis.genesis_vaults[0],
            1,
            "new x in { x!(0) }".to_string(),
        ),
        &None,
        false,
        "root",
    )
    .await
    .expect("well-formed offer is admitted");
    let anchor = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("an offered block extends the policy chain");
    assert_eq!(anchor.body.deploys.len(), 1);
    assert_eq!(anchor.header.parents_hash_list, vec![genesis_block
        .block_hash
        .clone()]);
    // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5; plan section 7, risk R3): a
    // protocol-6 block carries its attested root as its post-state hash (validity.rs:55-59), and
    // its post-state is the post root of its record, which exists after the engine fixes the block.
    // It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '733,736p'
    crate::helper::v6_network::broadcast(&mut nodes, &anchor).await;
    let anchor_root = crate::helper::v6_network::records_of(&mut nodes, &anchor.block_hash)
        .await
        .remove(0)
        .post_root()
        .clone();
    assert_ne!(anchor_root, genesis_block.body.state.post_state_hash);
    let runtime_manager = nodes[0].runtime_manager.clone();
    let shard_conf = nodes[0].casper.casper_shard_conf.clone();

    // Regression witness: the load before DR-99 takes the approved block as
    // the genesis block, so it refuses the anchor.
    let refused = AdoptedResourcePolicy::load(&runtime_manager, &anchor, &shard_conf)
        .await
        .expect_err("the anchor is not a genesis block");
    assert!(refused
        .to_string()
        .contains("requires the approved genesis block"));

    // The sealed constants read at the anchor equal the genesis values, and
    // the reads use the given state: an unknown state fails.
    let at_genesis = GenesisResourcePolicy::load(&runtime_manager, &genesis_block)
        .await
        .expect("the genesis policy loads at the genesis state");
    let at_anchor = GenesisResourcePolicy::load_at(
        &runtime_manager,
        &genesis_block,
        // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5; plan section 7, risk R3):
        // the anchor state is the post root of the anchor's record. It was
        // `&anchor.body.state.post_state_hash,`.
        &anchor_root,
    )
    .await
    .expect("the genesis policy loads at the anchor state");
    assert_eq!(
        at_anchor.genesis_root(),
        &genesis_block.body.state.post_state_hash
    );
    assert_eq!(at_anchor.genesis_root(), at_genesis.genesis_root());
    assert_eq!(
        at_anchor.record().encode().expect("the record encodes"),
        at_genesis.record().encode().expect("the record encodes")
    );
    assert_eq!(at_anchor.minimum_price(), at_genesis.minimum_price());
    assert!(GenesisResourcePolicy::load_at(
        &runtime_manager,
        &genesis_block,
        &vec![0x5c; 32].into(),
    )
    .await
    .is_err());

    let deploy_storage = nodes[0].deploy_storage.as_ref().clone();
    let joined = hash_set_casper(
        // Changed by the dev merge of 2026-11-18 (DR-138): dev's ingest handle
        // replaces the block retriever and the Casper buffer.
        // nodes[0].casper.block_retriever.clone(),
        nodes[0].casper.ingest.clone(),
        nodes[0].casper.event_publisher.clone(),
        Arc::new(runtime_manager.clone()),
        nodes[0].casper.estimator.clone(),
        nodes[0].block_store.clone(),
        nodes[0].block_dag_storage.clone(),
        deploy_storage,
        nodes[0].rejected_deploy_buffer.clone(),
        // nodes[0].casper.casper_buffer_storage.clone(),
        None,
        shard_conf.clone(),
        anchor.clone(),
        casper::rust::heartbeat_signal::new_heartbeat_signal_ref(),
    )
    .await
    .expect("a node restored from a post-genesis anchor starts");
    assert_eq!(
        joined
            .get_approved_block()
            .expect("the joined node has an approved block")
            .block_hash,
        anchor.block_hash
    );
    let adopted = joined
        .adopted_resource_policy()
        .expect("the joined node adopts the genesis policy");
    assert_eq!(
        adopted.genesis().genesis_root(),
        &genesis_block.body.state.post_state_hash
    );
    assert!(adopted.offered_funded_v6_active());
    assert!(joined.offered_funded_active());
    assert_eq!(joined.get_version(), 6);

    // Admission: the joined node admits an offer under its adopted policy and
    // refuses a policy with another genesis identity.
    let limits = offered_funded_v6_limits().envelope;
    let offer = DeployEnvelope::from_proto(
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2;
        // review F5): the offer is the exact protocol-6 intent of the test helper; the
        // direct-wallet builder `signed_offer_at` retires with direct wallet funding. It was:
        // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '822,826p'
        owner_direct_offer(
            &genesis.genesis_vaults[0],
            11,
            "new x in { x!(0) }".to_string(),
        ),
        limits,
    )
    .expect("the offer is a canonical envelope");
    assert!(matches!(
        joined.deploy_envelope(offer, adopted),
        Ok(Either::Right(_))
    ));
    let mut foreign_genesis = genesis_block.clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5; plan section 7, risk R3): the
    // anchor state is the post root of the anchor's record. It was
    // `foreign_genesis.body.state.post_state_hash = anchor.body.state.post_state_hash.clone();`.
    foreign_genesis.body.state.post_state_hash = anchor_root.clone();
    let foreign = AdoptedResourcePolicy::load_at(
        &runtime_manager,
        &foreign_genesis,
        // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5; plan section 7, risk R3):
        // the anchor state is the post root of the anchor's record. It was
        // `&anchor.body.state.post_state_hash,`.
        &anchor_root,
        &shard_conf,
    )
    .await
    .expect("a policy with another identity loads");
    assert_ne!(
        foreign.genesis().genesis_root(),
        adopted.genesis().genesis_root()
    );
    let second_offer = DeployEnvelope::from_proto(
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2;
        // review F5): the offer is the exact protocol-6 intent of the test helper; the
        // direct-wallet builder `signed_offer_at` retires with direct wallet funding. It was:
        // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '849,853p'
        owner_direct_offer(
            &genesis.genesis_vaults[0],
            12,
            "new x in { x!(0) }".to_string(),
        ),
        limits,
    )
    .expect("the offer is a canonical envelope");
    assert!(joined.deploy_envelope(second_offer, &foreign).is_err());
}

// DR-101 (bug 10056): system residue in shared registry state is not charged
// to the deployment that last wrote it.

/// The Embers testnet log initializer: registry lookups, a TreeHashMap,
/// contracts on a compound channel and an insertSigned of its environment.
const REGISTRY_ENVIRONMENT_INITIALIZER: &str = r#"new rl(`rho:registry:lookup`),
    rs(`rho:registry:insertSigned:secp256k1`),
    abort(`rho:execution:abort`),
    prevEnvCh,
    initEnv,
    contractDeployer(`rho:rchain:deployerId`),
    log,
    uriCh
in {
    rl!(ENV_URI, *prevEnvCh) |
    for(@Nil <- prevEnvCh) { initEnv!() } |
    for(@(version, _) <- prevEnvCh) {
        if (version < VERSION) { initEnv!() }
    } |
    for(<- initEnv) {
        new rl(`rho:registry:lookup`),
            devNull(`rho:io:devNull`),
            treeHashMapCh,
            treeHashMapLookupCh,
            treeHashMapInitCh,
            stackCh,
            stackLookupCh,
            private
        in {
            rl!(`rho:lang:treeHashMap`, *treeHashMapLookupCh) |
            for(treeHashMap <- treeHashMapLookupCh) {
                treeHashMap!("init", 3, *treeHashMapInitCh) |
                for(@map <- treeHashMapInitCh) { treeHashMapCh!(*treeHashMap, map) }
            } |
            rl!(`rho:lang:stack`, *stackLookupCh) |
            for(@(_, stack) <- stackLookupCh) { stackCh!(stack) } |
            contract @(*log, *private)(@level, @message) = {
                new deployData(`rho:deploy:data`), deployDataCh, valueCh, nilCh, logsCh in {
                    deployData!(*deployDataCh) |
                    for(_, _, @deployId <- deployDataCh; treeHashMap, @map <<- treeHashMapCh; stack <<- stackCh) {
                        treeHashMap!("getOrElse", map, deployId.toString(), *valueCh, *nilCh) |
                        for(@logs <- valueCh) {
                            stack!("push", logs, {"level": level, "message": message}, *devNull)
                        } |
                        for(<- nilCh) {
                            stack!("init", *logsCh) |
                            for(@logs <- logsCh) {
                                stack!("push", logs, {"level": level, "message": message}, *devNull) |
                                treeHashMap!("set", map, deployId.toString(), logs, *devNull)
                            }
                        }
                    }
                }
            } |
            contract log(@"info", @message) = { @(*log, *private)!("info", message) } |
            contract log(@"get", @deployId, ret) = {
                new valueCh, nilCh in {
                    for(treeHashMap, @map <<- treeHashMapCh) {
                        treeHashMap!("getOrElse", map, deployId, *valueCh, *nilCh)
                    } |
                    for(@logs <- valueCh; stack <<- stackCh) { stack!("toList", logs, *ret) } |
                    for(<- nilCh) { ret!(Nil) }
                }
            }
        } |
        rs!(PUBLIC_KEY, (VERSION, bundle+{*log}), SIG, *uriCh) |
        for(@Nil <- uriCh) { abort!("failed to insert env") }
    }
}"#;

const REGISTRY_LOOKUP: &str =
    "new rl(`rho:registry:lookup`), ret in { rl!(`rho:lang:treeHashMap`, *ret) }";

/// The insertSigned signature over `(timestamp, deployer, version)` that the
/// registry checks against the inserting deployment.
fn registry_insert_signature(
    environment_secret: &[u8; 32],
    deployer_public: &[u8],
    time_stamp: i64,
) -> (Vec<u8>, Vec<u8>) {
    use crypto::rust::hash::blake2b256::Blake2b256;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::{ETuple, Expr, Par};

    let ground = |instance: ExprInstance| Par {
        exprs: vec![Expr {
            expr_instance: Some(instance),
        }],
        ..Default::default()
    };
    let signed = ground(ExprInstance::ETupleBody(ETuple {
        ps: vec![
            ground(ExprInstance::GInt(time_stamp)),
            ground(ExprInstance::GByteArray(deployer_public.to_vec())),
            ground(ExprInstance::GInt(0)),
        ],
        ..Default::default()
    }));
    let environment_public = Secp256k1.to_public(
        &crypto::rust::private_key::PrivateKey::from_bytes(environment_secret),
    );
    (
        environment_public.bytes.to_vec(),
        Secp256k1.sign(
            &Blake2b256::hash(signed.encode_to_vec()),
            environment_secret,
        ),
    )
}

fn registry_environment_initializer(deployer_public: &[u8], time_stamp: i64) -> String {
    use crypto::rust::hash::blake2b256::Blake2b256;

    let (environment_public, signature) =
        registry_insert_signature(&[0x42; 32], deployer_public, time_stamp);
    let uri = rholang::rust::interpreter::registry::registry::Registry::build_uri(
        &Blake2b256::hash(environment_public.clone()),
    );
    REGISTRY_ENVIRONMENT_INITIALIZER
        .replace("ENV_URI", &format!("`{uri}`"))
        .replace("VERSION", "0")
        .replace(
            "PUBLIC_KEY",
            &format!("\"{}\".hexToBytes()", hex::encode(&environment_public)),
        )
        .replace(
            "SIG",
            &format!("\"{}\".hexToBytes()", hex::encode(&signature)),
        )
}

fn registry_insert(
    deployer_public: &[u8],
    time_stamp: i64,
    environment_secret: [u8; 32],
) -> String {
    let (environment_public, signature) =
        registry_insert_signature(&environment_secret, deployer_public, time_stamp);
    format!(
        "new rs(`rho:registry:insertSigned:secp256k1`), uriCh, value in {{ \
         rs!(\"{}\".hexToBytes(), (0, bundle+{{*value}}), \"{}\".hexToBytes(), *uriCh) }}",
        hex::encode(&environment_public),
        hex::encode(&signature)
    )
}

/// Proposes one owner-direct offer on node 0. Every other node replays the
/// block, and all settlement receipts agree.
// Changed by G3 (DR-135, S7): the body moved to `propose_offer_rows`, which
// takes the number of receipt rows. The receipt has a row for each client
// payer and each owner purse that paid. This offer expects one row.
// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review F5):
// the result is the protocol-6 result of the offer, which replaces the settlement receipt of the
// branch vault settlement. It was:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1012,1021p'
async fn propose_offer(
    nodes: &mut [TestNode],
    offer: models::casper::DeployDataProto,
) -> Result<Executed, String> {
    propose_offer_rows(nodes, offer, 1).await
}

/// Added by G3 (DR-135, S7): `propose_offer` for a receipt with `rows` rows.
// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review F5;
// plan section 7, risk R3): every node accepts the block and fixes one record for it, every node
// reports one receipt, and the offer completes. The rows are the charge rows of the offer and the
// owner draws of its run in the settlement of the record. It was:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1026,1072p'
async fn propose_offer_rows(
    nodes: &mut [TestNode],
    offer: models::casper::DeployDataProto,
    rows: usize,
) -> Result<Executed, String> {
    BlockAPI::deploy_offered(&nodes[0].engine_cell, offer.clone(), &None, false, "root")
        .await
        .expect("a well-formed offer is admitted");
    let id = models::rust::deploy_id::DeployIdV6::try_from(offer.deploy_id.to_vec())
        .expect("an offered deploy id has 32 bytes");
    let Ok(block) = nodes[0].create_block_unsafe(&[]).await else {
        let storage = &nodes[0].deploy_storage;
        return Err(storage
            .envelope_rejection(&id)
            .map(|rejection| rejection.reason)
            .unwrap_or_else(|| "no block and no recorded rejection".to_string()));
    };
    assert_eq!(block.body.deploys.len(), 1);
    let executed = accepted_everywhere_with_one_receipt(nodes, &block, &offer.deploy_id).await;
    assert_eq!(
        executed.receipt.outcome,
        EnvelopeOutcome::Completed,
        "the offer completes"
    );
    assert_eq!(executed.rows(), rows, "the rows of the offer");
    Ok(executed)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registry_initializer_is_funded_on_a_fresh_genesis() {
    let genesis = offered_v6_genesis(3).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5; plan section 7, risk R3): the engine fixes the record of a block only after a finalizing
    // stake orders the block, so each of the three validators of the genesis runs a node. It was
    // `let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)`.
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let signer = genesis.genesis_vaults[0].clone();
    let term = registry_environment_initializer(&signer.1.bytes, 1);
    propose_offer(&mut nodes, owner_direct_offer(&signer, 1, term))
        .await
        .expect("the initializer is funded by its own signer");
}

/// The registry work of signer B after signer A wrote the registry.
// Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the result is the protocol-6
// result of the second offer. It was:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1089,1091p'
async fn after_another_signers_registry_insert(
    second_term: impl Fn(&[u8], i64) -> String,
) -> Result<Executed, String> {
    let genesis = offered_v6_genesis(3).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5; plan section 7, risk R3): the engine fixes the record of a block only after a finalizing
    // stake orders the block, so each of the three validators of the genesis runs a node. It was
    // `let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)`.
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let writer = genesis.genesis_vaults[2].clone();
    let reader = genesis.genesis_vaults[0].clone();
    assert_ne!(writer.1.bytes, reader.1.bytes);
    propose_offer(
        &mut nodes,
        owner_direct_offer(&writer, 1, registry_insert(&writer.1.bytes, 1, [0x30; 32])),
    )
    .await
    .expect("the writer's insert is funded");
    propose_offer(
        &mut nodes,
        owner_direct_offer(&reader, 2, second_term(&reader.1.bytes, 2)),
    )
    .await
    // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the result is the protocol-6
    // result of the second offer. It was `.map(|(_, receipt)| receipt)`.
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_signer_initializes_a_registry_environment_after_a_registry_insert() {
    after_another_signers_registry_insert(registry_environment_initializer)
        .await
        .expect("registry residue of another signer costs this signer nothing");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_signer_looks_up_the_registry_after_a_registry_insert() {
    after_another_signers_registry_insert(|_, _| REGISTRY_LOOKUP.to_string())
        .await
        .expect("a registry lookup is funded by its own signer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_signer_inserts_into_the_registry_after_a_registry_insert() {
    after_another_signers_registry_insert(|public, time_stamp| {
        registry_insert(public, time_stamp, [0x31; 32])
    })
    .await
    .expect("a registry insert is funded by its own signer");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_registry_lookup_costs_the_same_whoever_wrote_the_registry_last() {
    let genesis = offered_v6_genesis(3).await;
    let writer = genesis.genesis_vaults[2].clone();
    let reader = genesis.genesis_vaults[0].clone();
    let mut spent = Vec::new();
    for looker in [&writer, &reader] {
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10;
        // review F5; plan section 7, risk R3): the engine fixes the record of a block only after a
        // finalizing stake orders the block, so each of the three validators of the genesis runs a
        // node. It was
        // `let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)`.
        let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
            .await
            .unwrap();
        propose_offer(
            &mut nodes,
            owner_direct_offer(&writer, 1, registry_insert(&writer.1.bytes, 1, [0x30; 32])),
        )
        .await
        .expect("the writer's insert is funded");
        // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the lookup returns its
        // protocol-6 result. It was `let (_, receipt) = propose_offer(`.
        let lookup = propose_offer(
            &mut nodes,
            owner_direct_offer(looker, 2, REGISTRY_LOOKUP.to_string()),
        )
        .await
        .expect("the lookup is funded");
        // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the REV of the lookup's
        // charge rows. It was `spent.push(receipt.rev_spent);`.
        spent.push(lookup.rev_spent());
    }
    assert_eq!(spent[0], spent[1]);
}

// Changed by G3 (DR-135, S7): the reader consumes the writer's datum, and the
// writer pays its share of the COMM from its own wallet (DR-135 items 1 to 4,
// T1). The test before G3 follows.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn user_written_data_still_needs_its_writers_token() {
//     let genesis = offered_v6_genesis(3).await;
//     let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
//         .await
//         .unwrap();
//     let writer = genesis.genesis_vaults[2].clone();
//     let reader = genesis.genesis_vaults[0].clone();
//     propose_offer(
//         &mut nodes,
//         owner_direct_offer(&writer, 1, "@\"user-written-channel\"!(1)".to_string()),
//     )
//     .await
//     .expect("the writer's datum is funded");
//     let rejection = propose_offer(
//         &mut nodes,
//         owner_direct_offer(
//             &reader,
//             2,
//             "for(_ <- @\"user-written-channel\") { Nil }".to_string(),
//         ),
//     )
//     .await
//     .expect_err("consuming a user-signed datum needs the writer's token (DR-68/D5)");
//     assert!(
//         rejection.contains("no feasible signed assignment"),
//         "{rejection}"
//     );
// }

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
// review F5): the purse rows of the branch receipt retire. The owner's row is its draw row in the
// settlement of the record, which pays no fee, and the owner's wallet falls by it over the block.
// It was:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1196,1225p'
async fn assert_owner_row(
    nodes: &[TestNode],
    executed: &Executed,
    owner: &crypto::rust::public_key::PublicKey,
) {
    let wallet = rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(
        &rholang::rust::interpreter::accounting::rev_stack::WalletOwner::from_public_key(owner)
            .expect("a key names a wallet"),
    );
    let row = executed
        .settlement()
        .owner_draws
        .iter()
        .find(|row| row.deploy_id == executed.id && row.wallet == wallet)
        .expect("the owner wallet has a draw row");
    let paid = row
        .comm_rev
        .checked_add(row.byte_rev)
        .expect("a draw row is within range");
    assert!(!paid.is_zero(), "the owner pays its share");
    let before = wallet_balance(nodes, &executed.pre_root(), owner).await;
    let after = wallet_balance(nodes, &executed.post_root(), owner).await;
    assert_eq!(
        after.checked_add(paid),
        Some(before),
        "the owner wallet falls by its row"
    );
}

/// T1 (DR-135, S7): a reader consumes a datum that a writer stored. The
/// writer pays its share of the COMM, so the receipt has the reader's row and
/// the writer's row, and the writer's wallet falls by its row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_consumes_user_written_data_and_the_writer_pays() {
    let genesis = offered_v6_genesis(3).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5; plan section 7, risk R3): the engine fixes the record of a block only after a finalizing
    // stake orders the block, so each of the three validators of the genesis runs a node. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1233,1235p'
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("a three-node network starts");
    let writer = genesis.genesis_vaults[2].clone();
    let reader = genesis.genesis_vaults[0].clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
    // review F5): the offers return their protocol-6 results, and the writer's row is its draw row
    // in the record of the read (`assert_owner_row` takes the writer's key and the result of the
    // read). It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1238,1263p'
    propose_offer(
        &mut nodes,
        owner_direct_offer(&writer, 1, "@\"user-written-channel\"!(1)".to_string()),
    )
    .await
    .expect("the writer's datum is funded");
    let read = propose_offer_rows(
        &mut nodes,
        owner_direct_offer(
            &reader,
            2,
            "for(_ <- @\"user-written-channel\") { Nil }".to_string(),
        ),
        2,
    )
    .await
    .expect("the reader consumes the writer's datum");
    assert_owner_row(&nodes, &read, &writer.1).await;
}

// Changed by G3 (DR-135, S7): the leftover receive of the caller fires for
// its caller, and the caller pays its share (DR-135 item 1). The test before
// G3 follows.
// /// DR-101 (P1 rem:signed-subst): `Either.map2` runs the caller's function
// /// inside a genesis body. The function keeps its caller's seal, so what it
// /// leaves behind is user-written data that still needs the caller's token.
// #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// async fn a_process_that_a_system_contract_runs_keeps_its_callers_seal() {
//     let genesis = offered_v6_genesis(3).await;
//     let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
//         .await
//         .unwrap();
//     let caller = genesis.genesis_vaults[2].clone();
//     let other = genesis.genesis_vaults[0].clone();
//     let map2 = r#"new rl(`rho:registry:lookup`), eitherCh, ret, f in {
//         rl!(`rho:lang:either`, *eitherCh) |
//         for(@(_, either) <- eitherCh) {
//             @either!("map2", (true, 1), (true, 2),
//                 for (@x, @y, r <- f) { r!(x + y) | for(_ <- @"either-leftover") { Nil } },
//                 *ret)
//         }
//     }"#;
//     propose_offer(&mut nodes, owner_direct_offer(&caller, 1, map2.to_string()))
//         .await
//         .expect("the caller's map2 is funded");
//     let rejection = propose_offer(
//         &mut nodes,
//         owner_direct_offer(&other, 2, "@\"either-leftover\"!(1)".to_string()),
//     )
//     .await
//     .expect_err("the leftover receive keeps the caller's seal");
//     assert!(
//         rejection.contains("no feasible signed assignment"),
//         "{rejection}"
//     );
// }

/// DR-101 (P1 rem:signed-subst): `Either.map2` runs the caller's function
/// inside a genesis body. The function keeps its caller's seal, so the
/// receive that it leaves behind belongs to the caller. Added by G3 (DR-135,
/// S7): when another signer sends to that receive, the receive fires for the
/// caller, and the caller pays its share. The receipt has the sender's row
/// and the caller's row, and the caller's wallet falls by its row.
///
/// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308; ARB3 Q6 A6):
/// re-specified. A system body runs the process that it receives in residue mode, so the receive
/// that `f` leaves in the Either body is residue with no owner and no caller. When `other` sends
/// to it, `other`'s run pays: the record of the send has one row, and the caller has no draw row.
/// The test was `the_leftover_receive_charges_its_caller`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_leftover_receive_is_residue_and_charges_no_caller() {
    let genesis = offered_v6_genesis(3).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5; plan section 7, risk R3): the engine fixes the record of a block only after a finalizing
    // stake orders the block, so each of the three validators of the genesis runs a node. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1312,1314p'
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("a three-node network starts");
    let caller = genesis.genesis_vaults[2].clone();
    let other = genesis.genesis_vaults[0].clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the owner row takes the
    // caller's key. It was
    // `let caller_vault = VaultAddress::from_public_key(&caller.1).expect("a key has a vault");`.
    let map2 = r#"new rl(`rho:registry:lookup`), eitherCh, ret, f in {
        rl!(`rho:lang:either`, *eitherCh) |
        for(@(_, either) <- eitherCh) {
            @either!("map2", (true, 1), (true, 2),
                for (@x, @y, r <- f) { r!(x + y) | for(_ <- @"either-leftover") { Nil } },
                *ret)
        }
    }"#;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
    // review F5): the offers return their protocol-6 results, and the caller's row is its draw row
    // in the record of the send (`assert_owner_row` takes the caller's key and the result of the
    // send). It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1326,1343p'
    propose_offer(&mut nodes, owner_direct_offer(&caller, 1, map2.to_string()))
        .await
        .expect("the caller's map2 is funded");
    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267; ARB3 Q6 A6): the send has one
    // row, and the caller has no draw row. It was:
    // let sent = propose_offer_rows(
    //     &mut nodes,
    //     owner_direct_offer(&other, 2, "@\"either-leftover\"!(1)".to_string()),
    //     2,
    // )
    // .await
    // .expect("the leftover receive fires for its caller");
    // assert_owner_row(&nodes, &sent, &caller.1).await;
    let sent = propose_offer_rows(
        &mut nodes,
        owner_direct_offer(&other, 2, "@\"either-leftover\"!(1)".to_string()),
        1,
    )
    .await
    .expect("the leftover receive fires as residue");
    let caller_wallet = rholang::rust::interpreter::accounting::rev_stack::wallet_channel_id(
        &rholang::rust::interpreter::accounting::rev_stack::WalletOwner::from_public_key(&caller.1)
            .expect("a key names a wallet"),
    );
    assert!(
        sent.settlement()
            .owner_draws
            .iter()
            .all(|row| row.deploy_id != sent.id || row.wallet != caller_wallet),
        "the caller has no draw row: {:?}",
        sent.settlement().owner_draws
    );
}

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review F5):
// the branch vault methods retire (SystemVault.rho takes the text of 3c5d4fe4c), so the term moves
// `amount` from the signer's native wallet to the wallet at `to` (`rho:rev:wallet`, as
// gated_executor_spec.rs does) and publishes the transfer result. It was:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1346,1367p'
fn wallet_transfer(to: &VaultAddress, amount: U256) -> String {
    format!(
        r#"new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), resultCh in {{
          w!("transfer", (*deployerId, "{}", {amount}), *resultCh) |
          for (@result <- resultCh) {{ @"wallet-transfer-result"!(result) }}
        }}"#,
        to.to_base58(),
    )
}

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review F5):
// the vault balance query (`vault_payer::balance_query_source`) retires with vault custody, so the
// helper reads the native wallet balance of `owner` at `root`. It was:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1369,1395p'
async fn wallet_balance(
    nodes: &[TestNode],
    root: &models::rust::block::state_hash::StateHash,
    owner: &crypto::rust::public_key::PublicKey,
) -> U256 {
    let owner =
        rholang::rust::interpreter::accounting::rev_stack::WalletOwner::from_public_key(owner)
            .expect("a key names a wallet");
    casper::rust::v6::genesis_wallets::read_wallet_balance(&nodes[0].runtime_manager, root, &owner)
        .await
        .expect("the wallet balance reads")
}

/// DR-101: a deposit into a vault is system residue of the deployment that
/// made it, so the owner of the vault spends it with its own token alone.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances are U256 token amounts, so
// the deposit and the spend are checked U256 sums (they were u64 and u128 sums), and the transfer
// amounts are the U256 of 1_000 and 500 (they were the integers).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signer_spends_a_deposit_that_another_signer_made() {
    let genesis = offered_v6_genesis(3).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5; plan section 7, risk R3): the engine fixes the record of a block only after a finalizing
    // stake orders the block, so each of the three validators of the genesis runs a node. It was
    // `let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)`.
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let owner = genesis.genesis_vaults[2].clone();
    let depositor = genesis.genesis_vaults[0].clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; review
    // F5): the branch vault methods retire (SystemVault.rho takes the text of 3c5d4fe4c), so a
    // deposit is a native wallet transfer. The balances are native wallet balances at the
    // post-states of the records, and the owner's wallet falls by the transfer and by the charge of
    // its run. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1410,1446p'
    let owner_vault = VaultAddress::from_public_key(&owner.1).expect("a key has a vault");
    let depositor_vault = VaultAddress::from_public_key(&depositor.1).expect("a key has a vault");
    let initial = wallet_balance(
        &nodes,
        &genesis.genesis_block.body.state.post_state_hash,
        &owner.1,
    )
    .await;
    let deposit = propose_offer(
        &mut nodes,
        owner_direct_offer(
            &depositor,
            1,
            wallet_transfer(&owner_vault, U256::from_u64(1_000)),
        ),
    )
    .await
    .expect("the depositor's transfer is funded");
    let deposited = wallet_balance(&nodes, &deposit.post_root(), &owner.1).await;
    assert_eq!(Some(deposited), initial.checked_add(U256::from_u64(1_000)));
    let spend = propose_offer(
        &mut nodes,
        owner_direct_offer(
            &owner,
            2,
            wallet_transfer(&depositor_vault, U256::from_u64(500)),
        ),
    )
    .await
    .expect("the owner spends the deposit with its own token");
    let remaining = wallet_balance(&nodes, &spend.post_root(), &owner.1).await;
    assert_eq!(
        remaining
            .checked_add(U256::from_u64(500))
            .and_then(|sum| sum.checked_add(spend.rev_spent())),
        Some(deposited)
    );
}

/// A term that inserts version 1.0.0 of `project` through the public
/// `rho:registry:1.0.0` entry point, and publishes the result.
// Changed by the dev merge of 2026-11-18 (DR-138, D6): dev's page-confinement
// fix (5be725254) gives `insertVersion` the caller's `deployerId` unforgeable
// before `ret`, bound through `rho:system:deployerId`.
// fn version_insert(project: &str) -> String {
//     format!(
//         r#"new getReg(`rho:registry:1.0.0`), notify, regCh, ret in {{
//           getReg!(*regCh, *notify) |
//           for (@reg <- regCh) {{
//             @reg!("insertVersion", "serve", "{project}", "1.0.0", "code", *ret) |
//             for (@inserted <- ret) {{ @"version-inserted-{project}"!(inserted) }}
//           }}
//         }}"#
//     )
// }
fn version_insert(project: &str) -> String {
    format!(
        r#"new getReg(`rho:registry:1.0.0`), deployerId(`rho:system:deployerId`),
            notify, regCh, ret in {{
          getReg!(*regCh, *notify) |
          for (@reg <- regCh) {{
            @reg!("insertVersion", "serve", "{project}", "1.0.0", "code", *deployerId, *ret) |
            for (@inserted <- ret) {{ @"version-inserted-{project}"!(inserted) }}
          }}
        }}"#
    )
}

/// DR-101: the versioned registry keeps every entry in one store datum. After
/// one signer inserts a version, another signer inserts a version with its own
/// token alone.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn another_signer_inserts_a_version_after_a_version_insert() {
    let genesis = offered_v6_genesis(3).await;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5; plan section 7, risk R3): the engine fixes the record of a block only after a finalizing
    // stake orders the block, so each of the three validators of the genesis runs a node. It was
    // `let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)`.
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let writer = genesis.genesis_vaults[2].clone();
    let reader = genesis.genesis_vaults[0].clone();
    propose_offer(
        &mut nodes,
        owner_direct_offer(&writer, 1, version_insert("first")),
    )
    .await
    .expect("the first insert is funded");
    // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the insert returns its
    // protocol-6 result. It was `let (block, _) = propose_offer(`.
    let inserted = propose_offer(
        &mut nodes,
        owner_direct_offer(&reader, 2, version_insert("second")),
    )
    .await
    .expect("the second insert is funded by its own signer");
    let published = nodes[0]
        .runtime_manager
        .get_data(
            // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5; plan section 7, risk
            // R3): the post-state of the insert is the post root of its record. It was
            // `block.body.state.post_state_hash.clone(),`.
            inserted.post_root(),
            &models::rust::utils::new_gstring_par(
                "version-inserted-second".to_owned(),
                Vec::new(),
                false,
            ),
        )
        .await
        .unwrap();
    assert_eq!(published.len(), 1);
    assert_eq!(
        rholang::rust::interpreter::rho_type::RhoBoolean::unapply(&published[0]),
        Some(true)
    );
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5): a
// third signer's version insert in a block that merges a writer's branch, a test of the branch
// merge rule and its cost-cursor signers. On protocol 6 no block merges the states of its parents,
// and another_signer_inserts_a_version_after_a_version_insert keeps the property that another
// signer inserts a version with its own token alone. Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1520,1628p'

/// DR-102: a small offered block replays on the producer and on every
/// validator. Changed by DR-131: the test no longer compares host-work usage,
/// which went with host work.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offered_block_replays_on_every_role_on_a_small_block() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let signer = genesis.genesis_vaults[0].clone();
    crate::helper::offered_replay_usage::propose_offer_replayed_by_every_role(
        &mut nodes,
        owner_direct_offer(&signer, 1, "new x in { x!(0) }".to_string()),
        "small block",
    )
    .await;
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the failing term of the merged-branch tests, which retire. Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1648,1651p'

// Added by the ca-canary merge of 2026-12-01 (lane CF3): the number of held proposals after which
// `offered_block` fails. A held proposal and the proposals that follow it add at most one block for
// each node, so ten of them stay within the deploy lifespan of 50 blocks of the test network
// (test_node.rs `deploy_lifespan.unwrap_or(50)`) on a network of up to four nodes.
const HELD_PROPOSALS_BOUND: usize = 10;

/// Admits `offer` on `nodes[creator]` and creates its block. No node has
/// processed the block yet, so a sibling can still be created first.
async fn offered_block(
    nodes: &mut [TestNode],
    creator: usize,
    offer: models::casper::DeployDataProto,
) -> (
    models::rust::casper::protocol::casper_message::BlockMessage,
    Vec<u8>,
) {
    BlockAPI::deploy_offered(
        &nodes[creator].engine_cell,
        offer.clone(),
        &None,
        false,
        "root",
    )
    .await
    .expect("a well-formed offer is admitted");
    let id = models::rust::deploy_id::DeployIdV6::try_from(offer.deploy_id.to_vec())
        .expect("an offered deploy id has 32 bytes");
    // Changed by the ca-canary merge of 2026-12-01 (lane CF3; the execution-lag gate of protocol 6,
    // docs/rev-stacks/decisions/P1-08.md decision 1, FX-17.md section 6 and
    // multi_node/v6_lag_gate.rs): a proposal carries no envelopes while the order floor of its
    // proposer is more than the lag threshold above the last block that the proposer fixed, and
    // the offer stays in the pool (v6/engine.rs `admits_envelopes`). On a loaded host the empty
    // blocks of `accepted_everywhere_with_one_receipt` (v6_network.rs `records_of`) outrun the
    // engines, so the first proposal of `creator` can be held. Every node processes a held
    // proposal that passes the parent check of validate.rs (`Validate::parents`). The check refuses
    // an empty block whose parents the last block of its sender reaches, and proposer.rs skips a
    // proposal that its self-validation refuses for its parents, so such a proposal is not
    // broadcast. Then the network executes, and the other nodes propose until `creator` is again
    // the least recent proposer (`pipeline_round`). The block of the offer is the first proposal of
    // `creator` that the gate admits. A proposal that the gate admits and that carries no envelope
    // fails with the recorded rejection. It was:
    // let block = match nodes[creator].create_block_unsafe(&[]).await {
    //     Ok(block) => block,
    //     Err(error) => {
    //         let storage = &nodes[creator].deploy_storage;
    //         panic!(
    //             "the offer's block is not created ({error:?}); recorded rejection: {:?}",
    //             storage
    //                 .envelope_rejection(&id)
    //                 .map(|rejection| rejection.reason)
    //         );
    //     }
    // };
    let mut held_proposals = 0;
    let block = loop {
        let block = crate::helper::v6_network::propose(&nodes[creator], &[]).await;
        let held = crate::helper::v6_network::engine(&nodes[creator]).lag_gate_engaged();
        match (block.body.deploys.is_empty(), held) {
            (false, _) => break block,
            (true, false) => panic!(
                "the proposal of node {creator} carries no envelope; recorded rejection: {:?}",
                nodes[creator]
                    .deploy_storage
                    .envelope_rejection(&id)
                    .map(|rejection| rejection.reason)
            ),
            (true, true) => {}
        }
        assert!(
            nodes[creator]
                .deploy_storage
                .contains_envelope_id(&id)
                .expect("the deploy storage answers"),
            "a held proposal leaves the offer in the pool"
        );
        held_proposals += 1;
        assert!(
            held_proposals <= HELD_PROPOSALS_BOUND,
            "node {creator} is still held after {HELD_PROPOSALS_BOUND} proposals"
        );
        let mut snapshot = nodes[creator]
            .casper
            .get_snapshot()
            .await
            .expect("a snapshot of the proposer");
        let conf = &nodes[creator].casper.casper_shard_conf;
        let parents = casper::rust::validate::Validate::parents(
            &block,
            &nodes[creator].casper.approved_block,
            &mut snapshot,
            conf.max_number_of_parents,
            conf.max_parent_depth,
            conf.disable_validator_progress_check,
        );
        match parents {
            Either::Right(_) => crate::helper::v6_network::broadcast(nodes, &block).await,
            Either::Left(BlockError::Invalid(
                casper::rust::block_status::InvalidBlock::InvalidParents,
            )) => {}
            Either::Left(error) => panic!("the parent check of a held proposal fails: {error:?}"),
        }
        crate::helper::v6_network::settle_round(nodes).await;
        while crate::helper::v6_network::least_recent_proposer(nodes) != creator {
            crate::helper::v6_network::pipeline_round(nodes).await;
        }
    };
    assert_eq!(block.body.deploys.len(), 1);
    assert!(block.body.deploys[0].as_offered().is_some());
    (block, offer.deploy_id.to_vec())
}

// Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
// 3.1; review F5): the tests of the branch merge rule and of offered recovery
// (a_failed_offered_deploy_keeps_its_charge_when_its_block_is_a_merged_branch,
// a_failed_offered_deploy_in_a_conflicting_merged_branch_is_rejected_not_dropped,
// an_owner_accepts_a_merge_that_rejects_its_own_offer,
// a_rejected_failed_offered_deploy_is_not_recovered and
// a_rejected_failed_offered_copy_removes_the_buffered_entry) and their helpers (merge_chain_index,
// produced_channels, buffered_envelope_ids, which read the recovery buffer, and
// rejected_failed_offer_merge). On protocol 6 no block merges the states of its parents
// (v6_order_then_execute::validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path),
// and offered recovery retires. a_failed_offered_deploy_in_two_sibling_blocks_is_charged_once
// retires too, because protocol-6 tests check its property:
// v6_order_then_execute::a_deploys_status_does_not_depend_on_which_twin_arrived_first and
// close_charge_spec::an_envelope_with_a_prior_status_is_refused_at_no_charge_and_replay_needs_the_same_prior.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '1691,2402p'

/// DR-113: a deploy that exhausts its signed phlo limit is a classified user
/// failure. The block publishes it as failed, the payer pays the granted work
/// and the fee, and every validator accepts the block with the same receipt.
/// Before DR-113 the exhaustion was a certificate failure, and the proposer
/// rejected the offer.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the charge is checked with `is_zero` (it
// was compared with 0), and the payer's debit is a checked U256 sum of the balance and the charge
// (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn signed_limit_exhaustion_is_published_as_a_charged_user_failure() {
    const ENDLESS_LOOP: &str = "new loop in { contract loop(@n) = { loop!(n + 1) } | loop!(0) }";
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let payer = genesis.genesis_vaults[2].clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
    // review F5): a protocol-6 block orders the offer, and its record holds the outcome and the
    // charge. Every node fixes one record and reports one receipt, the run is exhausted, its charge
    // rows stay within the signed limit, and the payer's wallet falls by them. The branch receipt,
    // its retained phlo and its fee retire. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '2420,2466p'
    let limit = 20_000;
    let offer = crate::helper::offered_deploy::owner_offer_limited(
        &payer,
        1,
        ENDLESS_LOOP.to_string(),
        0,
        "root".to_string(),
        limit,
    );
    let (block, id) = offered_block(&mut nodes, 0, offer).await;
    let executed = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
    assert_eq!(
        executed.receipt.outcome,
        EnvelopeOutcome::Exhausted,
        "the deploy exhausts its signed limit"
    );
    for charge in executed.charges() {
        assert!(charge.comm_phlo + charge.byte_phlo <= limit);
    }
    assert_charged(&nodes, &executed, &payer.1, "the exhausted deploy").await;
}

/// Added by DR-125 (bug 11008): a call of a method that the method table
/// lacks is a classified user failure (`MethodNotDefined`). The deploy is
/// published as failed and charged, every validator holds the same receipt,
/// and the user's write rolls back. The cases call the method at the top
/// level and after a COMM.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the receipt amounts and the balances are
// U256 token amounts: the charge is checked with `is_zero` (it was compared with 0), the billable
// work is the checked U256 product of the price and the fresh phlo plus the fee (it was a u128
// product and sum), and the payer's debit is a checked U256 sum (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_unknown_method_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "unknown-method-written";
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("a three-node network starts");
    let payer = genesis.genesis_vaults[2].clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
    // review F5): a protocol-6 block orders the offer, and its record holds the outcome and the
    // charge. Every node fixes one record and reports one receipt, the outcome is a user failure,
    // the charge rows are their phlo at their price and the payer's wallet falls by them, and the
    // write rolls back at the post-state of the record. The branch fee retires. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '2486,2539p'
    let cases = [
        format!("@\"{WRITTEN}\"!(1) | {{}}.xxx()"),
        format!("new ack in {{ @\"{WRITTEN}\"!(1) | ack!(0) | for (_ <- ack) {{ {{}}.xxx() }} }}"),
    ];
    for (index, term) in cases.into_iter().enumerate() {
        let offer = owner_direct_offer(
            &payer,
            i64::try_from(index + 1).expect("a small timestamp"),
            term,
        );
        let (block, id) = offered_block(&mut nodes, 0, offer).await;
        let executed = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
        assert_eq!(
            executed.receipt.outcome,
            EnvelopeOutcome::UserFailure,
            "case {index}: the deploy fails as a user failure"
        );
        assert_charged(&nodes, &executed, &payer.1, &format!("case {index}")).await;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the
        // same arguments. The line was `.play_exploratory_deploy(`.
        let (written, _) = nodes[0]
            .runtime_manager
            .play_exploratory_dry_run(
                format!("new return in {{ for (@value <<- @\"{WRITTEN}\") {{ return!(value) }} }}"),
                &executed.post_root(),
                None,
                nodes[0].adopted_policy(),
                Vec::new(),
            )
            .await
            .expect("the exploratory read runs");
        assert!(
            written.is_empty(),
            "case {index}: the user's write rolls back: {written:?}"
        );
    }
}

// ── Deterministic user reducer errors (DR-128, bug 11414) ──────────────────

/// Added by DR-128 (bug 11414): proposes `offer` on node 0. It returns the
/// block and the deploy id, or the reason that node 0 recorded when it
/// quarantined the offer.
async fn offered_block_or_rejection(
    nodes: &mut [TestNode],
    offer: models::casper::DeployDataProto,
) -> Result<
    (
        models::rust::casper::protocol::casper_message::BlockMessage,
        Vec<u8>,
    ),
    String,
> {
    BlockAPI::deploy_offered(&nodes[0].engine_cell, offer.clone(), &None, false, "root")
        .await
        .expect("a well-formed offer is admitted");
    let id = models::rust::deploy_id::DeployIdV6::try_from(offer.deploy_id.to_vec())
        .expect("an offered deploy id has 32 bytes");
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F27): a block
    // without the offer is the offer's rejection too. The v6 engine creates a block that only cites
    // records when its screen refuses the offer (engine.rs `create_block` answers NoNewDeploys only
    // when no envelope and no record remain), and the test does not process that block. The arms
    // were `Ok(block) => Ok((block, offer.deploy_id.to_vec())),` and
    // `Err(error) => {` with the format string `"{error:?}; recorded rejection: {:?}"`.
    let created = nodes[0].create_block_unsafe(&[]).await;
    match created {
        Ok(block)
            if block
                .body
                .deploys
                .iter()
                .any(|deploy| deploy.identity_bytes() == offer.deploy_id.as_ref()) =>
        {
            Ok((block, offer.deploy_id.to_vec()))
        }
        other => {
            let storage = &nodes[0].deploy_storage;
            Err(format!(
                "{:?}; recorded rejection: {:?}",
                other.map(|block| format!(
                    "a block without the offer, with {} deploys",
                    block.body.deploys.len()
                )),
                storage
                    .envelope_rejection(&id)
                    .map(|rejection| rejection.reason)
            ))
        }
    }
}

/// Added by DR-128 (bug 11414): runs each case as an owner-direct offer of
/// genesis vault 2 on three validators, as the probe of DR-125 does. Each
/// case must end in a charged user failure:
/// - the block holds the deploy, published as failed;
/// - every validator accepts the block, and all hold one equal receipt;
/// - the charge is the billable work and the fee, and the payer pays it;
/// - the write to `written` rolls back.
///
/// The probe runs every case, and then it reports each case that the
/// producer quarantined.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the receipt amounts and the balances are
// U256 token amounts: the charge is checked with `is_zero` (it was compared with 0), the billable
// work is the checked U256 product of the price and the fresh phlo plus the fee (it was a u128
// product and sum), and the payer's debit is a checked U256 sum (it was a u128 sum).
// Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the probe takes the
// signed phlo limit of its offers, so that the term-count case signs its measured cost.
// `assert_charged_user_failures` below keeps OFFER_PHLO_LIMIT for the other cases. It was:
// async fn assert_charged_user_failures(written: &str, cases: &[String]) {
async fn assert_charged_user_failures_at(written: &str, phlo_limit: u64, cases: &[String]) {
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
    // review F5): a protocol-6 block orders the offer, and its record holds the outcome and the
    // charge, so the block does not publish the deploy as failed. Every node fixes one record and
    // reports one receipt, the outcome is a user failure, the charge rows are their phlo at their
    // price and the payer's wallet falls by them, and the write rolls back at the post-state of the
    // record. The branch fee retires. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '2591,2656p'
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("a three-node network starts");
    let payer = genesis.genesis_vaults[2].clone();
    let mut quarantined = Vec::with_capacity(cases.len());
    for (index, term) in cases.iter().enumerate() {
        // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the offer signs
        // `phlo_limit`. `owner_direct_offer` signs OFFER_PHLO_LIMIT with the same other fields. It
        // was:
        // let offer = owner_direct_offer(
        //     &payer,
        //     i64::try_from(index + 1).expect("a small timestamp"),
        //     term.clone(),
        // );
        let offer = crate::helper::offered_deploy::owner_offer_limited(
            &payer,
            i64::try_from(index + 1).expect("a small timestamp"),
            term.clone(),
            0,
            TEST_SHARD.to_string(),
            phlo_limit,
        );
        let (block, id) = match offered_block_or_rejection(&mut nodes, offer).await {
            Ok(published) => published,
            Err(reason) => {
                quarantined.push(format!("case {index} `{term}`: {reason}"));
                continue;
            }
        };
        let executed = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
        assert_eq!(
            executed.receipt.outcome,
            EnvelopeOutcome::UserFailure,
            "case {index}: the deploy fails as a user failure"
        );
        assert_charged(&nodes, &executed, &payer.1, &format!("case {index}")).await;
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the
        // same arguments. The line was `.play_exploratory_deploy(`.
        let (read, _) = nodes[0]
            .runtime_manager
            .play_exploratory_dry_run(
                format!("new return in {{ for (@value <<- @\"{written}\") {{ return!(value) }} }}"),
                &executed.post_root(),
                None,
                nodes[0].adopted_policy(),
                Vec::new(),
            )
            .await
            .expect("the exploratory read runs");
        assert!(
            read.is_empty(),
            "case {index}: the user's write rolls back: {read:?}"
        );
    }
    assert!(
        quarantined.is_empty(),
        "the producer quarantined these cases: {quarantined:#?}"
    );
}

// Added by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the probe for the cases
// that sign OFFER_PHLO_LIMIT, as `owner_direct_offer` does.
async fn assert_charged_user_failures(written: &str, cases: &[String]) {
    assert_charged_user_failures_at(
        written,
        crate::helper::offered_deploy::OFFER_PHLO_LIMIT,
        cases,
    )
    .await;
}

/// Added by DR-128: the failing term at the top level, next to a write to
/// `written`.
fn at_top_level(written: &str, failing: &str) -> String {
    format!("@\"{written}\"!(1) | {failing}")
}

/// Added by DR-128: the failing term after a COMM, next to a write to
/// `written`.
fn after_a_comm(written: &str, failing: &str) -> String {
    format!("new ack in {{ @\"{written}\"!(1) | ack!(0) | for (_ <- ack) {{ {failing} }} }}")
}

/// Added by DR-128 (bug 11414): a division or a modulo by zero is the user
/// failure `DivisionByZero`. The cases divide an Int by zero at the top
/// level (`reduce.rs` EDivBody) and take a BigInt modulo zero after a COMM
/// (EModBody).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_division_by_zero_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "division-by-zero-written";
    assert_charged_user_failures(WRITTEN, &[
        at_top_level(WRITTEN, "@\"r\"!(1 / 0)"),
        after_a_comm(WRITTEN, "@\"r\"!(1n % 0n)"),
    ])
    .await;
}

/// Added by DR-128 (bug 11414): an integer result that does not fit its type
/// is the user failure `ArithmeticOverflow`. The cases multiply Ints at the
/// top level and sized integers after a COMM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_arithmetic_overflow_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "arithmetic-overflow-written";
    assert_charged_user_failures(WRITTEN, &[
        at_top_level(WRITTEN, "@\"r\"!(9223372036854775807 * 2)"),
        after_a_comm(WRITTEN, "@\"r\"!(255u8 * 2u8)"),
    ])
    .await;
}

/// Added by DR-128 (bug 11414): an integer method argument outside the
/// method's domain is the user failure `ArgumentOutOfRange`. The cases take
/// an index past the end of a tuple at the top level and a negative
/// `dropHead` count after a COMM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_argument_out_of_range_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "argument-out-of-range-written";
    assert_charged_user_failures(WRITTEN, &[
        at_top_level(WRITTEN, "@\"r\"!((4, 5).nth(9))"),
        after_a_comm(WRITTEN, "@\"r\"!({| [\"a\"] |}.dropHead(-1))"),
    ])
    .await;
}

/// Added by DR-128 (bug 11414): a send or a receive on a bundle without that
/// permission is the user failure `BundlePermissionError`. The cases send on
/// a `bundle0` at the top level and receive on one after a COMM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_bundle_permission_error_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "bundle-permission-written";
    assert_charged_user_failures(WRITTEN, &[
        format!("new x in {{ @\"{WRITTEN}\"!(1) | @{{bundle0{{*x}}}}!(1) }}"),
        format!(
            "new x, ack in {{ @\"{WRITTEN}\"!(1) | ack!(0) | \
             for (_ <- ack) {{ for (_ <- @{{bundle0{{*x}}}}) {{ Nil }} }} }}"
        ),
    ])
    .await;
}

/// Added by DR-128 (bug 11414): an operand, receiver or argument of a type
/// that the operation rejects is the user failure `ValueTypeError`. The
/// cases compare an Int with a String at the top level and call `toString`
/// on an Int after a COMM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_value_type_error_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "value-type-written";
    assert_charged_user_failures(WRITTEN, &[
        at_top_level(WRITTEN, "@\"r\"!(1 < \"a\")"),
        after_a_comm(WRITTEN, "@\"r\"!(42.toString())"),
    ])
    .await;
}

/// Added by DR-128 (bug 11414): a process with more than 32767 terms is the
/// user failure `TermStructureError`. A contract doubles a one-send process
/// fifteen times through substitution, and the receiver then evaluates the
/// 32768 sends. The pre-execution count reads no send data, so only the
/// reducer sees the process.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_process_with_too_many_terms_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "term-structure-written";
    // Changed by the ca-canary merge of 2026-11-25 (decision O-3, calibration): the offer signs
    // the measured cost of reaching the term-count failure, 2,980,832 phlo, which fits the v6
    // demand cap of 5,845,811. It was:
    // assert_charged_user_failures(WRITTEN, &[format!(
    assert_charged_user_failures_at(WRITTEN, 2_980_832, &[format!(
        "new double, ret in {{ @\"{WRITTEN}\"!(1) | \
         contract double(@p, @n, r) = {{ \
           if (n == 0) {{ r!(p) }} else {{ double!(p | p, n - 1, *r) }} \
         }} | \
         double!(@\"t\"!(0), 15, *ret) | \
         for (@big <- ret) {{ big }} }}"
    )])
    .await;
}

/// Added by DR-128 (bug 11414): two sites reuse existing user variants. A
/// float modulo is `OperatorNotDefined`, and `nth` on an Int is
/// `MethodNotDefined`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reused_user_variant_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "reused-variant-written";
    assert_charged_user_failures(WRITTEN, &[
        at_top_level(WRITTEN, "@\"r\"!(1.0f64 % 0.0f64)"),
        after_a_comm(WRITTEN, "@\"r\"!(42.nth(0))"),
    ])
    .await;
}

/// Added by DR-128 (bug 11414): a system-process call with an illegal
/// argument is the user failure `SystemProcessShapeError` in native
/// execution (DR-114). The cases look up an unknown URN at the top level and
/// call `rho:vault:address` with an Int command after a COMM.
// Changed by the ca-canary merge of 2026-11-28 (D.3; window step 5, fix F31): the second case calls
// `rho:vault:address`, because the grant issuer retires. The last doc line was
// "/// call the grant issuer with an Int after a COMM.".
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_illegal_system_process_call_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "system-process-written";
    assert_charged_user_failures(WRITTEN, &[
        format!(
            "new lookup(`rho:internal:registry_lookup`), ret in {{ \
             @\"{WRITTEN}\"!(1) | lookup!(\"no-such-urn\", *ret) }}"
        ),
        // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.1; window
        // step 5, fix F31): the grant issuer `rho:cost:grant:issue:v1` retires with the grant
        // definitions, so the term no longer normalizes and the screen refuses the offer ("the
        // deployment's terms are invalid") before it runs. The case calls `rho:vault:address`, a
        // system process of every protocol-6 runtime, with an Int command after a COMM; the process
        // refuses it with `illegal_argument_error` (system_processes.rs `vault_address`), which
        // native execution classifies as `SystemProcessShapeError` (dispatch.rs), the class of the
        // retired case. It was:
        // format!(
        //     "new issue(`rho:cost:grant:issue:v1`), ack in {{ \
        //      @\"{WRITTEN}\"!(1) | ack!(0) | for (_ <- ack) {{ issue!(1) }} }}"
        // ),
        format!(
            "new vaultAddress(`rho:vault:address`), ack in {{ \
             @\"{WRITTEN}\"!(1) | ack!(0) | for (_ <- ack) {{ vaultAddress!(1, 2, *ack) }} }}"
        ),
    ])
    .await;
}

/// Added by I6 (epic 8946, D3): the term of the legacy test
/// `replay_should_match_in_case_of_user_execution_error`
/// (`casper/tests/util/rholang/interpreter_util_test.rs`).
const MULTI_BRANCH_TERM_WITH_ERROR: &str = r#"
  new rl(`rho:registry:lookup`), RevVaultCh, ackCh, out(`rho:io:stdout`)
  in {
    new signal in {
      signal!(0) | signal!(0) | signal!(0) | signal!(0) | signal!(0) | signal!(0) | signal!(1) |
      contract signal(@x) = {
        rl!(`rho:vault:system`, *RevVaultCh) | ackCh!(x) |
        if (x == 1) {}.xxx() // Simulates error in one branch
      }
    } |
    for (@(_, RevVault) <= RevVaultCh & @x<= ackCh) {
      @(*ackCh, "parallel universe")!("Rick and Morty")
    }
  }
"#;

/// Added by I6 (epic 8946, D3): the offered form of the legacy test
/// `replay_should_match_in_case_of_user_execution_error`. Seven calls of one
/// contract run in parallel, and one of them calls an unknown method. The
/// deploy is a charged user failure: it is published as failed, it pays the
/// billable work and the fee, its write rolls back, and every node holds one
/// equal receipt, so replay matches play.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_user_error_in_one_branch_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "branch-error-written";
    assert_charged_user_failures(WRITTEN, &[at_top_level(
        WRITTEN,
        MULTI_BRANCH_TERM_WITH_ERROR,
    )])
    .await;
}

/// Added by I6 (epic 8946, D3): the offered form of the legacy test
/// `compute_state_should_capture_rholang_parsing_errors_and_charge_for_parsing`
/// (`casper/tests/util/rholang/runtime_manager_test.rs`). Its term parses.
/// The join fires, and `1 + "hi"` then fails with `OperatorExpectedError`, a
/// classified user failure.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_operator_error_after_a_join_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "join-error-written";
    assert_charged_user_failures(WRITTEN, &[at_top_level(
        WRITTEN,
        r#"for(@x <- @"x" & @y <- @"y"){ @"xy"!(x + y) } | @"x"!(1) | @"y"!("hi")"#,
    )])
    .await;
}

/// Added by I6 (epic 8946, D3): a term that does not parse is refused at
/// submission (`admit_deploy_envelope`). The node does not store the offer,
/// so the offer never runs and no block holds it. The payer pays nothing
/// (economic-failure-policy-decisions.md:82).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_term_that_does_not_parse_is_rejected_at_submission_without_charge() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("a three-node network starts");
    let payer = genesis.genesis_vaults[2].clone();
    let offer = owner_direct_offer(&payer, 1, "@\"x\"!(".to_string());
    let id = models::rust::deploy_id::DeployIdV6::try_from(offer.deploy_id.to_vec())
        .expect("an offered deploy id has 32 bytes");
    let error = BlockAPI::deploy_offered(&nodes[0].engine_cell, offer, &None, false, "root")
        .await
        .expect_err("a term that does not parse is refused at submission");
    assert!(
        error.to_string().contains("Error in parsing term"),
        "the refusal is a parse error: {error}"
    );
    assert!(
        !nodes[0]
            .deploy_storage
            .contains_envelope_id(&id)
            .expect("the deploy storage answers"),
        "the node does not store the refused offer"
    );
    assert!(
        nodes[0].create_block_unsafe(&[]).await.is_err(),
        "no block holds the refused offer"
    );
}

// Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review F5;
// plan section 7, risk R3): the settlement receipt of the branch vault settlement retires, and a
// protocol-6 block runs only after the linearizer orders it. Every node accepts `block` and fixes
// one record for it, and every node reports one receipt for `id`. It was:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '2878,2909p'
async fn accepted_everywhere_with_one_receipt(
    nodes: &mut [TestNode],
    block: &models::rust::casper::protocol::casper_message::BlockMessage,
    id: &[u8],
) -> Executed {
    crate::helper::v6_network::broadcast(nodes, block).await;
    let records = crate::helper::v6_network::records_of(nodes, &block.block_hash).await;
    assert!(
        records.windows(2).all(|pair| pair[0] == pair[1]),
        "every node fixes one record"
    );
    let receipts = futures::future::join_all(
        nodes
            .iter()
            .map(|node| BlockAPI::offered_status(&node.engine_cell, id)),
    )
    .await
    .into_iter()
    .map(|status| match status.expect("the status query succeeds") {
        casper::rust::v6::receipt::OfferedStatus::Executed(receipt) => receipt,
        other => panic!("every node holds the receipt, found {other:?}"),
    })
    .collect::<Vec<_>>();
    assert!(receipts.windows(2).all(|pair| pair[0] == pair[1]));
    Executed {
        record: records.into_iter().next().expect("a node holds the record"),
        receipt: receipts
            .into_iter()
            .next()
            .expect("a node holds the receipt"),
        id: models::rust::deploy_id::DeployIdV6::try_from(id.to_vec())
            .expect("an offered deploy id has 32 bytes"),
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review F5): the
// protocol-6 result of one offer: the record of its block, which every node fixes, its receipt, and
// its charge rows and owner draws in the settlement of the record.
struct Executed {
    record: casper::rust::v6::block_record::BlockRecord,
    receipt: casper::rust::v6::receipt::OfferedReceipt,
    id: models::rust::deploy_id::DeployIdV6,
}

impl Executed {
    fn pre_root(&self) -> models::rust::block::state_hash::StateHash {
        self.record.pre_root().clone()
    }

    fn post_root(&self) -> models::rust::block::state_hash::StateHash {
        self.record.post_root().clone()
    }

    fn settlement(&self) -> &casper::rust::v6::settle::Settlement {
        self.record
            .settlement()
            .expect("the record of an executed block holds its settlement")
    }

    fn charges(&self) -> Vec<&casper::rust::v6::settle::EnvelopeCharge> {
        self.settlement()
            .charges
            .iter()
            .filter(|charge| charge.deploy_id == self.id)
            .collect()
    }

    fn rows(&self) -> usize {
        self.charges().len()
            + self
                .settlement()
                .owner_draws
                .iter()
                .filter(|row| row.deploy_id == self.id)
                .count()
    }

    fn rev_spent(&self) -> U256 {
        self.charges()
            .iter()
            .try_fold(U256::ZERO, |sum, charge| {
                sum.checked_add(charge.comm_rev)?
                    .checked_add(charge.byte_rev)
            })
            .expect("the charge is within range")
    }
}

// Added by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10; review
// F5): the offer of `executed` is charged. Each charge row is its phlo at its price, the rows are
// not zero, and the wallet of `payer` falls by them over the block.
async fn assert_charged(
    nodes: &[TestNode],
    executed: &Executed,
    payer: &crypto::rust::public_key::PublicKey,
    case: &str,
) {
    let charges = executed.charges();
    assert!(!charges.is_empty(), "{case}: the offer has a charge row");
    for charge in &charges {
        assert_eq!(
            charge
                .comm_phlo
                .checked_add(charge.byte_phlo)
                .and_then(|phlo| charge.phlo_price.mul_u64(phlo)),
            charge.comm_rev.checked_add(charge.byte_rev),
            "{case}: a charge row is its phlo at its price"
        );
    }
    let spent = executed.rev_spent();
    assert!(!spent.is_zero(), "{case}: the offer is charged");
    let before = wallet_balance(nodes, &executed.pre_root(), payer).await;
    let after = wallet_balance(nodes, &executed.post_root(), payer).await;
    assert_eq!(
        after.checked_add(spent),
        Some(before),
        "{case}: the wallet of the payer falls by the charge"
    );
}

/// DR-114: an offered deploy asks an external service. The proposer records
/// the reply in the block, and every validator replays the block from the
/// record. A validator's own service answers differently, so a replay that
/// asked it would reject the block.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the charge is checked with `is_zero` (it
// was compared with 0).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offered_deploy_records_an_external_reply_and_validators_replay_it() {
    use rholang::rust::interpreter::openai_service::{OpenAIMockConfig, OpenAIService};
    use rholang::rust::interpreter::rho_type::RhoString;
    const ASK: &str = r#"new gpt4(`rho:ai:gpt4`), ack in {
        gpt4!("hello", *ack) | for (@answer <- ack) { @"answer"!(answer) }
    }"#;
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5; plan section 7, risk R3): on protocol 6 every node executes the ordered block, and a node
    // replays a cited record that its own execution does not match (core.rs, `Action::Replay`). The
    // service of node 0 answers "recorded answer" and the services of the other nodes answer
    // "another answer", so the nodes agree only if they replay the reply that the fixed record
    // carries. The record holds one reply, and the post-state of the record holds that reply on
    // every node. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '2928,2980p'
    for (index, node) in nodes.iter().enumerate() {
        let answer = if index == 0 {
            "recorded answer"
        } else {
            "another answer"
        };
        *node.runtime_manager.external_services.openai.lock().await =
            OpenAIService::Mock(OpenAIMockConfig::single_completion(answer));
    }
    let payer = genesis.genesis_vaults[2].clone();
    let (block, id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, ASK.to_string()),
    )
    .await;
    let executed = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
    assert_eq!(
        executed.receipt.outcome,
        EnvelopeOutcome::Completed,
        "the call succeeds"
    );
    let entry = executed
        .record
        .entries()
        .iter()
        .find(|entry| entry.executed.envelope_id == executed.id)
        .expect("the record holds the offer");
    let replies = entry
        .executed
        .user_log
        .iter()
        .filter_map(|event| match event {
            models::rust::casper::protocol::casper_message::Event::Produce(produce)
                if !produce.output_value.is_empty() =>
            {
                Some(produce.output_value.clone())
            }
            _ => None,
        })
        .collect::<Vec<_>>();
    let [reply] = replies.as_slice() else {
        panic!("the record holds one reply, found {}", replies.len());
    };
    let reply = reply
        .iter()
        .map(|bytes| models::rhoapi::Par::decode(bytes.as_ref()).expect("a record holds pars"))
        .collect::<Vec<_>>();
    assert!(
        reply == vec![RhoString::create_par("recorded answer".to_owned())]
            || reply == vec![RhoString::create_par("another answer".to_owned())],
        "the record holds the reply of a service: {reply:?}"
    );
    let answer = models::rust::utils::new_gstring_par("answer".to_string(), Vec::new(), false);
    for node in nodes.iter() {
        assert_eq!(
            node.runtime_manager
                .get_data(executed.post_root(), &answer)
                .await
                .expect("the post-state reads"),
            reply,
            "the post-state of each node holds the recorded reply"
        );
    }
}

/// Added by DR-132 (P-5): racing evaluation in the proposer and in the
/// validators agrees. An offered deploy with parallel branches, two joins
/// that race for the same data, and a peek runs on four nodes with 16 seeds
/// (the deploy timestamps). Node 0 proposes each block, and every node
/// replays it. A validator accepts a block only when its replay reaches the
/// post-state root of the block. Every node holds one receipt and the same
/// data on the output channel. The deploy issues no grant request (F7).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn racing_offered_deploys_agree_on_every_validator() {
    const RACE: &str = r#"@"race a"!(1) | @"race a"!(2) | @"race b"!(3) | @"race b"!(4) |
        @"race c"!(5) |
        for (@x <- @"race a" & @y <- @"race b") { @"race out"!(x + y) } |
        for (@x <- @"race a" & @y <- @"race b") { @"race out"!(x * y) } |
        for (@z <- @"race c") { @"race out"!(z) } |
        for (@p <<- @"race out") { @"race peek"!(p) }"#;
    let genesis = offered_v6_genesis(4).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 4, None, None, None, None)
        .await
        .expect("the four-node test network starts");
    let payer = genesis.genesis_vaults[3].clone();
    let out = models::rust::utils::new_gstring_par("race out".to_string(), Vec::new(), false);
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5): a protocol-6 block orders the offer, so its outcome is in the record that every node
    // fixes, and each node reads the outputs at the post-state of that record. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '3004,3033p'
    for seed in 1..=16 {
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F19): each
        // offer is valid after the highest block (v6_network.rs `highest_block_number`), so a later
        // seed does not expire while the records of the earlier seeds are fixed. It was:
        // let (block, id) = offered_block(
        //     &mut nodes,
        //     0,
        //     owner_direct_offer(&payer, seed, RACE.to_string()),
        // )
        // .await;
        let offer = owner_offer(
            &payer,
            seed,
            RACE.to_string(),
            crate::helper::v6_network::highest_block_number(&nodes),
            TEST_SHARD.to_string(),
        );
        let (block, id) = offered_block(&mut nodes, 0, offer).await;
        let executed = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
        assert_eq!(
            executed.receipt.outcome,
            EnvelopeOutcome::Completed,
            "seed {seed}: the deploy succeeds"
        );
        assert!(
            executed.receipt.comm_phlo > 0,
            "seed {seed}: the deploy charges phlo"
        );
        let mut outputs = Vec::with_capacity(nodes.len());
        for node in &nodes {
            outputs.push(
                node.runtime_manager
                    .get_data(executed.post_root(), &out)
                    .await
                    .expect("each node reads the output channel at the post-state"),
            );
        }
        assert!(
            outputs.windows(2).all(|pair| pair[0] == pair[1]),
            "seed {seed}: every node holds the same output"
        );
    }
}

/// DR-114 (§4.1 option A): a malformed call of a system process depends only
/// on the deploy's term. The block publishes it as a failed deploy, the payer
/// pays the granted work and the fee, and every validator accepts the block.
/// The datum that the deploy produced before the call is rolled back. Before
/// DR-114 the error was not a user failure, and the proposer rejected the
/// offer.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the charge is checked with `is_zero` (it
// was compared with 0), and the payer's debit is a checked U256 sum of the balance and the charge
// (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_malformed_system_call_is_published_as_a_charged_user_failure() {
    const MALFORMED: &str = r#"new hash(`rho:crypto:sha256Hash`), ack, done in {
        @"rolled back"!(1) | done!(0) | for (_ <- done) { hash!(42, *ack) }
    }"#;
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let payer = genesis.genesis_vaults[2].clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 10;
    // review F5): a protocol-6 block orders the offer, and its record holds the outcome and the
    // charge. Every node fixes one record, the outcome is a user failure, the payer's wallet falls
    // by the charge rows, and the post-state of the record holds no datum of the failed deploy. The
    // branch fee and the retained phlo retire. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '3055,3089p'
    let (block, id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, MALFORMED.to_string()),
    )
    .await;
    let executed = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
    assert_eq!(
        executed.receipt.outcome,
        EnvelopeOutcome::UserFailure,
        "the malformed call is a user failure"
    );
    assert_charged(&nodes, &executed, &payer.1, "the malformed call").await;
    let rolled_back =
        models::rust::utils::new_gstring_par("rolled back".to_string(), Vec::new(), false);
    for node in nodes.iter() {
        assert!(
            node.runtime_manager
                .get_data(executed.post_root(), &rolled_back)
                .await
                .expect("the post-state reads")
                .is_empty(),
            "the failed deploy leaves no datum"
        );
    }
}

// Retired by the ca-canary merge of 2026-11-28 (D.1 and D.3, deletion-manifest.md sections 1 and
// 3.1; review F5): the tests of the branch merge rule
// (two_signers_on_one_registry_key_keep_one_by_k,
// an_independent_offer_survives_the_rejection_of_its_block_mate,
// same_signer_siblings_keep_one_and_the_owner_buffers_the_other,
// permuted_secondary_parents_give_the_same_v6_root, scope_copy_of_a_base_offer_takes_the_slow_path,
// three_signers_compose_on_the_v6_fast_path and
// a_failed_offer_charge_survives_beside_another_signer), the tests of the cost cursors of the
// branch vault settlement (first_use_cursors_in_distinct_buckets_compose and
// first_use_cursors_in_one_bucket_keep_one), and their helpers (neutral_base_merge, records_for,
// block_merge_chains, merge_on and the moved cursor helpers). On protocol 6 no block merges the
// states of its parents: every validator executes the ordered blocks
// (v6_order_then_execute::validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path).
// duplicate_offer_in_two_siblings_is_charged_once retires too, because protocol-6 tests check its
// property: v6_order_then_execute::a_deploys_status_does_not_depend_on_which_twin_arrived_first and
// close_charge_spec::an_envelope_with_a_prior_status_is_refused_at_no_charge_and_replay_needs_the_same_prior.
// Restore:
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '3092,4067p'

// Added by DR-134 (DR-66 item 2): `node deploy` signs an owner-direct offer of
// the default resource schedule, which is the schedule of the offered test
// genesis. The node admits the offer through gRPC doDeploy, a block includes
// it, a validator replays it, and the receipt has the signed limit, price and
// REV ceiling.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the CLI signs a U256 price (it signed
// the integer 1); the receipt's ceiling is the checked U256 product of the price and the limit plus
// the one-unit fee (it was a u128 product and sum), and the fee is the U256 one (it was compared
// with 1).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cli_owner_direct_offer_is_admitted_proposed_and_replayed() {
    // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5): the CLI's protocol-6 offer. It
    // was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '4080,4083p'
    use casper::rust::util::comm::deploy_runtime::DeployRuntime;
    use casper::rust::util::rholang::costacc::owner_offer::{
        default_resource_policy, default_resource_schedule,
    };

    assert_eq!(
        default_resource_policy("root").expect("the default resource policy forms"),
        crate::helper::offered_deploy::offered_v6_policy(),
        "the shipped schedule is the schedule of the offered test genesis"
    );
    let genesis = offered_v6_genesis(2).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .expect("a two-node network starts");
    let owner_secret = genesis.genesis_vaults[0].0.clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.3, review F5; plan section 7, risk R1): the
    // signed limit is the test limit, inside the protocol-6 demand cap of a block. It was
    // `let phlo_limit = 100_000_000;`.
    let phlo_limit = crate::helper::offered_deploy::OFFER_PHLO_LIMIT;
    let phlo_price = U256::ONE;
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review
    // F5): on protocol 6 the node CLI signs the exact intent (`DeployRuntime::offer`,
    // deploy_runtime.rs:415-424), which the gate admits. The owner-direct intent is the CLI's offer
    // for a schedule of another protocol, and the protocol-6 gate refuses it
    // (gate_spec::the_cli_intent_on_protocol_6_passes_b1_and_the_owner_direct_intent_is_refused).
    // It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '4097,4113p'
    let offer = DeployRuntime::offer(
        &owner_secret,
        DeployData {
            parameters: Vec::new(),
            term: "new x in { x!(1) }".to_string(),
            language: "rholang".to_string(),
            time_stamp: 1,
            valid_after_block_number: 0,
            shard_id: "root".to_string(),
            expiration_timestamp: None,
            authority_presentations: Vec::new(),
        },
        phlo_limit,
        phlo_price,
        &default_resource_schedule("root"),
    )
    .expect("the CLI signs an exact protocol-6 offer");
    let response = offered_grpc_service(&nodes[0])
        .do_deploy(tonic::Request::new(offer.clone()))
        .await
        .expect("doDeploy answers")
        .into_inner();
    assert!(
        matches!(response.message, Some(DeployResponseMessage::Result(_))),
        "doDeploy admits the CLI offer: {response:?}"
    );
    // Changed by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 10; review
    // F5): the settlement receipt of the branch vault settlement and its fee retire, and a
    // protocol-6 block runs only after the linearizer orders it. Both nodes accept the block and
    // fix one record, both report one receipt, and the record holds one charge row at the signed
    // price within the signed limit. It was:
    // git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '4123,4151p'
    let block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("the CLI offer is proposed");
    assert_eq!(block.body.deploys.len(), 1);
    let executed = accepted_everywhere_with_one_receipt(&mut nodes, &block, &offer.deploy_id).await;
    assert_eq!(executed.receipt.outcome, EnvelopeOutcome::Completed);
    let charges = executed.charges();
    let [charge] = charges.as_slice() else {
        panic!("the offer has one charge row");
    };
    assert_eq!(charge.phlo_price, phlo_price);
    let spent = charge
        .comm_rev
        .checked_add(charge.byte_rev)
        .expect("a charge row is within range");
    let ceiling = phlo_price
        .mul_u64(phlo_limit)
        .expect("the ceiling is within range");
    assert!(
        spent <= ceiling,
        "the charge is within the signed limit at the signed price"
    );
}

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md sections 3.1 and 3.2;
// review F5): the admission tests of the branch's check before execution, which retire with their
// file. Their properties belong to the holds, lanes, sources and class permissions of the branch
// vault settlement, or protocol-6 tests check them (the F5 list names each test). Restore:
// git restore --source=14b867d52 -- casper/tests/api/offered_admission_api_test.rs and
// git apply ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__api__offered_admission_api_test.rs.merge-edits.patch
// and
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '4154,4158p'

// Retired by the ca-canary merge of 2026-11-28 (D.2, deletion-manifest.md section 2; review F5):
// the tests of the held-capacity guard with one offer per block, which retire with their file.
// Restore: git restore --source=14b867d52 -- casper/tests/api/offered_guard_api_test.rs and
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '4160,4164p'

// Retired by the ca-canary merge of 2026-11-28 (D.3, deletion-manifest.md section 3.2; review F5):
// the capture test of a lane offer, which retires with its file. Lane offers retire, and the
// protocol-6 gate refuses resource permissions (gate.rs:107-159). Restore:
// git restore --source=14b867d52 -- casper/tests/api/offered_capture_api_test.rs and
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '4166,4170p'

// Retired by the ca-canary merge of 2026-11-28 (D.2, deletion-manifest.md section 2; review F5):
// the batch tests of several offers in one block, which retire with their file. Restore:
// git restore --source=14b867d52 -- casper/tests/api/offered_batch_api_test.rs and
// git show 14b867d52:casper/tests/api/offered_funded_api_test.rs | sed -n '4172,4176p'

// Added by G3 (DR-135): the tests of owner funding. A stored process runs for
// its owner, and the owner pays its share. The module is declared here and not
// in `api/mod.rs`, so the step changes no Casper file that the branch shares
// with dev.
#[path = "offered_owner_api_test.rs"]
mod offered_owner_api_test;
