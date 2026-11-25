use shared::rust::u256::U256;

use super::*;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the price, the fee and the owner REV are
// U256 token amounts. In the tests below, every such amount or expected REV total that was an
// integer expression `n` is `amount(n)`.
fn amount(value: u64) -> U256 { U256::from_u64(value) }

fn limits() -> PhloWireLimits {
    PhloWireLimits {
        total_bytes: 4096,
        field_bytes: 1024,
    }
}

fn evidence<'a>(payload: &'a [u8]) -> NativeCostEvidenceV1<'a> {
    NativeCostEvidenceV1 {
        envelope_commitment: [1; 32],
        genesis_policy_commitment: [2; 32],
        schedule_commitment: [3; 32],
        original_funding_root: [4; 32],
        settlement_runtime_root: [5; 32],
        post_state_root: [6; 32],
        phlo_used: 17,
        fresh_phlo: 17,
        retained_phlo: 0,
        phlo_limit: 23,
        phlo_price: amount(7),
        fee_rev: amount(11),
        // Added by G3 (DR-135, S7): no owner funding.
        owner_phlo: 0,
        owner_rev: U256::ZERO,
        failure_class: NativeCostFailureClass::Success,
        wallet_settlement_log_events: 5,
        budget_recording: payload,
        operation_journal: payload,
        funding_case: payload,
        prepaid_delta: payload,
        wallet_settlement: payload,
    }
}

#[test]
fn evidence_round_trips_and_includes_separate_fee_in_rev_amounts() {
    let record = evidence(b"bounded");
    let encoded = record.encode(limits()).unwrap();
    assert_eq!(record.encoded_len(limits()).unwrap(), encoded.len());
    assert_eq!(
        NativeCostEvidenceV1::decode(&encoded, limits()).unwrap(),
        record
    );
    assert_eq!(record.rev_ceiling().unwrap(), amount(23 * 7 + 11));
    assert_eq!(record.rev_spent().unwrap(), amount(17 * 7 + 11));
}

#[test]
fn evidence_rejects_truncation_trailing_bytes_and_malformed_fields() {
    let encoded = evidence(b"bounded").encode(limits()).unwrap();
    for size in 0..encoded.len() {
        assert!(NativeCostEvidenceV1::decode(&encoded[..size], limits()).is_err());
    }
    let mut trailing = encoded.clone();
    trailing.push(0);
    assert_eq!(
        NativeCostEvidenceV1::decode(&trailing, limits()),
        Err(NativeCostEvidenceError::Wire(PhloWireError::TrailingBytes))
    );
    let mut bad_domain = encoded.clone();
    bad_domain[8] ^= 1;
    assert_eq!(
        NativeCostEvidenceV1::decode(&bad_domain, limits()),
        Err(NativeCostEvidenceError::FormatDomain)
    );
    assert!(NativeCostEvidenceV1::decode(&encoded, PhloWireLimits {
        total_bytes: encoded.len() - 1,
        field_bytes: 1024,
    })
    .is_err());
}

#[test]
fn evidence_rejects_over_limit_usage_and_field_limit() {
    let mut record = evidence(b"bounded");
    record.phlo_used = record.phlo_limit + 1;
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::PhloLimit)
    );
    let record = evidence(&[8; 1025]);
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::Wire(PhloWireError::LimitExceeded))
    );
}

