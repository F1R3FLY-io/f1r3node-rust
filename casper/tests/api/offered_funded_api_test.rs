use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::api::block_api::BlockAPI;
use casper::rust::api::block_report_api::BlockReportAPI;
use casper::rust::block_status::BlockError;
use casper::rust::casper::{Casper, MultiParentCasper};
use casper::rust::report_store::ReportStore;
use casper::rust::safety_oracle::CliqueOracleImpl;
use casper::rust::util::rholang::costacc::direct_wallet_funding::{
    authorize_offered_direct_wallet_funding, DirectWalletFundingLimits,
};
use casper::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy;
use casper::rust::util::rholang::costacc::vault_payer::{balance_query_source, vault_payer};
use comm::rust::discovery::node_discovery::NodeDiscovery;
use comm::rust::errors::CommError;
use comm::rust::peer_node::PeerNode;
use comm::rust::rp::rp_conf::RPConfCell;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::{Cosigned, Signed};
use models::casper::v1::deploy_response::Message as DeployResponseMessage;
use models::casper::v1::deploy_service_server::DeployService;
use models::rhoapi::cost_signature::Value;
use models::rhoapi::CostSignature;
use models::rust::casper::protocol::casper_message::ProcessedUserDeploy;
use models::rust::cost_deploy_data::DeployData;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::native_wallet_receipt::{NativeWalletReceiptLimits, NativeWalletReceiptV1};
use models::rust::phlo_controls::PhloControlsV1;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered path decodes only the V3
// intent (decision 2), whose names replaced the V2 names. It was:
// use models::rust::phlo_intent::{
//     PhloConversionCompositionV2, PhloFundingIntentV1, PhloFundingIntentV2,
//     PhloFundingIntentV2Limits,
// };
use models::rust::phlo_intent::{
    PhloConversionCompositionV3, PhloFundingIntentV1, PhloFundingIntentV3,
    PhloFundingIntentV3Limits,
};
// Changed by DR-116 (gap G6): unused after the port to offered envelopes.
// use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
use models::rust::phlo_schedule::PhloGenesisPolicy;
use models::rust::phlo_source::{PhloSourceLimits, PhloSourcePolicyV1};
use models::rust::phlo_wire::PhloWireLimits;
use models::rust::signed_phlo_deploy::OfferedFundedDeploy;
use node::rust::api::deploy_grpc_service_v1::DeployGrpcServiceV1Impl;
use node::rust::api::web_api::{WebApi, WebApiImpl};
use prost::Message;
use rholang::rust::interpreter::accounting::authority::cost_signature_to_sig;
// Changed by DR-116 (gap G6): unused after the port to offered envelopes.
// use rholang::rust::interpreter::accounting::native_phlo_rules::{
//     native_resource_compatibility_rule, NativePhloDimension,
// };
use rholang::rust::interpreter::accounting::phlo_execution::{PhloExecutionLimits, PhloResource};
use rholang::rust::interpreter::accounting::{principal_ground_v61, SignatureChannel};
use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoNumber};
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token amounts of the offers, the
// receipts and the vault balances.
use shared::rust::u256::U256;

use crate::helper::block_util::resign_block;
// Added by the dev merge of 2026-11-18 (DR-138): the cost-cursor signer search
// moved to the shared helper module.
use crate::helper::cursor_signers::{
    offered_v6_genesis_with_signers, owner_cursor_buckets, searched_signer,
};
// Added by DR-116 (gap G6): the offer builder and the schedule moved to the
// shared offered test module.
use crate::helper::offered_deploy::{owner_direct_offer, selected_schedule};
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

fn offered_web_api(node: &TestNode) -> WebApiImpl {
    WebApiImpl::new(
        10,
        false,
        "test".to_string(),
        "root".to_string(),
        1.into(),
        "F1R3".to_string(),
        "F1R3".to_string(),
        8,
        false,
        false,
        report_api(node),
        models::rhoapi::Par::default(),
        Arc::new(node.engine_cell.clone()),
        RPConfCell::new(node.rp_conf.clone()),
        node.connections_cell.clone(),
        Arc::new(EmptyDiscovery),
        None,
        100,
        0,
        Arc::new(AtomicBool::new(true)),
    )
}

