use std::num::NonZeroU64;

use shared::rust::token_amount::TokenAmount;
use shared::rust::u256::U256;

use super::*;

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 token amount. It
// was `price: u64`.
fn price_wire(price: U256) -> prost::bytes::Bytes {
    TokenAmount::from(price).to_wire().to_vec().into()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 token amount (it was
// `price: i64`), and the funding is the V3 intent of `standard_offered_funding` (it was the base
// record `funding(10, 3, 30)`, which the offered decode now refuses, decision 2).
fn offered(limit: i64, price: U256) -> OfferedFundedDeploy {
    OfferedFundedDeploy::new(body(), standard_offered_funding(), limit, price, limits()).unwrap()
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the largest amounts that a doubled or a
// single charge may reach: 2^255 - 1 and 2^256 - 2.
fn half_of_the_token_maximum() -> U256 {
    U256::MAX
        .div_rem_u64(NonZeroU64::new(2).expect("two is not zero"))
        .0
}

fn one_below_the_token_maximum() -> U256 {
    U256::MAX
        .checked_sub(U256::ONE)
        .expect("the token maximum is above zero")
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the REV ceiling is a U256 token amount.
// The test was `offered(17, 7).rev_ceiling(11) == 130` and an overflow of
// `offered(i64::MAX, i64::MAX).rev_ceiling(u128::MAX)`; the overflow cases now sit at the token
// maximum: a product above it, a sum one above it, and a sum equal to it.
#[test]
fn offered_rev_ceiling_includes_the_separate_fee() {
    assert_eq!(
        offered(17, amount(7)).rev_ceiling(amount(11)).unwrap(),
        amount(130)
    );
    assert!(offered(i64::MAX, U256::MAX)
        .rev_ceiling(U256::ZERO)
        .is_err());
    assert_eq!(
        offered(1, U256::MAX).rev_ceiling(U256::ZERO).unwrap(),
        U256::MAX
    );
    assert!(offered(1, U256::MAX).rev_ceiling(U256::ONE).is_err());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the receipt amounts, the
// funding-case amounts, the price and the REV amounts of the evidence are U256 token amounts made
// from the same literals, and the retired version 0x0006_0003 is refused with its explicit
// message (decision 4).
#[test]
fn offered_processed_wire_preserves_signed_envelope_and_rejects_changed_cost() {
    use std::num::NonZeroUsize;

    use crate::rhoapi::PCost;
    use crate::rust::casper::protocol::casper_message::ProcessedUserDeploy;
    use crate::rust::casper::protocol::offered_processed_deploy::OfferedProcessedDeploy;
    use crate::rust::cost_protocol_limits::offered_funded_v6_limits;
    use crate::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeLimits};
    use crate::rust::native_cost_evidence::{
        NativeCostEvidenceV1, NativeCostFailureClass, NativeFundingCaseSource, NativeFundingCaseV1,
        NativeFundingObligation, NativePrepaidDeltaV1,
    };
    use crate::rust::native_wallet_receipt::{
        NativeWalletReceiptLimits, NativeWalletReceiptRow, NativeWalletReceiptV1,
    };
    use crate::rust::phlo_wire::PhloWireLimits;

    let envelope_limits = DeployEnvelopeLimits {
        payload: limits(),
        members: NonZeroUsize::new(4).unwrap(),
    };
    let evidence_limits = PhloWireLimits {
        total_bytes: 4096,
        field_bytes: 1024,
    };
    let envelope = DeployEnvelope::from_proto(
        OfferedFundedDeploy::to_proto(&signed_offer(10, amount(2))).unwrap(),
        envelope_limits,
    )
    .unwrap();
    let commitment: [u8; 32] = envelope.identity().as_bytes().try_into().unwrap();
    let wallet_receipt = NativeWalletReceiptV1 {
        rows: vec![NativeWalletReceiptRow {
            address: b"purse",
            resource_rev: amount(14),
            fee_rev: U256::ONE,
            post_balance: amount(100),
        }],
        resource_rev: amount(14),
        fee_rev: U256::ONE,
    }
    .encode(NativeWalletReceiptLimits {
        wire: evidence_limits,
        payers: 4,
    })
    .unwrap();
    let section_limits = offered_funded_v6_limits();
    let funding_case = NativeFundingCaseV1 {
        sources: vec![NativeFundingCaseSource {
            custody: b"purse",
            capacity: amount(100),
            exposure_limit: amount(100),
            debit_limit: amount(100),
            hold: amount(15),
            debit: amount(15),
            fee: U256::ONE,
            refund: U256::ZERO,
        }],
        obligations: vec![NativeFundingObligation {
            key: b"cost",
            quantity: 1,
            amount: amount(15),
        }],
        eligible: vec![vec![true]],
        assignment: vec![vec![amount(15)]],
        resource_next_cursor: Some(0),
        fee_next_cursor: Some(0),
        resource_unrestricted: true,
        resource_restriction_witness: None,
        possible_fee_payers: vec![true],
    }
    .encode(section_limits.funding_case)
    .unwrap();
    let prepaid_delta = NativePrepaidDeltaV1 {
        draws: Vec::new(),
        births: Vec::new(),
        replacements: Vec::new(),
    }
    .encode(section_limits.prepaid_delta)
    .unwrap();
    let evidence_record = NativeCostEvidenceV1 {
        wallet_settlement_log_events: 0,
        envelope_commitment: commitment,
        genesis_policy_commitment: [1; 32],
        schedule_commitment: [2; 32],
        original_funding_root: [3; 32],
        settlement_runtime_root: [4; 32],
        post_state_root: [5; 32],
        phlo_used: 7,
        fresh_phlo: 7,
        retained_phlo: 0,
        phlo_limit: 10,
        phlo_price: amount(2),
        fee_rev: U256::ONE,
        // Added by G3 (DR-135, S7): no owner funding.
        owner_phlo: 0,
        owner_rev: U256::ZERO,
        failure_class: NativeCostFailureClass::Success,
        budget_recording: b"budget",
        operation_journal: b"journal",
        funding_case: &funding_case,
        prepaid_delta: &prepaid_delta,
        wallet_settlement: &wallet_receipt,
    };
    let evidence = evidence_record.encode(evidence_limits).unwrap();
    let processed = OfferedProcessedDeploy::new(
        envelope,
        PCost { cost: 7 },
        Vec::new(),
        false,
        evidence,
        evidence_limits,
    )
    .unwrap();
    let proto = processed.to_proto(evidence_limits).unwrap();
    assert_eq!(
        OfferedProcessedDeploy::from_proto(proto.clone(), envelope_limits, evidence_limits)
            .unwrap(),
        processed
    );
    let decoded = ProcessedUserDeploy::from_proto(proto.clone()).unwrap();
    assert!(decoded.as_offered().is_some());
    assert_eq!(decoded.identity_bytes(), processed.identity_bytes());
    assert_eq!(decoded.to_proto(), proto);
    let mut oversized = proto.clone();
    oversized.native_cost_evidence =
        Some(vec![0; offered_funded_v6_limits().evidence.total_bytes + 1].into());
    assert!(ProcessedUserDeploy::from_proto(oversized).is_err());
    let mut malformed_wallet = evidence_record.clone();
    malformed_wallet.wallet_settlement = b"malformed";
    let mut malformed = proto.clone();
    malformed.native_cost_evidence = Some(malformed_wallet.encode(evidence_limits).unwrap().into());
    assert!(ProcessedUserDeploy::from_proto(malformed).is_err());
    let mut malformed_case = evidence_record.clone();
    malformed_case.funding_case = b"malformed";
    let mut malformed = proto.clone();
    malformed.native_cost_evidence = Some(malformed_case.encode(evidence_limits).unwrap().into());
    assert!(ProcessedUserDeploy::from_proto(malformed).is_err());
    let mut malformed_delta = evidence_record.clone();
    malformed_delta.prepaid_delta = b"malformed";
    let mut malformed = proto.clone();
    malformed.native_cost_evidence = Some(malformed_delta.encode(evidence_limits).unwrap().into());
    assert!(ProcessedUserDeploy::from_proto(malformed).is_err());
    let mismatched_wallet = NativeWalletReceiptV1 {
        rows: vec![NativeWalletReceiptRow {
            address: b"purse",
            resource_rev: amount(13),
            fee_rev: U256::ONE,
            post_balance: amount(100),
        }],
        resource_rev: amount(13),
        fee_rev: U256::ONE,
    }
    .encode(NativeWalletReceiptLimits {
        wire: evidence_limits,
        payers: 4,
    })
    .unwrap();
    let mut mismatched_evidence = evidence_record;
    mismatched_evidence.wallet_settlement = &mismatched_wallet;
    let mut mismatched = proto.clone();
    mismatched.native_cost_evidence =
        Some(mismatched_evidence.encode(evidence_limits).unwrap().into());
    assert!(ProcessedUserDeploy::from_proto(mismatched).is_err());
    let mut retired = proto.clone();
    retired
        .deploy
        .as_mut()
        .unwrap()
        .authorization_v61
        .as_mut()
        .unwrap()
        .format_version = RETIRED_OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION;
    assert_eq!(
        ProcessedUserDeploy::from_proto(retired).map(|_| ()),
        Err(
            "offered-funded authorization 0x0006_0003 is retired; sign 0x0006_0004 (uint256 \
             phloPrice)"
                .to_string()
        )
    );
    let mut changed = proto;
    changed.cost = Some(PCost { cost: 8 });
    assert!(OfferedProcessedDeploy::from_proto(changed, envelope_limits, evidence_limits).is_err());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price was `price: i64`.
fn signed_offer(limit: i64, price: U256) -> Cosigned<OfferedFundedDeploy> {
    Cosigned::create_single_envelope(
        offered(limit, price),
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&[1; 32]),
    )
    .unwrap()
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the offered path decodes only the V3
// intent (decision 2), so the base record that this test still accepted is refused; the test below
// checks V3 acceptance and the refusals. It was:
// #[test]
// fn offered_envelope_accepts_canonical_v2_funding_without_changing_v1() {
//     use crate::rust::phlo_intent::{
//         PhloConversionCompositionV2, PhloFundingIntentV1, PhloFundingIntentV2,
//         PhloFundingIntentV2Limits,
//     };
//
//     let original = funding(10, 3, 30);
//     let base = PhloFundingIntentV1::decode(&original, limits().funding).unwrap();
//     let v2_limits = PhloFundingIntentV2Limits {
//         wire: limits().funding.wire,
//         base: limits().funding,
//         grant_uses: limits().funding.wire.total_bytes / 8,
//         grant_id_bytes: limits().funding.wire.field_bytes,
//         quote_evidence_bytes: limits().funding.wire.field_bytes,
//     };
//     let v2 = PhloFundingIntentV2 {
//         base,
//         grant_uses: Vec::new(),
//         conversion: PhloConversionCompositionV2::NoConversion,
//     }
//     .encode(v2_limits)
//     .unwrap();
//     let envelope = Cosigned::create_single_envelope(
//         OfferedFundedDeploy::new(body(), v2, 10, 2, limits()).unwrap(),
//         Box::new(Secp256k1),
//         PrivateKey::from_bytes(&[1; 32]),
//     )
//     .unwrap();
//     let wire = OfferedFundedDeploy::to_proto(&envelope).unwrap();
//     assert_eq!(
//         OfferedFundedDeploy::from_proto(wire, limits()).unwrap(),
//         envelope
//     );
//     assert_eq!(
//         OfferedFundedDeploy::from_proto(
//             OfferedFundedDeploy::to_proto(&signed_offer(10, 2)).unwrap(),
//             limits(),
//         )
//         .unwrap(),
//         signed_offer(10, 2),
//     );
// }

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the offered decode accepts a canonical V3
// intent and refuses a bare base record, a V1 record and a V2 envelope by their domains
// (decision 2).
#[test]
fn offered_envelope_accepts_only_canonical_v3_funding() {
    use crate::rust::phlo_wire::PhloWireDecoder;

    let envelope = signed_offer(10, amount(2));
    let wire = OfferedFundedDeploy::to_proto(&envelope).unwrap();
    assert_eq!(
        OfferedFundedDeploy::from_proto(wire, limits()).unwrap(),
        envelope
    );
    let refused = Err("unsupported phlo funding-intent format domain".to_string());
    assert_eq!(
        OfferedFundedDeploy::new(body(), funding(10, 3, 30), 10, amount(2), limits()),
        refused
    );
    let v3 = standard_offered_funding();
    let mut decoder = PhloWireDecoder::new(&v3, limits().funding.wire).unwrap();
    let mut outer = Vec::new();
    while !decoder.remaining().is_empty() {
        outer.push(decoder.bytes().unwrap());
    }
    assert_eq!(outer.len(), 4);
    for domain in [
        b"f1r3node:phlo-funding-intent:v1".as_slice(),
        b"f1r3node:phlo-funding-intent:v2".as_slice(),
    ] {
        let mut old = PhloWireEncoder::new(limits().funding.wire);
        old.bytes(domain).unwrap();
        for field in &outer[1..] {
            old.bytes(field).unwrap();
        }
        assert_eq!(
            OfferedFundedDeploy::new(body(), old.into_bytes(), 10, amount(2), limits()),
            refused
        );
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the decode refuses an offer whose signed
// maximum charge, phloLimit times the price ceiling plus the fixed one-unit fee, exceeds the
// token maximum 2^256 - 1 (R1, D8). Each boundary is accepted at exactly the token maximum and
// refused one unit above it, by `new` and through `from_proto`, where the payload check runs
// before the signature check.
#[test]
fn offered_decode_bounds_the_signed_maximum_charge_by_the_token_maximum() {
    let refused: Result<(), String> = Err("offered maximum charge exceeds 2^256-1".to_string());
    let half = half_of_the_token_maximum();
    let above_half = half
        .checked_add(U256::ONE)
        .expect("2^255 is a token amount");
    for (limit, ceiling, admitted) in [
        (0, U256::MAX, true),
        (1, one_below_the_token_maximum(), true),
        (1, U256::MAX, false),
        (2, half, true),
        (2, above_half, false),
        (
            u64::try_from(i64::MAX).expect("i64::MAX is nonnegative"),
            amount(3),
            true,
        ),
    ] {
        let funding = offered_funding(limit, ceiling, amount(30));
        let phlo_limit = i64::try_from(limit).expect("the test limits fit the signed range");
        let offer =
            OfferedFundedDeploy::new(body(), funding.clone(), phlo_limit, amount(2), limits());
        if admitted {
            assert!(offer.is_ok(), "limit {limit}, ceiling {ceiling}");
        } else {
            assert_eq!(
                offer.map(|_| ()),
                refused,
                "limit {limit}, ceiling {ceiling}"
            );
        }
    }
    let admitted = Cosigned::create_single_envelope(
        OfferedFundedDeploy::new(
            body(),
            offered_funding(1, one_below_the_token_maximum(), amount(30)),
            1,
            amount(2),
            limits(),
        )
        .unwrap(),
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&[1; 32]),
    )
    .unwrap();
    let proto = OfferedFundedDeploy::to_proto(&admitted).unwrap();
    assert_eq!(
        OfferedFundedDeploy::from_proto(proto.clone(), limits()).unwrap(),
        admitted
    );
    let mut changed = proto;
    changed.funding_intent = Some(offered_funding(1, U256::MAX, amount(30)).into());
    assert_eq!(
        OfferedFundedDeploy::from_proto(changed, limits()).map(|_| ()),
        refused
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the payload tag was [0, 3], the version
// bytes were [0, 6, 0, 3], and the price was the 8-byte word `2u64.to_be_bytes()`; it is the
// 32-byte word of the U256 price.
#[test]
fn offered_payload_matches_independent_framing_and_both_version_separations() {
    let data = offered(10, amount(2));
    let mut expected = vec![0, 4];
    for field in [
        b"f1r3node:offered-funded-deploy-intent:v1".as_slice(),
        &[0, 6, 0, 4],
        body().envelope_intent_v61().unwrap().as_slice(),
        data.funding_intent(),
        &10u64.to_be_bytes(),
        &amount(2).to_be_bytes(),
    ] {
        expected.extend_from_slice(&(field.len() as u64).to_be_bytes());
        expected.extend_from_slice(field);
    }
    assert_eq!(data.envelope_intent_v61().unwrap(), expected);
    assert_ne!(expected, funded().envelope_intent_v61().unwrap());
    assert_ne!(expected, body().envelope_intent_v61().unwrap());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price is a U256 token amount, so
// the signed prices range over 0, 1, 2^64, 2^128 and 2^256 - 1 (they were 0, 1 and i64::MAX), a
// negative price cannot be written, and the prices above i64::MAX that were refused (i64::MAX + 1,
// u64::MAX and 32 bytes of 0xFF) are accepted amounts; the refused prices are the wire words whose
// width is not 32 bytes.
#[test]
fn offered_scalars_retain_original_protobuf_tags_and_numeric_boundaries() {
    // Changed by the dev merge of 2026-11-18 (P-PRICE, DR-138): `phloPrice` is
    // dev's 32-byte big-endian `TokenAmount` in field 15.
    // let proto = DeployDataProto {
    //     phlo_price: 2,
    //     phlo_limit: 10,
    //     ..Default::default()
    // };
    // assert_eq!(proto.encode_to_vec(), [0x38, 2, 0x40, 10]);
    let proto = DeployDataProto {
        phlo_price: price_wire(amount(2)),
        phlo_limit: 10,
        ..Default::default()
    };
    let mut expected_wire = vec![0x40, 10, 0x7A, 32];
    expected_wire.extend_from_slice(&[0; 31]);
    expected_wire.push(2);
    assert_eq!(proto.encode_to_vec(), expected_wire);
    let two_to_the_64 = U256::from_u128(1 << 64);
    let two_to_the_128 = U256::from_u128(u128::MAX)
        .checked_add(U256::ONE)
        .expect("2^128 is a token amount");
    for limit in [0, 1, i64::MAX] {
        for price in [
            U256::ZERO,
            U256::ONE,
            two_to_the_64,
            two_to_the_128,
            U256::MAX,
        ] {
            let envelope = signed_offer(limit, price);
            let proto = OfferedFundedDeploy::to_proto(&envelope).unwrap();
            assert_eq!(proto.phlo_limit, limit);
            assert_eq!(proto.phlo_price, price_wire(price));
            let wire = proto.encode_to_vec();
            let decoded = OfferedFundedDeploy::from_proto(
                DeployDataProto::decode(wire.as_slice()).unwrap(),
                limits(),
            )
            .unwrap();
            assert_eq!(decoded, envelope);
        }
    }
    for invalid in [i64::MIN, -1] {
        assert!(OfferedFundedDeploy::new(
            body(),
            standard_offered_funding(),
            invalid,
            U256::ONE,
            limits()
        )
        .is_err());
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): a U256 price cannot be
        // negative. This assertion was:
        // assert!(
        //     OfferedFundedDeploy::new(body(), funding(10, 3, 30), 10, invalid, limits()).is_err()
        // );
    }
    let proto = OfferedFundedDeploy::to_proto(&signed_offer(10, amount(2))).unwrap();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): these three wire prices were
    // refused because they exceed i64::MAX; they are accepted amounts now:
    // let above_signed_range = u64::try_from(i64::MAX).expect("i64::MAX is nonnegative") + 1;
    // price_wire(above_signed_range),
    // price_wire(u64::MAX),
    // vec![0xFF; 32].into(),
    let mut short = vec![0; 31];
    short.push(2);
    let mut long = vec![0; 32];
    long.push(2);
    for invalid in [
        prost::bytes::Bytes::new(),
        vec![0; 8].into(),
        short[1..].to_vec().into(),
        long.into(),
    ] {
        let mut changed = proto.clone();
        changed.phlo_price = invalid;
        assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
    }
}

#[test]
fn offered_authorization_rejects_each_scalar_bit_mutation() {
    let proto = OfferedFundedDeploy::to_proto(&signed_offer(10, amount(2))).unwrap();
    for bit in 0..64 {
        let mut changed = proto.clone();
        changed.phlo_limit ^= 1i64 << bit;
        assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
        // Changed by the dev merge of 2026-11-18 (P-PRICE, DR-138): the price
        // is 256 bits on the wire, so the loop below flips each of them.
        // let mut changed = proto.clone();
        // changed.phlo_price ^= 1i64 << bit;
        // assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
    }
    assert_eq!(proto.phlo_price.len(), 32);
    for bit in 0..256 {
        let mut price = proto.phlo_price.to_vec();
        price[bit / 8] ^= 1 << (bit % 8);
        let mut changed = proto.clone();
        changed.phlo_price = price.into();
        assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
    }
}

#[test]
fn offered_authorization_rejects_body_funding_identity_and_mixed_authorization_changes() {
    let proto = OfferedFundedDeploy::to_proto(&signed_offer(10, amount(2))).unwrap();
    for index in 0..proto.funding_intent.as_ref().unwrap().len() {
        let mut changed = proto.clone();
        let mut funding = changed.funding_intent.take().unwrap().to_vec();
        funding[index] ^= 1;
        changed.funding_intent = Some(funding.into());
        assert!(
            OfferedFundedDeploy::from_proto(changed, limits()).is_err(),
            "funding byte {index}"
        );
    }
    let mut changed = proto.clone();
    changed.term.push(' ');
    assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
    let mut changed = proto.clone();
    changed.deploy_id = vec![0; 32].into();
    assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
    let mut changed = proto.clone();
    changed.sig = vec![1].into();
    assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
    for funding in [None, Some(Vec::new().into())] {
        let mut changed = proto.clone();
        changed.funding_intent = funding;
        assert!(OfferedFundedDeploy::from_proto(changed, limits()).is_err());
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the zero price is U256::ZERO, and the
// retired version 0x0006_0003 joins the refused versions.
#[test]
fn offered_formats_cannot_be_transplanted_or_downgraded() {
    let proto = OfferedFundedDeploy::to_proto(&signed_offer(0, U256::ZERO)).unwrap();
    assert!(DeployData::decode(proto.encode_to_vec()).is_err());
    assert!(DeployData::from_proto(proto.clone()).is_err());
    assert!(DeployData::from_proto_cosigned_legacy(proto.clone()).is_err());
    assert!(DeployData::from_proto_cosigned(proto.clone()).is_err());
    assert!(FundedDeploy::from_proto(proto.clone(), limits()).is_err());
    for version in [0, 1, 0x0006_0001, 0x0006_0002, 0x0006_0003, u32::MAX] {
        let mut changed = proto.clone();
        changed.authorization_v61.as_mut().unwrap().format_version = version;
        assert!(OfferedFundedDeploy::from_proto(changed.clone(), limits()).is_err());
        assert!(FundedDeploy::from_proto(changed.clone(), limits()).is_err());
        changed.funding_intent = None;
        assert!(DeployData::from_proto_cosigned(changed).is_err());
    }
    let mut old_funded = FundedDeploy::to_proto(&signed()).unwrap();
    old_funded
        .authorization_v61
        .as_mut()
        .unwrap()
        .format_version = OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION;
    assert!(OfferedFundedDeploy::from_proto(old_funded, limits()).is_err());
    let old_body = Cosigned::create_single_envelope(
        body(),
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&[1; 32]),
    )
    .unwrap();
    let mut transplanted = DeployData::to_proto_cosigned(&old_body);
    transplanted
        .authorization_v61
        .as_mut()
        .unwrap()
        .format_version = OFFERED_FUNDED_DEPLOY_AUTHORIZATION_VERSION;
    transplanted.funding_intent = proto.funding_intent;
    assert!(OfferedFundedDeploy::from_proto(transplanted, limits()).is_err());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the wire prices are made from U256
// amounts with the same values.
#[test]
fn existing_decoders_reject_added_unsigned_offer_scalars() {
    let old_body = Cosigned::create_single_envelope(
        body(),
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&[1; 32]),
    )
    .unwrap();
    let legacy = Signed::create(
        body(),
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&[1; 32]),
    )
    .unwrap();
    for original in [
        DeployData::to_proto_cosigned(&old_body),
        DeployData::to_proto(legacy),
    ] {
        // Changed by the dev merge of 2026-11-18 (P-PRICE, DR-138): a price is
        // present when its bytes are not empty. A 32-byte zero is present.
        // for (limit, price) in [(1, 0), (0, 1), (-1, 0), (0, -1), (i64::MAX, i64::MAX)] {
        for (limit, price) in [
            (1, prost::bytes::Bytes::new()),
            (0, price_wire(U256::ONE)),
            (-1, prost::bytes::Bytes::new()),
            (0, price_wire(U256::ZERO)),
            (0, vec![0xFF; 32].into()),
            (i64::MAX, price_wire(amount(u64::MAX))),
        ] {
            let mut proto = original.clone();
            proto.phlo_limit = limit;
            proto.phlo_price = price.clone();
            assert!(DeployData::decode(proto.encode_to_vec()).is_err());
            assert!(DeployData::from_proto(proto.clone()).is_err());
            assert!(DeployData::from_proto_cosigned_legacy(proto.clone()).is_err());
            assert!(DeployData::from_proto_cosigned(proto).is_err());
            let mut funded = FundedDeploy::to_proto(&signed()).unwrap();
            funded.phlo_limit = limit;
            funded.phlo_price = price;
            assert!(FundedDeploy::from_proto(funded, limits()).is_err());
        }
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the full-width price is U256::MAX (it
// was i64::MAX), and the funding is the V3 intent of `standard_offered_funding` (it was
// `funding(10, 3, 30)`).
#[test]
fn offered_byte_limits_include_both_scalars_and_full_signing_payload() {
    let envelope = signed_offer(i64::MAX, U256::MAX);
    let proto = OfferedFundedDeploy::to_proto(&envelope).unwrap();
    let mut bounded = limits();
    bounded.deploy_bytes = proto.encoded_len();
    assert!(OfferedFundedDeploy::from_proto(proto.clone(), bounded).is_ok());
    bounded.deploy_bytes -= 1;
    assert!(OfferedFundedDeploy::from_proto(proto, bounded).is_err());
    bounded = limits();
    bounded.signing.total_bytes = envelope.data.envelope_intent_v61().unwrap().len();
    assert!(OfferedFundedDeploy::new(
        body(),
        standard_offered_funding(),
        i64::MAX,
        U256::MAX,
        bounded
    )
    .is_ok());
    bounded.signing.total_bytes -= 1;
    assert!(OfferedFundedDeploy::new(
        body(),
        standard_offered_funding(),
        i64::MAX,
        U256::MAX,
        bounded
    )
    .is_err());
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price ranges over the full
    // U256 width (it was `0i64..=i64::MAX`), and the altered price flips its lowest bit (it was
    // `price ^ 1`).
    #[test]
    fn full_width_offers_bind_identity_and_round_trip(
        limit in 0i64..=i64::MAX,
        price in any::<[u8; 32]>().prop_map(U256::from_be_bytes),
    ) {
        let envelope = signed_offer(limit, price);
        let altered = signed_offer(limit, low_bit_flipped(price));
        prop_assert_ne!(envelope.envelope_commitment().unwrap(), altered.envelope_commitment().unwrap());
        let proto = OfferedFundedDeploy::to_proto(&envelope).unwrap();
        prop_assert_eq!(OfferedFundedDeploy::from_proto(proto, limits()).unwrap(), envelope);
    }
}

#[test]
fn offered_threshold_preserves_arbitrary_member_counts_and_exact_witness_selection() {
    for count in [1usize, 3, 17, 65] {
        let envelope = threshold_envelope(offered(10, amount(2)), count);
        let proto = OfferedFundedDeploy::to_proto(&envelope).unwrap();
        assert_eq!(
            proto.authorization_v61.as_ref().unwrap().witnesses.len(),
            count.div_ceil(2)
        );
        assert_eq!(
            OfferedFundedDeploy::from_proto(proto, limits()).unwrap(),
            envelope
        );
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the substituted wire price is made from
// the U256 amount 1.
#[test]
fn offered_ethereum_signatures_bind_the_same_offer_fields() {
    let envelope = Cosigned::create_single_envelope(
        offered(10, amount(2)),
        Box::new(Secp256k1Eth),
        PrivateKey::from_bytes(&[1; 32]),
    )
    .unwrap();
    let mut proto = OfferedFundedDeploy::to_proto(&envelope).unwrap();
    assert_eq!(
        OfferedFundedDeploy::from_proto(proto.clone(), limits()).unwrap(),
        envelope
    );
    proto.phlo_price = price_wire(U256::ONE);
    assert!(OfferedFundedDeploy::from_proto(proto, limits()).is_err());
}
