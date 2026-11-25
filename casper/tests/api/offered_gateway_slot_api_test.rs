use casper::rust::api::block_api::BlockAPI;
use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::util::rholang::costacc::vault_payer::{balance_query_source, vault_payer};
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::Cosigned;
use models::rhoapi::cost_signature::Value;
use models::rhoapi::{CostSignature, Par};
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::cost_deploy_data::DeployData;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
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
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
use models::rust::phlo_source::{PhloSourceLimits, PhloSourcePolicyV1};
use models::rust::signed_phlo_deploy::OfferedFundedDeploy;
use models::rust::utils::new_gstring_par;
use prost::Message;
use rholang::rust::interpreter::accounting::authority::cost_signature_to_sig;
use rholang::rust::interpreter::accounting::native_phlo_rules::{
    native_resource_compatibility_rule, NativePhloDimension,
};
use rholang::rust::interpreter::accounting::phlo_execution::{PhloExecutionLimits, PhloResource};
use rholang::rust::interpreter::accounting::{principal_ground_v61, SignatureChannel};
use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoBoolean, RhoNumber, RhoString};
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::history::Either;
// Added by the dev merge of 2026-11-18 (DR-138 item 22): the token amounts of the offers, the
// receipts and the vault balances.
use shared::rust::u256::U256;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, EXTRA_GENESIS_VAULT_KEY_PAIRS};

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is the U256 two (it
// was 2).
fn schedule() -> PhloScheduleV1<'static> {
    let identities: [&[u8]; 4] = [b"compute", b"introduction", b"transfer", b"trace"];
    PhloScheduleV1 {
        protocol_version: 6,
        network: b"test",
        shard: b"root",
        settlement_asset: b"REV",
        settlement_unit: b"atomic-REV",
        decimal_scale: 8,
        classes: NativePhloDimension::ALL
            .into_iter()
            .zip(identities)
            .map(|(dimension, identity)| dimension.resource_class(identity, 1))
            .collect(),
        actual_price: U256::from_u64(2),
        compatibility_rule: native_resource_compatibility_rule(),
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offer signs a V3 intent (decision 2)
// with U256 token amounts: the source caps, the ceilings, the exposure and the price are the U256
// of the former literals 5_000_000, 2, 5_000_000 and 2.
fn signed_direct_offer(
    term: String,
    timestamp: i64,
    valid_after: i64,
    owner_secret: crypto::rust::private_key::PrivateKey,
    owner_public: &crypto::rust::public_key::PublicKey,
) -> models::casper::DeployDataProto {
    let limits = offered_funded_v6_limits().envelope.payload;
    let signature = CostSignature {
        value: Some(Value::Ground(principal_ground_v61(&owner_public.bytes))),
    };
    let payer = vault_payer(&signature).unwrap();
    let selected = schedule();
    let terms = selected.encode(PhloGenesisPolicy::LIMITS).unwrap();
    let authority = cost_signature_to_sig(&signature).unwrap();
    let location = SignatureChannel::from_sig(&authority).par.encode_to_vec();
    let permissions = (0..selected.classes.len())
        .map(|class| {
            PhloResource {
                location: &location,
                class,
                acquisition_terms: &terms,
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
            resource_permissions: selected.classes.len(),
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
                permitted_schedules: vec![selected.clone()],
            },
            schedule_commitment: selected.digest(PhloGenesisPolicy::LIMITS).unwrap(),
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
        term,
        language: "rholang".to_owned(),
        time_stamp: timestamp,
        valid_after_block_number: valid_after,
        shard_id: "root".to_owned(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
    };
    let payload =
        OfferedFundedDeploy::new(body, funding, 2_000_000, U256::from_u64(2), limits).unwrap();
    let signed =
        Cosigned::create_single_envelope(payload, Box::new(Secp256k1), owner_secret).unwrap();
    OfferedFundedDeploy::to_proto(&signed).unwrap()
}

async fn propagate_offer(
    nodes: &mut [TestNode],
    offer: models::casper::DeployDataProto,
    stage: &str,
) -> BlockMessage {
    BlockAPI::deploy_offered(&nodes[0].engine_cell, offer, &None, false, "root")
        .await
        .unwrap_or_else(|error| panic!("{stage} admission: {error}"));
    let block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .unwrap_or_else(|error| panic!("{stage} proposal: {error}"));
    for node in nodes {
        assert!(matches!(
            node.process_block(block.clone()).await.unwrap(),
            Either::Right(_)
        ));
    }
    block
}

fn collect_private_signature(signature: &CostSignature, output: &mut Vec<CostSignature>) {
    match signature.value.as_ref() {
        Some(Value::Name(par)) if par.unforgeables.len() == 1 => {
            if vault_payer(signature).is_ok() && !output.contains(signature) {
                output.push(signature.clone());
            }
        }
        Some(Value::Compound(compound)) => {
            for part in &compound.elements {
                collect_private_signature(part, output);
            }
        }
        _ => {}
    }
}

fn collect_private_in_par(par: &Par, output: &mut Vec<CostSignature>) {
    for signed in &par.cost_signed_terms {
        if let Some(signature) = &signed.signature {
            collect_private_signature(signature, output);
        }
        if let Some(body) = &signed.body {
            collect_private_in_par(body, output);
        }
    }
    for new in &par.news {
        if let Some(body) = &new.p {
            collect_private_in_par(body, output);
        }
    }
    for receive in &par.receives {
        if let Some(body) = &receive.body {
            collect_private_in_par(body, output);
        }
        if let Some(condition) = &receive.condition {
            collect_private_in_par(condition, output);
        }
    }
    for conditional in &par.conditionals {
        for branch in [
            conditional.condition.as_ref(),
            conditional.if_true.as_ref(),
            conditional.if_false.as_ref(),
        ]
        .into_iter()
        .flatten()
        {
            collect_private_in_par(branch, output);
        }
    }
    for branch in &par.matches {
        if let Some(target) = &branch.target {
            collect_private_in_par(target, output);
        }
        for case in &branch.cases {
            if let Some(source) = &case.source {
                collect_private_in_par(source, output);
            }
        }
    }
    for bundle in &par.bundles {
        if let Some(body) = &bundle.body {
            collect_private_in_par(body, output);
        }
    }
}

async fn data(
    nodes: &[TestNode],
    root: &models::rust::block::state_hash::StateHash,
    name: &str,
) -> Vec<Par> {
    nodes[0]
        .runtime_manager
        .get_data(
            root.clone(),
            &new_gstring_par(name.to_owned(), Vec::new(), false),
        )
        .await
        .unwrap()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): a vault balance is dev's token amount,
// up to 2^256-1, so the helper returns its U256 (it returned the u64 of the balance; item 22
// converts no balance to a u64).
async fn balance(
    nodes: &[TestNode],
    root: &models::rust::block::state_hash::StateHash,
    address: &VaultAddress,
) -> U256 {
    let (values, _) = nodes[0]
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
    assert_eq!(values.len(), 1);
    U256::try_from(
        &RhoBigInt::unapply(&values[0])
            .or_else(|| RhoNumber::unapply(&values[0]).map(num_bigint::BigInt::from))
            .unwrap(),
    )
    .expect("a vault balance is a token amount")
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the call signs a V3 intent (decision 2)
// with U256 token amounts: the source caps, the ceilings, the exposure and the price are the U256
// of the former literals 600_000 or 100_000, 2, 900_000 and 2.
fn offered_gateway_call(
    gateway_secret: crypto::rust::private_key::PrivateKey,
    gateway_public: &crypto::rust::public_key::PublicKey,
    entry: CostSignature,
    slot: CostSignature,
) -> models::casper::DeployDataProto {
    let limits = offered_funded_v6_limits().envelope.payload;
    let gateway = CostSignature {
        value: Some(Value::Ground(principal_ground_v61(&gateway_public.bytes))),
    };
    let signatures = [gateway, entry, slot];
    let payers = signatures
        .iter()
        .map(|signature| vault_payer(signature).unwrap())
        .collect::<Vec<_>>();
    let authorities = signatures
        .iter()
        .map(|signature| cost_signature_to_sig(signature).unwrap())
        .collect::<Vec<_>>();
    let locations = authorities
        .iter()
        .map(|authority| SignatureChannel::from_sig(authority).par.encode_to_vec())
        .collect::<Vec<_>>();
    let selected = schedule();
    let terms = selected.encode(PhloGenesisPolicy::LIMITS).unwrap();
    let sources = payers
        .iter()
        .enumerate()
        .map(|(index, payer)| {
            let permissions = (0..selected.classes.len())
                .map(|class| {
                    PhloResource {
                        location: &locations[index],
                        class,
                        acquisition_terms: &terms,
                        authority: &authorities[index],
                    }
                    .wire_key(PhloExecutionLimits {
                        resource_entries: 1,
                        authority_nodes: limits.funding.authority_nodes,
                        key_bytes: limits.funding.wire.field_bytes,
                    })
                    .unwrap()
                })
                .collect();
            // Changed by G3 (DR-135): an on-chain purse funds nothing before
            // execution (rule G-5), so the gateway's own purse holds the whole
            // estimate of the call.
            // PhloSourcePolicyV1::new(
            //     &payer.custody_key,
            //     if index == 0 { 300_000 } else { 100_000 },
            //     if index == 0 { 300_000 } else { 100_000 },
            PhloSourcePolicyV1::new(
                &payer.custody_key,
                U256::from_u64(if index == 0 { 600_000 } else { 100_000 }),
                U256::from_u64(if index == 0 { 600_000 } else { 100_000 }),
                index == 0,
                permissions,
                PhloSourceLimits {
                    wire: limits.funding.wire,
                    resource_permissions: selected.classes.len(),
                    authority_nodes: limits.funding.authority_nodes,
                },
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    let intent = PhloFundingIntentV3 {
        base: PhloFundingIntentV1 {
            controls: PhloControlsV1 {
                limit: 250_000,
                price_ceiling: U256::from_u64(2),
                required_owner_ceilings: vec![U256::from_u64(2)],
                permitted_schedules: vec![selected.clone()],
            },
            schedule_commitment: selected.digest(PhloGenesisPolicy::LIMITS).unwrap(),
            total_exposure: U256::from_u64(900_000),
            sources,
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
        term: "new deployerId(`rho:system:deployerId`) in { @\"agent-trigger\"!(0, *deployerId) }"
            .to_owned(),
        language: "rholang".to_owned(),
        time_stamp: 4,
        valid_after_block_number: 3,
        shard_id: "root".to_owned(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
    };
    let payload =
        OfferedFundedDeploy::new(body, intent, 250_000, U256::from_u64(2), limits).unwrap();
    let signed =
        Cosigned::create_single_envelope(payload, Box::new(Secp256k1), gateway_secret).unwrap();
    OfferedFundedDeploy::to_proto(&signed).unwrap()
}

/// The three-node network with a funded gateway vault that the gateway tests
/// share.
async fn gateway_network() -> (crate::util::genesis_builder::GenesisContext, Vec<TestNode>) {
    let mut parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(3));
    parameters.2.version = 6;
    parameters.2.proof_of_stake.min_phlo_price = 1.into();
    let extra_gateway = EXTRA_GENESIS_VAULT_KEY_PAIRS[1].clone();
    parameters.2.vaults.push(Vault {
        vault_address: VaultAddress::from_public_key(&extra_gateway.1).unwrap(),
        initial_balance: 9_000_000.into(),
    });
    parameters.1.push(extra_gateway);
    let policy = PhloGenesisPolicy::from_schedule(&schedule())
        .unwrap()
        .with_offered_funded_v6_active();
    let genesis = GenesisBuilder::new()
        .with_resource_policy(policy)
        .build_genesis_with_parameters(Some(parameters))
        .await
        .unwrap();
    let nodes = TestNode::create_network(genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    (genesis, nodes)
}

/// The installer's offer: a trigger whose body the slot owns, and that runs
/// the gateway's signed `entry -o slot` body. It publishes the entry and slot
/// vault addresses.
///
/// Changed by G3 (DR-135): the trigger transfers ownership of its body to the
/// slot, `for (...) { {% body %}[slot] }`, which is
/// `{for(...) body}[installer -o slot]` (P1:1274-1283, :1557-1567). The
/// installer pays its side of the trigger COMM as the owner of the stored
/// trigger, the slot pays the body, and entry and slot pay the inner
/// `[entry -o slot]`. Before G3 the trigger body was unsigned:
/// `for (@request, deployerId <= @"agent-trigger") { new publicKeyCh in { .. } }`.
fn installer_offer(
    genesis: &crate::util::genesis_builder::GenesisContext,
) -> models::casper::DeployDataProto {
    let installer_secret = genesis.genesis_vaults[0].0.clone();
    let gateway_public = &genesis.genesis_vaults[3].1;
    let installer_source = r#"new entry, slot, entryAddressCh, slotAddressCh,
      VaultAddress(`rho:vault:address`), DeployerIdOps(`rho:system:deployerId:ops`) in {
      for (@request, deployerId <= @"agent-trigger") {
        {% new publicKeyCh in {
          DeployerIdOps!("pubKeyBytes", *deployerId, *publicKeyCh) |
          for (@publicKey <- publicKeyCh) {
            if (publicKey == "GATEWAY_PUBLIC_KEY".hexToBytes()) {
              {% for(@accepted <- entry) {
                new x in { x!(0) | for(@0 <- x) { @"agent-ran"!(true) } }
              } %}[entry -o slot] |
              entry!(request)
            }
          }
        } %}[slot]
      } |
      VaultAddress!("fromUnforgeable", *entry, *entryAddressCh) |
      for (@entryAddress <- entryAddressCh) { @"agent-entry-address"!!(entryAddress) } |
      VaultAddress!("fromUnforgeable", *slot, *slotAddressCh) |
      for (@slotAddress <- slotAddressCh) { @"agent-slot-address"!!(slotAddress) }
    }"#
    .replace("GATEWAY_PUBLIC_KEY", &hex::encode(&gateway_public.bytes));
    signed_direct_offer(
        installer_source,
        1,
        0,
        installer_secret,
        &genesis.genesis_vaults[0].1,
    )
}

/// The sponsor's offer that funds the entry and slot vaults with 100,000 each.
fn funding_offer(
    genesis: &crate::util::genesis_builder::GenesisContext,
    entry_address: &VaultAddress,
    slot_address: &VaultAddress,
) -> models::casper::DeployDataProto {
    let sponsor_secret = genesis.genesis_vaults[2].0.clone();
    let sponsor_address = VaultAddress::from_public_key(&genesis.genesis_vaults[2].1).unwrap();
    let funding_source = format!(
        r#"new rl(`rho:registry:lookup`), systemVaultCh, payerCh, authKeyCh,
          transferCh, deployerId(`rho:system:deployerId`) in {{
          rl!(`rho:vault:system`, *systemVaultCh) |
          for (@(_, systemVault) <- systemVaultCh) {{
            @systemVault!("find", "{}", *payerCh) |
            @systemVault!("deployerAuthKey", *deployerId, *authKeyCh) |
            for (@(true, payer) <- payerCh & key <- authKeyCh) {{
              @payer!("transferBatch", [("{}", 100000), ("{}", 100000)], *key, *transferCh) |
              for (@result <- transferCh) {{ @"agent-slot-funded"!(result) }}
            }}
          }}
        }}"#,
        sponsor_address.to_base58(),
        entry_address.to_base58(),
        slot_address.to_base58(),
    );
    signed_direct_offer(
        funding_source,
        2,
        1,
        sponsor_secret,
        &genesis.genesis_vaults[2].1,
    )
}

/// The entry and slot vault addresses that the installer published at `root`.
async fn installed_addresses(
    nodes: &[TestNode],
    root: &models::rust::block::state_hash::StateHash,
) -> (VaultAddress, VaultAddress) {
    let entry_address = VaultAddress::parse(
        &RhoString::unapply(&data(nodes, root, "agent-entry-address").await[0]).unwrap(),
    )
    .unwrap();
    let slot_address = VaultAddress::parse(
        &RhoString::unapply(&data(nodes, root, "agent-slot-address").await[0]).unwrap(),
    )
    .unwrap();
    (entry_address, slot_address)
}

/// DR-102: the installer block and the gateway funding block each replay on
/// the producer and on every validator. Changed by DR-131: the test no longer
/// compares host-work usage, which went with host work.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances are U256 token amounts,
// compared with the U256 of 100_000 (they were compared with the integer).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offered_block_replays_on_every_role() {
    let (genesis, mut nodes) = gateway_network().await;
    let installed = crate::helper::offered_replay_usage::propose_offer_replayed_by_every_role(
        &mut nodes,
        installer_offer(&genesis),
        "installer",
    )
    .await;
    let (entry_address, slot_address) =
        installed_addresses(&nodes, &installed.body.state.post_state_hash).await;
    let funded = crate::helper::offered_replay_usage::propose_offer_replayed_by_every_role(
        &mut nodes,
        funding_offer(&genesis, &entry_address, &slot_address),
        "funding",
    )
    .await;
    let funded_root = &funded.body.state.post_state_hash;
    assert_eq!(
        balance(&nodes, funded_root, &entry_address).await,
        U256::from_u64(100_000)
    );
    assert_eq!(
        balance(&nodes, funded_root, &slot_address).await,
        U256::from_u64(100_000)
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the balances and the receipt amounts are
// U256 token amounts: the balances compare with the U256 of 100_000, the rows are checked with
// `is_zero` and the U256 zero (they were compared with 0), the row sums are checked U256 folds
// (they were u128 sums), the fee is the U256 one, and the charge and the ceiling are checked U256
// products of the price and the phlo plus the fee (they were u128 arithmetic). The phlo sum stays a
// u128 sum, because phlo is not an amount (D2).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offered_gateway_call_draws_funded_private_purses_across_validators() {
    let (genesis, mut nodes) = gateway_network().await;
    let installer_secret = genesis.genesis_vaults[0].0.clone();
    let gateway_secret = genesis.genesis_vaults[3].0.clone();
    let gateway_public = &genesis.genesis_vaults[3].1;
    let installed = propagate_offer(&mut nodes, installer_offer(&genesis), "installer").await;
    let installed_root = &installed.body.state.post_state_hash;
    let (entry_address, slot_address) = installed_addresses(&nodes, installed_root).await;
    let continuations = nodes[0]
        .runtime_manager
        .get_continuation(installed_root.clone(), vec![new_gstring_par(
            "agent-trigger".to_owned(),
            Vec::new(),
            false,
        )])
        .await
        .unwrap();
    let mut private = Vec::new();
    for (_, body) in &continuations {
        collect_private_in_par(body, &mut private);
    }
    let entry_signature = private
        .iter()
        .find(|signature| vault_payer(signature).unwrap().address == entry_address)
        .cloned()
        .expect("installed entry authority is rooted");
    let slot_signature = private
        .iter()
        .find(|signature| vault_payer(signature).unwrap().address == slot_address)
        .cloned()
        .expect("installed slot authority is rooted");
    let funding = funding_offer(&genesis, &entry_address, &slot_address);
    let funded = propagate_offer(&mut nodes, funding, "funding").await;
    let funded_root = &funded.body.state.post_state_hash;
    assert_eq!(
        balance(&nodes, funded_root, &entry_address).await,
        U256::from_u64(100_000)
    );
    assert_eq!(
        balance(&nodes, funded_root, &slot_address).await,
        U256::from_u64(100_000)
    );
    let unauthorized = signed_direct_offer(
        "new deployerId(`rho:system:deployerId`) in { @\"agent-trigger\"!(0, *deployerId) }"
            .to_owned(),
        3,
        2,
        installer_secret,
        &genesis.genesis_vaults[0].1,
    );
    let rejected = propagate_offer(&mut nodes, unauthorized, "unauthorized").await;
    let rejected_root = &rejected.body.state.post_state_hash;
    assert!(data(&nodes, rejected_root, "agent-ran").await.is_empty());
    assert_eq!(
        balance(&nodes, rejected_root, &entry_address).await,
        U256::from_u64(100_000)
    );
    // Changed by G3 (DR-135): the slot owns the trigger body, so it pays the
    // key check of the unauthorized call, and only that. The entry pays
    // nothing, because the check fails before the inner body.
    // assert_eq!(balance(&nodes, rejected_root, &slot_address).await, 100_000);
    assert!(balance(&nodes, rejected_root, &slot_address).await < U256::from_u64(100_000));

    let offer = offered_gateway_call(
        gateway_secret,
        gateway_public,
        entry_signature,
        slot_signature,
    );
    let offer_id: block_storage::rust::dag::block_dag_key_value_storage::DeployId =
        offer.deploy_id.to_vec();
    BlockAPI::deploy_offered(&nodes[0].engine_cell, offer, &None, false, "root")
        .await
        .unwrap();
    let block = nodes[0].create_block_unsafe(&[]).await.unwrap();
    assert_eq!(block.body.deploys.len(), 1);
    assert_eq!(block.body.deploys[0].identity_bytes(), offer_id.as_slice());
    for node in &mut nodes {
        assert!(matches!(
            node.process_block(block.clone()).await.unwrap(),
            Either::Right(_)
        ));
    }
    let root = &block.body.state.post_state_hash;
    assert_eq!(
        RhoBoolean::unapply(&data(&nodes, root, "agent-ran").await[0]),
        Some(true)
    );
    let producer = BlockAPI::find_offered_settlement_receipt(&nodes[0].engine_cell, &offer_id)
        .await
        .unwrap()
        .unwrap();
    let validator = BlockAPI::find_offered_settlement_receipt(&nodes[1].engine_cell, &offer_id)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(producer, validator);
    // Changed by G3 (DR-135): the installer pays its side of the trigger COMM
    // as the owner of the stored trigger, so the receipt has an owner row
    // beside the gateway, entry and slot rows.
    // assert_eq!(producer.purses.len(), 3);
    assert_eq!(producer.purses.len(), 4);
    let installer_address = VaultAddress::from_public_key(&genesis.genesis_vaults[0].1).unwrap();
    let installer_row = producer
        .purses
        .iter()
        .find(|purse| purse.address == installer_address.to_base58().as_bytes())
        .expect("the installer pays as the owner of the stored trigger");
    assert!(!installer_row.resource_rev.is_zero());
    assert_eq!(installer_row.fee_rev, U256::ZERO);
    assert_eq!(
        producer
            .purses
            .iter()
            .map(|purse| purse.fee_rev)
            .try_fold(U256::ZERO, U256::checked_add),
        Some(U256::ONE)
    );
    assert_eq!(
        producer
            .purses
            .iter()
            .map(|purse| purse.resource_rev)
            .try_fold(U256::ZERO, U256::checked_add),
        producer.rev_spent.checked_sub(producer.fee_rev)
    );
    for address in [&entry_address, &slot_address] {
        let purse = producer
            .purses
            .iter()
            .find(|purse| purse.address == address.to_base58().as_bytes())
            .expect("funded private purse is settled");
        assert!(!purse.resource_rev.is_zero());
        assert_eq!(purse.fee_rev, U256::ZERO);
        assert!(purse.post_balance < U256::from_u64(100_000));
        assert_eq!(balance(&nodes, root, address).await, purse.post_balance);
    }
    assert_eq!(producer.fee_rev, U256::ONE);
    assert!(producer.fresh_phlo <= producer.phlo_used);
    assert!(
        u128::from(producer.phlo_used) + u128::from(producer.retained_phlo)
            <= u128::from(producer.phlo_limit)
    );
    assert_eq!(
        Some(producer.rev_spent),
        producer
            .fresh_phlo
            .checked_add(producer.retained_phlo)
            .and_then(|phlo| producer.phlo_price.mul_u64(phlo))
            .and_then(|rev| rev.checked_add(producer.fee_rev))
    );
    assert_eq!(
        Some(producer.rev_ceiling),
        producer
            .phlo_price
            .mul_u64(producer.phlo_limit)
            .and_then(|rev| rev.checked_add(producer.fee_rev))
    );
    assert!(producer.rev_spent <= producer.rev_ceiling);
}