fn signed_offer(
    owner_secret: crypto::rust::private_key::PrivateKey,
    owner_public: &crypto::rust::public_key::PublicKey,
) -> models::casper::DeployDataProto {
    signed_offer_at(owner_secret, owner_public, 1)
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offer signs a V3 intent (decision 2)
// with U256 token amounts: the source caps, the ceilings, the exposure and the price are the U256
// of the former literals 5_000_000, 2, 5_000_000 and 2.
fn signed_offer_at(
    owner_secret: crypto::rust::private_key::PrivateKey,
    owner_public: &crypto::rust::public_key::PublicKey,
    time_stamp: i64,
) -> models::casper::DeployDataProto {
    let limits = offered_funded_v6_limits().envelope.payload;
    let signature = CostSignature {
        value: Some(Value::Ground(principal_ground_v61(&owner_public.bytes))),
    };
    let payer = vault_payer(&signature).unwrap();
    let schedule = selected_schedule();
    let acquisition_terms = schedule.encode(PhloGenesisPolicy::LIMITS).unwrap();
    let authority = cost_signature_to_sig(&signature).unwrap();
    let location = SignatureChannel::from_sig(&authority).par.encode_to_vec();
    let permissions = (0..schedule.classes.len())
        .map(|class| {
            PhloResource {
                location: &location,
                class,
                acquisition_terms: &acquisition_terms,
                authority: &authority,
            }
            .wire_key(PhloExecutionLimits {
                resource_entries: 1,
                authority_nodes: limits.funding.authority_nodes,
                key_bytes: limits.funding.wire.field_bytes,
            })
            .unwrap()
        })
        .collect();
    let source = PhloSourcePolicyV1::new(
        &payer.custody_key,
        U256::from_u64(5_000_000),
        U256::from_u64(5_000_000),
        true,
        permissions,
        PhloSourceLimits {
            wire: limits.funding.wire,
            resource_permissions: schedule.classes.len(),
            authority_nodes: limits.funding.authority_nodes,
        },
    )
    .unwrap();
    let funding = PhloFundingIntentV3 {
        base: PhloFundingIntentV1 {
            controls: PhloControlsV1 {
                limit: 2_000_000,
                price_ceiling: U256::from_u64(2),
                required_owner_ceilings: vec![U256::from_u64(2)],
                permitted_schedules: vec![schedule.clone()],
            },
            schedule_commitment: schedule.digest(PhloGenesisPolicy::LIMITS).unwrap(),
            total_exposure: U256::from_u64(5_000_000),
            sources: vec![source],
        },
        grant_uses: Vec::new(),
        conversion: PhloConversionCompositionV3::NoConversion,
    }
    .encode(PhloFundingIntentV3Limits {
        wire: limits.funding.wire,
        base: limits.funding,
        grant_uses: limits.funding.wire.total_bytes / 8,
        grant_id_bytes: limits.funding.wire.field_bytes,
        quote_evidence_bytes: limits.funding.wire.field_bytes,
    })
    .unwrap();
    let body = DeployData {
        parameters: Vec::new(),
        term: "new x in { x!(0) }".to_string(),
        language: "rholang".to_string(),
        time_stamp,
        valid_after_block_number: 0,
        shard_id: "root".to_string(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
    };
    let payload =
        OfferedFundedDeploy::new(body, funding, 2_000_000, U256::from_u64(2), limits).unwrap();
    let signed =
        Cosigned::create_single_envelope(payload, Box::new(Secp256k1), owner_secret).unwrap();
    OfferedFundedDeploy::to_proto(&signed).unwrap()
}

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

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn unfundable_offer_at_queue_head_is_quarantined_and_next_offer_is_included() {
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;

    let genesis = offered_v6_genesis(1).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 1, None, None, None, None)
        .await
        .expect("single-node network starts");
    let unfunded_secret = crypto::rust::private_key::PrivateKey::from_bytes(&[0x5a; 32]);
    let unfunded_public = Secp256k1.to_public(&unfunded_secret);
    assert!(genesis
        .genesis_vaults
        .iter()
        .all(|(_, public)| public.bytes != unfunded_public.bytes));
    let unfundable = signed_offer_at(unfunded_secret, &unfunded_public, 1);
    let fundable = signed_offer_at(
        genesis.genesis_vaults[0].0.clone(),
        &genesis.genesis_vaults[0].1,
        2,
    );
    for offer in [&unfundable, &fundable] {
        BlockAPI::deploy_offered(&nodes[0].engine_cell, offer.clone(), &None, false, "root")
            .await
            .expect("well-formed offer is admitted");
    }
    let unfundable_id =
        models::rust::deploy_id::DeployIdV6::try_from(unfundable.deploy_id.to_vec())
            .expect("offered deploy id has 32 bytes");

    let block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("the proposer skips the unfundable head offer");
    assert_eq!(block.body.deploys.len(), 1);
    assert_eq!(
        block.body.deploys[0].identity_bytes(),
        fundable.deploy_id.as_ref()
    );
    let storage = &nodes[0].deploy_storage;
    assert!(!storage
        .contains_envelope_id(&unfundable_id)
        .expect("pending envelope lookup succeeds"));
    let rejection = storage
        .envelope_rejection(&unfundable_id)
        .expect("the rejected offer has a status entry");
    assert_eq!(rejection.block_number, block.body.state.block_number);
    assert_eq!(
        rejection.pre_state_root.as_deref(),
        Some(block.body.state.pre_state_hash.as_ref())
    );
    assert!(!rejection.reason.is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn active_validator_rejects_a_block_with_a_body_only_deploy() {
    let genesis = offered_v6_genesis(2).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .expect("two-node network starts");
    let offer = signed_offer(
        genesis.genesis_vaults[0].0.clone(),
        &genesis.genesis_vaults[0].1,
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

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the signed price and the receipt amounts
// are U256 token amounts, compared with the U256 two (they were compared with 2); the tampered
// receipt balance is a checked U256 sum (it was `+= 1`); the charge is a checked U256 product and
// sum (it was a u128 product and sum); the observed balance converts to a U256 (it converted to a
// u64); the public receipt shows the price as a decimal string (it was the u64, P-API). The V1
// intent check expects the constructor to refuse the intent (see the note at the check).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offered_direct_rev_api_proposal_validator_replay_and_receipt() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let adopted = AdoptedResourcePolicy::load(
        &nodes[0].runtime_manager,
        &genesis.genesis_block,
        nodes[0].casper.casper_shard_conf(),
    )
    .await
    .unwrap();
    assert!(adopted.offered_funded_v6_active());
    let selected = selected_schedule()
        .encode(PhloGenesisPolicy::LIMITS)
        .unwrap();
    adopted.check_acquisition_terms(&selected).unwrap();
    let offer = signed_offer(
        genesis.genesis_vaults[0].0.clone(),
        &genesis.genesis_vaults[0].1,
    );
    let limits = offered_funded_v6_limits().envelope;
    let checked = OfferedFundedDeploy::from_proto(offer.clone(), limits.payload).unwrap();
    assert_eq!(checked.data.phlo_limit(), 2_000_000);
    assert_eq!(checked.data.phlo_price(), U256::from_u64(2));
    let body_only = Signed::create(
        models::rust::casper::protocol::casper_message::DeployData {
            parameters: Vec::new(),
            term: checked.data.body().term.clone(),
            time_stamp: checked.data.body().time_stamp,
            phlo_price: 2.into(),
            phlo_limit: 2_000_000,
            valid_after_block_number: checked.data.body().valid_after_block_number,
            shard_id: checked.data.body().shard_id.clone(),
            expiration_timestamp: checked.data.body().expiration_timestamp,
        },
        Box::new(Secp256k1),
        genesis.genesis_vaults[0].0.clone(),
    )
    .unwrap();
    assert!(BlockAPI::deploy(
        &nodes[0].engine_cell,
        body_only.clone(),
        &None,
        false,
        "root",
    )
    .await
    .is_err());
    assert!(nodes[0].casper.deploy(body_only).is_err());
    let wallet = authorize_offered_direct_wallet_funding(&checked, DirectWalletFundingLimits {
        members: limits.members,
        funding: limits.payload.funding,
    })
    .unwrap();
    assert_eq!(wallet.payers().len(), 1);
    let service = offered_grpc_service(&nodes[0]);
    let mut changed_price = offer.clone();
    // Changed by the dev merge of 2026-11-18 (DR-138, P-WIRE): the price is
    // dev's 32-byte big-endian TokenAmount on the wire.
    // changed_price.phlo_price = 3;
    changed_price.phlo_price = shared::rust::token_amount::TokenAmount::from(3u64)
        .to_wire()
        .to_vec()
        .into();
    assert!(OfferedFundedDeploy::from_proto(changed_price.clone(), limits.payload).is_err());
    let changed_price_result = service
        .do_deploy(tonic::Request::new(changed_price))
        .await
        .unwrap()
        .into_inner();
    assert!(matches!(
        changed_price_result.message,
        Some(DeployResponseMessage::Error(_))
    ));
    let mut changed_limit = offer.clone();
    changed_limit.phlo_limit = 2_000_001;
    assert!(OfferedFundedDeploy::from_proto(changed_limit.clone(), limits.payload).is_err());
    let changed_limit_result = service
        .do_deploy(tonic::Request::new(changed_limit))
        .await
        .unwrap()
        .into_inner();
    assert!(matches!(
        changed_limit_result.message,
        Some(DeployResponseMessage::Error(_))
    ));
    let deploy_id: block_storage::rust::dag::block_dag_key_value_storage::DeployId =
        offer.deploy_id.to_vec();
    let wire_offer =
        models::casper::DeployDataProto::decode(offer.encode_to_vec().as_slice()).unwrap();
    let accepted = service
        .do_deploy(tonic::Request::new(wire_offer))
        .await
        .unwrap()
        .into_inner();
    assert!(
        matches!(accepted.message, Some(DeployResponseMessage::Result(result)) if result.contains("DeployId is:"))
    );
    let v1_funding =
        PhloFundingIntentV3::decode(checked.data.funding_intent(), PhloFundingIntentV3Limits {
            wire: limits.payload.funding.wire,
            base: limits.payload.funding,
            grant_uses: limits.payload.funding.wire.total_bytes / 8,
            grant_id_bytes: limits.payload.funding.wire.field_bytes,
            quote_evidence_bytes: limits.payload.funding.wire.field_bytes,
        })
        .unwrap()
        .base
        .encode(limits.payload.funding)
        .unwrap();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered path decodes only the V3
    // intent (decision 2, D5). The constructor refuses the V1 intent, and the proto decoder of
    // every API path runs the constructor, so no V1 offer can be signed for the API. It was:
    // let v1_offer = OfferedFundedDeploy::new(
    //     checked.data.body().clone(),
    //     v1_funding,
    //     2_000_000,
    //     2,
    //     limits.payload,
    // )
    // .unwrap();
    // let v1_offer = Cosigned::create_single_envelope(
    //     v1_offer,
    //     Box::new(Secp256k1),
    //     genesis.genesis_vaults[0].0.clone(),
    // )
    // .unwrap();
    // assert!(BlockAPI::deploy_offered(
    //     &nodes[0].engine_cell,
    //     OfferedFundedDeploy::to_proto(&v1_offer).unwrap(),
    //     &None,
    //     false,
    //     "root",
    // )
    // .await
    // .is_err());
    assert!(OfferedFundedDeploy::new(
        checked.data.body().clone(),
        v1_funding,
        2_000_000,
        U256::from_u64(2),
        limits.payload,
    )
    .is_err());
    // Disabled: legacy accounting forbidden under v6 (epic 8946, D3). Offered deploys no
    // longer alternate block turns with legacy deploys, so block 1 carries the offer.
    // nodes[0].allow_empty_blocks = true;
    // let legacy_turn = TestNode::propagate_block_at_index(&mut nodes, 0, &[])
    //     .await
    //     .unwrap();
    // assert_eq!(legacy_turn.body.state.block_number, 1);
    // assert!(legacy_turn.body.deploys.is_empty());
    let block = nodes[0].create_block_unsafe(&[]).await.unwrap();
    // Disabled: see the legacy-turn note above (epic 8946, D3).
    // assert_eq!(block.body.state.block_number, 2);
    assert_eq!(block.body.state.block_number, 1);
    assert_eq!(block.body.deploys.len(), 1);
    assert_eq!(block.body.deploys[0].identity_bytes(), deploy_id.as_slice());
    let protocol = offered_funded_v6_limits();
    let offered = block.body.deploys[0].as_offered().unwrap();
    let evidence = offered.evidence(protocol.evidence).unwrap();
    let receipt_limits = NativeWalletReceiptLimits {
        wire: PhloWireLimits {
            total_bytes: protocol.evidence.field_bytes,
            field_bytes: protocol.evidence.field_bytes,
        },
        payers: protocol.envelope.members.get(),
    };
    let mut altered_receipt =
        NativeWalletReceiptV1::decode(evidence.wallet_settlement, receipt_limits).unwrap();
    altered_receipt.rows[0].post_balance = altered_receipt.rows[0]
        .post_balance
        .checked_add(U256::ONE)
        .expect("a test balance stays below 2^256-1");
    let altered_receipt = altered_receipt.encode(receipt_limits).unwrap();
    let mut altered_evidence = evidence.clone();
    altered_evidence.wallet_settlement = &altered_receipt;
    let mut altered_proto = offered.to_proto(protocol.evidence).unwrap();
    altered_proto.native_cost_evidence =
        Some(altered_evidence.encode(protocol.evidence).unwrap().into());
    let mut altered_block = block.clone();
    altered_block.body.deploys[0] = ProcessedUserDeploy::from_proto(altered_proto).unwrap();
    let altered_block = resign_block(
        &altered_block,
        &nodes[0].validator_id_opt.as_ref().unwrap().private_key,
    );
    assert_ne!(altered_block.block_hash, block.block_hash);
    let original_heads = nodes[2]
        .casper
        .block_dag()
        .await
        .unwrap()
        .latest_message_hashes();
    let altered_status = nodes[2].process_block(altered_block.clone()).await.unwrap();
    assert!(matches!(
        altered_status,
        Either::Left(BlockError::BlockException(error))
            if error.to_string().contains("independent wallet receipt differs from committed cost evidence")
    ));
    assert!(!nodes[2]
        .casper
        .dag_contains(&altered_block.block_hash)
        .expect("the DAG lookup succeeds"));
    assert_eq!(
        nodes[2]
            .casper
            .block_dag()
            .await
            .unwrap()
            .latest_message_hashes(),
        original_heads
    );
    assert!(
        BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &deploy_id)
            .await
            .is_err()
    );
    assert!(matches!(
        nodes[0].process_block(block.clone()).await.unwrap(),
        Either::Right(_)
    ));
    assert!(matches!(
        nodes[1].process_block(block.clone()).await.unwrap(),
        Either::Right(_)
    ));
    let producer_receipt =
        BlockAPI::find_offered_settlement_receipt(&nodes[0].engine_cell, &deploy_id)
            .await
            .unwrap()
            .unwrap();
    let validator_receipt =
        BlockAPI::find_offered_settlement_receipt(&nodes[1].engine_cell, &deploy_id)
            .await
            .unwrap()
            .unwrap();
    assert_eq!(producer_receipt, validator_receipt);
    let public_receipt = offered_web_api(&nodes[1])
        .offered_settlement_receipt(hex::encode(&deploy_id))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(
        public_receipt.rev_spent,
        validator_receipt.rev_spent.to_string()
    );
    assert_eq!(
        public_receipt.rev_ceiling,
        validator_receipt.rev_ceiling.to_string()
    );
    assert_eq!(public_receipt.phlo_limit, validator_receipt.phlo_limit);
    assert_eq!(
        public_receipt.phlo_price,
        validator_receipt.phlo_price.to_string()
    );
    assert_eq!(
        public_receipt.purses[0].post_balance,
        validator_receipt.purses[0].post_balance.to_string()
    );
    let public_json = serde_json::to_value(&public_receipt).unwrap();
    assert_eq!(
        public_json["revSpent"],
        validator_receipt.rev_spent.to_string()
    );
    assert_eq!(public_json["phloLimit"], validator_receipt.phlo_limit);
    assert_eq!(
        public_json["purses"][0]["postBalance"],
        validator_receipt.purses[0].post_balance.to_string()
    );
    assert_eq!(
        producer_receipt.block_hash.as_ref(),
        block.block_hash.as_ref()
    );
    assert_eq!(producer_receipt.phlo_limit, 2_000_000);
    assert_eq!(producer_receipt.phlo_price, U256::from_u64(2));
    assert!(producer_receipt.phlo_used <= producer_receipt.phlo_limit);
    assert_eq!(
        Some(producer_receipt.rev_spent),
        U256::from_u64(2)
            .mul_u64(producer_receipt.phlo_used)
            .and_then(|work| work.checked_add(producer_receipt.fee_rev))
    );
    assert!(producer_receipt.rev_spent <= producer_receipt.rev_ceiling);
    let payer_address = VaultAddress::from_public_key(&genesis.genesis_vaults[0].1).unwrap();
    assert_eq!(producer_receipt.purses.len(), 1);
    assert_eq!(
        producer_receipt.purses[0].address,
        payer_address.to_base58().as_bytes()
    );
    let (observed, _) = nodes[1]
        .runtime_manager
        .play_exploratory_deploy(
            balance_query_source(&payer_address),
            &block.body.state.post_state_hash,
            None,
            nodes[1].adopted_policy(),
            Vec::new(),
        )
        .await
        .unwrap();
    assert_eq!(observed.len(), 1);
    assert_eq!(
        U256::try_from(
            &RhoBigInt::unapply(&observed[0])
                .or_else(|| RhoNumber::unapply(&observed[0]).map(num_bigint::BigInt::from))
                .unwrap(),
        )
        .expect("the observed balance is a token amount"),
        producer_receipt.purses[0].post_balance
    );
}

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
        signed_offer(
            genesis.genesis_vaults[0].0.clone(),
            &genesis.genesis_vaults[0].1,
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
    assert_ne!(
        anchor.body.state.post_state_hash,
        genesis_block.body.state.post_state_hash
    );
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
        &anchor.body.state.post_state_hash,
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
        signed_offer_at(
            genesis.genesis_vaults[0].0.clone(),
            &genesis.genesis_vaults[0].1,
            11,
        ),
        limits,
    )
    .expect("the offer is a canonical envelope");
    assert!(matches!(
        joined.deploy_envelope(offer, adopted),
        Ok(Either::Right(_))
    ));
    let mut foreign_genesis = genesis_block.clone();
    foreign_genesis.body.state.post_state_hash = anchor.body.state.post_state_hash.clone();
    let foreign = AdoptedResourcePolicy::load_at(
        &runtime_manager,
        &foreign_genesis,
        &anchor.body.state.post_state_hash,
        &shard_conf,
    )
    .await
    .expect("a policy with another identity loads");
    assert_ne!(
        foreign.genesis().genesis_root(),
        adopted.genesis().genesis_root()
    );
    let second_offer = DeployEnvelope::from_proto(
        signed_offer_at(
            genesis.genesis_vaults[0].0.clone(),
            &genesis.genesis_vaults[0].1,
            12,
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
async fn propose_offer(
    nodes: &mut [TestNode],
    offer: models::casper::DeployDataProto,
) -> Result<
    (
        models::rust::casper::protocol::casper_message::BlockMessage,
        casper::rust::api::block_api::OfferedSettlementReceipt,
    ),
    String,
> {
    propose_offer_rows(nodes, offer, 1).await
}

/// Added by G3 (DR-135, S7): `propose_offer` for a receipt with `rows` rows.
async fn propose_offer_rows(
    nodes: &mut [TestNode],
    offer: models::casper::DeployDataProto,
    rows: usize,
) -> Result<
    (
        models::rust::casper::protocol::casper_message::BlockMessage,
        casper::rust::api::block_api::OfferedSettlementReceipt,
    ),
    String,
> {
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
    assert!(!block.body.deploys[0].is_failed());
    for node in nodes.iter_mut() {
        assert!(matches!(
            node.process_block(block.clone()).await.unwrap(),
            Either::Right(_)
        ));
    }
    let deploy_id = offer.deploy_id.to_vec();
    let receipts = futures::future::join_all(
        nodes
            .iter()
            .map(|node| BlockAPI::find_offered_settlement_receipt(&node.engine_cell, &deploy_id)),
    )
    .await;
    let receipts = receipts
        .into_iter()
        .map(|receipt| receipt.unwrap().expect("every node holds the receipt"))
        .collect::<Vec<_>>();
    assert!(receipts.windows(2).all(|pair| pair[0] == pair[1]));
    // Changed by G3 (DR-135, S7): the receipt has `rows` rows.
    // assert_eq!(receipts[0].purses.len(), 1);
    assert_eq!(receipts[0].purses.len(), rows, "{:?}", receipts[0].purses);
    Ok((block, receipts[0].clone()))
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn registry_initializer_is_funded_on_a_fresh_genesis() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();
    let signer = genesis.genesis_vaults[0].clone();
    let term = registry_environment_initializer(&signer.1.bytes, 1);
    propose_offer(&mut nodes, owner_direct_offer(&signer, 1, term))
        .await
        .expect("the initializer is funded by its own signer");
}

/// The registry work of signer B after signer A wrote the registry.
async fn after_another_signers_registry_insert(
    second_term: impl Fn(&[u8], i64) -> String,
) -> Result<casper::rust::api::block_api::OfferedSettlementReceipt, String> {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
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
    .map(|(_, receipt)| receipt)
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
        let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
            .await
            .unwrap();
        propose_offer(
            &mut nodes,
            owner_direct_offer(&writer, 1, registry_insert(&writer.1.bytes, 1, [0x30; 32])),
        )
        .await
        .expect("the writer's insert is funded");
        let (_, receipt) = propose_offer(
            &mut nodes,
            owner_direct_offer(looker, 2, REGISTRY_LOOKUP.to_string()),
        )
        .await
        .expect("the lookup is funded");
        spent.push(receipt.rev_spent);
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

/// Added by G3 (DR-135, S7): checks the owner row of the purse at `address`
/// in `receipt`. The row pays resource REV and no fee, and its post balance
/// is the purse balance at `after`. The purse fell by the row from its
/// balance at `before`.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the receipt amounts and the vault
// balance are U256 token amounts: the row is checked with `is_zero` and the U256 zero (it was
// compared with 0), and the purse falls by a checked U256 sum (it was a u128 sum).
async fn assert_owner_row(
    nodes: &[TestNode],
    receipt: &casper::rust::api::block_api::OfferedSettlementReceipt,
    address: &VaultAddress,
    before: &models::rust::block::state_hash::StateHash,
    after: &models::rust::block::state_hash::StateHash,
) {
    let encoded = address.to_base58();
    let row = receipt
        .purses
        .iter()
        .find(|purse| purse.address == encoded.as_bytes())
        .expect("the owner purse has a row");
    assert!(!row.resource_rev.is_zero(), "the owner pays its share");
    assert_eq!(row.fee_rev, U256::ZERO, "an owner row pays no fee");
    let balance_after = vault_balance(nodes, after, address).await;
    assert_eq!(row.post_balance, balance_after);
    assert_eq!(
        balance_after.checked_add(row.resource_rev),
        Some(vault_balance(nodes, before, address).await),
        "the owner purse falls by its row"
    );
}

/// T1 (DR-135, S7): a reader consumes a datum that a writer stored. The
/// writer pays its share of the COMM, so the receipt has the reader's row and
/// the writer's row, and the writer's wallet falls by its row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_reader_consumes_user_written_data_and_the_writer_pays() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .expect("a two-node network starts");
    let writer = genesis.genesis_vaults[2].clone();
    let reader = genesis.genesis_vaults[0].clone();
    let writer_vault = VaultAddress::from_public_key(&writer.1).expect("a key has a vault");
    let (written, _) = propose_offer(
        &mut nodes,
        owner_direct_offer(&writer, 1, "@\"user-written-channel\"!(1)".to_string()),
    )
    .await
    .expect("the writer's datum is funded");
    let (read, receipt) = propose_offer_rows(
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
    assert_owner_row(
        &nodes,
        &receipt,
        &writer_vault,
        &written.body.state.post_state_hash,
        &read.body.state.post_state_hash,
    )
    .await;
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
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_leftover_receive_charges_its_caller() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .expect("a two-node network starts");
    let caller = genesis.genesis_vaults[2].clone();
    let other = genesis.genesis_vaults[0].clone();
    let caller_vault = VaultAddress::from_public_key(&caller.1).expect("a key has a vault");
    let map2 = r#"new rl(`rho:registry:lookup`), eitherCh, ret, f in {
        rl!(`rho:lang:either`, *eitherCh) |
        for(@(_, either) <- eitherCh) {
            @either!("map2", (true, 1), (true, 2),
                for (@x, @y, r <- f) { r!(x + y) | for(_ <- @"either-leftover") { Nil } },
                *ret)
        }
    }"#;
    let (mapped, _) = propose_offer(&mut nodes, owner_direct_offer(&caller, 1, map2.to_string()))
        .await
        .expect("the caller's map2 is funded");
    let (sent, receipt) = propose_offer_rows(
        &mut nodes,
        owner_direct_offer(&other, 2, "@\"either-leftover\"!(1)".to_string()),
        2,
    )
    .await
    .expect("the leftover receive fires for its caller");
    assert_owner_row(
        &nodes,
        &receipt,
        &caller_vault,
        &mapped.body.state.post_state_hash,
        &sent.body.state.post_state_hash,
    )
    .await;
}

/// A term that moves `amount` from the signer's vault at `from` to the vault at
/// `to`, and publishes the transfer result.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the amount is a U256 token amount (it
// was a u64), because the callers derive amounts from U256 balances.
fn vault_transfer(from: &VaultAddress, to: &VaultAddress, amount: U256) -> String {
    format!(
        r#"new rl(`rho:registry:lookup`), systemVaultCh, vaultCh, authKeyCh, resultCh,
          deployerId(`rho:system:deployerId`) in {{
          rl!(`rho:vault:system`, *systemVaultCh) |
          for (@(_, systemVault) <- systemVaultCh) {{
            @systemVault!("find", "{}", *vaultCh) |
            @systemVault!("deployerAuthKey", *deployerId, *authKeyCh) |
            for (@(true, vault) <- vaultCh & key <- authKeyCh) {{
              @vault!("transfer", "{}", {amount}, *key, *resultCh) |
              for (@result <- resultCh) {{ @"vault-transfer-result"!(result) }}
            }}
          }}
        }}"#,
        from.to_base58(),
        to.to_base58(),
    )
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): a vault balance is dev's token amount,
// up to 2^256-1, so the helper returns its U256 (it returned the u64 of the balance; item 22
// converts no balance to a u64).
async fn vault_balance(
    nodes: &[TestNode],
    root: &models::rust::block::state_hash::StateHash,
    address: &VaultAddress,
) -> U256 {
    let (observed, _) = nodes[0]
        .runtime_manager
        .play_exploratory_deploy(
            balance_query_source(address),
            root,
            None,
            nodes[0].adopted_policy(),
            Vec::new(),
        )
        .await
        .unwrap();
    assert_eq!(observed.len(), 1);
    U256::try_from(
        &RhoBigInt::unapply(&observed[0])
            .or_else(|| RhoNumber::unapply(&observed[0]).map(num_bigint::BigInt::from))
            .unwrap(),
    )
    .expect("a vault balance is a token amount")
}

/// DR-101: a deposit into a vault is system residue of the deployment that
/// made it, so the owner of the vault spends it with its own token alone.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances are U256 token amounts, so
// the deposit and the spend are checked U256 sums (they were u64 and u128 sums), and the transfer
// amounts are the U256 of 1_000 and 500 (they were the integers).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_signer_spends_a_deposit_that_another_signer_made() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
        .await
        .unwrap();
    let owner = genesis.genesis_vaults[2].clone();
    let depositor = genesis.genesis_vaults[0].clone();
    let owner_vault = VaultAddress::from_public_key(&owner.1).unwrap();
    let depositor_vault = VaultAddress::from_public_key(&depositor.1).unwrap();
    let initial = vault_balance(
        &nodes,
        &genesis.genesis_block.body.state.post_state_hash,
        &owner_vault,
    )
    .await;
    let (deposit, _) = propose_offer(
        &mut nodes,
        owner_direct_offer(
            &depositor,
            1,
            vault_transfer(&depositor_vault, &owner_vault, U256::from_u64(1_000)),
        ),
    )
    .await
    .expect("the depositor's transfer is funded");
    let deposited = vault_balance(&nodes, &deposit.body.state.post_state_hash, &owner_vault).await;
    assert_eq!(Some(deposited), initial.checked_add(U256::from_u64(1_000)));
    let (spend, receipt) = propose_offer(
        &mut nodes,
        owner_direct_offer(
            &owner,
            2,
            vault_transfer(&owner_vault, &depositor_vault, U256::from_u64(500)),
        ),
    )
    .await
    .expect("the owner spends the deposit with its own token");
    let remaining = vault_balance(&nodes, &spend.body.state.post_state_hash, &owner_vault).await;
    assert_eq!(
        remaining
            .checked_add(U256::from_u64(500))
            .and_then(|sum| sum.checked_add(receipt.rev_spent)),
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
    let mut nodes = TestNode::create_network(genesis.clone(), 2, None, None, None, None)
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
    let (block, _) = propose_offer(
        &mut nodes,
        owner_direct_offer(&reader, 2, version_insert("second")),
    )
    .await
    .expect("the second insert is funded by its own signer");
    let published = nodes[0]
        .runtime_manager
        .get_data(
            block.body.state.post_state_hash.clone(),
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

/// DR-101: one signer writes the versioned registry in a block, and another
/// signer writes a user datum in a sibling block. A third signer inserts a
/// version in the block that merges both branches, with its own token alone.
///
/// Disabled until gap G6 of the Phase D plan lands: on this branch, the
/// proposer of a block with two offered parents fails with "offered-funded
/// recovery requires an envelope buffer", before funding runs. The test
/// fails for that reason with and without DR-101.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
// Re-enabled by DR-116: gap G6 lands offered recovery for a multi-parent merge.
// #[ignore = "needs gap G6 (offered recovery for a multi-parent merge); see DR-101"]
async fn a_third_signer_inserts_a_version_after_a_merge_with_a_writers_branch() {
    // Changed by DR-119 (bug 11004): the two siblings are the first uses of two
    // cohorts, so their creation buckets must differ. The extra vault keys are
    // random per run, and two of them share a bucket in about 1.6% of runs.
    // DEFAULT_SEC2 is the Registry's system key, so the API refuses its offers.
    // The first writer is DEFAULT_SEC. The second writer is a searched key with
    // a genesis vault, and its buckets differ from those of DEFAULT_SEC.
    // let genesis = offered_v6_genesis(4).await;
    let default_buckets = owner_cursor_buckets(&casper::rust::util::construct_deploy::DEFAULT_PUB);
    let searched_writer = searched_signer("dr-119-version-writer", |buckets| {
        buckets
            .iter()
            .all(|bucket| !default_buckets.contains(bucket))
    });
    let genesis = offered_v6_genesis_with_signers(4, std::slice::from_ref(&searched_writer)).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    // let first = genesis.genesis_vaults[2].clone();
    // let second = genesis.genesis_vaults[3].clone();
    // let third = genesis.genesis_vaults[0].clone();
    let first = genesis.genesis_vaults[0].clone();
    let second = searched_writer;
    let third = genesis.genesis_vaults[2].clone();
    let mut siblings = Vec::with_capacity(2);
    for (index, (writer, term)) in [
        (&first, version_insert("first")),
        (&second, "@\"sibling-datum\"!(1)".to_string()),
    ]
    .into_iter()
    .enumerate()
    {
        let offer = owner_direct_offer(writer, index as i64 + 1, term);
        BlockAPI::deploy_offered(&nodes[index].engine_cell, offer, &None, false, "root")
            .await
            .expect("a well-formed offer is admitted");
        let block = nodes[index]
            .create_block_unsafe(&[])
            .await
            .expect("each sibling deploy is funded");
        assert_eq!(block.header.parents_hash_list, vec![genesis
            .genesis_block
            .block_hash
            .clone()]);
        siblings.push(block);
    }
    for node in nodes.iter_mut() {
        for block in &siblings {
            assert!(matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ));
        }
    }
    let (merged, _) = propose_offer(
        &mut nodes,
        owner_direct_offer(&third, 3, version_insert("third")),
    )
    .await
    .expect("the third insert is funded by its own signer");
    assert_eq!(merged.header.parents_hash_list.len(), 2);
    // Added by DR-119 (bug 11004): before DR-119 the global cost-cursor lock made
    // the two siblings conflict, and the merge rejected one of them.
    assert!(
        merged.body.rejected_deploys.is_empty(),
        "both siblings survive the merge"
    );
    let main_parent = &merged.header.parents_hash_list[0];
    for block in &siblings {
        let id = block.body.deploys[0].identity_bytes();
        assert!(
            block.block_hash == *main_parent
                || merged
                    .body
                    .applied_from_scope
                    .iter()
                    .any(|sig| sig.as_ref() == id),
            "the merge keeps each sibling's deploy, in the main parent or from the scope"
        );
    }
    let published = nodes[0]
        .runtime_manager
        .get_data(
            merged.body.state.post_state_hash.clone(),
            &models::rust::utils::new_gstring_par(
                "version-inserted-third".to_owned(),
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

/// A term that completes one COMM and then fails with a classified user
/// error (OperatorExpectedError), so the native run rolls back its user
/// events and publishes the deploy as a charged user failure.
const FAILING_AFTER_A_COMM: &str = "new ack in { ack!(0) | for (_ <- ack) { ack!(1 + \"a\") } }";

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
    let block = match nodes[creator].create_block_unsafe(&[]).await {
        Ok(block) => block,
        Err(error) => {
            let storage = &nodes[creator].deploy_storage;
            panic!(
                "the offer's block is not created ({error:?}); recorded rejection: {:?}",
                storage
                    .envelope_rejection(&id)
                    .map(|rejection| rejection.reason)
            );
        }
    };
    assert_eq!(block.body.deploys.len(), 1);
    assert!(block.body.deploys[0].as_offered().is_some());
    (block, offer.deploy_id.to_vec())
}

/// The user event index of `deploy_id`'s merge chain in `block`, and the index
/// that `events` alone give with the deploy's stored mergeable map.
fn merge_chain_index(
    node: &TestNode,
    block: &models::rust::casper::protocol::casper_message::BlockMessage,
    deploy_id: &[u8],
    events: &[models::rust::casper::protocol::casper_message::Event],
) -> (
    rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex,
    rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex,
) {
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use rspace_plus_plus::rspace::merger::event_log_index::EventLogIndex;
    let runtime_manager = &node.runtime_manager;
    let pre_state = Blake2b256Hash::from_bytes_prost(&block.body.state.pre_state_hash);
    let post_state = Blake2b256Hash::from_bytes_prost(&block.body.state.post_state_hash);
    let mergeable = runtime_manager
        .load_mergeable_channels(
            &block.body.state.post_state_hash,
            block.sender.clone(),
            block.seq_num,
        )
        .expect("the block's mergeable channels are stored");
    let index = casper::rust::merging::block_index::new(
        &block.block_hash,
        block.body.state.block_number,
        &block.body.deploys,
        &block.body.system_deploys,
        &pre_state,
        &post_state,
        &runtime_manager.history_repo,
        &mergeable,
    )
    .expect("the block indexes");
    let chain = index
        .deploy_chains
        .iter()
        .find(|chain| {
            chain
                .deploys_with_cost
                .0
                .iter()
                .any(|deploy| deploy.deploy_id.as_ref() == deploy_id)
        })
        .expect("the deploy has a merge chain");
    let expected = casper::rust::merging::block_index::create_event_log_index(
        events,
        runtime_manager.history_repo.clone(),
        &pre_state,
        mergeable[0].clone(),
    );
    (
        chain.user_event_log_index.as_ref().clone(),
        EventLogIndex::combine(&EventLogIndex::empty(), &expected)
            .expect("an index combines with the empty index"),
    )
}

/// The channels that `events` produce on, directly or inside a COMM.
fn produced_channels(
    events: &[models::rust::casper::protocol::casper_message::Event],
) -> Vec<rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash> {
    use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
    let mut channels = Vec::with_capacity(events.len());
    for event in events {
        match casper::rust::util::event_converter::to_rspace_event(event) {
            Event::IoEvent(IOEvent::Produce(produce)) => channels.push(produce.channel_hash),
            Event::IoEvent(IOEvent::Consume(_)) => {}
            Event::Comm(comm) => channels.extend(comm.produces.into_iter().map(|p| p.channel_hash)),
        }
    }
    channels.sort();
    channels.dedup();
    channels
}

/// DR-115 (bug 10986): block A holds a failed offered deploy, and block B is
/// an empty sibling with more stake. The merge block M takes B as its base
/// and merges A from scope. M's pre-state must keep A's payer debit and fee.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts: the fee vault starts at the U256 zero (it was compared with 0), the charge is
// checked with `is_zero` (it was compared with 0), the payer's debit is a checked U256 sum (it was
// a u128 sum), and the fee compares as a U256 (it was widened to a u128).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_offered_deploy_keeps_its_charge_when_its_block_is_a_merged_branch() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    nodes[1].allow_empty_blocks = true;
    nodes[2].allow_empty_blocks = true;
    let payer = genesis.genesis_vaults[2].clone();
    let payer_vault = VaultAddress::from_public_key(&payer.1).unwrap();
    let fee_vault = VaultAddress::from_public_key(&genesis.validator_key_pairs[0].1).unwrap();
    let genesis_root = genesis.genesis_block.body.state.post_state_hash.clone();
    let initial = vault_balance(&nodes, &genesis_root, &payer_vault).await;
    assert_eq!(
        vault_balance(&nodes, &genesis_root, &fee_vault).await,
        U256::ZERO
    );

    let (failed, id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, FAILING_AFTER_A_COMM.to_string()),
    )
    .await;
    assert!(failed.body.deploys[0].is_failed());
    assert_eq!(failed.sender, genesis.validator_key_pairs[0].1.bytes);
    let sibling = nodes[1]
        .create_block_unsafe(&[])
        .await
        .expect("node 1 creates an empty sibling");
    assert!(sibling.body.deploys.is_empty());
    for node in nodes.iter_mut() {
        for block in [&failed, &sibling] {
            assert!(matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ));
        }
    }

    // The merge index holds exactly the committed suffix: everything after the
    // three user events of the term (one stored and one matched operation),
    // with the wallet map.
    let offered = failed.body.deploys[0]
        .as_offered()
        .expect("block A holds an offered deploy");
    let evidence = offered
        .evidence(offered_funded_v6_limits().evidence)
        .expect("the committed evidence decodes");
    let user_events =
        casper::rust::util::rholang::costacc::offered_evidence::committed_user_event_count(
            &evidence,
        )
        .expect("the committed journal decodes");
    assert_eq!(user_events, 3);
    let suffix =
        casper::rust::util::rholang::costacc::offered_evidence::failed_offered_committed_suffix(
            offered,
        )
        .expect("the committed suffix decodes");
    assert_eq!(suffix, &offered.deploy_log()[user_events..]);
    assert!(!suffix.is_empty());
    // A journal that does not decode fails closed: the index neither skips the
    // deploy nor takes its whole log.
    let corrupted_evidence = models::rust::native_cost_evidence::NativeCostEvidenceV1 {
        operation_journal: &[0xff, 0xff],
        ..evidence.clone()
    };
    let corrupted =
        models::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy::new(
            offered.envelope().clone(),
            *offered.cost(),
            offered.deploy_log().to_vec(),
            true,
            casper::rust::util::rholang::costacc::offered_evidence::encode_committed_native_evidence(
                &corrupted_evidence,
                offered_funded_v6_limits().evidence,
            )
            .expect("the corrupted evidence encodes"),
            offered_funded_v6_limits().evidence,
        )
        .expect("the envelope checks do not decode the journal");
    assert!(
        casper::rust::util::rholang::costacc::offered_evidence::failed_offered_committed_suffix(
            &corrupted
        )
        .is_err()
    );
    let (indexed, expected) = merge_chain_index(&nodes[2], &failed, &id, suffix);
    assert_eq!(
        indexed, expected,
        "the merge index holds exactly the committed suffix"
    );

    let merge = nodes[2]
        .create_block_unsafe(&[])
        .await
        .expect("node 2 creates the merge block");
    assert_eq!(merge.header.parents_hash_list, vec![
        sibling.block_hash.clone(),
        failed.block_hash.clone()
    ]);
    for node in nodes.iter_mut() {
        assert!(matches!(
            node.process_block(merge.clone()).await.unwrap(),
            Either::Right(_)
        ));
    }
    assert!(merge.body.rejected_deploys.is_empty());

    let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &id)
        .await
        .unwrap()
        .expect("the failed deploy carries a settlement receipt");
    assert!(!receipt.rev_spent.is_zero());
    let merged_root = merge.body.state.pre_state_hash.clone();
    let charged = vault_balance(&nodes, &merged_root, &payer_vault).await;
    assert_eq!(
        charged.checked_add(receipt.rev_spent),
        Some(initial),
        "the merged state keeps the payer debit"
    );
    assert_eq!(charged, receipt.purses[0].post_balance);
    let fee = vault_balance(&nodes, &merged_root, &fee_vault).await;
    assert_eq!(fee, receipt.fee_rev, "the merged state keeps the fee");
    assert_eq!(
        fee,
        vault_balance(&nodes, &failed.body.state.post_state_hash, &fee_vault).await
    );
    assert!(merge
        .body
        .applied_from_scope
        .iter()
        .any(|sig| sig.as_ref() == id.as_slice()));

    // M's pre-state agrees with A's post-state on every channel that A's
    // committed suffix produces on: the balances, the fee vault, the payer's
    // settlement cursor and the receipts.
    let channels = produced_channels(suffix);
    assert!(!channels.is_empty());
    let history = &nodes[2].runtime_manager.history_repo;
    let after_failed = history
        .get_history_reader(&Blake2b256Hash::from_bytes_prost(
            &failed.body.state.post_state_hash,
        ))
        .expect("A's post-state is readable");
    let merged = history
        .get_history_reader(&Blake2b256Hash::from_bytes_prost(
            &merge.body.state.pre_state_hash,
        ))
        .expect("M's pre-state is readable");
    for channel in &channels {
        let committed = after_failed
            .get_data(channel)
            .expect("A's post-state data reads");
        let carried = merged.get_data(channel).expect("M's pre-state data reads");
        assert_eq!(committed.len(), carried.len(), "channel {channel:?}");
        assert!(
            committed.iter().all(|datum| carried.contains(datum)),
            "channel {channel:?}"
        );
    }
}

/// DR-115 (bug 10986): the base sibling settles an offered deploy of the same
/// payer. A failed offered deploy of the merged branch is then charged in the
/// merged state or rejected with a record. It is never dropped.
///
/// Changed by DR-119 (bug 11004): before DR-119 the sibling paid for another
/// payer, and the global cost-cursor lock made the two settlements conflict.
/// Now the two settlements of one cohort conflict on its cost cursor.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts, so the balance after the sibling's charge is a checked U256 difference, and
// the comparisons use checked U256 sums (they used u128 arithmetic).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_offered_deploy_in_a_conflicting_merged_branch_is_rejected_not_dropped() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let payer = genesis.genesis_vaults[2].clone();
    let payer_vault = VaultAddress::from_public_key(&payer.1).unwrap();
    let genesis_root = genesis.genesis_block.body.state.post_state_hash.clone();
    let initial = vault_balance(&nodes, &genesis_root, &payer_vault).await;

    let (failed, id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, FAILING_AFTER_A_COMM.to_string()),
    )
    .await;
    assert!(failed.body.deploys[0].is_failed());
    // Changed by DR-119 (bug 11004): the sibling pays for the same cohort.
    // let (sibling, sibling_id) = offered_block(
    //     &mut nodes,
    //     1,
    //     owner_direct_offer(
    //         &genesis.genesis_vaults[0],
    //         2,
    //         "new x in { x!(0) }".to_string(),
    //     ),
    // )
    // .await;
    let (sibling, sibling_id) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&payer, 2, "new x in { x!(0) }".to_string()),
    )
    .await;
    assert!(!sibling.body.deploys[0].is_failed());
    let (sibling_indexed, sibling_expected) = merge_chain_index(
        &nodes[1],
        &sibling,
        &sibling_id,
        sibling.body.deploys[0].deploy_log(),
    );
    assert_eq!(
        sibling_indexed, sibling_expected,
        "a successful offered deploy keeps its whole log in the index"
    );
    for node in nodes.iter_mut() {
        for block in [&failed, &sibling] {
            assert!(matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ));
        }
    }

    let snapshot = nodes[2]
        .casper
        .get_snapshot()
        .await
        .expect("node 2 takes a snapshot");
    assert_eq!(snapshot.parents.len(), 2);
    assert_eq!(snapshot.parents[0].block_hash, sibling.block_hash);
    let latest_messages: std::collections::BTreeMap<_, _> = snapshot
        .justifications
        .iter()
        .map(|justification| {
            (
                justification.validator.clone(),
                justification.latest_block_hash.clone(),
            )
        })
        .collect();
    let runtime_manager = nodes[2].runtime_manager.clone();
    let merged = casper::rust::util::rholang::interpreter_util::compute_parents_post_state(
        &nodes[2].block_store,
        snapshot.parents.clone(),
        &snapshot,
        &runtime_manager,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("the merge over both siblings computes");

    let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &id)
        .await
        .unwrap()
        .expect("the failed deploy carries a settlement receipt");
    let balance = vault_balance(&nodes[2..], &merged.state, &payer_vault).await;
    // Changed by DR-119 (bug 11004): the base sibling's own charge to the payer
    // stays in the merged state.
    // let charged = u128::from(balance) + receipt.rev_spent == u128::from(initial);
    // let untouched = balance == initial;
    let sibling_receipt =
        BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &sibling_id)
            .await
            .unwrap()
            .expect("the sibling carries a settlement receipt");
    let after_sibling = initial
        .checked_sub(sibling_receipt.rev_spent)
        .expect("the sibling's charge fits the payer's balance");
    let charged = balance.checked_add(receipt.rev_spent) == Some(after_sibling);
    let untouched = balance == after_sibling;
    let rejected = merged
        .rejected_user
        .iter()
        .any(|record| record.sig.as_ref() == id.as_slice() && record.carrier == failed.block_hash);
    assert!(
        charged || untouched,
        "the payer is charged once or not at all"
    );
    assert!(
        charged ^ rejected,
        "the failed deploy is charged or rejected with a record \
         (charged = {charged}, rejected = {rejected})"
    );
}

