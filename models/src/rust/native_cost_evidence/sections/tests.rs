use shared::rust::u256::U256;

use super::*;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the funding-case amounts are U256 token
// amounts. In the tests below, every source amount, obligation amount, assignment and witness value
// that was an integer literal `n` is `amount(n)`.
fn amount(value: u64) -> U256 { U256::from_u64(value) }

fn funding_limits() -> NativeFundingCaseLimits {
    NativeFundingCaseLimits {
        wire: PhloWireLimits {
            total_bytes: 4096,
            field_bytes: 512,
        },
        sources: 2,
        obligations: 2,
        cells: 4,
        custody_bytes: 16,
        key_bytes: 16,
    }
}

fn funding_case() -> NativeFundingCaseV1<'static> {
    NativeFundingCaseV1 {
        sources: vec![
            NativeFundingCaseSource {
                custody: b"alice",
                capacity: amount(30),
                exposure_limit: amount(20),
                debit_limit: amount(20),
                hold: amount(12),
                debit: amount(9),
                fee: amount(1),
                refund: amount(3),
            },
            NativeFundingCaseSource {
                custody: b"bob",
                capacity: amount(20),
                exposure_limit: amount(20),
                debit_limit: amount(20),
                hold: amount(8),
                debit: amount(6),
                fee: amount(0),
                refund: amount(2),
            },
        ],
        obligations: vec![
            NativeFundingObligation {
                key: b"fee",
                quantity: 1,
                amount: amount(1),
            },
            NativeFundingObligation {
                key: b"resource",
                quantity: 2,
                amount: amount(14),
            },
        ],
        eligible: vec![vec![true, true], vec![false, true]],
        assignment: vec![vec![amount(1), amount(8)], vec![U256::ZERO, amount(6)]],
        resource_next_cursor: Some(1),
        fee_next_cursor: Some(0),
        resource_unrestricted: false,
        resource_restriction_witness: Some(vec![amount(1), U256::ZERO]),
        possible_fee_payers: vec![true, false],
    }
}

fn prepaid_limits() -> NativePrepaidDeltaLimits {
    NativePrepaidDeltaLimits {
        wire: PhloWireLimits {
            total_bytes: 4096,
            field_bytes: 512,
        },
        draws: 2,
        positions: 3,
        births: 1,
        replacements: 1,
    }
}

#[test]
fn funding_case_roundtrip_and_conservation_rejection() {
    let case = funding_case();
    let encoded = case.encode(funding_limits()).unwrap();
    assert_eq!(
        NativeFundingCaseV1::decode(&encoded, funding_limits()).unwrap(),
        case
    );
    for end in 0..encoded.len() {
        assert!(NativeFundingCaseV1::decode(&encoded[..end], funding_limits()).is_err());
    }
    let mut incorrect = case.clone();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): was
    // `incorrect.assignment[1][1] += 1;`; U256 has no addition operator.
    incorrect.assignment[1][1] = incorrect.assignment[1][1]
        .checked_add(U256::ONE)
        .expect("a small assignment has room for one more unit");
    assert_eq!(
        incorrect.encode(funding_limits()),
        Err(NativeSectionError::Conservation)
    );
    let mut incorrect = case;
    incorrect.sources.swap(0, 1);
    incorrect.eligible.swap(0, 1);
    incorrect.assignment.swap(0, 1);
    assert_eq!(
        incorrect.encode(funding_limits()),
        Err(NativeSectionError::Noncanonical)
    );
}

#[test]
fn funding_case_rejects_excess_count_before_allocation() {
    let mut wire = PhloWireEncoder::new(funding_limits().wire);
    wire.bytes(FUNDING_CASE_DOMAIN).unwrap();
    wire.u32(u32::MAX).unwrap();
    wire.u32(1).unwrap();
    assert_eq!(
        NativeFundingCaseV1::decode(wire.as_bytes(), funding_limits()),
        Err(NativeSectionError::Limit)
    );
}

