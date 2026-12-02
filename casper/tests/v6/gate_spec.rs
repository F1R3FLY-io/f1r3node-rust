// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the wallet reader of the
// gate rows of the funding intent.
use casper::rust::errors::CasperError;
use casper::rust::genesis::contracts::vault::Vault;
use casper::rust::genesis::genesis::Genesis;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the offer that the node CLI
// signs on protocol 6.
use casper::rust::util::comm::deploy_runtime::{DeployParams, DeployRuntime};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the schedule that the
// envelopes of the step-7 tests sign (plan B.6, Q-B1 (a)).
// Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
// owner-direct offer retires. It was:
// sed -n '9,14p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__v6__gate_spec.rs
use casper::rust::util::rholang::costacc::owner_offer::default_resource_schedule;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1). The line was
// `use casper::rust::util::construct_deploy;`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the gate rows of the
// funding intent read balances, commitments and the signed intent. It was:
// use casper::rust::v6::gate::{
//     check_recorded, gate_block, GateInput, PhloLimitDemand, Refusal, StoreReader, Verdict,
// };
use casper::rust::v6::gate::{
    check_recorded, gate_block, Commitment, FundingIntent, GateEntry, GateInput, PhloLimitDemand,
    Refusal, SignedIntent, SignedSource, StoreReader, Verdict, WalletReader,
};
use casper::rust::v6::resource_policy::PROTOCOL_V6;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the envelopes that
// sign a chosen funding intent and a chosen set of policy members (plan B.6, Q-B1 (a); C.2, C-2).
use crypto::rust::signatures::signed::{Cosigned, Cosigner};
use models::casper::DeployDataProto;
use models::rust::cost_deploy_data::DeployData;
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::deploy_envelope::DeployEnvelope;
use models::rust::phlo_controls::PhloControlsV1;
use models::rust::phlo_intent::{
    quote_evidence_commitment, PhloConversionCompositionV3, PhloFundingGrantUseV3,
    PhloFundingIntentV1, PhloFundingIntentV3, PhloFundingIntentV3Limits,
};
use models::rust::phlo_quote_v2::{PhloQuoteEvidenceV2, PhloQuoteUseV2};
use models::rust::phlo_resource::{PhloAuthorityNode, PhloResourceKeyV1};
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
use models::rust::phlo_source::{PhloSourceLimits, PhloSourcePolicyV1};
use models::rust::phlo_wire::PhloWireLimits;
use models::rust::signed_phlo_deploy::OfferedFundedDeploy;
use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use shared::rust::u256::U256;