/// DR-115 (bug 10986): two validators include the same failed offer in sibling
/// blocks. Both copies settle on the payer's cursor, so their settlements
/// conflict and the merged state charges the payer exactly once.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts, so the payer's debit is a checked U256 sum (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_offered_deploy_in_two_sibling_blocks_is_charged_once() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    let payer = genesis.genesis_vaults[2].clone();
    let payer_vault = VaultAddress::from_public_key(&payer.1).unwrap();
    let genesis_root = genesis.genesis_block.body.state.post_state_hash.clone();
    let initial = vault_balance(&nodes, &genesis_root, &payer_vault).await;

    let offer = owner_direct_offer(&payer, 1, FAILING_AFTER_A_COMM.to_string());
    let (first, id) = offered_block(&mut nodes, 0, offer.clone()).await;
    let (second, second_id) = offered_block(&mut nodes, 1, offer).await;
    assert_eq!(id, second_id);
    assert!(first.body.deploys[0].is_failed());
    assert!(second.body.deploys[0].is_failed());
    for node in nodes.iter_mut() {
        for block in [&first, &second] {
            assert!(matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ));
        }
    }

    let snapshot = nodes[2]
        .casper
        .get_snapshot()
        .await
        .expect("node 2 takes a snapshot");
    assert_eq!(snapshot.parents.len(), 2);
    let latest_messages: std::collections::BTreeMap<_, _> = snapshot
        .justifications
        .iter()
        .map(|justification| {
            (
                justification.validator.clone(),
                justification.latest_block_hash.clone(),
            )
        })
        .collect();
    let runtime_manager = nodes[2].runtime_manager.clone();
    let merged = casper::rust::util::rholang::interpreter_util::compute_parents_post_state(
        &nodes[2].block_store,
        snapshot.parents.clone(),
        &snapshot,
        &runtime_manager,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("the merge over both copies computes");

    let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &id)
        .await
        .unwrap()
        .expect("the failed deploy carries a settlement receipt");
    let balance = vault_balance(&nodes[2..], &merged.state, &payer_vault).await;
    assert_eq!(
        balance.checked_add(receipt.rev_spent),
        Some(initial),
        "the merged state charges the payer exactly once"
    );
    assert_eq!(
        merged
            .rejected_user
            .iter()
            .filter(|record| record.sig.as_ref() == id.as_slice())
            .count(),
        1,
        "the merge rejects the second copy with one record"
    );
}