#[test]
fn prepaid_delta_roundtrip_and_repeated_position_rejection() {
    let delta = NativePrepaidDeltaV1 {
        draws: vec![
            NativePrepaidDraw {
                stack_id: [1; 32],
                receipt_index: 0,
                positions: vec![0, 2],
            },
            NativePrepaidDraw {
                stack_id: [2; 32],
                receipt_index: 1,
                positions: vec![1],
            },
        ],
        births: vec![NativePrepaidBirth {
            stack_id: [3; 32],
            source_hash: [4; 32],
            encoded_cells_hash: [5; 32],
        }],
        replacements: vec![NativePrepaidReplacement {
            receipt_id: [6; 32],
            expected_hash: None,
            replacement_hash: Some([7; 32]),
        }],
    };
    let encoded = delta.encode(prepaid_limits()).unwrap();
    assert_eq!(
        NativePrepaidDeltaV1::decode(&encoded, prepaid_limits()).unwrap(),
        delta
    );
    let mut repeated = delta.clone();
    repeated.draws[1].positions[0] = 2;
    assert_eq!(
        repeated.encode(prepaid_limits()),
        Err(NativeSectionError::Noncanonical)
    );
    let mut wrong_order = delta;
    wrong_order.draws.swap(0, 1);
    assert_eq!(
        wrong_order.encode(prepaid_limits()),
        Err(NativeSectionError::Noncanonical)
    );
}

#[test]
fn prepaid_delta_accepts_consumption_and_rejects_noop_receipt_transition() {
    let mut delta = NativePrepaidDeltaV1 {
        draws: Vec::new(),
        births: Vec::new(),
        replacements: vec![NativePrepaidReplacement {
            receipt_id: [1; 32],
            expected_hash: Some([2; 32]),
            replacement_hash: None,
        }],
    };
    let encoded = delta.encode(prepaid_limits()).unwrap();
    assert_eq!(
        NativePrepaidDeltaV1::decode(&encoded, prepaid_limits()).unwrap(),
        delta
    );
    delta.replacements[0].replacement_hash = Some([2; 32]);
    assert_eq!(
        delta.encode(prepaid_limits()),
        Err(NativeSectionError::Noncanonical)
    );
}

// Added by the dev merge of 2026-11-18 (DR-138 item 22): a funding case holds full-width token
// amounts, a column whose exact total leaves [0, 2^256 - 1] fails conservation, and a v1 case is
// refused by its domain.
#[test]
fn funding_case_accepts_exactly_the_token_range_and_refuses_v1() {
    let full = NativeFundingCaseV1 {
        sources: vec![NativeFundingCaseSource {
            custody: b"alice",
            capacity: U256::MAX,
            exposure_limit: U256::MAX,
            debit_limit: U256::MAX,
            hold: U256::MAX,
            debit: U256::MAX,
            fee: U256::ZERO,
            refund: U256::ZERO,
        }],
        obligations: vec![NativeFundingObligation {
            key: b"resource",
            quantity: 1,
            amount: U256::MAX,
        }],
        eligible: vec![vec![true]],
        assignment: vec![vec![U256::MAX]],
        resource_next_cursor: None,
        fee_next_cursor: None,
        resource_unrestricted: true,
        resource_restriction_witness: None,
        possible_fee_payers: vec![false],
    };
    let encoded = full
        .encode(funding_limits())
        .expect("a full-width funding case encodes");
    assert_eq!(
        NativeFundingCaseV1::decode(&encoded, funding_limits()),
        Ok(full.clone())
    );
    let mut overflowing = full.clone();
    let mut second = overflowing.sources[0].clone();
    second.custody = b"bob";
    overflowing.sources.push(second);
    overflowing.eligible.push(vec![true]);
    overflowing.assignment.push(vec![U256::MAX]);
    overflowing.possible_fee_payers.push(false);
    assert_eq!(
        overflowing.encode(funding_limits()),
        Err(NativeSectionError::Conservation)
    );
    let mut v1 = encoded;
    let domain = b"f1r3node:native-funding-case:v2";
    let position = v1
        .windows(domain.len())
        .position(|window| window == domain)
        .expect("the encoding holds its domain");
    v1[position + domain.len() - 1] = b'1';
    assert_eq!(
        NativeFundingCaseV1::decode(&v1, funding_limits()),
        Err(NativeSectionError::FormatDomain)
    );
}
