use models::rhoapi::cost_signature::Value;
use models::rhoapi::{CostAuthority, CostRegion, CostSignatureCompound};
use models::rust::phlo_schedule::PhloGenesisPolicy;
use models::rust::rholang::sorter::cost_accounting_sorter::sort_signature;
use proptest::prelude::*;

use super::*;
// Changed by the dev merge of 2026-11-18 (DR-138 item 22): the stored form of a region price (32
// bytes, D4).
// use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::authority::{stored_price_bytes, AuthorityByteEventKind};
use crate::rust::interpreter::accounting::byte_accounting::ByteCharge;
use crate::rust::interpreter::accounting::native_phlo_rules::tests::schedule;
use crate::rust::interpreter::accounting::phlo_controls::{
    check_phlo_controls, SignedPhloControls,
};

mod budget_trace;

fn limits() -> NativePhloRegionLimits {
    NativePhloRegionLimits {
        regions: 4096,
        encoded_authority_bytes: 10_000_000,
    }
}

fn with_contract<R>(
    weights: [u64; 4],
    limit: u64,
    bound: u64,
    price: u64,
    test: impl FnOnce(NativePhloExecutionContract<'_>) -> R,
) -> R {
    let mut descriptor = schedule();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is a U256 token
    // amount; the helper keeps its u64 price and widens it.
    // descriptor.actual_price = price;
    descriptor.actual_price = U256::from_u64(price);
    for (class, weight) in descriptor.classes.iter_mut().zip(weights) {
        class.weight = weight;
    }
    let binding = PhloScheduleBinding::new(&descriptor, PhloGenesisPolicy::LIMITS).unwrap();
    let selected = binding.schedule();
    let permitted = [selected];
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner ceiling is a U256 token
    // amount.
    // let owners = [price];
    let owners = [U256::from_u64(price)];
    let controls = check_phlo_controls(
        selected.environment,
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the minimum price and the
        // machine maximum are U256 token amounts, and the machine maximum is the U256 maximum, as
        // the u64 maximum was the maximum of the old type.
        // 0,
        // u64::MAX,
        U256::ZERO,
        U256::MAX,
        SignedPhloControls {
            limit,
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the price ceiling is a U256
            // token amount.
            // price_ceiling: price,
            price_ceiling: U256::from_u64(price),
            required_owner_ceilings: &owners,
            permitted_schedules: &permitted,
        },
        selected,
        bound,
    )
    .unwrap();
    // Changed by DR-113: the contract names the source of its bound.
    // test(NativePhloExecutionContract::new(controls, &binding).unwrap())
    test(
        NativePhloExecutionContract::new(controls, &binding, NativeBoundSource::Certificate)
            .unwrap(),
    )
}

fn row(owners: usize, regions: usize, comm: bool, raw: [u64; 3]) -> Arc<ByteObservation> {
    let atom = CostSignature {
        value: Some(Value::Ground(vec![7])),
    };
    let signature = match owners {
        0 => CostSignature {
            value: Some(Value::Unit(true)),
        },
        1 => atom,
        _ => {
            sort_signature(&CostSignature {
                value: Some(Value::Compound(CostSignatureCompound {
                    elements: vec![atom; owners],
                })),
            })
            .term
        }
    };
    let mut authority = CostAuthority {
        regions: (0..regions)
            .map(|index| {
                let mut instance_id = vec![0; 32];
                instance_id[24..].copy_from_slice(&(index as u64).to_be_bytes());
                CostRegion {
                    instance_id,
                    signature: Some(signature.clone()),
                    // Added by the dev merge of 2026-11-18 (DR-138 item 22): the zero price is 32
                    // zero bytes (D4). The default price is empty, and `stored_price` refuses an
                    // empty price.
                    price: stored_price_bytes(U256::ZERO),
                    // Added by G3 (DR-135): no price and no caller.
                    ..Default::default()
                }
            })
            .collect(),
    };
    authority
        .regions
        .sort_by(|a, b| a.instance_id.cmp(&b.instance_id));
    Arc::new(ByteObservation {
        event_id: [4; 32],
        kind: if comm {
            AuthorityByteEventKind::Comm
        } else {
            AuthorityByteEventKind::ProduceIntroduction
        },
        authority,
        measurement: Some(ByteCharge {
            introduction_bytes: raw[0],
            transfer_bytes: raw[1],
            trace_bytes: raw[2],
        }),
        legacy_amount: None,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only: Vec::new(),
    })
}

#[test]
fn arbitrary_authorities_and_distinct_regions_keep_every_occurrence() {
    with_contract([2, 3, 5, 7], u64::MAX, u64::MAX, 0, |contract| {
        let mut meter = contract.reservation();
        let mut expected_total = 0;
        for owners in [0, 1, 2, 3, 65, 1024] {
            for regions in [1, 2, 3] {
                let observation = row(owners, regions, true, [11, 13, 17]);
                let prepared = meter.prepare(Arc::clone(&observation), limits()).unwrap();
                assert_eq!(
                    prepared.usage(),
                    (2 + 3 * 11 + 5 * 13 + 7 * 17) * owners as u64 * regions as u64
                );
                assert!(Arc::ptr_eq(prepared.observation(), &observation));
                meter.reserve(&prepared).unwrap();
                expected_total += prepared.usage();
                assert_eq!(meter.used(), expected_total);
            }
        }
    });
}

#[test]
fn full_width_quantities_zero_prices_zero_valuations_and_limits_are_exact() {
    with_contract([0, 1, 0, 0], u64::MAX, u64::MAX, 0, |contract| {
        let maximum = contract
            .prepare(row(1, 1, false, [u64::MAX, 0, 0]), limits())
            .unwrap();
        let zero = contract
            .prepare(row(0, 1, true, [u64::MAX; 3]), limits())
            .unwrap();
        let one = contract
            .prepare(row(1, 1, false, [1, 0, 0]), limits())
            .unwrap();
        let mut meter = contract.reservation();
        meter.reserve(&maximum).unwrap();
        meter.reserve(&zero).unwrap();
        assert_eq!(meter.used(), u64::MAX);
        assert!(matches!(
            meter.reserve(&one),
            Err(NativePhloExecutionError::Overflow)
        ));
        assert_eq!(meter.used(), u64::MAX);
    });
    with_contract([u64::MAX; 4], 0, 0, 0, |contract| {
        let zero = contract
            .prepare(row(0, 1, true, [u64::MAX; 3]), limits())
            .unwrap();
        let mut meter = contract.reservation();
        meter.reserve(&zero).unwrap();
        assert!(matches!(
            meter.prepare(row(2, 1, true, [0; 3]), limits()),
            Err(NativePhloExecutionError::Overflow)
        ));
    });
    with_contract([1; 4], 100, 3, 1, |contract| {
        let first = contract
            .prepare(row(1, 1, true, [2, 0, 0]), limits())
            .unwrap();
        let mut meter = contract.reservation();
        meter.reserve(&first).unwrap();
        assert!(matches!(
            meter.reserve(&first),
            Err(NativePhloExecutionError::BoundExceeded)
        ));
        assert_eq!(meter.used(), 3);
    });
}

#[test]
fn foreign_contracts_incomplete_measurements_and_bad_authorities_are_rejected() {
    with_contract([1; 4], 100, 100, 1, |contract| {
        let observation = row(3, 1, true, [1; 3]);
        let prepared = contract
            .prepare(Arc::clone(&observation), limits())
            .unwrap();
        with_contract([1; 4], 100, 100, 1, |other| {
            let mut meter = other.reservation();
            assert!(matches!(
                meter.reserve(&prepared),
                Err(NativePhloExecutionError::ContractMismatch)
            ));
            assert_eq!(meter.used(), 0);
        });
        for change in 0..5 {
            let mut altered = observation.as_ref().clone();
            match change {
                0 => altered.measurement = None,
                1 => altered.authority.regions.clear(),
                2 => altered.authority.regions[0]
                    .instance_id
                    .pop()
                    .map(|_| ())
                    .unwrap(),
                3 => altered.authority.regions[0].signature = None,
                _ => altered
                    .authority
                    .regions
                    .push(altered.authority.regions[0].clone()),
            }
            assert!(contract.prepare(Arc::new(altered), limits()).is_err());
        }
        assert!(contract
            .prepare(Arc::clone(&observation), NativePhloRegionLimits {
                regions: 0,
                ..limits()
            })
            .is_err());
        assert!(contract
            .prepare(Arc::clone(&observation), NativePhloRegionLimits {
                encoded_authority_bytes: 0,
                ..limits()
            })
            .is_err());
    });
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn arbitrary_reservation_histories_preserve_exact_usage_and_failure_atomicity(
        limit in any::<u64>(),
        charges in prop::collection::vec(prop_oneof![Just(0_u64), Just(u64::MAX), any::<u64>(), 0_u64..100], 0..80),
    ) {
        let mut used = 0_u64;
        let mut reference = 0_u128;
        for charge in charges {
            let expected = reference + u128::from(charge);
            let accepted = reserve_native_usage(&mut used, limit, charge).is_ok();
            prop_assert_eq!(accepted, expected <= u128::from(limit));
            if accepted { reference = expected; }
            prop_assert_eq!(u128::from(used), reference);
            prop_assert!(used <= limit);
        }
        let before = used;
        prop_assert!(reserve_native_usage(&mut used, limit, 0).is_ok());
        prop_assert_eq!(used, before);
    }

    #[test]
    fn prepared_usage_and_reservations_match_independent_integer_oracle(
        weights in prop::array::uniform4(0_u64..20),
        raw in prop::array::uniform3(0_u64..100),
        owners in 0_usize..80, regions in 1_usize..5, comm in any::<bool>(),
        limit in 0_u64..100_000, repeats in 0_usize..12,
    ) {
        // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the bound
        // counts each region once, and `used` still counts the whole charge, so the oracle keeps
        // both totals. It was:
        // with_contract(weights, limit, limit, 0, |contract| {
        //     let charge = contract.prepare(row(owners, regions, comm, raw), limits()).unwrap();
        //     let expected = (u128::from(comm) * u128::from(weights[0]) +
        //         raw.into_iter().zip(weights[1..].iter()).map(|(n,w)| u128::from(n) * u128::from(*w)).sum::<u128>()) * owners as u128 * regions as u128;
        //     assert_eq!(u128::from(charge.usage()), expected);
        //     let mut meter = contract.reservation();
        //     let mut used = 0_u128;
        //     for _ in 0..repeats {
        //         let fits = used + expected <= u128::from(limit);
        //         assert_eq!(meter.reserve(&charge).is_ok(), fits);
        //         if fits { used += expected; }
        //         assert_eq!(u128::from(meter.used()), used);
        //     }
        // });
        with_contract(weights, limit, limit, 0, |contract| {
            let charge = contract.prepare(row(owners, regions, comm, raw), limits()).unwrap();
            let per_region = u128::from(comm) * u128::from(weights[0]) +
                raw.into_iter().zip(weights[1..].iter()).map(|(n,w)| u128::from(n) * u128::from(*w)).sum::<u128>();
            let expected = per_region * owners as u128 * regions as u128;
            let once = per_region * u128::from(owners > 0) * regions as u128;
            assert_eq!(u128::from(charge.usage()), expected);
            assert_eq!(u128::from(charge.once_usage()), once);
            let mut meter = contract.reservation();
            let mut used = 0_u128;
            let mut client_used = 0_u128;
            for _ in 0..repeats {
                let fits = client_used + once <= u128::from(limit);
                assert_eq!(meter.reserve(&charge).is_ok(), fits);
                if fits {
                    used += expected;
                    client_used += once;
                }
                assert_eq!(u128::from(meter.used()), used);
                assert_eq!(u128::from(meter.client_used()), client_used);
            }
        });
    }
}

// Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the bound counts
// each region of the three-leaf row once, so the bound 4 is the bound 12 of the per-leaf count
// divided by the three leaves, and the same interleavings are refused. `used` keeps the whole
// charges and can exceed the bound; the client part stays within it. The first line of the body
// was:
//     let (policy, charges) = with_contract([2, 0, 1, 0], 12, 12, 0, |contract| {
#[test]
fn loom_reservation_and_receipt_publication_share_one_critical_section() {
    let (policy, charges) = with_contract([2, 0, 1, 0], 4, 4, 0, |contract| {
        let charges: Vec<_> = [(0, true, 1), (0, true, 2), (1, false, 1)]
            .into_iter()
            .map(|(identity, comm, transfer)| {
                let mut observation = row(3, 1, comm, [0, transfer, 0]);
                Arc::make_mut(&mut observation).event_id = [identity as u8; 32];
                let charge = contract.prepare(observation, limits()).unwrap();
                (identity, charge)
            })
            .collect();
        (contract.reservation().policy, charges)
    });
    loom::model(move || {
        let reservation = NativePhloReservation {
            policy: Arc::clone(&policy),
            used: 0,
            // Added by G3 (DR-135, S11).
            client_used: 0,
            // Added by G3 (DR-135, S4).
            owners: None,
        };
        let state = loom::sync::Arc::new(loom::sync::Mutex::new((reservation, [
            None::<PreparedNativePhloCharge>,
            None,
        ])));
        let mut handles = Vec::new();
        for (identity, charge) in charges.iter().cloned() {
            let shared = loom::sync::Arc::clone(&state);
            handles.push(loom::thread::spawn(move || {
                loom::thread::yield_now();
                let mut state = shared.lock().unwrap();
                if state.1[identity].is_none() && state.0.reserve(&charge).is_ok() {
                    state.1[identity] = Some(charge);
                }
                assert_eq!(
                    state.0.used(),
                    state
                        .1
                        .iter()
                        .flatten()
                        .map(PreparedNativePhloCharge::usage)
                        .sum::<u64>()
                );
                // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''):
                // the client part counts each published charge once and stays within the bound.
                // It was:
                // assert!(state.0.used() <= 12);
                assert_eq!(
                    state.0.client_used(),
                    state
                        .1
                        .iter()
                        .flatten()
                        .map(PreparedNativePhloCharge::once_usage)
                        .sum::<u64>()
                );
                assert!(state.0.client_used() <= 4);
            }));
        }
        for handle in handles {
            handle.join().unwrap();
        }
        let state = state.lock().unwrap();
        assert_eq!(
            state.0.used(),
            state
                .1
                .iter()
                .flatten()
                .map(PreparedNativePhloCharge::usage)
                .sum::<u64>()
        );
        for (identity, charge) in state.1.iter().enumerate() {
            if let Some(charge) = charge {
                assert_eq!(charge.observation().event_id, [identity as u8; 32]);
            }
        }
    });
}

/// Added by G3 (DR-135): an observation whose regions have their own
/// signatures. A signature is Unit (`0`), one ground (`1`) or a canonical
/// compound of that many grounds. The identities ascend, as canonical
/// authorities require.
fn mixed_row(owners: &[usize], comm: bool, raw: [u64; 3]) -> Arc<ByteObservation> {
    let mut regions = Vec::with_capacity(owners.len());
    for (index, count) in owners.iter().enumerate() {
        let atom = |byte: usize| CostSignature {
            value: Some(Value::Ground(vec![byte as u8, 7])),
        };
        let signature = match count {
            0 => CostSignature {
                value: Some(Value::Unit(true)),
            },
            1 => atom(index),
            _ => {
                sort_signature(&CostSignature {
                    value: Some(Value::Compound(CostSignatureCompound {
                        elements: (0..*count).map(atom).collect(),
                    })),
                })
                .term
            }
        };
        let mut instance_id = vec![0; 32];
        instance_id[24..].copy_from_slice(&(index as u64).to_be_bytes());
        regions.push(CostRegion {
            instance_id,
            signature: Some(signature),
            // The price does not change the usage of a region (R4).
            // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the region stores its price
            // as 32 bytes (D4); it was the u64 index.
            // price: index as u64,
            price: stored_price_bytes(U256::from_u64(index as u64)),
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308). It was:
            // caller: None,
            // Added by the ca-canary merge of 2026-11-25 (DR-140 item 1; step 6).
            firing_limit: None,
        });
    }
    Arc::new(ByteObservation {
        event_id: [5; 32],
        kind: if comm {
            AuthorityByteEventKind::Comm
        } else {
            AuthorityByteEventKind::ProduceIntroduction
        },
        authority: CostAuthority { regions },
        measurement: Some(ByteCharge {
            introduction_bytes: raw[0],
            transfer_bytes: raw[1],
            trace_bytes: raw[2],
        }),
        legacy_amount: None,
        // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution).
        data_only: Vec::new(),
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]

    /// Added by G3 (DR-135): the usage of each region position is the
    /// measured quantity times the region's leaf units, and the positions
    /// sum to the prepared usage (R4). The oracle is the loop that `prepare`
    /// ran before G3: one total over every occurrence, here in `u128`.
    #[test]
    fn region_usages_sum_to_the_prepared_usage(
        weights in prop::array::uniform4(0_u64..20),
        raw in prop::array::uniform3(0_u64..100),
        owners in prop::collection::vec(prop_oneof![Just(0_usize), Just(1_usize), 2_usize..7], 1..9),
        comm in any::<bool>(),
    ) {
        with_contract(weights, u64::MAX, u64::MAX, 0, |contract| {
            let observation = mixed_row(&owners, comm, raw);
            let charge = contract.prepare(Arc::clone(&observation), limits()).unwrap();
            let quantity = u128::from(comm) * u128::from(weights[0])
                + raw
                    .into_iter()
                    .zip(&weights[1..])
                    .map(|(amount, weight)| u128::from(amount) * u128::from(*weight))
                    .sum::<u128>();
            let total: u128 = owners.iter().map(|count| quantity * *count as u128).sum();
            assert_eq!(u128::from(charge.usage()), total);
            assert_eq!(charge.region_usages().len(), observation.authority.regions.len());
            assert_eq!(
                charge.region_usages().iter().map(|usage| u128::from(*usage)).sum::<u128>(),
                u128::from(charge.usage())
            );
            for (usage, count) in charge.region_usages().iter().zip(&owners) {
                assert_eq!(u128::from(*usage), quantity * *count as u128);
            }
        });
    }
}

/// Added by G3 (DR-135, S11): the caller's bound counts only the client part
/// of a charge (item 13). With bound 10, a charge of 30 whose owners pay 25
/// is accepted, because its client part is 5. A later charge of 10 with no
/// owner usage exceeds the bound. The total counts each granted charge, and
/// an error changes nothing.
#[test]
fn reserve_with_owner_usage_counts_only_the_client_part() {
    with_contract([0, 0, 1, 0], 10, 10, 0, |contract| {
        let charge = contract
            .prepare(row(1, 1, false, [0, 30, 0]), limits())
            .expect("a charge of 30");
        assert_eq!(charge.usage(), 30);
        let later = contract
            .prepare(row(1, 1, false, [0, 10, 0]), limits())
            .expect("a charge of 10");
        let mut meter = contract.reservation();
        meter
            .reserve_with_owner_usage(&charge, 25)
            .expect("the client part 5 fits the bound 10");
        assert_eq!((meter.used(), meter.client_used()), (30, 5));
        assert!(matches!(
            meter.reserve_with_owner_usage(&later, 0),
            Err(NativePhloExecutionError::BoundExceeded)
        ));
        assert_eq!(
            (meter.used(), meter.client_used()),
            (30, 5),
            "a denial changes nothing"
        );
        assert!(matches!(
            meter.reserve_with_owner_usage(&later, 11),
            Err(NativePhloExecutionError::Overflow)
        ));
        assert_eq!(
            (meter.used(), meter.client_used()),
            (30, 5),
            "an owner usage above the charge changes nothing"
        );
        meter
            .reserve_with_owner_usage(&later, 5)
            .expect("the client part 5 fills the bound");
        assert_eq!((meter.used(), meter.client_used()), (40, 10));
        assert!(matches!(
            meter.reserve(&later),
            Err(NativePhloExecutionError::BoundExceeded)
        ));
        assert_eq!((meter.used(), meter.client_used()), (40, 10));
    });
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): a row whose region
/// is sealed by the two-leaf compound of two distinct grounds, a (x) b.
fn two_leaf_row(raw: [u64; 3]) -> Arc<ByteObservation> {
    let mut observation = (*row(1, 1, false, raw)).clone();
    observation.authority.regions[0].signature = Some(
        sort_signature(&CostSignature {
            value: Some(Value::Compound(CostSignatureCompound {
                elements: vec![
                    CostSignature {
                        value: Some(Value::Ground(vec![7])),
                    },
                    CostSignature {
                        value: Some(Value::Ground(vec![8])),
                    },
                ],
            })),
        })
        .term,
    );
    Arc::new(observation)
}

/// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): every paying wallet
/// commits the bound, and the bound bounds the work of the run (F:329, F:334, F:343; r28:643,
/// r28:651). A two-leaf client lane whose work is the bound 30 fits it, each of its two wallets
/// does the work 30, and the whole usage 60 is recorded; the work 31 exceeds the bound. Before
/// R-17 the meter counted the lane once per leaf and refused the work 30 (lane S5-R, run 6 A1).
#[test]
fn a_two_leaf_client_lane_counts_its_work_once_against_the_bound() {
    with_contract([0, 0, 1, 0], 30, 30, 0, |contract| {
        let one_leaf = contract
            .prepare(row(1, 1, false, [0, 30, 0]), limits())
            .expect("a one-leaf charge");
        assert_eq!((one_leaf.usage(), one_leaf.once_usage()), (30, 30));
        let mut meter = contract.reservation();
        meter
            .reserve(&one_leaf)
            .expect("the one-leaf work 30 fits the bound 30");
        assert_eq!((meter.used(), meter.client_used()), (30, 30));
    });
    with_contract([0, 0, 1, 0], 30, 30, 0, |contract| {
        let two_leaf = contract
            .prepare(two_leaf_row([0, 30, 0]), limits())
            .expect("a two-leaf charge");
        let later = contract
            .prepare(two_leaf_row([0, 1, 0]), limits())
            .expect("a later two-leaf charge");
        assert_eq!((two_leaf.usage(), two_leaf.once_usage()), (60, 30));
        assert_eq!(two_leaf.region_usages(), [60_u64].as_slice());
        let mut meter = contract.reservation();
        meter
            .reserve(&two_leaf)
            .expect("the two-leaf work 30 fits the bound 30");
        assert_eq!((meter.used(), meter.client_used()), (60, 30));
        assert!(matches!(
            meter.reserve(&later),
            Err(NativePhloExecutionError::BoundExceeded)
        ));
        assert_eq!(
            (meter.used(), meter.client_used()),
            (60, 30),
            "a denial changes nothing"
        );
    });
    with_contract([0, 0, 1, 0], 30, 30, 0, |contract| {
        let over = contract
            .prepare(two_leaf_row([0, 31, 0]), limits())
            .expect("a two-leaf charge above the bound");
        assert_eq!((over.usage(), over.once_usage()), (62, 31));
        let mut meter = contract.reservation();
        assert!(matches!(
            meter.reserve(&over),
            Err(NativePhloExecutionError::BoundExceeded)
        ));
        assert_eq!(
            (meter.used(), meter.client_used()),
            (0, 0),
            "a denial changes nothing"
        );
    });
}

// Added by the ca-canary merge of 2026-11-30 (R-21; arbitration of 2026-11-30, section 3).
#[test]
fn a_price_zero_share_counts_in_the_owner_phlo_and_not_in_the_priced_owner_usage() {
    use crate::rust::interpreter::accounting::owner_funding::OwnerTableEntry;
    let purse = |byte: u8| OwnerPurse {
        custody: [byte; 32],
        signature: CostSignature {
            value: Some(Value::Ground(vec![byte; 4])),
        },
    };
    let share = |purses: OwnerPurseSet, units: u64, usage: u64, price: u64| OwnerRegionShare {
        purses: Some(purses),
        units,
        usage,
        amount: Some(U256::from_u64(usage * price)),
        comm_usage: 0,
        comm_amount: Some(U256::ZERO),
        vault_funded: false,
    };
    let charge =
        |shares: Vec<OwnerRegionShare>, restorations: Vec<([u8; 32], OwnerCharge)>| OwnerCharge {
            shares,
            transferee: None,
            restorations,
            transferee_vault_funded: false,
            holds: Vec::new(),
        };
    let vault = OwnerPurse {
        custody: [9; 32],
        signature: sort_signature(&CostSignature {
            value: Some(Value::Compound(CostSignatureCompound {
                elements: vec![purse(2).signature, purse(3).signature],
            })),
        })
        .term,
    };
    let mut entries: Vec<([u8; 32], OwnerTableEntry)> = Vec::with_capacity(4);
    entries.extend([1_u8, 2, 3, 9].map(|byte| {
        ([byte; 32], OwnerTableEntry {
            budget: U256::from_u64(1_000),
            funded: false,
        })
    }));
    let mut ledger =
        OwnerReservation::new(OwnerTable::new(entries, 4).expect("distinct custody keys"));
    let price_zero = |usage: u64| share(OwnerPurseSet::Single(purse(1)), 1, usage, 0);
    let compound = share(
        OwnerPurseSet::Compound {
            vault,
            atoms: vec![purse(2), purse(3)].into(),
        },
        2,
        6,
        2,
    );
    let restoration = charge(vec![price_zero(4)], Vec::new());
    let identity = [7; 32];
    let granted = charge(vec![price_zero(5), compound], vec![(
        identity,
        restoration.clone(),
    )]);
    let draws = ledger
        .allocate_parts(&granted, UnlistedRule::Play, None)
        .expect("the budgets cover the charge");
    ledger.grant(&draws, &granted).expect("the grant applies");
    assert_eq!(
        (ledger.usage(), ledger.priced_usage()),
        (11, 6),
        "a grant adds the price-0 share to the owner phlo only, and the compound share with \
         its 2 units to both (DR-135 item 13, DR-141 item 1)"
    );
    assert!(ledger
        .bill_reservation(&identity, &restoration)
        .expect("the reservation bills"));
    assert_eq!(
        (ledger.usage(), ledger.priced_usage()),
        (15, 6),
        "a billed reservation adds its price-0 share to the owner phlo only"
    );
    let fired = charge(vec![price_zero(7)], Vec::new());
    let fired_draws = ledger
        .allocate_parts(&fired, UnlistedRule::Play, None)
        .expect("a price-0 share draws nothing");
    ledger
        .bill_firing(&fired_draws, &fired)
        .expect("the firing bills");
    assert_eq!(
        (ledger.usage(), ledger.priced_usage()),
        (22, 6),
        "a billed firing adds its price-0 share to the owner phlo only"
    );
}