/// DR-116 (gap G6): the identities in a node's rejected-envelope buffer.
fn buffered_envelope_ids(node: &TestNode) -> Vec<Vec<u8>> {
    node.rejected_deploy_buffer
        .lock()
        .expect("the buffer lock is not poisoned")
        .read_all_envelopes(offered_funded_v6_limits().envelope)
        .expect("the envelope table decodes")
        .iter()
        .map(|envelope| envelope.identity().as_bytes().to_vec())
        .collect()
}

/// DR-116 (gap G6): two offered siblings of one cohort conflict on its cost
/// cursor, so the merge rejects node 0's offer. Node 0 owns the rejected
/// carrier. It accepts the merge block and buffers the envelope. Before DR-116
/// it marked the honest block invalid.
///
/// Changed by DR-119 (bug 11004): before DR-119 the siblings had two signers,
/// and the global cost-cursor lock made them conflict.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_owner_accepts_a_merge_that_rejects_its_own_offer() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    nodes[2].allow_empty_blocks = true;
    let (first, first_id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(
            &genesis.genesis_vaults[2],
            1,
            "new x in { x!(0) }".to_string(),
        ),
    )
    .await;
    // Changed by DR-119 (bug 11004): the second sibling has the same signer.
    // let (second, _) = offered_block(
    //     &mut nodes,
    //     1,
    //     owner_direct_offer(
    //         &genesis.genesis_vaults[0],
    //         2,
    //         "new y in { y!(0) }".to_string(),
    //     ),
    // )
    // .await;
    let (second, _) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(
            &genesis.genesis_vaults[2],
            2,
            "new y in { y!(0) }".to_string(),
        ),
    )
    .await;
    assert!(!first.body.deploys[0].is_failed());
    for node in nodes.iter_mut() {
        for block in [&first, &second] {
            assert!(matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ));
        }
    }
    let merge = nodes[2]
        .create_block_unsafe(&[])
        .await
        .expect("node 2 creates the merge block");
    assert_eq!(merge.header.parents_hash_list, vec![
        second.block_hash.clone(),
        first.block_hash.clone()
    ]);
    assert!(
        merge.body.rejected_deploys.iter().any(|record| {
            record.sig.as_ref() == first_id.as_slice()
                && record.carrier == first.block_hash
                && !record.duplicate
        }),
        "staging precondition: the merge rejects node 0's offer"
    );
    for node in nodes.iter_mut() {
        assert!(
            matches!(
                node.process_block(merge.clone()).await.unwrap(),
                Either::Right(_)
            ),
            "every node accepts the merge block"
        );
    }
    assert_eq!(buffered_envelope_ids(&nodes[0]), vec![first_id]);
    assert!(buffered_envelope_ids(&nodes[1]).is_empty());
    assert!(buffered_envelope_ids(&nodes[2]).is_empty());
}

