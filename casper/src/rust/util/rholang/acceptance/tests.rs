use models::rust::phlo_controls::PhloControlsV1;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the tests build the V3 intent
// (decision 2); the import was `PhloConversionCompositionV2`.
use models::rust::phlo_intent::{PhloConversionCompositionV3, PhloFundingIntentV1};
use models::rust::phlo_resource::PhloResourceKeyV1;
use models::rust::phlo_schedule::PhloResourceClassV1;
use models::rust::phlo_source::{PhloSourceLimits, PhloSourcePolicyV1};
use models::rust::phlo_wire::PhloWireLimits;

use super::*;

// Added by the dev merge of 2026-11-18 (DR-138 item 22): the U256 token amount of a
// literal, for the amounts that were u64 and u128 literals.
fn amount(value: u64) -> U256 { U256::from_u64(value) }

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is the U256
// amount 10 (it was the literal 10).
fn schedule() -> PhloScheduleV1<'static> {
    PhloScheduleV1 {
        protocol_version: 6,
        network: b"test",
        shard: b"root",
        settlement_asset: b"REV",
        settlement_unit: b"atomic-REV",
        decimal_scale: 8,
        classes: vec![PhloResourceClassV1 {
            identity: b"compute",
            measurement_unit: b"unit",
            measurement_rule: [1; 32],
            valuation_rule: [2; 32],
            weight: 1,
        }],
        actual_price: amount(10),
        compatibility_rule: [3; 32],
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the intent is V3 (decision 2), and its
// source caps, price ceiling, owner ceilings and total exposure are U256 token amounts; they were
// the literals 200, 10, [10, 12] and 200 of a `PhloFundingIntentV2` with
// `PhloConversionCompositionV2::NoConversion`.
fn intent() -> PhloFundingIntentV3<'static> {
    let selected = schedule();
    let source = PhloSourcePolicyV1::new(
        b"custody",
        amount(200),
        amount(200),
        true,
        Vec::<PhloResourceKeyV1<'_>>::new(),
        PhloSourceLimits {
            wire: PhloWireLimits {
                total_bytes: 4096,
                field_bytes: 2048,
            },
            resource_permissions: 0,
            authority_nodes: 0,
        },
    )
    .unwrap();
    PhloFundingIntentV3 {
        base: PhloFundingIntentV1 {
            controls: PhloControlsV1 {
                limit: 10,
                price_ceiling: amount(10),
                required_owner_ceilings: vec![amount(10), amount(12)],
                permitted_schedules: vec![selected.clone()],
            },
            schedule_commitment: selected.digest(PhloGenesisPolicy::LIMITS).unwrap(),
            total_exposure: amount(200),
            sources: vec![source],
        },
        grant_uses: vec![],
        conversion: PhloConversionCompositionV3::NoConversion,
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the REV amounts are U256 token
// amounts; they were the literals 30, 1 and 0.
fn observation() -> StateBoundObservation {
    StateBoundObservation {
        envelope_identity: [1; 32],
        funding_root: [2; 32],
        execution_root: [7; 32],
        settlement_root: [3; 32],
        final_root: [4; 32],
        phlo_used: 3,
        fresh_phlo: 3,
        retained_phlo: 0,
        resource_rev: amount(30),
        fee_rev: U256::ONE,
        // Added by G3 (DR-135, S7): no owner funding.
        owner_phlo: 0,
        owner_rev: U256::ZERO,
        operation_evidence_hash: [5; 32],
        funding_evidence_hash: [6; 32],
        failure_class: 0,
    }
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minimum, the price, the owner
// ceilings, the total exposure and the ceiling 101 are U256 token amounts; each was the same u64 or
// u128 literal.
#[test]
fn offered_preflight_binds_signed_limit_price_owner_schedule_and_fee_ceiling() {
    let mut record = intent();
    let selected = schedule();
    assert_eq!(
        check_offer_terms(&record, &selected, amount(10), 10, amount(10), 10).unwrap(),
        amount(101)
    );
    for (limit, price, minimum, max_limit) in [
        (11, 10, 10, 20),
        (10, 11, 10, 10),
        (10, 10, 11, 10),
        (10, 10, 10, 9),
    ] {
        assert!(check_offer_terms(
            &record,
            &selected,
            amount(minimum),
            limit,
            amount(price),
            max_limit
        )
        .is_err());
    }
    record.base.controls.required_owner_ceilings[0] = amount(9);
    assert!(check_offer_terms(&record, &selected, amount(10), 10, amount(10), 10).is_err());
    record.base.controls.required_owner_ceilings[0] = amount(10);
    record.base.total_exposure = amount(100);
    assert!(check_offer_terms(&record, &selected, amount(10), 10, amount(10), 10).is_err());
    record.base.total_exposure = amount(200);
    record.base.schedule_commitment[0] ^= 1;
    assert!(check_offer_terms(&record, &selected, amount(10), 10, amount(10), 10).is_err());
    record.base.schedule_commitment[0] ^= 1;
    record.base.controls.permitted_schedules.clear();
    assert!(check_offer_terms(&record, &selected, amount(10), 10, amount(10), 10).is_err());
    record
        .base
        .controls
        .permitted_schedules
        .push(selected.clone());
    record.base.sources.clear();
    assert!(check_offer_terms(&record, &selected, amount(10), 10, amount(10), 10).is_err());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the prices are U256 token
// amounts; they were the literals 10 and 11.
#[test]
fn concrete_schedule_selection_comes_from_signed_intent() {
    let mut record = intent();
    let (selected, bytes) = select_signed_schedule(&record, amount(10)).unwrap();
    assert_eq!(selected.actual_price, amount(10));
    assert_eq!(bytes, schedule().encode(PhloGenesisPolicy::LIMITS).unwrap());
    assert!(select_signed_schedule(&record, amount(11)).is_err());
    record.base.schedule_commitment[0] ^= 1;
    assert!(select_signed_schedule(&record, amount(10)).is_err());
    record.base.schedule_commitment[0] ^= 1;
    record.base.controls.permitted_schedules.push(schedule());
    assert!(select_signed_schedule(&record, amount(10)).is_err());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price and the REV amounts are U256
// token amounts; they were the literals 10, 110, 29 and 2. The last case pairs the limit u64::MAX
// with the price 2^256-1 (it was u64::MAX), whose REV charge overflows.
#[test]
fn private_replay_comparison_checks_complete_observation_root_limit_and_separate_fee() {
    let expected = observation();
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &expected,
        &expected
    )
    .is_ok());
    let mut prepaid = expected.clone();
    prepaid.phlo_used = 5;
    prepaid.fresh_phlo = 2;
    prepaid.retained_phlo = 1;
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &prepaid,
        &prepaid
    )
    .is_ok());
    prepaid.retained_phlo = 6;
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &prepaid,
        &prepaid
    )
    .is_err());
    for changed in [
        StateBoundObservation {
            final_root: [8; 32],
            ..expected.clone()
        },
        StateBoundObservation {
            operation_evidence_hash: [8; 32],
            ..expected.clone()
        },
        StateBoundObservation {
            funding_evidence_hash: [8; 32],
            ..expected.clone()
        },
        StateBoundObservation {
            failure_class: 1,
            ..expected.clone()
        },
    ] {
        assert!(compare_state_bound_observations(
            [1; 32],
            [2; 32],
            [7; 32],
            10,
            amount(10),
            &expected,
            &changed
        )
        .is_err());
    }
    let mut changed = expected.clone();
    changed.execution_root = [9; 32];
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &changed,
        &changed
    )
    .is_err());
    let mut changed = expected.clone();
    changed.envelope_identity = [9; 32];
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &changed,
        &changed
    )
    .is_err());
    let mut changed = expected.clone();
    changed.phlo_used = 11;
    changed.resource_rev = amount(110);
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &changed,
        &changed
    )
    .is_err());
    let mut changed = expected.clone();
    changed.resource_rev = amount(29);
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &changed,
        &changed
    )
    .is_err());
    let mut changed = expected.clone();
    changed.fee_rev = amount(2);
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &changed,
        &changed
    )
    .is_err());
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        u64::MAX,
        U256::MAX,
        &expected,
        &expected
    )
    .is_err());
}

// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price, the fee and the
// ceiling are U256 token amounts; they were the literals 10, 1 and 101.
#[test]
fn publication_remains_closed_without_authenticated_scope_and_schedule() {
    let prepared = PreparedOfferedCandidate {
        intent: intent(),
        selected_schedule_bytes: schedule().encode(PhloGenesisPolicy::LIMITS).unwrap(),
        envelope_identity: [1; 32],
        funding_root: [2; 32],
        execution_root: [7; 32],
        phlo_limit: 10,
        phlo_price: amount(10),
        fee_rev: U256::ONE,
        rev_ceiling: amount(101),
    };
    let observed = observation();
    assert!(prepared
        .compare_private_replay(&observed, &observed)
        .is_ok());
    assert!(prepared
        .authorize_private_draft([9; 32], true, Some(0))
        .is_err());
    assert!(prepared
        .authorize_private_draft([1; 32], false, Some(0))
        .is_err());
    assert!(prepared
        .authorize_private_draft([1; 32], true, None)
        .is_err());
    let draft = prepared
        .authorize_private_draft([1; 32], true, Some(0))
        .expect("a complete private cut may be settled in isolation");
    assert_eq!(draft.envelope_identity(), [1; 32]);
    assert!(prepared.authorize_publication().is_err());
}

/// Added by G3 (DR-135, S11): item 13. The signed limit bounds only the
/// caller's part of the used phlo. A run that uses 5 past the limit 10 is
/// accepted when its owners paid those 5, and it exceeds the limit when
/// they paid 4. An owner part above the used phlo is rejected.
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the REV amounts are U256 token
// amounts of the same products.
#[test]
fn the_signed_limit_bounds_only_the_client_part() {
    let mut owned = observation();
    owned.phlo_used = 15;
    owned.fresh_phlo = 15;
    owned.owner_phlo = 5;
    owned.owner_rev = amount(5 * 3);
    owned.resource_rev = amount((15 - 5) * 10 + 5 * 3);
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &owned,
        &owned
    )
    .is_ok());
    let mut short = owned.clone();
    short.owner_phlo = 4;
    short.owner_rev = amount(4 * 3);
    short.resource_rev = amount((15 - 4) * 10 + 4 * 3);
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &short,
        &short
    )
    .is_err());
    let mut above = owned.clone();
    above.owner_phlo = 16;
    assert!(compare_state_bound_observations(
        [1; 32],
        [2; 32],
        [7; 32],
        10,
        amount(10),
        &above,
        &above
    )
    .is_err());
}