#[test]
fn evidence_prices_fresh_and_retained_phlo_within_the_execution_limit() {
    let mut record = evidence(b"bounded");
    record.fresh_phlo = 9;
    record.retained_phlo = 4;
    assert_eq!(record.resource_rev().unwrap(), amount(13 * 7));
    assert_eq!(record.rev_spent().unwrap(), amount(13 * 7 + 11));
    assert_eq!(
        NativeCostEvidenceV1::decode(&record.encode(limits()).unwrap(), limits()).unwrap(),
        record
    );
    record.retained_phlo = 7;
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::PhloLimit)
    );
    record.retained_phlo = 0;
    record.fresh_phlo = 18;
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::PhloBreakdown)
    );
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the v1 and v2 records are refused, so
// the helper writes either old layout from explicit old widths (an 8-byte price and 16-byte REV
// amounts, taken from the low bytes of small test amounts). The v1 helper follows.
// /// Added by G3 (DR-135, S7): the v1 encoding of `record`, which has no owner
// /// terms.
// fn encode_v1(record: &NativeCostEvidenceV1<'_>) -> Vec<u8> {
//     let mut wire = PhloWireEncoder::new(limits());
//     for field in [
//         NATIVE_COST_EVIDENCE_V1_DOMAIN,
//         &record.envelope_commitment,
//         &record.genesis_policy_commitment,
//         &record.schedule_commitment,
//         &record.original_funding_root,
//         &record.settlement_runtime_root,
//         &record.post_state_root,
//         &record.phlo_used.to_be_bytes(),
//         &record.fresh_phlo.to_be_bytes(),
//         &record.retained_phlo.to_be_bytes(),
//         &record.phlo_limit.to_be_bytes(),
//         &record.phlo_price.to_be_bytes(),
//         &record.fee_rev.to_be_bytes(),
//         &[record.failure_class.as_byte()],
//         &record.wallet_settlement_log_events.to_be_bytes(),
//         record.budget_recording,
//         record.operation_journal,
//         record.funding_case,
//         record.prepaid_delta,
//         record.wallet_settlement,
//     ] {
//         wire.bytes(field).expect("a v1 field fits the limits");
//     }
//     wire.into_bytes()
// }
fn encode_old_layout(record: &NativeCostEvidenceV1<'_>, owner_terms: bool) -> Vec<u8> {
    let price = record.phlo_price.to_be_bytes();
    let fee = record.fee_rev.to_be_bytes();
    let owner_rev = record.owner_rev.to_be_bytes();
    let mut wire = PhloWireEncoder::new(limits());
    let domain: &[u8] = match owner_terms {
        false => b"f1r3node:native-cost-evidence:v1",
        true => b"f1r3node:native-cost-evidence:v2",
    };
    let mut fields: Vec<&[u8]> = vec![
        domain,
        &record.envelope_commitment,
        &record.genesis_policy_commitment,
        &record.schedule_commitment,
        &record.original_funding_root,
        &record.settlement_runtime_root,
        &record.post_state_root,
    ];
    let phlo_used = record.phlo_used.to_be_bytes();
    let fresh_phlo = record.fresh_phlo.to_be_bytes();
    let retained_phlo = record.retained_phlo.to_be_bytes();
    let phlo_limit = record.phlo_limit.to_be_bytes();
    let owner_phlo = record.owner_phlo.to_be_bytes();
    let failure_class = [record.failure_class.as_byte()];
    let log_events = record.wallet_settlement_log_events.to_be_bytes();
    fields.extend([
        phlo_used.as_slice(),
        &fresh_phlo,
        &retained_phlo,
        &phlo_limit,
        &price[24..],
        &fee[16..],
    ]);
    if owner_terms {
        fields.extend([owner_phlo.as_slice(), &owner_rev[16..]]);
    }
    fields.extend([
        failure_class.as_slice(),
        &log_events,
        record.budget_recording,
        record.operation_journal,
        record.funding_case,
        record.prepaid_delta,
        record.wallet_settlement,
    ]);
    for field in fields {
        wire.bytes(field)
            .expect("an old-layout field fits the limits");
    }
    wire.into_bytes()
}

