// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the tests check the V3 intent,
// which replaced V2 (decision 2, lead decision L4). Every V2 name became its V3 name
// (PhloFundingIntentV2, PhloFundingIntentV2Error, PhloFundingIntentV2Limits, PhloFundingGrantUseV2,
// PhloConversionCompositionV2 and PHLO_FUNDING_INTENT_V2_DOMAIN), and every test named `v2_...` is
// named `v3_...`. The amounts are U256 token amounts; each changed function notes its old
// literals. The quote evidence stays V2.
use std::sync::OnceLock;

use super::*;
use crate::rust::phlo_controls::{PhloControlsLimits, PhloControlsV1};
use crate::rust::phlo_quote_v2::{PhloQuoteEvidenceV2, PhloQuoteUseV2};
use crate::rust::phlo_source::PhloSourcePolicyV1;

fn limits() -> PhloFundingIntentV3Limits {
    let wire = PhloWireLimits {
        total_bytes: 8192,
        field_bytes: 4096,
    };
    PhloFundingIntentV3Limits {
        wire,
        base: PhloFundingIntentLimits {
            wire,
            controls: PhloControlsLimits {
                wire,
                owners: 2,
                schedules: 2,
                total_classes: 2,
            },
            sources: 2,
            resource_permissions: 2,
            authority_nodes: 2,
        },
        grant_uses: 2,
        grant_id_bytes: 32,
        quote_evidence_bytes: 2048,
    }
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): helpers for the U256 token amounts that
// replaced the u64 and u128 amounts.
fn amount(value: u64) -> U256 { U256::from_u64(value) }