/// Stages a merge that rejects a failed offered deploy of node 0: block A holds
/// the failed deploy, and the base sibling B settles another offer of the same
/// payer. Returns the nodes, A, the failed deploy's identity, the merge block and
/// the payer's balance after B's own charge. No node has processed the merge
/// block yet.
///
/// Changed by DR-119 (bug 11004): before DR-119 B paid for another payer, and the
/// global cost-cursor lock made the two settlements conflict. Now the two
/// settlements of one cohort conflict on its cost cursor, so B pays for the same
/// payer, and the helper returns the balance after B's charge instead of the
/// genesis balance.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the helper returns the U256 balance
// after the sibling's charge, a checked U256 difference (it returned the u64 of a u128 difference).
async fn rejected_failed_offer_merge() -> (
    Vec<TestNode>,
    models::rust::casper::protocol::casper_message::BlockMessage,
    Vec<u8>,
    models::rust::casper::protocol::casper_message::BlockMessage,
    U256,
) {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    nodes[2].allow_empty_blocks = true;
    let payer = genesis.genesis_vaults[2].clone();
    let payer_vault = VaultAddress::from_public_key(&payer.1).unwrap();
    let initial = vault_balance(
        &nodes,
        &genesis.genesis_block.body.state.post_state_hash,
        &payer_vault,
    )
    .await;
    let (failed, id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, FAILING_AFTER_A_COMM.to_string()),
    )
    .await;
    assert!(failed.body.deploys[0].is_failed());
    // Changed by DR-119 (bug 11004): the base sibling pays for the same payer.
    // let (sibling, _) = offered_block(
    //     &mut nodes,
    //     1,
    //     owner_direct_offer(
    //         &genesis.genesis_vaults[0],
    //         2,
    //         "new x in { x!(0) }".to_string(),
    //     ),
    // )
    // .await;
    let (sibling, sibling_id) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&payer, 2, "new x in { x!(0) }".to_string()),
    )
    .await;
    for node in nodes.iter_mut() {
        for block in [&failed, &sibling] {
            assert!(matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ));
        }
    }
    let merge = nodes[2]
        .create_block_unsafe(&[])
        .await
        .expect("node 2 creates the merge block");
    assert!(
        merge.body.rejected_deploys.iter().any(|record| {
            record.sig.as_ref() == id.as_slice()
                && record.carrier == failed.block_hash
                && !record.duplicate
        }),
        "staging precondition: the merge rejects the failed offered deploy"
    );
    // Added by DR-119 (bug 11004): the payer's balance after B's own charge.
    let sibling_receipt =
        BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &sibling_id)
            .await
            .expect("the receipt query succeeds")
            .expect("the sibling carries a settlement receipt");
    let after_sibling = initial
        .checked_sub(sibling_receipt.rev_spent)
        .expect("the sibling's charge fits the payer's balance");
    // Changed by DR-119 (bug 11004): the balance after B's charge replaces the
    // genesis balance.
    // (nodes, failed, id, merge, initial)
    (nodes, failed, id, merge, after_sibling)
}

/// DR-116 (gap G6): a failed offered deploy that a merge rejects is final, as a
/// failed deploy is in Casper. Its owner accepts the merge and buffers nothing,
/// and the merged state does not charge the payer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejected_failed_offered_deploy_is_not_recovered() {
    // Changed by DR-119 (bug 11004): the helper returns the payer's balance after
    // the base sibling's own charge.
    // let (mut nodes, _failed, id, merge, initial) = rejected_failed_offer_merge().await;
    let (mut nodes, _failed, id, merge, after_sibling) = rejected_failed_offer_merge().await;
    for node in nodes.iter_mut() {
        assert!(
            matches!(
                node.process_block(merge.clone()).await.unwrap(),
                Either::Right(_)
            ),
            "every node accepts the merge block"
        );
    }
    for node in &nodes {
        assert!(buffered_envelope_ids(node).is_empty());
    }
    let payer =
        VaultAddress::from_public_key(&offered_v6_genesis(3).await.genesis_vaults[2].1).unwrap();
    assert_eq!(
        vault_balance(&nodes, &merge.body.state.pre_state_hash, &payer).await,
        // Changed by DR-119 (bug 11004): see the helper.
        // initial,
        after_sibling,
        "the merged state does not charge the rejected failed deploy"
    );
    assert!(!merge
        .body
        .applied_from_scope
        .iter()
        .any(|sig| sig.as_ref() == id.as_slice()));
}