use crate::helper::offered_deploy::offered_v6_shard_policy;
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): one signed source of a
// funding intent.
#[derive(Clone, Debug)]
pub struct IntentSource {
    pub custody: Vec<u8>,
    pub hold_cap: U256,
    pub debit_cap: U256,
    pub fee_permitted: bool,
    pub resource: bool,
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the conversion that an
// intent signs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum IntentConversion {
    NoConversion,
    SeparatePrior,
    AtomicQuote,
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the funding intent that an
// envelope signs.
#[derive(Clone, Debug)]
pub struct Intent {
    pub sources: Vec<IntentSource>,
    pub grant_use: bool,
    pub conversion: IntentConversion,
    pub total_exposure: U256,
}

impl Intent {
    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the exact intent of B1.
    // Each paying wallet is one source at its wallet channel id, with both caps at price x limit,
    // no fee and no resource, and the exposure is price x limit with no fee (r28:354).
    pub fn exact(payers: &[WalletOwner], phlo_limit: u64, phlo_price: u64) -> Self {
        let ceiling = U256::from_u64(phlo_price)
            .mul_u64(phlo_limit)
            .expect("the REV ceiling is within range");
        let mut sources = Vec::with_capacity(payers.len());
        for payer in payers {
            sources.push(IntentSource {
                custody: wallet_channel_id(payer),
                hold_cap: ceiling,
                debit_cap: ceiling,
                fee_permitted: false,
                resource: false,
            });
        }
        Intent {
            sources,
            grant_use: false,
            conversion: IntentConversion::NoConversion,
            total_exposure: ceiling,
        }
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the limits of the V3
// intent on the offered v6.1 path, as `meter::classify` decodes it.
fn intent_limits() -> PhloFundingIntentV3Limits {
    let base = offered_funded_v6_limits().envelope.payload.funding;
    PhloFundingIntentV3Limits {
        wire: base.wire,
        base,
        grant_uses: base.wire.total_bytes / 8,
        grant_id_bytes: base.wire.field_bytes,
        quote_evidence_bytes: base.wire.field_bytes,
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the wire form of `intent`
// under the default schedule at the signed price.
fn intent_bytes(
    intent: &Intent,
    phlo_limit: u64,
    price: U256,
    schedule: &PhloScheduleV1<'_>,
) -> Vec<u8> {
    let limits = intent_limits();
    let source_limits = PhloSourceLimits {
        wire: limits.base.wire,
        resource_permissions: 1,
        authority_nodes: limits.base.authority_nodes,
    };
    let schedule_commitment = schedule
        .digest(PhloGenesisPolicy::LIMITS)
        .expect("the schedule digests");
    let mut sources = Vec::with_capacity(intent.sources.len());
    for source in &intent.sources {
        let resources = match source.resource {
            true => vec![PhloResourceKeyV1 {
                location: b"lane",
                class: 0,
                acquisition_terms: b"terms",
                authority: vec![PhloAuthorityNode::Unit],
            }],
            false => Vec::new(),
        };
        sources.push(
            PhloSourcePolicyV1::new(
                &source.custody,
                source.hold_cap,
                source.debit_cap,
                source.fee_permitted,
                resources,
                source_limits,
            )
            .expect("the source policy is valid"),
        );
    }
    let recipient = intent
        .sources
        .first()
        .map_or(&b"recipient"[..], |source| source.custody.as_slice());
    let quote_evidence = PhloQuoteEvidenceV2 {
        quote_id: [1; 32],
        network: b"test",
        shard: b"root",
        context_commitment: [2; 32],
        input_custody: b"input-purse",
        input_asset: b"INPUT",
        input_authority: b"input-owner",
        provider_custody: b"provider-purse",
        provider_authority: b"provider-owner",
        output_asset: b"REV",
        output_recipient: recipient,
        fee_recipient: b"fee-purse",
        schedule_commitment,
        valid_from: None,
        valid_until: None,
        use_policy: PhloQuoteUseV2::Once,
        max_output: 10,
        max_input_debit: 20,
        input_hold_cap: 30,
        provider_hold_cap: 15,
        rate_numerator: 3,
        rate_denominator: 2,
        fixed_input_fee: 2,
        input_scale: 1,
        output_scale: 1,
    }
    .encode(PhloWireLimits {
        total_bytes: limits.quote_evidence_bytes,
        field_bytes: limits.quote_evidence_bytes,
    })
    .expect("the quote evidence encodes");
    let conversion = match intent.conversion {
        IntentConversion::NoConversion => PhloConversionCompositionV3::NoConversion,
        IntentConversion::SeparatePrior => PhloConversionCompositionV3::SeparatePrior {
            accepted_trade: [5; 32],
            output_source_index: 0,
            output_asset: b"REV",
        },
        IntentConversion::AtomicQuote => PhloConversionCompositionV3::AtomicQuote {
            quote_commitment: quote_evidence_commitment(&quote_evidence),
            quote_evidence: &quote_evidence,
            output_source_index: 0,
            input_custody: b"input-purse",
            input_asset: b"INPUT",
            provider_custody: b"provider-purse",
            output_asset: b"REV",
            max_input_debit: U256::from_u64(20),
            max_output_debit: U256::from_u64(10),
            input_hold_cap: U256::from_u64(30),
            provider_hold_cap: U256::from_u64(15),
        },
    };
    let grant_uses = match intent.grant_use {
        true => vec![PhloFundingGrantUseV3 {
            source_index: 0,
            grant_id: b"grant",
            authority_version: 1,
            operation_id: [4; 32],
            max_draw: U256::ONE,
            cumulative_ceiling: U256::ONE,
            valid_from: None,
            valid_until: None,
        }],
        false => Vec::new(),
    };
    PhloFundingIntentV3 {
        base: PhloFundingIntentV1 {
            controls: PhloControlsV1 {
                limit: phlo_limit,
                price_ceiling: price,
                required_owner_ceilings: vec![price],
                permitted_schedules: vec![schedule.clone()],
            },
            schedule_commitment,
            total_exposure: intent.total_exposure,
            sources,
        },
        grant_uses,
        conversion,
    }
    .encode(limits)
    .expect("the funding intent encodes")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the wire form of a
// v6.1 offered envelope. Each member is a policy member, and the members marked true sign it, so
// they are its selected signers and the threshold (V61:306-338).
pub fn offered_proto(
    members: &[(&PrivateKey, bool)],
    time_stamp: i64,
    term: &str,
    phlo_limit: u64,
    phlo_price: u64,
    intent: &Intent,
) -> DeployDataProto {
    let price = U256::from_u64(phlo_price);
    let schedule = PhloScheduleV1 {
        actual_price: price,
        ..default_resource_schedule("root")
    };
    let funding = intent_bytes(intent, phlo_limit, price, &schedule);
    let body = DeployData {
        term: term.to_string(),
        language: "rholang".to_string(),
        time_stamp,
        valid_after_block_number: 0,
        shard_id: "root".to_string(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
        parameters: Vec::new(),
    };
    let payload = OfferedFundedDeploy::new(
        body,
        funding,
        i64::try_from(phlo_limit).expect("the phlo limit fits an i64"),
        price,
        offered_funded_v6_limits().envelope.payload,
    )
    .expect("the offered payload is valid");
    let mut cosigners = Vec::with_capacity(members.len());
    for (key, signs) in members {
        cosigners.push(Cosigner {
            pk: Secp256k1.to_public(key),
            sig: match signs {
                true => prost::bytes::Bytes::from_static(&[1]),
                false => prost::bytes::Bytes::new(),
            },
            sig_algorithm: Box::new(Secp256k1),
        });
    }
    let threshold = u32::try_from(members.iter().filter(|(_, signs)| *signs).count())
        .expect("a small signer count");
    let hash = Cosigned::envelope_signing_hash(&payload, &cosigners, threshold, &Secp256k1::name())
        .expect("the envelope hash computes");
    for (cosigner, (key, signs)) in cosigners.iter_mut().zip(members) {
        if *signs {
            cosigner.sig = Secp256k1.sign(&hash, &key.bytes).into();
        }
    }
    let signed = Cosigned::from_envelope_signed_data_threshold(payload, cosigners, threshold)
        .expect("the selected members sign the offer");
    OfferedFundedDeploy::to_proto(&signed).expect("a signed offer encodes")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 12 and 28; step 7): the decoded form of
// `offered_proto`.
pub fn offered_envelope(
    members: &[(&PrivateKey, bool)],
    time_stamp: i64,
    term: &str,
    phlo_limit: u64,
    phlo_price: u64,
    intent: &Intent,
) -> DeployEnvelope {
    DeployEnvelope::from_proto(
        offered_proto(members, time_stamp, term, phlo_limit, phlo_price, intent),
        offered_funded_v6_limits().envelope,
    )
    .expect("a v6.1 envelope")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): an envelope that every
// signer signs, with the exact intent of `payers`.
pub fn exact_envelope(
    signers: &[&PrivateKey],
    time_stamp: i64,
    term: &str,
    phlo_limit: u64,
    phlo_price: u64,
    payers: &[WalletOwner],
) -> DeployEnvelope {
    let mut members = Vec::with_capacity(signers.len());
    for signer in signers {
        members.push((*signer, true));
    }
    offered_envelope(
        &members,
        time_stamp,
        term,
        phlo_limit,
        phlo_price,
        &Intent::exact(payers, phlo_limit, phlo_price),
    )
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 12; step 7): the policy member index of
// `who` among `members`, which `rho:system:cosignerId:<i>` names (C-2): the canonical order of
// the v6.1 principals.
pub fn member_index(members: &[&PublicKey], who: &PublicKey) -> usize {
    let principal = |key: &PublicKey| {
        Cosigner {
            pk: key.clone(),
            sig: prost::bytes::Bytes::new(),
            sig_algorithm: Box::new(Secp256k1),
        }
        .principal_bytes_v61()
        .expect("a secp256k1 key is a v6.1 principal")
    };
    let own = principal(who);
    members.iter().filter(|key| principal(key) < own).count()
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, plan E.1): the input is a v6.1
// offered envelope that `from_envelope` reads. The replaced builder signed a legacy
// `construct_deploy::source_deploy` with the limit and the price on the body and called
// `GateInput::from_deploy(&deploy, Vec::new()).unwrap()`.
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the envelope signs the
// exact intent of its signer's wallet, the only paying wallet of a term that names no seal (B1).
// The line was `let envelope = crate::v6::v6_envelope(sec, ts, "Nil", limit, price);`.
fn input(sec: &PrivateKey, ts: i64, limit: u64, price: u64) -> GateInput {
    let owner = WalletOwner::from_public_key(&Secp256k1.to_public(sec))
        .expect("a secp256k1 key owns a wallet");
    let envelope = exact_envelope(&[sec], ts, "Nil", limit, price, &[owner]);
    GateInput::from_envelope(&envelope, Vec::new()).expect("a gate input")
}

#[tokio::test]
async fn the_gate_reads_wallets_natively_at_the_pre_state() {
    let rm = mk_runtime_manager("v6-gate", Some(Genesis::default_mergeable_tags_arc())).await;
    let (alice_sk, alice_pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let (bob_sk, _) = Secp256k1.new_key_pair();
    let (_, _, mut genesis) = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    genesis.version = PROTOCOL_V6;
    genesis.vaults = vec![Vault {
        vault_address: VaultAddress::from_public_key(&alice_pk).unwrap(),
        initial_balance: 10_000.into(),
    }];
    let block =
        Genesis::create_genesis_block_with_policy(&rm, &genesis, Some(&offered_v6_shard_policy()))
            .await
            .unwrap();
    let pre = &block.body.state.post_state_hash;
    let reader = StoreReader::at(&rm, pre).await.unwrap();

    let inputs = vec![
        input(&alice_sk, 1, 1_000, 4),
        input(&alice_sk, 2, 1_000, 4),
        input(&alice_sk, 3, 1_000, 4),
        input(&bob_sk, 4, 10, 1),
        input(&bob_sk, 5, 10, 0),
    ];
    let out = gate_block(&reader, &PhloLimitDemand, &inputs).unwrap();
    assert_eq!(out.admitted(), vec![true, true, false, false, true]);
    let alice = wallet_channel_id(&WalletOwner::from_public_key(&alice_pk).unwrap());
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, plan E.1): the amounts are
    // U256. The replaced amounts were the integers 8_000, 4_000, 2_000 and 10_000.
    assert_eq!(out.table.committed(&alice), U256::from_u64(8_000));
    assert_eq!(
        out.entries[2].verdict,
        Verdict::Refused(Refusal::InsufficientFunds {
            wallet: alice.clone(),
            need: U256::from_u64(4_000),
            have: U256::from_u64(2_000),
        })
    );
    assert_eq!(
        out.visible_balance(U256::from_u64(10_000), 1, &alice),
        Some(U256::from_u64(2_000))
    );

    let replay_reader = StoreReader::at(&rm, pre).await.unwrap();
    assert!(check_recorded(&replay_reader, &PhloLimitDemand, &inputs, &out.entries).is_ok());
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the control of the step-7
// gate tests. Each intent that the builder signs decodes with the limits of `meter::classify`, so
// the gate refuses such an envelope by one of its checks and not as an undecodable intent.
#[test]
fn each_intent_that_the_builder_signs_decodes_with_the_limits_of_classify() {
    let mut owners = Vec::with_capacity(2);
    for _ in 0..2 {
        let (_, key): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
        owners.push(WalletOwner::from_public_key(&key).expect("a secp256k1 key owns a wallet"));
    }
    let exact = Intent::exact(&owners, 1_000, 2);
    let mut shapes = Vec::with_capacity(6);
    shapes.push(exact.clone());
    let mut fee = exact.clone();
    fee.sources[0].fee_permitted = true;
    shapes.push(fee);
    let mut resource = exact.clone();
    resource.sources[0].resource = true;
    shapes.push(resource);
    let mut grant = exact.clone();
    grant.grant_use = true;
    shapes.push(grant);
    for conversion in [
        IntentConversion::SeparatePrior,
        IntentConversion::AtomicQuote,
    ] {
        let mut converted = exact.clone();
        converted.conversion = conversion;
        shapes.push(converted);
    }
    let price = U256::from_u64(2);
    let schedule = PhloScheduleV1 {
        actual_price: price,
        ..default_resource_schedule("root")
    };
    for intent in &shapes {
        let bytes = intent_bytes(intent, 1_000, price, &schedule);
        let decoded = PhloFundingIntentV3::decode(&bytes, intent_limits())
            .expect("the signed intent decodes");
        assert_eq!(decoded.base.sources.len(), intent.sources.len());
        assert_eq!(decoded.base.total_exposure, intent.total_exposure);
        assert_eq!(decoded.grant_uses.len(), usize::from(intent.grant_use));
        assert_eq!(
            matches!(
                decoded.conversion,
                PhloConversionCompositionV3::NoConversion
            ),
            intent.conversion == IntentConversion::NoConversion
        );
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the REV balances of a
// pre-state, read by the gate.
struct Balances(std::collections::HashMap<Vec<u8>, U256>);

impl WalletReader for Balances {
    fn balance(&self, owner: &WalletOwner) -> Result<U256, CasperError> {
        Ok(self
            .0
            .get(&wallet_channel_id(owner))
            .copied()
            .unwrap_or(U256::ZERO))
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): a signer and its wallet.
struct Member {
    sk: PrivateKey,
    owner: WalletOwner,
}

fn member() -> Member {
    let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
    let owner = WalletOwner::from_public_key(&pk).expect("a secp256k1 key owns a wallet");
    Member { sk, owner }
}

const LIMIT: u64 = 1_000;
const PRICE: u64 = 2;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the need of each paying
// wallet of a term that names no seal under `PhloLimitDemand`: the signed limit at the signed
// price.
fn need() -> U256 {
    U256::from_u64(PRICE)
        .mul_u64(LIMIT)
        .expect("the need is within range")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the gate input of an
// envelope that every member signs, with `intent`.
fn signed_input(members: &[&Member], ts: i64, intent: &Intent) -> GateInput {
    let mut signers = Vec::with_capacity(members.len());
    for member in members {
        signers.push((&member.sk, true));
    }
    let envelope = offered_envelope(&signers, ts, "Nil", LIMIT, PRICE, intent);
    GateInput::from_envelope(&envelope, Vec::new()).expect("a gate input")
}

fn exact(members: &[&Member]) -> Intent {
    let mut payers = Vec::with_capacity(members.len());
    for member in members {
        payers.push(member.owner.clone());
    }
    Intent::exact(&payers, LIMIT, PRICE)
}

fn balances(members: &[&Member]) -> Balances {
    let mut map = std::collections::HashMap::with_capacity(members.len());
    for member in members {
        map.insert(wallet_channel_id(&member.owner), U256::from_u64(10_000));
    }
    Balances(map)
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): the entries of one block,
// after the replay recomputed them from the same inputs.
fn gated(reader: &Balances, inputs: &[GateInput]) -> Vec<GateEntry> {
    let out = gate_block(reader, &PhloLimitDemand, inputs).expect("the gate runs");
    assert!(check_recorded(reader, &PhloLimitDemand, inputs, &out.entries).is_ok());
    out.entries
}

fn refused_with_zero_charge(entry: &GateEntry) -> bool {
    entry.verdict == Verdict::Refused(Refusal::InvalidTerms) && entry.commitments.is_empty()
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): `refused` is refused with
// zero charge, and its control `admitted`, which differs from it only in the checked datum, is
// admitted in the same block.
fn refused_beside_its_control(members: &[&Member], refused: &Intent, admitted: &Intent) {
    let entries = gated(&balances(members), &[
        signed_input(members, 1, refused),
        signed_input(members, 2, admitted),
    ]);
    assert!(refused_with_zero_charge(&entries[0]), "{:?}", entries[0]);
    assert_eq!(entries[1].verdict, Verdict::Admitted, "{:?}", entries[1]);
}

#[test]
fn the_gate_admits_an_exact_intent_and_commits_each_need() {
    let alice = member();
    let entries = gated(&balances(&[&alice]), &[signed_input(
        &[&alice],
        1,
        &exact(&[&alice]),
    )]);
    assert_eq!(entries[0].verdict, Verdict::Admitted);
    assert_eq!(entries[0].commitments, vec![Commitment {
        wallet: wallet_channel_id(&alice.owner),
        amount: need(),
    }]);
}

#[test]
fn the_gate_refuses_an_intent_with_a_source_that_does_not_pay() {
    let (alice, bob) = (member(), member());
    let mut extra = exact(&[&alice]);
    extra.sources.extend(exact(&[&bob]).sources);
    refused_beside_its_control(&[&alice], &extra, &exact(&[&alice]));
}

#[test]
fn the_gate_refuses_an_intent_that_misses_a_paying_wallet() {
    let (alice, bob) = (member(), member());
    refused_beside_its_control(&[&alice, &bob], &exact(&[&alice]), &exact(&[&alice, &bob]));
}

#[test]
fn the_gate_refuses_a_hold_cap_below_the_need() {
    let alice = member();
    let mut short = exact(&[&alice]);
    short.sources[0].hold_cap = need().checked_sub(U256::ONE).expect("the need is positive");
    refused_beside_its_control(&[&alice], &short, &exact(&[&alice]));
}

#[test]
fn the_gate_refuses_a_debit_cap_below_the_need() {
    let alice = member();
    let mut short = exact(&[&alice]);
    short.sources[0].debit_cap = need().checked_sub(U256::ONE).expect("the need is positive");
    refused_beside_its_control(&[&alice], &short, &exact(&[&alice]));
}

#[test]
fn the_gate_refuses_a_source_that_permits_a_fee() {
    let alice = member();
    let mut fee = exact(&[&alice]);
    fee.sources[0].fee_permitted = true;
    refused_beside_its_control(&[&alice], &fee, &exact(&[&alice]));
}

#[test]
fn the_gate_refuses_a_source_that_names_a_resource() {
    let alice = member();
    let mut resource = exact(&[&alice]);
    resource.sources[0].resource = true;
    refused_beside_its_control(&[&alice], &resource, &exact(&[&alice]));
}

#[test]
fn the_gate_refuses_an_intent_with_a_grant_use() {
    let alice = member();
    let mut grant = exact(&[&alice]);
    grant.grant_use = true;
    refused_beside_its_control(&[&alice], &grant, &exact(&[&alice]));
}

#[test]
fn the_gate_refuses_each_conversion() {
    for conversion in [
        IntentConversion::SeparatePrior,
        IntentConversion::AtomicQuote,
    ] {
        let alice = member();
        let mut converted = exact(&[&alice]);
        converted.conversion = conversion;
        refused_beside_its_control(&[&alice], &converted, &exact(&[&alice]));
    }
}

#[test]
fn the_gate_refuses_an_intent_with_no_source() {
    let alice = member();
    let mut empty = exact(&[&alice]);
    empty.sources.clear();
    refused_beside_its_control(&[&alice], &empty, &exact(&[&alice]));
}

#[test]
fn the_gate_refuses_an_exposure_below_the_signed_ceiling() {
    let alice = member();
    let mut low = exact(&[&alice]);
    low.total_exposure = need().checked_sub(U256::ONE).expect("the need is positive");
    refused_beside_its_control(&[&alice], &low, &exact(&[&alice]));
}

#[test]
fn an_undecodable_intent_is_refused_and_an_allocation_failure_is_an_error() {
    let alice = member();
    let reader = balances(&[&alice]);
    let mut undecodable = signed_input(&[&alice], 1, &exact(&[&alice]));
    undecodable.intent = FundingIntent::Undecodable;
    let entries = gated(&reader, std::slice::from_ref(&undecodable));
    assert!(refused_with_zero_charge(&entries[0]), "{:?}", entries[0]);
    let mut allocation = signed_input(&[&alice], 2, &exact(&[&alice]));
    allocation.intent = FundingIntent::AllocationFailed;
    assert!(gate_block(&reader, &PhloLimitDemand, &[allocation]).is_err());
}

#[test]
fn the_replay_recomputes_a_refusal_of_the_intent() {
    let alice = member();
    let reader = balances(&[&alice]);
    let mut fee = exact(&[&alice]);
    fee.sources[0].fee_permitted = true;
    let inputs = [signed_input(&[&alice], 1, &fee)];
    let out = gate_block(&reader, &PhloLimitDemand, &inputs).expect("the gate runs");
    assert!(refused_with_zero_charge(&out.entries[0]));
    let mut forged = out.entries.clone();
    forged[0].verdict = Verdict::Admitted;
    forged[0].commitments = vec![Commitment {
        wallet: wallet_channel_id(&alice.owner),
        amount: need(),
    }];
    assert!(check_recorded(&reader, &PhloLimitDemand, &inputs, &forged).is_err());
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 28; step 7): on protocol 6 the node CLI
// signs an exact intent, which passes B1.
// Changed by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the
// owner-direct intent retires with its builder, so the test no longer signs it. Its refusal is the
// refusal of an intent that misses a paying wallet, which
// the_gate_refuses_an_intent_that_misses_a_paying_wallet and
// the_gate_refuses_an_intent_with_a_source_that_does_not_pay check. It was:
// sed -n '709,769p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__v6__gate_spec.rs
#[test]
fn the_cli_intent_on_protocol_6_passes_b1() {
    let alice = member();
    let params = DeployParams {
        phlo_limit: i64::try_from(LIMIT).expect("the limit fits an i64"),
        phlo_price: PRICE.into(),
        valid_after_block: 0,
        shard_id: "root".to_string(),
    };
    let cli = DeployRuntime::signed_deploy("Nil".to_string(), &params, &alice.sk, 1)
        .expect("the CLI signs the deploy");
    let envelope = DeployEnvelope::from_proto(cli, offered_funded_v6_limits().envelope)
        .expect("a v6.1 envelope");
    let inputs = vec![GateInput::from_envelope(&envelope, Vec::new()).expect("a gate input")];
    assert_eq!(
        inputs[0].intent,
        FundingIntent::Signed(SignedIntent {
            sources: vec![SignedSource {
                wallet: wallet_channel_id(&alice.owner),
                hold_cap: need(),
                debit_cap: need(),
                fee_permitted: false,
                resources: 0,
            }],
            grant_uses: 0,
            converts: false,
            total_exposure: need(),
        })
    );
    let entries = gated(&balances(&[&alice]), &inputs);
    assert_eq!(entries[0].verdict, Verdict::Admitted, "{:?}", entries[0]);
    assert_eq!(entries[0].commitments, vec![Commitment {
        wallet: wallet_channel_id(&alice.owner),
        amount: need(),
    }]);
}

// Added by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29): the node CLI
// refuses a resource schedule of another protocol, for which it signed the owner-direct offer
// before.
#[test]
fn the_cli_refuses_a_schedule_of_another_protocol() {
    let alice = member();
    let schedule = PhloScheduleV1 {
        protocol_version: 5,
        ..default_resource_schedule("root")
    };
    let body = DeployData {
        term: "Nil".to_string(),
        language: "rholang".to_string(),
        time_stamp: 2,
        valid_after_block_number: 0,
        shard_id: "root".to_string(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
        parameters: Vec::new(),
    };
    let error = DeployRuntime::offer(&alice.sk, body, LIMIT, U256::from_u64(PRICE), &schedule)
        .expect_err("a protocol-5 schedule is refused");
    assert!(
        error.to_string().contains("accepts only protocol 6 offers"),
        "{error}"
    );
}

// Moved by the ca-canary merge of 2026-11-28 (D.3; the user's ruling of 2026-11-29) from the
// owner-direct offer test `an_owner_direct_offer_refuses_a_ceiling_above_2_pow_256_minus_1`
// (owner_offer.rs): the exact offer of the node CLI refuses a REV ceiling, the limit times the
// price, above 2^256-1, and it signs the highest ceiling whose fixed fee keeps the maximum charge
// at 2^256-1 (window step 5, fix F13).
#[test]
fn the_cli_offer_refuses_a_ceiling_above_2_pow_256_minus_1() {
    let alice = member();
    let schedule = default_resource_schedule("root");
    let body = || DeployData {
        term: "Nil".to_string(),
        language: "rholang".to_string(),
        time_stamp: 3,
        valid_after_block_number: 0,
        shard_id: "root".to_string(),
        expiration_timestamp: None,
        authority_presentations: Vec::new(),
        parameters: Vec::new(),
    };
    let half = U256::MAX
        .div_rem_u64(std::num::NonZeroU64::new(2).expect("2 is nonzero"))
        .0;
    let two_to_the_255 = half
        .checked_add(U256::ONE)
        .expect("2^255 is a token amount");
    for (phlo_limit, phlo_price) in [(u64::MAX, U256::MAX), (2, two_to_the_255), (3, half)] {
        let error = DeployRuntime::offer(&alice.sk, body(), phlo_limit, phlo_price, &schedule)
            .expect_err("a ceiling above 2^256-1 is refused");
        assert!(
            error.to_string().contains("the REV ceiling overflows"),
            "{error}"
        );
    }
    // Changed by the ca-canary merge of 2026-11-28 (D.3; window step 5, fix F13): the exact offer
    // signs an offered payload, whose maximum charge is the ceiling plus the fixed one-unit fee
    // (models signed_phlo_deploy/offered.rs `OfferedFundedDeploy::new`, dev merge DR-138 item 22).
    // The ceiling 2^256-1 is refused there, and the highest ceiling at limit 1 is 2^256-2. The
    // owner-direct offer that the test came from signed the ceiling 2^256-1. It was:
    // DeployRuntime::offer(&alice.sk, body(), 1, U256::MAX, &schedule)
    //     .expect("the ceiling 2^256-1 of the price 2^256-1 at limit 1 is signed");
    let error = DeployRuntime::offer(&alice.sk, body(), 1, U256::MAX, &schedule)
        .expect_err("the ceiling 2^256-1 and the fee are above 2^256-1");
    assert!(
        error
            .to_string()
            .contains("offered maximum charge exceeds 2^256-1"),
        "{error}"
    );
    let highest = U256::MAX
        .checked_sub(U256::ONE)
        .expect("2^256-2 is a token amount");
    DeployRuntime::offer(&alice.sk, body(), 1, highest, &schedule)
        .expect("the ceiling 2^256-2 of the price 2^256-2 at limit 1 is signed");
}