fn incremented(value: U256) -> U256 {
    value
        .checked_add(U256::ONE)
        .expect("a small test amount has room for one more unit")
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price ceiling, the owner
// ceiling, the exposure and the source caps were the literals 2, `vec![2]`, 50 and 50.
fn base() -> PhloFundingIntentV1<'static> {
    let source_limits = limits().base.source();
    PhloFundingIntentV1 {
        controls: PhloControlsV1 {
            limit: 10,
            price_ceiling: amount(2),
            required_owner_ceilings: vec![amount(2)],
            permitted_schedules: vec![],
        },
        schedule_commitment: [7; 32],
        total_exposure: amount(50),
        sources: vec![
            PhloSourcePolicyV1::new(
                b"purse-a",
                amount(50),
                amount(50),
                true,
                vec![],
                source_limits,
            )
            .unwrap(),
            PhloSourcePolicyV1::new(
                b"purse-b",
                amount(50),
                amount(50),
                true,
                vec![],
                source_limits,
            )
            .unwrap(),
        ],
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draw and the ceiling were the
// literals 10 and 100.
fn grant(id: &'static [u8], source_index: u32) -> PhloFundingGrantUseV3<'static> {
    PhloFundingGrantUseV3 {
        source_index,
        grant_id: id,
        authority_version: 3,
        operation_id: [4; 32],
        max_draw: amount(10),
        cumulative_ceiling: amount(100),
        valid_from: Some(5),
        valid_until: Some(10),
    }
}

fn intent(conversion: PhloConversionCompositionV3<'static>) -> PhloFundingIntentV3<'static> {
    PhloFundingIntentV3 {
        base: base(),
        grant_uses: vec![grant(b"grant-a", 0), grant(b"grant-b", 1)],
        conversion,
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the four caps were the literals 20,
// 10, 30 and 15; the quote evidence keeps its u128 terms.
fn quote() -> PhloConversionCompositionV3<'static> {
    let quote_evidence = quote_bytes();
    PhloConversionCompositionV3::AtomicQuote {
        quote_commitment: quote_evidence_commitment(quote_evidence),
        quote_evidence,
        output_source_index: 1,
        input_custody: b"input-purse",
        input_asset: b"INPUT",
        provider_custody: b"provider-purse",
        output_asset: b"REV",
        max_input_debit: amount(20),
        max_output_debit: amount(10),
        input_hold_cap: amount(30),
        provider_hold_cap: amount(15),
    }
}

fn quote_bytes() -> &'static [u8] {
    static QUOTE: OnceLock<Vec<u8>> = OnceLock::new();
    QUOTE.get_or_init(|| {
        PhloQuoteEvidenceV2 {
            quote_id: [1; 32],
            network: b"testnet",
            shard: b"root",
            context_commitment: [2; 32],
            input_custody: b"input-purse",
            input_asset: b"INPUT",
            input_authority: b"input-owner",
            provider_custody: b"provider-purse",
            provider_authority: b"provider-owner",
            output_asset: b"REV",
            output_recipient: b"purse-b",
            fee_recipient: b"fee-purse",
            schedule_commitment: [7; 32],
            valid_from: Some(5),
            valid_until: Some(10),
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
            total_bytes: 2048,
            field_bytes: 2048,
        })
        .unwrap()
    })
}

fn pack(fields: &[&[u8]]) -> Vec<u8> {
    fields
        .iter()
        .flat_map(|field| {
            (field.len() as u64)
                .to_be_bytes()
                .into_iter()
                .chain(field.iter().copied())
        })
        .collect()
}

fn fields(input: &[u8]) -> Vec<&[u8]> {
    let mut decoder = PhloWireDecoder::new(input, limits().wire).unwrap();
    let mut output = Vec::new();
    while !decoder.remaining().is_empty() {
        output.push(decoder.bytes().unwrap());
    }
    output
}

fn reference_grant(grant: &PhloFundingGrantUseV3<'_>) -> Vec<u8> {
    let from = [vec![1], grant.valid_from.unwrap().to_be_bytes().to_vec()].concat();
    let until = [vec![1], grant.valid_until.unwrap().to_be_bytes().to_vec()].concat();
    pack(&[
        &grant.source_index.to_be_bytes(),
        grant.grant_id,
        &grant.authority_version.to_be_bytes(),
        &grant.operation_id,
        &grant.max_draw.to_be_bytes(),
        &grant.cumulative_ceiling.to_be_bytes(),
        &from,
        &until,
    ])
}

#[test]
fn v3_wire_field_order_matches_independent_reference_packing() {
    let record = intent(PhloConversionCompositionV3::NoConversion);
    let first = reference_grant(&record.grant_uses[0]);
    let second = reference_grant(&record.grant_uses[1]);
    let expected = pack(&[
        PHLO_FUNDING_INTENT_V3_DOMAIN,
        &record.base.encode(limits().base()).unwrap(),
        &pack(&[&2u32.to_be_bytes(), &first, &second]),
        &pack(&[&[0]]),
    ]);
    assert_eq!(record.encode(limits()).unwrap(), expected);

    let record = intent(PhloConversionCompositionV3::SeparatePrior {
        accepted_trade: [9; 32],
        output_source_index: 1,
        output_asset: b"REV",
    });
    let expected = pack(&[
        PHLO_FUNDING_INTENT_V3_DOMAIN,
        &record.base.encode(limits().base()).unwrap(),
        &pack(&[&2u32.to_be_bytes(), &first, &second]),
        &pack(&[&[1], &[9; 32], &1u32.to_be_bytes(), b"REV"]),
    ]);
    assert_eq!(record.encode(limits()).unwrap(), expected);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the V1/V2 dispatch is retired, so a
// base record no longer decodes as an intent (decision 2); the test below checks the refusal.
// It was:
// #[test]
// fn v1_bytes_and_historical_decoder_are_preserved() {
//     let old = base();
//     let bytes = old.encode(limits().base()).unwrap();
//     assert_eq!(
//         PhloFundingIntentV1::decode(&bytes, limits().base()).unwrap(),
//         old
//     );
//     assert_eq!(
//         PhloFundingIntentVersioned::decode(&bytes, limits()).unwrap(),
//         PhloFundingIntentVersioned::V1(old)
//     );
//     assert_eq!(
//         PhloFundingIntentVersioned::decode(&bytes, limits())
//             .unwrap()
//             .encode(limits())
//             .unwrap(),
//         bytes
//     );
// }

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the V3 decoder refuses a bare base
// record, a V1 record and a V2 envelope by their domains (decision 2).
#[test]
fn v3_refuses_base_v1_and_v2_records_by_domain() {
    let base_bytes = base().encode(limits().base()).unwrap();
    assert_eq!(
        PhloFundingIntentV3::decode(&base_bytes, limits()),
        Err(PhloFundingIntentV3Error::FormatDomain)
    );
    let bytes = intent(PhloConversionCompositionV3::NoConversion)
        .encode(limits())
        .unwrap();
    let outer = fields(&bytes);
    for domain in [
        b"f1r3node:phlo-funding-intent:v1".as_slice(),
        b"f1r3node:phlo-funding-intent:v2".as_slice(),
    ] {
        let old = pack(&[domain, outer[1], outer[2], outer[3]]);
        assert_eq!(
            PhloFundingIntentV3::decode(&old, limits()),
            Err(PhloFundingIntentV3Error::FormatDomain)
        );
    }
}

#[test]
fn v3_roundtrips_all_three_explicit_compositions_with_distinct_signed_bytes() {
    let cases = [
        PhloConversionCompositionV3::NoConversion,
        PhloConversionCompositionV3::SeparatePrior {
            accepted_trade: [9; 32],
            output_source_index: 1,
            output_asset: b"REV",
        },
        quote(),
    ];
    let mut bytes = Vec::new();
    for conversion in cases {
        let record = intent(conversion);
        let encoded = record.encode(limits()).unwrap();
        assert_eq!(
            PhloFundingIntentV3::decode(&encoded, limits()).unwrap(),
            record
        );
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the V1/V2 dispatch is
        // retired (decision 2). This assertion was:
        // assert_eq!(
        //     PhloFundingIntentVersioned::decode(&encoded, limits()).unwrap(),
        //     PhloFundingIntentVersioned::V2(record)
        // );
        assert_eq!(
            PhloFundingIntentV3::decode(&encoded, limits())
                .unwrap()
                .encode(limits())
                .unwrap(),
            encoded
        );
        bytes.push(encoded);
    }
    assert!(bytes[0] != bytes[1] && bytes[1] != bytes[2] && bytes[0] != bytes[2]);
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the draw and the ceiling were raised
// with `+= 1`, and the draw above the ceiling was the literal 101.
#[test]
fn v3_grant_fields_are_signed_and_strictly_bounded() {
    let original = intent(PhloConversionCompositionV3::NoConversion);
    let bytes = original.encode(limits()).unwrap();
    let mut variants = Vec::new();
    let mut changed = original.clone();
    changed.grant_uses[0].authority_version += 1;
    variants.push(changed);
    let mut changed = original.clone();
    changed.grant_uses[0].operation_id[0] ^= 1;
    variants.push(changed);
    let mut changed = original.clone();
    changed.grant_uses[0].max_draw = incremented(changed.grant_uses[0].max_draw);
    variants.push(changed);
    let mut changed = original.clone();
    changed.grant_uses[0].cumulative_ceiling =
        incremented(changed.grant_uses[0].cumulative_ceiling);
    variants.push(changed);
    let mut changed = original.clone();
    changed.grant_uses[0].valid_from = None;
    variants.push(changed);
    let mut changed = original.clone();
    changed.grant_uses[0].valid_until = None;
    variants.push(changed);
    let mut changed = original.clone();
    changed.grant_uses[0].grant_id = b"changed";
    variants.push(changed);
    for changed in variants {
        let altered = changed.encode(limits()).unwrap();
        assert_ne!(altered, bytes);
        assert_eq!(
            PhloFundingIntentV3::decode(&altered, limits()).unwrap(),
            changed
        );
    }
    let mut bad = original.clone();
    bad.grant_uses.swap(0, 1);
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::GrantOrder)
    );
    let mut bad = original.clone();
    bad.grant_uses[1] = bad.grant_uses[0].clone();
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::GrantOrder)
    );
    let mut bad = original.clone();
    bad.grant_uses[0].source_index = 2;
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::SourceIndex)
    );
    let mut bad = original.clone();
    bad.grant_uses[0].grant_id = b"";
    assert_eq!(bad.encode(limits()), Err(PhloFundingIntentV3Error::GrantId));
    let mut bad = original.clone();
    bad.grant_uses[0].max_draw = amount(101);
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::GrantBounds)
    );
    let mut bad = original.clone();
    bad.grant_uses[0].valid_from = Some(11);
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::GrantBounds)
    );
    assert_eq!(
        original.encode(PhloFundingIntentV3Limits {
            grant_uses: 1,
            ..limits()
        }),
        Err(PhloFundingIntentV3Error::GrantUseLimit)
    );
    assert_eq!(
        PhloFundingIntentV3::decode(&bytes, PhloFundingIntentV3Limits {
            grant_uses: 1,
            ..limits()
        }),
        Err(PhloFundingIntentV3Error::GrantUseLimit)
    );
    let short_id = PhloFundingIntentV3Limits {
        grant_id_bytes: 6,
        ..limits()
    };
    assert_eq!(
        original.encode(short_id),
        Err(PhloFundingIntentV3Error::GrantId)
    );
    assert_eq!(
        PhloFundingIntentV3::decode(&bytes, short_id),
        Err(PhloFundingIntentV3Error::GrantId)
    );
    let outer = fields(&bytes);
    let first = reference_grant(&original.grant_uses[0]);
    let second = reference_grant(&original.grant_uses[1]);
    let reversed = pack(&[&2u32.to_be_bytes(), &second, &first]);
    let bad = pack(&[outer[0], outer[1], &reversed, outer[3]]);
    assert_eq!(
        PhloFundingIntentV3::decode(&bad, limits()),
        Err(PhloFundingIntentV3Error::GrantOrder)
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the caps above their holds were the
// literals 31 and 16.
#[test]
fn v3_quote_and_composition_caps_are_canonical_and_signed() {
    let original = intent(quote());
    let bytes = original.encode(limits()).unwrap();
    let mut changed = original.clone();
    if let PhloConversionCompositionV3::AtomicQuote { quote_evidence, .. } = &mut changed.conversion
    {
        *quote_evidence = b"changed quote";
    }
    assert_eq!(
        changed.encode(limits()),
        Err(PhloFundingIntentV3Error::QuoteCommitment)
    );
    let mut changed = original.clone();
    if let PhloConversionCompositionV3::AtomicQuote {
        quote_commitment,
        quote_evidence,
        ..
    } = &mut changed.conversion
    {
        let mut record = PhloQuoteEvidenceV2::decode(quote_evidence, PhloWireLimits {
            total_bytes: 2048,
            field_bytes: 2048,
        })
        .unwrap();
        record.quote_id[0] ^= 1;
        *quote_evidence = Box::leak(
            record
                .encode(PhloWireLimits {
                    total_bytes: 2048,
                    field_bytes: 2048,
                })
                .unwrap()
                .into_boxed_slice(),
        );
        *quote_commitment = quote_evidence_commitment(quote_evidence);
    }
    assert_ne!(changed.encode(limits()).unwrap(), bytes);
    let mut bad = original.clone();
    if let PhloConversionCompositionV3::AtomicQuote { input_asset, .. } = &mut bad.conversion {
        *input_asset = b"OTHER";
    }
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::QuoteMismatch)
    );
    let mut bad = original.clone();
    if let PhloConversionCompositionV3::AtomicQuote {
        max_input_debit, ..
    } = &mut bad.conversion
    {
        *max_input_debit = amount(31);
    }
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::ConversionBounds)
    );
    let mut bad = original.clone();
    if let PhloConversionCompositionV3::AtomicQuote {
        max_output_debit, ..
    } = &mut bad.conversion
    {
        *max_output_debit = amount(16);
    }
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::ConversionBounds)
    );
    let mut bad = original.clone();
    if let PhloConversionCompositionV3::AtomicQuote { quote_evidence, .. } = &mut bad.conversion {
        *quote_evidence = b"";
    }
    assert_eq!(
        bad.encode(limits()),
        Err(PhloFundingIntentV3Error::ConversionIdentity)
    );
    assert_eq!(
        PhloFundingIntentV3::decode(&bytes, PhloFundingIntentV3Limits {
            quote_evidence_bytes: 5,
            ..limits()
        }),
        Err(PhloFundingIntentV3Error::ConversionIdentity)
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the V3 caps compare with the u128
// quote terms widened to U256, so a cap of u128::MAX matches a quote term of u128::MAX, and the
// next amount, 2^128, never matches a quote term (the cap is never narrowed, D3).
#[test]
fn v3_conversion_caps_compare_with_the_widened_quote_terms() {
    let quote_limits = PhloWireLimits {
        total_bytes: 2048,
        field_bytes: 2048,
    };
    let mut record = PhloQuoteEvidenceV2::decode(quote_bytes(), quote_limits).unwrap();
    record.input_hold_cap = u128::MAX;
    let evidence: &'static [u8] =
        Box::leak(record.encode(quote_limits).unwrap().into_boxed_slice());
    let widened = U256::from_u128(u128::MAX);
    let beyond = widened
        .checked_add(U256::ONE)
        .expect("2^128 is a token amount");
    for (cap, expected) in [
        (widened, Ok(())),
        (beyond, Err(PhloFundingIntentV3Error::QuoteMismatch)),
    ] {
        let mut changed = intent(quote());
        if let PhloConversionCompositionV3::AtomicQuote {
            quote_commitment,
            quote_evidence,
            input_hold_cap,
            ..
        } = &mut changed.conversion
        {
            *quote_evidence = evidence;
            *quote_commitment = quote_evidence_commitment(evidence);
            *input_hold_cap = cap;
        }
        assert_eq!(changed.encode(limits()).map(|_| ()), expected);
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the domain check uses the V3
// decoder, and the old 16-byte width of a grant draw and of a conversion cap joins the wrong widths.
#[test]
fn v3_rejects_unknown_tags_noncanonical_endpoints_wrong_widths_and_trailing_bytes() {
    let original = intent(PhloConversionCompositionV3::NoConversion);
    let bytes = original.encode(limits()).unwrap();
    let outer = fields(&bytes);
    assert_eq!(outer.len(), 4);
    let bad_tag = pack(&[outer[0], outer[1], outer[2], &pack(&[&[3]])]);
    assert_eq!(
        PhloFundingIntentV3::decode(&bad_tag, limits()),
        Err(PhloFundingIntentV3Error::ConversionTag)
    );
    let extra_conversion = pack(&[outer[0], outer[1], outer[2], &pack(&[&[0], b"extra"])]);
    assert!(PhloFundingIntentV3::decode(&extra_conversion, limits()).is_err());
    let bad_domain = pack(&[b"unknown-v2", outer[1], outer[2], outer[3]]);
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the V1/V2 dispatch is retired
    // (decision 2), so the V3 decoder checks the domain. This assertion was:
    // assert_eq!(
    //     PhloFundingIntentVersioned::decode(&bad_domain, limits()),
    //     Err(PhloFundingIntentV2Error::FormatDomain)
    // );
    assert_eq!(
        PhloFundingIntentV3::decode(&bad_domain, limits()),
        Err(PhloFundingIntentV3Error::FormatDomain)
    );
    let grant_list = fields(outer[2]);
    let first_grant = fields(grant_list[1]);
    let mut malformed = first_grant.clone();
    malformed[6] = &[1];
    let bad_first = pack(&malformed);
    let bad_grants = pack(&[grant_list[0], &bad_first, grant_list[2]]);
    let bad = pack(&[outer[0], outer[1], &bad_grants, outer[3]]);
    assert_eq!(
        PhloFundingIntentV3::decode(&bad, limits()),
        Err(PhloFundingIntentV3Error::FieldWidth)
    );
    let mut malformed = first_grant.clone();
    malformed[0] = &[0; 3];
    let bad_first = pack(&malformed);
    let bad_grants = pack(&[grant_list[0], &bad_first, grant_list[2]]);
    let bad = pack(&[outer[0], outer[1], &bad_grants, outer[3]]);
    assert_eq!(
        PhloFundingIntentV3::decode(&bad, limits()),
        Err(PhloFundingIntentV3Error::FieldWidth)
    );
    let mut malformed = first_grant.clone();
    malformed[4] = &[0; 16];
    let bad_first = pack(&malformed);
    let bad_grants = pack(&[grant_list[0], &bad_first, grant_list[2]]);
    let bad = pack(&[outer[0], outer[1], &bad_grants, outer[3]]);
    assert_eq!(
        PhloFundingIntentV3::decode(&bad, limits()),
        Err(PhloFundingIntentV3Error::FieldWidth)
    );
    let quoted = intent(quote()).encode(limits()).unwrap();
    let quoted_outer = fields(&quoted);
    let mut caps = fields(quoted_outer[3]);
    assert_eq!(caps.len(), 12);
    caps[8] = &[0; 16];
    let bad = pack(&[
        quoted_outer[0],
        quoted_outer[1],
        quoted_outer[2],
        &pack(&caps),
    ]);
    assert_eq!(
        PhloFundingIntentV3::decode(&bad, limits()),
        Err(PhloFundingIntentV3Error::FieldWidth)
    );
    for cut in 0..bytes.len() {
        assert!(PhloFundingIntentV3::decode(&bytes[..cut], limits()).is_err());
    }
    let trailing = [bytes.as_slice(), b"extra"].concat();
    assert!(PhloFundingIntentV3::decode(&trailing, limits()).is_err());
}