/// DR-116 (gap G6): the rejection of a failed offered copy ends the recovery
/// custody of its identity, so an entry that the owner already buffered for the
/// same identity is removed.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rejected_failed_offered_copy_removes_the_buffered_entry() {
    let (mut nodes, failed, id, merge, _initial) = rejected_failed_offer_merge().await;
    let envelope = failed.body.deploys[0]
        .as_offered()
        .expect("block A holds an offered deploy")
        .envelope()
        .clone();
    nodes[0]
        .rejected_deploy_buffer
        .lock()
        .expect("the buffer lock is not poisoned")
        .add_envelopes(std::slice::from_ref(&envelope))
        .expect("the envelope is buffered");
    assert_eq!(buffered_envelope_ids(&nodes[0]), vec![id]);
    assert!(matches!(
        nodes[0].process_block(merge.clone()).await.unwrap(),
        Either::Right(_)
    ));
    assert!(buffered_envelope_ids(&nodes[0]).is_empty());
}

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
    let payer_vault = VaultAddress::from_public_key(&payer.1).unwrap();
    let genesis_root = genesis.genesis_block.body.state.post_state_hash.clone();
    let initial = vault_balance(&nodes, &genesis_root, &payer_vault).await;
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
    assert!(
        block.body.deploys[0].is_failed(),
        "the exhausted deploy is published as failed"
    );
    for node in nodes.iter_mut() {
        assert!(
            matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ),
            "every validator accepts the block"
        );
    }
    let receipts = futures::future::join_all(
        nodes
            .iter()
            .map(|node| BlockAPI::find_offered_settlement_receipt(&node.engine_cell, &id)),
    )
    .await
    .into_iter()
    .map(|receipt| receipt.unwrap().expect("every node holds the receipt"))
    .collect::<Vec<_>>();
    assert!(receipts.windows(2).all(|pair| pair[0] == pair[1]));
    let receipt = &receipts[0];
    assert_eq!(receipt.phlo_limit, limit);
    assert!(receipt.phlo_used > 0 && receipt.phlo_used <= receipt.phlo_limit);
    assert_eq!(receipt.retained_phlo, 0);
    assert!(!receipt.rev_spent.is_zero() && receipt.rev_spent <= receipt.rev_ceiling);
    let balance = vault_balance(&nodes, &block.body.state.post_state_hash, &payer_vault).await;
    assert_eq!(
        balance.checked_add(receipt.rev_spent),
        Some(initial),
        "the payer pays the granted work and the fee"
    );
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
    let payer_vault = VaultAddress::from_public_key(&payer.1).expect("a payer vault address");
    let cases = [
        format!("@\"{WRITTEN}\"!(1) | {{}}.xxx()"),
        format!("new ack in {{ @\"{WRITTEN}\"!(1) | ack!(0) | for (_ <- ack) {{ {{}}.xxx() }} }}"),
    ];
    let mut root = genesis.genesis_block.body.state.post_state_hash.clone();
    for (index, term) in cases.into_iter().enumerate() {
        let initial = vault_balance(&nodes, &root, &payer_vault).await;
        let offer = owner_direct_offer(
            &payer,
            i64::try_from(index + 1).expect("a small timestamp"),
            term,
        );
        let (block, id) = offered_block(&mut nodes, 0, offer).await;
        assert!(
            block.body.deploys[0].is_failed(),
            "case {index}: the deploy is published as failed"
        );
        let receipt = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
        assert!(
            !receipt.rev_spent.is_zero(),
            "case {index}: the failure is charged"
        );
        assert_eq!(
            Some(receipt.rev_spent),
            receipt
                .phlo_price
                .mul_u64(receipt.fresh_phlo)
                .and_then(|work| work.checked_add(receipt.fee_rev)),
            "case {index}: the charge is the billable work and the fee"
        );
        root = block.body.state.post_state_hash.clone();
        let balance = vault_balance(&nodes, &root, &payer_vault).await;
        assert_eq!(
            balance.checked_add(receipt.rev_spent),
            Some(initial),
            "case {index}: the payer pays rev_spent"
        );
        let (written, _) = nodes[0]
            .runtime_manager
            .play_exploratory_deploy(
                format!("new return in {{ for (@value <<- @\"{WRITTEN}\") {{ return!(value) }} }}"),
                &root,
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
    match nodes[0].create_block_unsafe(&[]).await {
        Ok(block) => Ok((block, offer.deploy_id.to_vec())),
        Err(error) => {
            let storage = &nodes[0].deploy_storage;
            Err(format!(
                "{error:?}; recorded rejection: {:?}",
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
async fn assert_charged_user_failures(written: &str, cases: &[String]) {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("a three-node network starts");
    let payer = genesis.genesis_vaults[2].clone();
    let payer_vault = VaultAddress::from_public_key(&payer.1).expect("a payer vault address");
    let mut root = genesis.genesis_block.body.state.post_state_hash.clone();
    let mut quarantined = Vec::with_capacity(cases.len());
    for (index, term) in cases.iter().enumerate() {
        let initial = vault_balance(&nodes, &root, &payer_vault).await;
        let offer = owner_direct_offer(
            &payer,
            i64::try_from(index + 1).expect("a small timestamp"),
            term.clone(),
        );
        let (block, id) = match offered_block_or_rejection(&mut nodes, offer).await {
            Ok(published) => published,
            Err(reason) => {
                quarantined.push(format!("case {index} `{term}`: {reason}"));
                continue;
            }
        };
        assert!(
            block.body.deploys[0].is_failed(),
            "case {index}: the deploy is published as failed"
        );
        let receipt = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
        assert!(
            !receipt.rev_spent.is_zero(),
            "case {index}: the failure is charged"
        );
        assert_eq!(
            Some(receipt.rev_spent),
            receipt
                .phlo_price
                .mul_u64(receipt.fresh_phlo)
                .and_then(|work| work.checked_add(receipt.fee_rev)),
            "case {index}: the charge is the billable work and the fee"
        );
        root = block.body.state.post_state_hash.clone();
        let balance = vault_balance(&nodes, &root, &payer_vault).await;
        assert_eq!(
            balance.checked_add(receipt.rev_spent),
            Some(initial),
            "case {index}: the payer pays rev_spent"
        );
        let (read, _) = nodes[0]
            .runtime_manager
            .play_exploratory_deploy(
                format!("new return in {{ for (@value <<- @\"{written}\") {{ return!(value) }} }}"),
                &root,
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
    assert_charged_user_failures(WRITTEN, &[format!(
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
/// call the grant issuer with an Int after a COMM.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_illegal_system_process_call_is_published_as_a_charged_user_failure() {
    const WRITTEN: &str = "system-process-written";
    assert_charged_user_failures(WRITTEN, &[
        format!(
            "new lookup(`rho:internal:registry_lookup`), ret in {{ \
             @\"{WRITTEN}\"!(1) | lookup!(\"no-such-urn\", *ret) }}"
        ),
        format!(
            "new issue(`rho:cost:grant:issue:v1`), ack in {{ \
             @\"{WRITTEN}\"!(1) | ack!(0) | for (_ <- ack) {{ issue!(1) }} }}"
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

/// DR-114: every node accepts `block`, and every node holds the same
/// settlement receipt for `id`. Returns that receipt.
async fn accepted_everywhere_with_one_receipt(
    nodes: &mut [TestNode],
    block: &models::rust::casper::protocol::casper_message::BlockMessage,
    id: &[u8],
) -> casper::rust::api::block_api::OfferedSettlementReceipt {
    for node in nodes.iter_mut() {
        assert!(
            matches!(
                node.process_block(block.clone()).await.unwrap(),
                Either::Right(_)
            ),
            "every validator accepts the block"
        );
    }
    let id = id.to_vec();
    let receipts = futures::future::join_all(
        nodes
            .iter()
            .map(|node| BlockAPI::find_offered_settlement_receipt(&node.engine_cell, &id)),
    )
    .await
    .into_iter()
    .map(|receipt| receipt.unwrap().expect("every node holds the receipt"))
    .collect::<Vec<_>>();
    assert!(receipts.windows(2).all(|pair| pair[0] == pair[1]));
    receipts
        .into_iter()
        .next()
        .expect("a node holds the receipt")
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
    *nodes[0]
        .runtime_manager
        .external_services
        .openai
        .lock()
        .await = OpenAIService::Mock(OpenAIMockConfig::single_completion("recorded answer"));
    let payer = genesis.genesis_vaults[2].clone();
    let (block, id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, ASK.to_string()),
    )
    .await;
    let deploy = block.body.deploys[0]
        .as_offered()
        .expect("the block holds an offered deploy");
    assert!(!deploy.is_failed(), "the call succeeds");
    let records = deploy
        .deploy_log()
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
    let [record] = records.as_slice() else {
        panic!("the block records one reply, found {}", records.len());
    };
    let reply = record
        .iter()
        .map(|bytes| models::rhoapi::Par::decode(bytes.as_ref()).expect("a record holds pars"))
        .collect::<Vec<_>>();
    assert_eq!(reply, vec![RhoString::create_par(
        "recorded answer".to_owned()
    )]);
    let receipt = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
    assert!(receipt.phlo_used > 0 && receipt.phlo_used <= receipt.phlo_limit);
    assert!(!receipt.rev_spent.is_zero() && receipt.rev_spent <= receipt.rev_ceiling);
    let answer = models::rust::utils::new_gstring_par("answer".to_string(), Vec::new(), false);
    for node in nodes.iter().skip(1) {
        assert_eq!(
            node.runtime_manager
                .get_data(block.body.state.post_state_hash.clone(), &answer)
                .await
                .unwrap(),
            vec![RhoString::create_par("recorded answer".to_owned())],
            "the post-state of each validator holds the recorded reply"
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
    for seed in 1..=16 {
        let (block, id) = offered_block(
            &mut nodes,
            0,
            owner_direct_offer(&payer, seed, RACE.to_string()),
        )
        .await;
        let deploy = block.body.deploys[0]
            .as_offered()
            .expect("the block holds an offered deploy");
        assert!(!deploy.is_failed(), "seed {seed}: the deploy succeeds");
        let receipt = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
        assert!(
            receipt.phlo_used > 0,
            "seed {seed}: the deploy charges phlo"
        );
        let mut outputs = Vec::with_capacity(nodes.len());
        for node in &nodes {
            outputs.push(
                node.runtime_manager
                    .get_data(block.body.state.post_state_hash.clone(), &out)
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
    let payer_vault = VaultAddress::from_public_key(&payer.1).unwrap();
    let genesis_root = genesis.genesis_block.body.state.post_state_hash.clone();
    let initial = vault_balance(&nodes, &genesis_root, &payer_vault).await;
    let (block, id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, MALFORMED.to_string()),
    )
    .await;
    assert!(
        block.body.deploys[0].is_failed(),
        "the malformed call is published as failed"
    );
    let receipt = accepted_everywhere_with_one_receipt(&mut nodes, &block, &id).await;
    assert!(receipt.phlo_used > 0 && receipt.phlo_used <= receipt.phlo_limit);
    assert_eq!(receipt.retained_phlo, 0);
    assert!(!receipt.rev_spent.is_zero() && receipt.rev_spent <= receipt.rev_ceiling);
    let balance = vault_balance(&nodes, &block.body.state.post_state_hash, &payer_vault).await;
    assert_eq!(
        balance.checked_add(receipt.rev_spent),
        Some(initial),
        "the payer pays the granted work and the fee"
    );
    let rolled_back =
        models::rust::utils::new_gstring_par("rolled back".to_string(), Vec::new(), false);
    for node in nodes.iter() {
        assert!(
            node.runtime_manager
                .get_data(block.body.state.post_state_hash.clone(), &rolled_back)
                .await
                .unwrap()
                .is_empty(),
            "the failed deploy leaves no datum"
        );
    }
}

/// DR-120 (gap G9): a merge of two contender siblings above a neutral base.
/// Node 2 creates an empty sibling before it sees the contenders, every node
/// receives the three blocks, and node 2 merges them with the empty sibling
/// as the main parent. Both contenders are then in the merge scope, so the
/// v6 rule, not the base, decides between them.
async fn neutral_base_merge(
    nodes: &mut [TestNode],
    contenders: [&models::rust::casper::protocol::casper_message::BlockMessage; 2],
) -> models::rust::casper::protocol::casper_message::BlockMessage {
    let neutral = nodes[2]
        .create_block_unsafe(&[])
        .await
        .expect("node 2 creates an empty sibling");
    assert!(neutral.body.deploys.is_empty());
    for block in [contenders[0], contenders[1], &neutral] {
        for node in nodes.iter_mut() {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    let merge = crate::batch2::staging::mint_on_parents(
        &mut nodes[2],
        vec![
            neutral.clone(),
            contenders[0].clone(),
            contenders[1].clone(),
        ],
        "neutral-base merge",
    )
    .await;
    assert_eq!(
        merge.header.parents_hash_list.first(),
        Some(&neutral.block_hash)
    );
    for node in nodes.iter_mut().take(2) {
        assert!(
            matches!(
                node.process_block(merge.clone())
                    .await
                    .expect("the node processes the merge block"),
                Either::Right(_)
            ),
            "every node accepts the merge block"
        );
    }
    merge
}

/// The rejection records of `merge` for the deploy ids in `ids`.
fn records_for<'a>(
    merge: &'a models::rust::casper::protocol::casper_message::BlockMessage,
    ids: &[&[u8]],
) -> Vec<&'a models::rust::casper::protocol::casper_message::RejectedDeploy> {
    merge
        .body
        .rejected_deploys
        .iter()
        .filter(|record| ids.contains(&record.sig.as_ref()))
        .collect()
}

/// DR-120 (gap G9): two signers' version inserts conflict on the one store
/// datum of the versioned registry. Above a neutral base both are in the
/// merge scope, so the order K decides. The candidates tie on the pinned
/// flag, the prior losses and the height, so dev's branch order decides, and
/// it puts the chain that costs more first (deploy_chain_index.rs:179-190).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_signers_on_one_registry_key_keep_one_by_k() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let padding: Vec<String> = (0..8).map(|i| format!("@\"g9-pad\"!({i})")).collect();
    let costly = format!("{} | {}", version_insert("costly"), padding.join(" | "));
    let (cheap_block, cheap_id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&genesis.genesis_vaults[2], 1, version_insert("cheap")),
    )
    .await;
    let (costly_block, costly_id) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&genesis.genesis_vaults[0], 2, costly),
    )
    .await;
    let cheap_cost = cheap_block.body.deploys[0].cost().cost;
    let costly_cost = costly_block.body.deploys[0].cost().cost;
    assert!(
        costly_cost > cheap_cost,
        "staging precondition: the padded insert costs more ({costly_cost} > {cheap_cost})"
    );
    let merge = neutral_base_merge(&mut nodes, [&cheap_block, &costly_block]).await;
    let records = records_for(&merge, &[cheap_id.as_slice(), costly_id.as_slice()]);
    assert_eq!(records.len(), 1, "the merge keeps one contender");
    assert_eq!(
        records[0].sig.as_ref(),
        cheap_id.as_slice(),
        "K keeps the chain that costs more"
    );
    assert_eq!(records[0].carrier, cheap_block.block_hash);
    assert!(!records[0].duplicate);
}

/// Added by the dev merge of 2026-11-18 (DR-138, M-SIB): the merge chains of
/// `block`, as `node` indexes them.
fn block_merge_chains(
    node: &TestNode,
    block: &models::rust::casper::protocol::casper_message::BlockMessage,
) -> Vec<casper::rust::merging::deploy_chain_index::DeployChainIndex> {
    use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    let runtime_manager = &node.runtime_manager;
    let mergeable = runtime_manager
        .load_mergeable_channels(
            &block.body.state.post_state_hash,
            block.sender.clone(),
            block.seq_num,
        )
        .expect("the block's mergeable channels are stored");
    casper::rust::merging::block_index::new(
        &block.block_hash,
        block.body.state.block_number,
        &block.body.deploys,
        &block.body.system_deploys,
        &Blake2b256Hash::from_bytes_prost(&block.body.state.pre_state_hash),
        &Blake2b256Hash::from_bytes_prost(&block.body.state.post_state_hash),
        &runtime_manager.history_repo,
        &mergeable,
    )
    .expect("the block indexes")
    .deploy_chains
}

/// Added by the dev merge of 2026-11-18 (DR-138, M-SIB): the guard against an
/// amplified sibling rule (arbiter Q2). Block A holds two offers of different
/// signers: an independent send and a version insert. Block B, a sibling,
/// holds a costlier version insert of a third signer, which conflicts with
/// A's insert on the one store datum of the versioned registry. Above a
/// neutral base the order K keeps B's insert and rejects A's. Dev's sibling
/// rule then keeps A's send, because the send carries no channel of the
/// rejected insert that it does not fold: the purses and the fee vault are
/// folded, and the three signers' cursor scopes fall in six distinct creation
/// buckets.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_independent_offer_survives_the_rejection_of_its_block_mate() {
    let first = searched_signer("dr-138-guard-first", |buckets| buckets[0] != buckets[1]);
    let first_buckets = owner_cursor_buckets(&first.1);
    let second = searched_signer("dr-138-guard-second", |buckets| {
        buckets[0] != buckets[1] && buckets.iter().all(|bucket| !first_buckets.contains(bucket))
    });
    let second_buckets = owner_cursor_buckets(&second.1);
    let third = searched_signer("dr-138-guard-third", |buckets| {
        buckets[0] != buckets[1]
            && buckets
                .iter()
                .all(|bucket| !first_buckets.contains(bucket) && !second_buckets.contains(bucket))
    });
    let buckets: std::collections::BTreeSet<u8> = first_buckets
        .into_iter()
        .chain(second_buckets)
        .chain(owner_cursor_buckets(&third.1))
        .collect();
    assert_eq!(
        buckets.len(),
        6,
        "staging precondition: six distinct buckets"
    );
    let genesis =
        offered_v6_genesis_with_signers(3, &[first.clone(), second.clone(), third.clone()]).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let independent = owner_direct_offer(&first, 1, "@\"dr-138-guard\"!(1)".to_string());
    let loser = owner_direct_offer(&second, 2, version_insert("dr-138-loser"));
    for offer in [&independent, &loser] {
        BlockAPI::deploy_offered(&nodes[0].engine_cell, offer.clone(), &None, false, "root")
            .await
            .expect("a well-formed offer is admitted");
    }
    let block_a = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("node 0 proposes both offers");
    assert_eq!(
        block_a.body.deploys.len(),
        2,
        "staging precondition: one block holds both offers"
    );
    let padding: Vec<String> = (0..8).map(|i| format!("@\"dr-138-pad\"!({i})")).collect();
    let (block_b, winner_id) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(
            &third,
            3,
            format!(
                "{} | {}",
                version_insert("dr-138-winner"),
                padding.join(" | ")
            ),
        ),
    )
    .await;
    let cost_of = |block: &models::rust::casper::protocol::casper_message::BlockMessage,
                   id: &[u8]| {
        block
            .body
            .deploys
            .iter()
            .find(|deploy| deploy.identity_bytes() == id)
            .expect("the block holds the offer")
            .cost()
            .cost
    };
    assert!(
        cost_of(&block_b, &winner_id) > cost_of(&block_a, &loser.deploy_id),
        "staging precondition: B's insert costs more, so K puts it first"
    );
    let merge = neutral_base_merge(&mut nodes, [&block_a, &block_b]).await;
    let chains = block_merge_chains(&nodes[2], &block_a);
    let chain_of = |id: &[u8]| {
        chains
            .iter()
            .position(|chain| {
                chain
                    .deploys_with_cost
                    .0
                    .iter()
                    .any(|deploy| deploy.deploy_id.as_ref() == id)
            })
            .expect("the offer has a merge chain")
    };
    assert_ne!(
        chain_of(&independent.deploy_id),
        chain_of(&loser.deploy_id),
        "staging precondition: the two offers of block A form separate merge chains"
    );
    let records = records_for(&merge, &[
        independent.deploy_id.as_ref(),
        loser.deploy_id.as_ref(),
        winner_id.as_slice(),
    ]);
    assert_eq!(
        records
            .iter()
            .map(|record| record.sig.to_vec())
            .collect::<Vec<_>>(),
        vec![loser.deploy_id.to_vec()],
        "the merge rejects A's insert and keeps A's independent send"
    );
}

/// DR-120 (gap G9), same-signer siblings: two offers of one signer conflict
/// on the signer's cursor cells. Above a neutral base the order K keeps one
/// and defers the other. The owner of the rejected carrier buffers the
/// offer; it re-proposes it once the rejection settles in the floor
/// (`retry_gate_spec::settled_rejection_opens_the_gate_and_the_owner_retries`).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn same_signer_siblings_keep_one_and_the_owner_buffers_the_other() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let signer = genesis.genesis_vaults[2].clone();
    let (first, first_id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&signer, 1, "new x in { x!(0) }".to_string()),
    )
    .await;
    let (second, second_id) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&signer, 2, "new y in { y!(1) }".to_string()),
    )
    .await;
    let merge = neutral_base_merge(&mut nodes, [&first, &second]).await;
    let records = records_for(&merge, &[first_id.as_slice(), second_id.as_slice()]);
    assert_eq!(records.len(), 1, "the merge keeps one sibling");
    let (owner, loser_id) = match records[0].sig.as_ref() == first_id.as_slice() {
        true => (0usize, first_id.clone()),
        false => (1usize, second_id.clone()),
    };
    assert_eq!(
        records[0].carrier,
        [&first, &second][owner].block_hash,
        "the record names the deferred sibling's carrier"
    );
    for (index, node) in nodes.iter().enumerate() {
        match index == owner {
            true => assert_eq!(buffered_envelope_ids(node), vec![loser_id.clone()]),
            false => assert!(buffered_envelope_ids(node).is_empty()),
        }
    }
}

/// DR-120 (gap G9): the v6 merge result does not depend on the order of the
/// secondary parents (DR-15 item 4). Two nodes merge one neutral base with
/// the same two contenders in opposite secondary orders. Each node uses its
/// own parents-post-state cache, and both compute one state and one
/// rejection set.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn permuted_secondary_parents_give_the_same_v6_root() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let (left, _) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&genesis.genesis_vaults[2], 1, version_insert("left")),
    )
    .await;
    let (right, _) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&genesis.genesis_vaults[0], 2, version_insert("right")),
    )
    .await;
    let neutral = nodes[2]
        .create_block_unsafe(&[])
        .await
        .expect("node 2 creates an empty sibling");
    for block in [&left, &right, &neutral] {
        for node in nodes.iter_mut() {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    let mut results = Vec::with_capacity(2);
    for (index, parents) in [vec![neutral.clone(), left.clone(), right.clone()], vec![
        neutral.clone(),
        right.clone(),
        left.clone(),
    ]]
    .into_iter()
    .enumerate()
    {
        let snapshot = nodes[index]
            .casper
            .get_snapshot()
            .await
            .expect("the node takes a snapshot");
        let latest_messages: std::collections::BTreeMap<_, _> = snapshot
            .justifications
            .iter()
            .map(|justification| {
                (
                    justification.validator.clone(),
                    justification.latest_block_hash.clone(),
                )
            })
            .collect();
        let runtime_manager = nodes[index].runtime_manager.clone();
        let merged = casper::rust::util::rholang::interpreter_util::compute_parents_post_state(
            &nodes[index].block_store,
            parents,
            &snapshot,
            &runtime_manager,
            &latest_messages,
            None,
            None,
            None,
            // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
            None,
        )
        .await
        .expect("the merge computes");
        let mut rejected: Vec<Vec<u8>> = merged
            .rejected_user
            .iter()
            .map(|record| record.sig.to_vec())
            .collect();
        rejected.sort();
        results.push((merged.state.clone(), rejected));
    }
    assert_eq!(
        results[0], results[1],
        "both secondary orders give one state and one rejection set"
    );
    assert_eq!(results[0].1.len(), 1, "the contenders conflict");
}

/// DR-120 (gap G9): `node` merges `parents` with its own snapshot and the
/// latest messages of that snapshot.
async fn merge_on(
    node: &TestNode,
    parents: Vec<models::rust::casper::protocol::casper_message::BlockMessage>,
) -> casper::rust::util::rholang::runtime_manager::MergedPreState {
    let snapshot = node
        .casper
        .get_snapshot()
        .await
        .expect("the node takes a snapshot");
    let latest_messages: std::collections::BTreeMap<_, _> = snapshot
        .justifications
        .iter()
        .map(|justification| {
            (
                justification.validator.clone(),
                justification.latest_block_hash.clone(),
            )
        })
        .collect();
    let runtime_manager = node.runtime_manager.clone();
    casper::rust::util::rholang::interpreter_util::compute_parents_post_state(
        &node.block_store,
        parents,
        &snapshot,
        &runtime_manager,
        &latest_messages,
        None,
        None,
        None,
        // Added by DR-134 (DR-66): no adopted policy, the behavior before this parameter.
        None,
    )
    .await
    .expect("the merge computes")
}

/// DR-120 (gap G9), C2: one offer in two sibling blocks above a neutral base.
/// Both copies are in the merge scope. The fast path declines on the
/// repeated deploy id (F5). The two copies are equal chains, so dev's chain
/// set keeps one of them (deploy_chain_index.rs:163-171), and the merge
/// applies the offer once. The merged state charges the payer exactly once,
/// and no record defers the offer.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts, so the payer's debit is a checked U256 sum (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn duplicate_offer_in_two_siblings_is_charged_once() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let payer = genesis.genesis_vaults[2].clone();
    let payer_vault =
        VaultAddress::from_public_key(&payer.1).expect("the payer key forms a vault address");
    let genesis_root = genesis.genesis_block.body.state.post_state_hash.clone();
    let initial = vault_balance(&nodes, &genesis_root, &payer_vault).await;
    let offer = owner_direct_offer(&payer, 1, "new x in { x!(0) }".to_string());
    let (first, id) = offered_block(&mut nodes, 0, offer.clone()).await;
    let (second, second_id) = offered_block(&mut nodes, 1, offer).await;
    assert_eq!(id, second_id);
    let neutral = nodes[2]
        .create_block_unsafe(&[])
        .await
        .expect("node 2 creates an empty sibling");
    for block in [&first, &second, &neutral] {
        for node in nodes.iter_mut() {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    let merged = merge_on(&nodes[2], vec![neutral, first, second]).await;
    assert!(
        merged
            .applied_from_scope
            .contains(&prost::bytes::Bytes::from(id.clone())),
        "the merge applies the offer from its scope"
    );
    assert!(
        merged
            .rejected_user
            .iter()
            .all(|record| record.sig.as_ref() != id.as_slice() || record.duplicate),
        "no record defers the offer"
    );
    let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &id)
        .await
        .expect("the receipt query succeeds")
        .expect("the offer carries a settlement receipt");
    let balance = vault_balance(&nodes[2..], &merged.state, &payer_vault).await;
    assert_eq!(
        balance.checked_add(receipt.rev_spent),
        Some(initial),
        "the merged state charges the payer exactly once"
    );
}

/// DR-120 (gap G9), law L7: one offer in two sibling blocks, and the merge's
/// main parent is one of them. The other copy is a scope copy of an offer
/// that the base settled. Its settlement consumes a fee-cursor datum that the
/// base no longer holds, so the fast path declines
/// (`CursorLinearity.scope_copy_of_base_deploy_fails_fast_path`). The fast
/// path would apply every scope chain. The slow path drops the copy, so the
/// merge does not apply the offer from its scope, and the merged state
/// charges the payer exactly once.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts, so the payer's debit is a checked U256 sum (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn scope_copy_of_a_base_offer_takes_the_slow_path() {
    let genesis = offered_v6_genesis(3).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    let payer = genesis.genesis_vaults[2].clone();
    let payer_vault =
        VaultAddress::from_public_key(&payer.1).expect("the payer key forms a vault address");
    let genesis_root = genesis.genesis_block.body.state.post_state_hash.clone();
    let initial = vault_balance(&nodes, &genesis_root, &payer_vault).await;
    let offer = owner_direct_offer(&payer, 1, "new x in { x!(0) }".to_string());
    let (first, id) = offered_block(&mut nodes, 0, offer.clone()).await;
    let (second, _) = offered_block(&mut nodes, 1, offer).await;
    for node in nodes.iter_mut() {
        for block in [&first, &second] {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    let merged = merge_on(&nodes[2], vec![first, second]).await;
    assert!(
        !merged
            .applied_from_scope
            .contains(&prost::bytes::Bytes::from(id.clone())),
        "the merge does not apply the scope copy"
    );
    assert!(
        merged
            .rejected_user
            .iter()
            .all(|record| record.sig.as_ref() != id.as_slice() || record.duplicate),
        "no record defers the offer"
    );
    let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &id)
        .await
        .expect("the receipt query succeeds")
        .expect("the offer carries a settlement receipt");
    let balance = vault_balance(&nodes[2..], &merged.state, &payer_vault).await;
    assert_eq!(
        balance.checked_add(receipt.rev_spent),
        Some(initial),
        "the merged state charges the payer exactly once"
    );
}

// Moved by the dev merge of 2026-11-18 (DR-138) to helper/cursor_signers.rs,
// which the merge specs share; the functions are unchanged.
// /// DR-119 (bug 11004): the SystemVault creation bucket of a cursor scope: the
// /// first byte of keccak256 over the protobuf encoding of the scope's ByteArray
// /// (`SystemVault.rho` `ensureCostCursor`, `reduce.rs:3707-3754`).
// fn cost_cursor_bucket(scope: &[u8; 32]) -> u8 {
//     let encoded = rholang::rust::interpreter::rho_type::RhoByteArray::create_par(scope.to_vec())
//         .encode_to_vec();
//     crypto::rust::hash::keccak256::Keccak256::hash(encoded)[0]
// }
//
// /// DR-119 (bug 11004): the resource scope and the fee scope of an owner's
// /// owner-direct cohort. The two policy contexts are the hashes of
// /// `policy_snapshot.rs:131-147`. A drift there breaks the staging
// /// preconditions below.
// fn owner_cursor_scopes(owner: &crypto::rust::public_key::PublicKey) -> [[u8; 32]; 2] {
//     use crypto::rust::hash::blake2b256::Blake2b256;
//     use rholang::rust::interpreter::accounting::monetary_allocation::monetary_scope_for_custodies;
//
//     let signature = CostSignature {
//         value: Some(Value::Ground(principal_ground_v61(&owner.bytes))),
//     };
//     let custody = vault_payer(&signature)
//         .expect("a principal signature has a vault payer")
//         .custody_key;
//     let context = |label: &[u8]| -> [u8; 32] {
//         Blake2b256::hash(label.to_vec())
//             .try_into()
//             .expect("a Blake2b-256 digest has 32 bytes")
//     };
//     [
//         context(
//             b"f1r3node:monetary-resource:canonical-family-lexicographic-minimax:v1:SystemVault:General",
//         ),
//         context(b"f1r3node:monetary-fee:rotating-capped-max-min:v1:SystemVault:General"),
//     ]
//     .map(|policy| monetary_scope_for_custodies(&policy, std::iter::once(&custody)))
// }
//
// fn owner_cursor_buckets(owner: &crypto::rust::public_key::PublicKey) -> [u8; 2] {
//     owner_cursor_scopes(owner).map(|scope| cost_cursor_bucket(&scope))
// }
//
// /// DR-119 (bug 11004): the first key of the chain
// /// Blake2b256("{label}-{counter}") whose cohort buckets satisfy `accept`. The
// /// chain does not depend on the run, so the bucket relation that a test needs
// /// holds in every run. The genesis keys do not give this: DEFAULT_SEC2 is the
// /// Registry's system key, so the API refuses its offers, and the extra vault
// /// keys are random per run.
// fn searched_signer(
//     label: &str,
//     accept: impl Fn(&[u8; 2]) -> bool,
// ) -> (
//     crypto::rust::private_key::PrivateKey,
//     crypto::rust::public_key::PublicKey,
// ) {
//     use crypto::rust::hash::blake2b256::Blake2b256;
//     use crypto::rust::signatures::signatures_alg::SignaturesAlg;
//
//     (0u32..65_536)
//         .map(|counter| {
//             let secret = crypto::rust::private_key::PrivateKey::from_bytes(&Blake2b256::hash(
//                 format!("{label}-{counter}").into_bytes(),
//             ));
//             let public = Secp256k1.to_public(&secret);
//             (secret, public)
//         })
//         .find(|(_, public)| accept(&owner_cursor_buckets(public)))
//         .expect("the key chain holds a key with the wanted buckets")
// }
//
// /// DR-119 (bug 11004): the genesis of `offered_v6_genesis` with a genesis vault
// /// for each signer in `signers`. `GenesisBuilder::offered_v6` raises each of
// /// these vaults to `OFFERED_TEST_VAULT_BALANCE`, 10^12 (step F0 of gap G1).
// /// The signers follow the default keys in `genesis_vaults`. A genesis vault
// /// avoids a funding deploy.
// async fn offered_v6_genesis_with_signers(
//     validators: usize,
//     signers: &[(
//         crypto::rust::private_key::PrivateKey,
//         crypto::rust::public_key::PublicKey,
//     )],
// ) -> crate::util::genesis_builder::GenesisContext {
//     let mut parameters =
//         GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(validators));
//     for signer in signers {
//         parameters
//             .2
//             .vaults
//             .push(casper::rust::genesis::contracts::vault::Vault {
//                 vault_address: VaultAddress::from_public_key(&signer.1)
//                     .expect("a signer key forms a vault address"),
//                 initial_balance: 9_000_000.into(),
//             });
//         parameters.1.push(signer.clone());
//     }
//     GenesisBuilder::offered_v6()
//         .build_genesis_with_parameters(Some(parameters))
//         .await
//         .expect("offered v6 genesis builds")
// }

/// DR-119 (bug 11004): the first offers of two cohorts in sibling blocks. Both
/// settlements create their cursors, and their four scopes fall in four
/// distinct creation buckets, so the merge keeps both siblings. Before DR-119
/// the global cost-cursor lock made them conflict. The two signers are
/// searched keys with genesis vaults.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts, so the payer's debit is a checked U256 sum (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_use_cursors_in_distinct_buckets_compose() {
    let first = searched_signer("dr-119-distinct-first", |buckets| buckets[0] != buckets[1]);
    let first_buckets = owner_cursor_buckets(&first.1);
    let second = searched_signer("dr-119-distinct-second", |buckets| {
        buckets[0] != buckets[1] && buckets.iter().all(|bucket| !first_buckets.contains(bucket))
    });
    let buckets: std::collections::BTreeSet<u8> = first_buckets
        .into_iter()
        .chain(owner_cursor_buckets(&second.1))
        .collect();
    assert_eq!(
        buckets.len(),
        4,
        "staging precondition: four distinct buckets"
    );
    let genesis = offered_v6_genesis_with_signers(3, &[first.clone(), second.clone()]).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    let (first_block, first_id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&first, 1, "new x in { x!(0) }".to_string()),
    )
    .await;
    let (second_block, second_id) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&second, 2, "new y in { y!(1) }".to_string()),
    )
    .await;
    for node in nodes.iter_mut() {
        for block in [&first_block, &second_block] {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    let merged = merge_on(&nodes[2], vec![first_block, second_block]).await;
    assert!(
        merged.rejected_user.is_empty(),
        "the merge keeps both first uses"
    );
    assert!(merged
        .applied_from_scope
        .contains(&prost::bytes::Bytes::from(second_id.clone())));
    for (owner, id) in [(&first, &first_id), (&second, &second_id)] {
        let vault =
            VaultAddress::from_public_key(&owner.1).expect("the owner key forms a vault address");
        let initial = vault_balance(
            &nodes,
            &genesis.genesis_block.body.state.post_state_hash,
            &vault,
        )
        .await;
        let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, id)
            .await
            .expect("the receipt query succeeds")
            .expect("the offer carries a settlement receipt");
        let balance = vault_balance(&nodes[2..], &merged.state, &vault).await;
        assert_eq!(
            balance.checked_add(receipt.rev_spent),
            Some(initial),
            "the merged state charges each payer once"
        );
    }
}

/// DR-119 (bug 11004): the first offers of two cohorts whose scopes share a
/// creation bucket. Both first uses take the one creation lock of that bucket,
/// so the two settlements conflict, and the merge keeps the base's first use.
/// The two signers are searched keys with genesis vaults.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn first_use_cursors_in_one_bucket_keep_one() {
    let base_signer = searched_signer("dr-119-shared-first", |_| true);
    let base_buckets = owner_cursor_buckets(&base_signer.1);
    let rival = searched_signer("dr-119-shared-second", |buckets| {
        buckets.iter().any(|bucket| base_buckets.contains(bucket))
    });
    let genesis = offered_v6_genesis_with_signers(3, &[base_signer.clone(), rival.clone()]).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    let (base_block, base_id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&base_signer, 2, "new x in { x!(0) }".to_string()),
    )
    .await;
    let (rival_block, rival_id) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&rival, 3, "new y in { y!(1) }".to_string()),
    )
    .await;
    for block in [&base_block, &rival_block] {
        assert_eq!(
            block.header.parents_hash_list,
            vec![genesis.genesis_block.block_hash.clone()],
            "staging precondition: both first uses build on genesis"
        );
    }
    for node in nodes.iter_mut() {
        for block in [&base_block, &rival_block] {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    let merged = merge_on(&nodes[2], vec![base_block, rival_block]).await;
    let rejected: Vec<&[u8]> = merged
        .rejected_user
        .iter()
        .map(|record| record.sig.as_ref())
        .filter(|sig| *sig == base_id.as_slice() || *sig == rival_id.as_slice())
        .collect();
    assert_eq!(
        rejected,
        vec![rival_id.as_slice()],
        "the merge keeps the base's first use and rejects the scope's"
    );
}

/// DR-119 (bug 11004) and DR-120 (gap G9): three signers' offers in three
/// sibling blocks. Earlier blocks settle one offer of each signer, so every
/// cursor exists before the siblings, and the lookups take no lock. The three
/// settlements touch disjoint cells, so the merge composes the scope without
/// a rejection (P1:356-359). By L5 the fast path and the ordered pass compose
/// the same state, and the unit tests check the path itself. The third signer
/// is a searched key with a genesis vault. The proposer selects one offered
/// deploy for each block, so each warm-up offer has its own block.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts, so the payer's debit is a checked U256 sum (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn three_signers_compose_on_the_v6_fast_path() {
    let searched = searched_signer("dr-119-third-signer", |_| true);
    let genesis = offered_v6_genesis_with_signers(3, std::slice::from_ref(&searched)).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    let signers = [
        genesis.genesis_vaults[0].clone(),
        genesis.genesis_vaults[2].clone(),
        searched,
    ];
    let mut warmup = None;
    for (index, signer) in signers.iter().enumerate() {
        let (block, _) = propose_offer(
            &mut nodes,
            owner_direct_offer(signer, index as i64 + 1, "new x in { x!(0) }".to_string()),
        )
        .await
        .expect("each warm-up offer is funded");
        warmup = Some(block);
    }
    let warmup = warmup.expect("the warm-up proposes one block for each signer");
    let mut siblings = Vec::with_capacity(3);
    let mut ids = Vec::with_capacity(3);
    for (index, signer) in signers.iter().enumerate() {
        let (block, id) = offered_block(
            &mut nodes,
            index,
            owner_direct_offer(signer, index as i64 + 11, "new y in { y!(1) }".to_string()),
        )
        .await;
        assert_eq!(block.header.parents_hash_list, vec![warmup
            .block_hash
            .clone()]);
        siblings.push(block);
        ids.push(id);
    }
    for node in nodes.iter_mut() {
        for block in &siblings {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    // Node 2's validator holds 5 of the 9 bonded units, so every node finalizes
    // node 2's sibling when it processes it. That sibling is the main parent, so
    // the base holds the floor (F1) and the fast path can run.
    let parents = vec![
        siblings[2].clone(),
        siblings[0].clone(),
        siblings[1].clone(),
    ];
    let merged = merge_on(&nodes[0], parents).await;
    assert_eq!(
        merged.merge_base,
        Some(siblings[2].block_hash.clone()),
        "staging precondition: the main parent is the base"
    );
    assert!(
        merged.rejected_user.is_empty(),
        "the three signers' settlements compose"
    );
    for id in &ids[..2] {
        assert!(
            merged
                .applied_from_scope
                .contains(&prost::bytes::Bytes::from(id.clone())),
            "the merge applies every scope sibling"
        );
    }
    for (signer, id) in signers.iter().zip(&ids) {
        let vault =
            VaultAddress::from_public_key(&signer.1).expect("the signer key forms a vault address");
        let before = vault_balance(&nodes, &warmup.body.state.post_state_hash, &vault).await;
        let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[0].engine_cell, id)
            .await
            .expect("the receipt query succeeds")
            .expect("the offer carries a settlement receipt");
        let after = vault_balance(&nodes, &merged.state, &vault).await;
        assert_eq!(
            after.checked_add(receipt.rev_spent),
            Some(before),
            "the merged state charges each signer once"
        );
    }
}

/// DR-119 (bug 11004): a failed offer of the DEFAULT_SEC cohort in a merged
/// branch, beside a sibling that settles the first offer of another signer.
/// Both settlements are first uses, and the other signer is a searched key
/// with a genesis vault whose buckets differ from those of DEFAULT_SEC. So the
/// settlements do not conflict, and the failed deploy's charge survives in the
/// merged state. Before DR-119 the global cost-cursor lock made the two
/// settlements conflict.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts, so the payer's debit is a checked U256 sum (it was a u128 sum).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_failed_offer_charge_survives_beside_another_signer() {
    let default_buckets = owner_cursor_buckets(&casper::rust::util::construct_deploy::DEFAULT_PUB);
    let other = searched_signer("dr-119-failed-offer-neighbour", |buckets| {
        buckets
            .iter()
            .all(|bucket| !default_buckets.contains(bucket))
    });
    let genesis = offered_v6_genesis_with_signers(3, std::slice::from_ref(&other)).await;
    let mut nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .expect("the test network starts");
    let payer = genesis.genesis_vaults[0].clone();
    let payer_vault =
        VaultAddress::from_public_key(&payer.1).expect("the payer key forms a vault address");
    let initial = vault_balance(
        &nodes,
        &genesis.genesis_block.body.state.post_state_hash,
        &payer_vault,
    )
    .await;
    let (failed, failed_id) = offered_block(
        &mut nodes,
        0,
        owner_direct_offer(&payer, 1, FAILING_AFTER_A_COMM.to_string()),
    )
    .await;
    assert!(failed.body.deploys[0].is_failed());
    let (sibling, _) = offered_block(
        &mut nodes,
        1,
        owner_direct_offer(&other, 2, "new x in { x!(0) }".to_string()),
    )
    .await;
    for node in nodes.iter_mut() {
        for block in [&failed, &sibling] {
            assert!(matches!(
                node.process_block(block.clone())
                    .await
                    .expect("the node processes the block"),
                Either::Right(_)
            ));
        }
    }
    let merged = merge_on(&nodes[2], vec![sibling, failed]).await;
    assert!(
        merged.rejected_user.is_empty(),
        "the merge keeps the failed offer's branch"
    );
    let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[2].engine_cell, &failed_id)
        .await
        .expect("the receipt query succeeds")
        .expect("the failed deploy carries a settlement receipt");
    let balance = vault_balance(&nodes[2..], &merged.state, &payer_vault).await;
    assert_eq!(
        balance.checked_add(receipt.rev_spent),
        Some(initial),
        "the merged state keeps the failed deploy's charge"
    );
}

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
    use casper::rust::util::rholang::costacc::owner_offer::{
        default_resource_policy, default_resource_schedule,
        owner_direct_offer as cli_owner_direct_offer,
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
    let phlo_limit = 100_000_000;
    let phlo_price = U256::ONE;
    let offer = cli_owner_direct_offer(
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
    .expect("the CLI signs an owner-direct offer");
    let response = offered_grpc_service(&nodes[0])
        .do_deploy(tonic::Request::new(offer.clone()))
        .await
        .expect("doDeploy answers")
        .into_inner();
    assert!(
        matches!(response.message, Some(DeployResponseMessage::Result(_))),
        "doDeploy admits the CLI offer: {response:?}"
    );
    let block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("the CLI offer is proposed");
    assert_eq!(block.body.deploys.len(), 1);
    assert!(!block.body.deploys[0].is_failed());
    assert!(matches!(
        nodes[1]
            .process_block(block.clone())
            .await
            .expect("the validator processes the block"),
        Either::Right(_)
    ));
    let deploy_id = offer.deploy_id.to_vec();
    let receipt = BlockAPI::find_offered_settlement_receipt(&nodes[1].engine_cell, &deploy_id)
        .await
        .expect("the receipt query succeeds")
        .expect("the validator holds the receipt");
    assert_eq!(receipt.phlo_limit, phlo_limit);
    assert_eq!(receipt.phlo_price, phlo_price);
    assert_eq!(
        Some(receipt.rev_ceiling),
        phlo_price
            .mul_u64(phlo_limit)
            .and_then(|charge| charge.checked_add(U256::ONE))
    );
    assert_eq!(receipt.fee_rev, U256::ONE);
    assert!(receipt.rev_spent <= receipt.rev_ceiling);
    assert_eq!(receipt.purses.len(), 1);
}

// Added by G1-6 (DR-124): the admission tests of the live check before
// execution. The module is declared here and not in `api/mod.rs`, so the step
// changes no Casper file that the branch shares with dev.
#[path = "offered_admission_api_test.rs"]
mod offered_admission_api_test;

// Added by G1-7 (DR-65 item 5): the tests of the held-capacity guard with one
// offer per block. The module is declared here and not in `api/mod.rs`, so
// the step changes no Casper file that the branch shares with dev.
#[path = "offered_guard_api_test.rs"]
mod offered_guard_api_test;

// Added by H2 (bug 11419, DR-127): the capture of measured purse heads by
// channel. The module is declared here and not in `api/mod.rs`, so the step
// changes no Casper file that the branch shares with dev.
#[path = "offered_capture_api_test.rs"]
mod offered_capture_api_test;

// Added by DR-134 (DR-65, gap G2): the batch tests of several offered deploys
// in one block. The module is declared here and not in `api/mod.rs`, so the
// step changes no Casper file that the branch shares with dev.
#[path = "offered_batch_api_test.rs"]
mod offered_batch_api_test;

// Added by G3 (DR-135): the tests of owner funding. A stored process runs for
// its owner, and the owner pays its share. The module is declared here and not
// in `api/mod.rs`, so the step changes no Casper file that the branch shares
// with dev.
#[path = "offered_owner_api_test.rs"]
mod offered_owner_api_test;