/// Added by G3 (DR-135, S7): v2 evidence commits the owner phlo and the owner
/// REV (plan §5). The client pays the fresh phlo that no owner paid at the
/// signed price, and the owners pay the owner REV at their own prices. With
/// equal prices the v1 amount holds. A v1 record decodes with no owner terms.
/// (DR-138 item 22 corrected this text: the record is v3, and v1 and v2 records
/// are refused.)
#[test]
fn evidence_v2_resource_rev_counts_owner_rev() {
    let mut record = evidence(b"bounded");
    record.fresh_phlo = 12;
    record.retained_phlo = 3;
    record.owner_phlo = 5;
    record.owner_rev = amount(5 * 9);
    assert_eq!(
        record.resource_rev().unwrap(),
        amount((12 - 5 + 3) * 7 + 5 * 9)
    );
    assert_eq!(
        record.rev_spent().unwrap(),
        amount((12 - 5 + 3) * 7 + 5 * 9 + 11)
    );
    let encoded = record.encode(limits()).unwrap();
    assert_eq!(record.encoded_len(limits()).unwrap(), encoded.len());
    assert_eq!(
        NativeCostEvidenceV1::decode(&encoded, limits()).unwrap(),
        record
    );
    record.owner_rev = amount(5 * 7);
    assert_eq!(record.resource_rev().unwrap(), amount((12 + 3) * 7));
    record.owner_phlo = 13;
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::OwnerPhlo)
    );
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): v1 and v2 records are refused (old
    // formats are refused, never misdecoded). The replaced lines follow.
    // let v1 = evidence(b"bounded");
    // assert_eq!(
    //     NativeCostEvidenceV1::decode(&encode_v1(&v1), limits()).unwrap(),
    //     v1
    // );
    let old = evidence(b"bounded");
    for owner_terms in [false, true] {
        assert_eq!(
            NativeCostEvidenceV1::decode(&encode_old_layout(&old, owner_terms), limits()),
            Err(NativeCostEvidenceError::FormatDomain)
        );
    }
}

/// Added by G3 (DR-135, S11): item 13. The signed limit bounds only the
/// caller's part of the used phlo. A run that uses 5 past the limit is
/// accepted when its owners paid those 5, and it exceeds the limit when
/// they paid 4. An owner part above the used phlo is rejected.
#[test]
fn the_signed_limit_bounds_only_the_client_part() {
    let mut record = evidence(b"bounded");
    record.phlo_limit = record.phlo_used - 5;
    record.owner_phlo = 5;
    record.owner_rev = amount(5 * 9);
    assert_eq!(
        record
            .resource_rev()
            .expect("the owners paid the 5 past the limit"),
        amount((17 - 5) * 7 + 5 * 9)
    );
    let encoded = record
        .encode(limits())
        .expect("the client part fits the limit");
    assert_eq!(
        NativeCostEvidenceV1::decode(&encoded, limits()).expect("the evidence decodes"),
        record
    );
    record.owner_phlo = 4;
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::PhloLimit)
    );
    record.owner_phlo = record.phlo_used + 1;
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::OwnerPhlo)
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the REV amounts accept exactly dev's
// token range. A ceiling and a spent total of exactly 2^256 - 1 encode and decode, and one more
// unit is the overflow error.
#[test]
fn evidence_rev_amounts_accept_exactly_the_token_range() {
    let mut record = evidence(b"bounded");
    record.phlo_used = 1;
    record.fresh_phlo = 1;
    record.phlo_limit = 1;
    record.fee_rev = U256::ONE;
    record.phlo_price = U256::MAX
        .checked_sub(U256::ONE)
        .expect("the maximum has a predecessor");
    assert_eq!(record.rev_ceiling(), Ok(U256::MAX));
    assert_eq!(record.rev_spent(), Ok(U256::MAX));
    let encoded = record
        .encode(limits())
        .expect("a ceiling of exactly 2^256 - 1 encodes");
    assert_eq!(record.encoded_len(limits()), Ok(encoded.len()));
    assert_eq!(
        NativeCostEvidenceV1::decode(&encoded, limits()),
        Ok(record.clone())
    );
    record.phlo_price = U256::MAX;
    assert_eq!(
        record.rev_ceiling(),
        Err(NativeCostEvidenceError::RevOverflow)
    );
    assert_eq!(
        record.encode(limits()),
        Err(NativeCostEvidenceError::RevOverflow)
    );
}
