use std::collections::{BTreeMap, HashMap};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{CostAuthority, CostSignature};
use models::rust::phlo_schedule::{PhloGenesisPolicy, PhloScheduleV1};
use proptest::prelude::*;

use super::*;
use crate::rust::interpreter::accounting::authority::{self, ResourceMultiset};
use crate::rust::interpreter::accounting::costs::Cost;
use crate::rust::interpreter::accounting::native_phlo_rules::{
    native_resource_compatibility_rule, NativePhloDimension, NativePhloRegionLimits,
};
use crate::rust::interpreter::accounting::phlo_controls::{
    check_phlo_controls, PhloScheduleBinding, SignedPhloControls,
};
use crate::rust::interpreter::accounting::Sig;

pub(super) fn with_contract<T>(
    limit: u64,
    weights: [u64; 4],
    action: impl FnOnce(NativePhloExecutionContract<'_>) -> T,
) -> T {
    with_priced_contract(limit, weights, 0, action)
}

pub(super) fn native_schedule(weights: [u64; 4], price: u64) -> PhloScheduleV1<'static> {
    PhloScheduleV1 {
        protocol_version: 6,
        network: b"native-test",
        shard: b"root",
        settlement_asset: b"REV",
        settlement_unit: b"atomic-REV",
        decimal_scale: 8,
        classes: NativePhloDimension::ALL
            .into_iter()
            .zip(weights)
            .zip([b"c".as_slice(), b"i", b"t", b"r"])
            .map(|((dimension, weight), name)| dimension.resource_class(name, weight))
            .collect(),
        // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the schedule price is a U256
        // token amount; the helper keeps its u64 price and widens it.
        // actual_price: price,
        actual_price: U256::from_u64(price),
        compatibility_rule: native_resource_compatibility_rule(),
    }
}

// Changed by DR-113: the fixtures keep a certified bound, so their exhaustion
// stays a certificate failure. The DR-113 tests name the signed limit.
pub(super) fn with_priced_contract<T>(
    limit: u64,
    weights: [u64; 4],
    price: u64,
    action: impl FnOnce(NativePhloExecutionContract<'_>) -> T,
) -> T {
    with_priced_contract_from(
        limit,
        limit,
        weights,
        price,
        NativeBoundSource::Certificate,
        |contract| action(contract.expect("a certified bound up to the limit is admissible")),
    )
}

/// Added by DR-113: a contract with an explicit resource bound and bound
/// source. The action receives the result of the guarded constructor.
pub(super) fn with_priced_contract_from<T>(
    limit: u64,
    bound: u64,
    weights: [u64; 4],
    price: u64,
    source: NativeBoundSource,
    action: impl FnOnce(Result<NativePhloExecutionContract<'_>, NativePhloExecutionError>) -> T,
) -> T {
    let descriptor = native_schedule(weights, price);
    let binding = PhloScheduleBinding::new(&descriptor, PhloGenesisPolicy::LIMITS).unwrap();
    let selected = binding.schedule();
    let schedules = [selected];
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the owner ceiling is a U256 token
    // amount.
    // let owner_ceilings = [price];
    let owner_ceilings = [U256::from_u64(price)];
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
            required_owner_ceilings: &owner_ceilings,
            permitted_schedules: &schedules,
        },
        selected,
        bound,
    )
    .unwrap();
    // Changed by DR-113: the contract names the source of its bound.
    // let contract = NativePhloExecutionContract::new(controls, &binding).unwrap();
    // action(contract)
    action(NativePhloExecutionContract::new(controls, &binding, source))
}

pub(super) fn config(limit: u64, weights: [u64; 4]) -> NativeRuntimeConfig {
    priced_config(limit, weights, 0)
}

pub(super) fn priced_config(limit: u64, weights: [u64; 4], price: u64) -> NativeRuntimeConfig {
    priced_config_from(limit, weights, price, NativeBoundSource::Certificate)
}

/// Added by DR-113: a runtime configuration whose bound is the limit, with the
/// given bound source.
pub(super) fn priced_config_from(
    limit: u64,
    weights: [u64; 4],
    price: u64,
    source: NativeBoundSource,
) -> NativeRuntimeConfig {
    with_priced_contract_from(limit, limit, weights, price, source, |contract| {
        let contract = contract.expect("a bound equal to the limit fits every source");
        NativeRuntimeConfig::new(contract, NativeBudgetTraceLimits {
            attempts: 100_000,
            path_segments: 4096,
            regions: NativePhloRegionLimits {
                regions: 1000,
                encoded_authority_bytes: 10_000_000,
            },
        })
    })
}

/// The path trie of the journal test fixtures: the one-segment paths
/// [(k, 0)] for k in 0..64, interned in order (C7b, DR-86).
pub(super) fn fixture_paths() -> Arc<NativePathTrie> {
    static PATHS: std::sync::LazyLock<Arc<NativePathTrie>> = std::sync::LazyLock::new(|| {
        let mut paths = NativePathTrie::new(1_024);
        for id in 0..64 {
            paths
                .intern(PathId::ROOT, &[(id, 0)])
                .expect("fixture path fits");
        }
        Arc::new(paths)
    });
    Arc::clone(&PATHS)
}

/// The node of the fixture path [(id, 0)].
pub(super) fn fixture_path(id: u64) -> PathId {
    fixture_paths()
        .find(&[(id, 0)])
        .expect("fixture paths cover ids below 64")
}

pub(super) fn journal_limits() -> NativeOperationJournalLimits {
    NativeOperationJournalLimits {
        budget: config(100, [0, 0, 1, 0]).limits,
        operations: 100_000,
        total_path_segments: 1_000_000,
        source_entries: 1_000_000,
        footprint_entries: 1_000_000,
        footprint_bytes: 10_000_000,
        predecessor_edges: 1_000_000,
    }
}

// Changed by DR-114: native funded execution runs stdout instead of banning it.
// The replacement is `native_funded_runtime_runs_stdout_and_charges_the_call`.
// #[tokio::test]
// async fn native_funded_runtime_rejects_external_output_before_dispatch() {
//     use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
//     use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
//
//     use crate::rust::interpreter::test_utils::resources::create_runtimes;
//
//     let mut manager = InMemoryStoreManager::new();
//     let stores = manager.r_space_stores().await.unwrap();
//     let (mut runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
//     runtime
//         .cost
//         .set_deploy_signature_funded(b"native-external-guard", Sig::Ground(vec![9]));
//     let result = runtime
//         .evaluate_with_native_phlo(
//             r#"new out(`rho:io:stdout`) in { out!("must not print") }"#,
//             HashMap::new(),
//             Blake2b512Random::create_from_bytes(b"native-external-guard"),
//             None,
//             config(1_000_000, [0; 4]),
//         )
//         .await;
//     let error = match result {
//         Ok(evaluation) => format!("{:?}", evaluation.errors),
//         Err(error) => error.to_string(),
//     };
//     assert!(error.contains("native funded execution forbids external service calls"));
// }

/// DR-114: native funded execution prints in play and charges the call.
#[tokio::test]
async fn native_funded_runtime_runs_stdout_and_charges_the_call() {
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    use crate::rust::interpreter::test_utils::resources::create_runtimes;

    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.unwrap();
    let (mut runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime
        .cost
        .set_deploy_signature_funded(b"native-external-print", Sig::Ground(vec![9]));
    let evaluation = runtime
        .evaluate_with_native_phlo(
            r#"new out(`rho:io:stdout`) in { out!("printed in play") }"#,
            HashMap::new(),
            Blake2b512Random::create_from_bytes(b"native-external-print"),
            None,
            config(1_000_000, [1; 4]),
        )
        .await
        .expect("the native evaluation runs");
    assert!(evaluation.errors.is_empty(), "{:?}", evaluation.errors);
    assert!(evaluation.native_phlo_usage.is_some_and(|usage| usage > 0));
}

pub(super) fn authority(owners: usize) -> CostAuthority {
    let signatures: Vec<CostSignature> = (0..owners)
        .map(|index| authority::sig_to_cost_signature(&Sig::Ground(vec![index as u8])).unwrap())
        .collect();
    let signature = signatures
        .into_iter()
        .reduce(|left, right| authority::compound_cost_signatures(&left, &right).unwrap())
        .unwrap_or_else(|| authority::sig_to_cost_signature(&Sig::Unit).unwrap());
    CostAuthority {
        regions: vec![authority::cost_region(&signature, b"native runtime", 0).unwrap()],
    }
}

fn reserve(
    budget: &RuntimeBudget,
    auth: &CostAuthority,
    id: u8,
    kind: u8,
    amount: u64,
) -> Result<(), InterpreterError> {
    let raw = ByteCharge {
        introduction_bytes: 0,
        transfer_bytes: amount,
        trace_bytes: 0,
    };
    with_operation(budget, || match kind {
        0 => {
            budget.reserve_produce_introduction_measured([id; 32], auth, raw, id.is_multiple_of(2))
        }
        1 => {
            budget.reserve_consume_introduction_measured([id; 32], auth, raw, id.is_multiple_of(2))
        }
        _ => budget.reserve_comm_authority_measured([id; 32], auth, raw),
    })
}

pub(super) fn with_operation<T>(budget: &RuntimeBudget, call: impl FnOnce() -> T) -> T {
    use std::sync::atomic::{AtomicU64, Ordering};

    use futures::FutureExt;
    use rspace_plus_plus::rspace::operation_context::{self, OperationOrder};
    static SEQUENCE: AtomicU64 = AtomicU64::new(0);
    let order = OperationOrder {
        session: budget.deploy_id(),
        path: vec![(SEQUENCE.fetch_add(1, Ordering::Relaxed), 0)].into(),
    };
    operation_context::scope(order, async { call() })
        .now_or_never()
        .unwrap()
}

#[test]
fn native_runtime_uses_native_weights_and_full_width_without_legacy_double_charge() {
    let budget = RuntimeBudget::new(Cost::create(1, "native test"));
    budget
        .reset_for_native_execution(config(u64::MAX, [0, 0, 1, 0]))
        .unwrap();
    let scope = budget.enter_comm_accounting_scope();
    let auth = authority(1);
    reserve(&budget, &auth, 0, 0, u64::MAX).unwrap();
    reserve(&budget, &auth, 0, 0, u64::MAX).unwrap();
    assert_eq!(budget.native_phlo_usage(), Some(u64::MAX));
    assert_eq!(budget.byte_observations().rows.len(), 1);
    assert!(budget.byte_observations().legacy_events().is_empty());
    assert!(matches!(
        reserve(&budget, &auth, 1, 2, 1),
        Err(InterpreterError::OutOfPhlogistonsError)
    ));
    assert_eq!(budget.native_phlo_usage(), Some(u64::MAX));
    assert_eq!(budget.byte_observations().rows.len(), 1);
    assert!(budget
        .reset_for_native_execution(config(0, [0; 4]))
        .is_err());
    drop(scope);
    assert_eq!(budget.total_cost().value, 0);
    budget
        .reset_for_native_execution(config(0, [0; 4]))
        .unwrap();
    let _scope = budget.enter_comm_accounting_scope();
    with_operation(&budget, || {
        budget.reserve_comm_authority_measured([2; 32], &auth, ByteCharge {
            introduction_bytes: u64::MAX,
            transfer_bytes: u64::MAX,
            trace_bytes: u64::MAX,
        })
    })
    .unwrap();
    assert_eq!(budget.native_phlo_usage(), Some(0));
}

#[test]
fn native_runtime_rejects_missing_measurements_and_preserves_usage_across_partial_clear() {
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(config(6, [2, 0, 0, 0]))
        .unwrap();
    let scope = budget.enter_comm_accounting_scope();
    let auth = authority(3);
    assert!(with_operation(&budget, || budget.reserve_comm_identity([3; 32])).is_err());
    assert!(with_operation(&budget, || budget
        .reserve_comm_authority_identity([3; 32], &auth))
    .is_err());
    assert!(with_operation(&budget, || budget
        .reserve_produce_introduction_identity([3; 32], &auth, 0, false))
    .is_err());
    assert!(budget.byte_observations().rows.is_empty());
    assert_eq!(budget.native_phlo_usage(), Some(0));
    assert!(budget.native_budget_recording().is_err());
    drop(scope);
    budget
        .reset_for_native_execution(config(6, [2, 0, 0, 0]))
        .unwrap();
    let _scope = budget.enter_comm_accounting_scope();
    reserve(&budget, &auth, 3, 2, 0).unwrap();
    let before = budget.byte_observations();
    reserve(&budget, &auth, 3, 2, 0).unwrap();
    assert_eq!(budget.byte_observations(), before);
    assert!(reserve(&budget, &auth, 3, 2, 1).is_err());
    assert_eq!(budget.native_phlo_usage(), Some(6));
    budget.install_authority_allocation(ResourceMultiset::default());
    assert_eq!(budget.native_phlo_usage(), Some(6));
    assert!(!budget.byte_observations().has_complete_measurements());
    assert!(reserve(&budget, &auth, 4, 2, 0).is_err());
    assert_eq!(budget.native_phlo_usage(), Some(6));
    assert_eq!(before.rows.len(), 1);
}

// Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the bound counts the
// region of the `owners`-leaf authority once, so the bound is 6 for every number of leaves, and it
// refuses the same rows as the bound `owners * 6` of the per-leaf count. The native usage keeps the
// whole charges. The reset was:
//         budget
//             .reset_for_native_execution(config(owners as u64 * 6, [2, 0, 1, 0]))
//             .unwrap();
#[test]
fn native_runtime_parallel_acceptance_never_overdraws_and_retains_exact_receipts() {
    for owners in [1, 3, 65] {
        let budget = RuntimeBudget::new(Cost::unsafe_max());
        budget
            .reset_for_native_execution(config(6, [2, 0, 1, 0]))
            .unwrap();
        let scope = budget.enter_comm_accounting_scope();
        let auth = authority(owners);
        std::thread::scope(|threads| {
            let barrier = Arc::new(std::sync::Barrier::new(8));
            for worker in 0..8 {
                let budget = budget.clone();
                let auth = &auth;
                let barrier = Arc::clone(&barrier);
                threads.spawn(move || {
                    barrier.wait();
                    let _ = reserve(&budget, auth, worker % 3, 2, (worker % 2) as u64);
                });
            }
        });
        let observed = budget.byte_observations();
        let sum: u64 = observed
            .rows
            .iter()
            .map(|row| (2 + row.measurement.unwrap().transfer_bytes) * owners as u64)
            .sum();
        assert_eq!(budget.native_phlo_usage(), Some(sum));
        // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the
        // accepted rows, each counted once, stay within the bound. It was:
        // assert!(sum <= owners as u64 * 6);
        let once: u64 = observed
            .rows
            .iter()
            .map(|row| 2 + row.measurement.unwrap().transfer_bytes)
            .sum();
        assert!(once <= 6);
        assert_eq!(budget.authority_events().len(), observed.rows.len());
        drop(scope);
    }
}

#[tokio::test]
async fn native_runtime_real_comm_replays_native_usage_and_complete_measurements() {
    use std::collections::HashMap;

    use crypto::rust::hash::blake2b512_random::Blake2b512Random;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    use crate::rust::interpreter::rho_runtime::RhoRuntime;
    use crate::rust::interpreter::test_utils::resources::create_runtimes;

    for (limit, weights) in [(0, [0; 4]), (1_000_000, [2, 3, 5, 7])] {
        let mut manager = InMemoryStoreManager::new();
        let stores = manager.r_space_stores().await.unwrap();
        let (mut play, mut replay, _) = create_runtimes(stores, false, &mut Vec::new()).await;
        for runtime in [&play, &replay] {
            runtime
                .cost
                .set_deploy_signature_funded(b"native-play-replay", Sig::Ground(vec![7]));
        }
        let root = play.get_root().await;
        let term = r#"new x in { x!(7) | for (@value <- x) { @"native-result"!(value) } }"#;
        let rand = Blake2b512Random::create_from_bytes(b"native-play-replay");
        let result = play
            .evaluate_with_native_phlo(
                term,
                HashMap::new(),
                rand.clone(),
                None,
                config(limit, weights),
            )
            .await
            .unwrap();
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        assert!(result.byte_observations.has_complete_measurements());
        assert!(result
            .byte_observations
            .rows
            .iter()
            .any(|row| row.kind == authority::AuthorityByteEventKind::Comm));
        assert!(result.native_phlo_usage.unwrap() <= limit);
        if limit > 0 {
            assert!(result.native_phlo_usage.unwrap() > 0);
        }
        let checkpoint = play.create_checkpoint().await;
        replay.reset(&root).await.unwrap();
        replay.rig(checkpoint.log).await.unwrap();
        let replayed = replay
            .evaluate_with_native_phlo(term, HashMap::new(), rand, None, config(limit, weights))
            .await
            .unwrap();
        assert!(replayed.errors.is_empty(), "{:?}", replayed.errors);
        replay.check_replay_data().await.unwrap();
        assert_eq!(result.native_phlo_usage, replayed.native_phlo_usage);
        assert_eq!(result.byte_observations, replayed.byte_observations);
        let recorded = result.native_budget_recording.as_ref().unwrap();
        let replay_recorded = replayed.native_budget_recording.as_ref().unwrap();
        assert_eq!(recorded.session, play.cost.deploy_id());
        assert_eq!(recorded.session, replay_recorded.session);
        assert_eq!(Some(recorded.used), result.native_phlo_usage);
        assert_eq!(recorded.used, replay_recorded.used);
        for (recording, observations) in [
            (recorded, &result.byte_observations),
            (replay_recorded, &replayed.byte_observations),
        ] {
            assert!(recording.attempts.iter().all(|row| row.granted));
            let observed = recording
                .attempts
                .iter()
                .map(|row| row.observation.as_ref())
                .collect::<Vec<_>>();
            assert_eq!(
                observed,
                observations
                    .rows
                    .iter()
                    .map(AsRef::as_ref)
                    .collect::<Vec<_>>()
            );
            assert!(recording.attempts.iter().all(|row| {
                row.occurrence.session == recording.session && row.occurrence.path.depth() != 0
            }));
        }
        let by_occurrence = |recording: &NativeBudgetRecording| {
            recording
                .attempts
                .iter()
                .map(|row| {
                    (
                        (
                            row.occurrence.session,
                            recording.paths.segments(row.occurrence.path),
                            row.occurrence.stage,
                        ),
                        (row.observation.clone(), row.granted),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(by_occurrence(recorded), by_occurrence(replay_recorded));
        let operations = result.native_operation_recording.as_ref().unwrap();
        let replay_operations = replayed.native_operation_recording.as_ref().unwrap();
        assert!(!operations.is_empty());
        let operation_sources = |rows: &[NativeOperationRecord], paths: &NativePathTrie| {
            rows.iter()
                .map(|row| {
                    (
                        (row.occurrence.session, paths.segments(row.occurrence.path)),
                        (
                            row.source.clone(),
                            row.comm.as_ref().map(|comm| comm.source.clone()),
                            row.completion,
                        ),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        };
        assert_eq!(
            operation_sources(operations, &recorded.paths),
            operation_sources(replay_operations, &replay_recorded.paths)
        );
        for (rows, budget) in [(operations, recorded), (replay_operations, replay_recorded)] {
            with_contract(limit, weights, |contract| {
                let checked = contract
                    .check_operation_journal(
                        budget.session,
                        budget,
                        Arc::clone(rows),
                        journal_limits(),
                    )
                    .unwrap();
                assert_eq!(checked.total(), budget.used);
                assert_eq!(checked.operation_count(), rows.len());
            });
            let mut links = std::collections::BTreeSet::new();
            for row in rows.iter() {
                assert!(row.budget_start <= row.budget_end);
                assert!(row.budget_end <= budget.attempts.len());
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
                // for link in std::iter::once(row.introduction)
                //     .chain(row.comm.as_ref().map(|comm| comm.observation))
                // {
                for link in row
                    .introduction
                    .into_iter()
                    .chain(row.comm.as_ref().and_then(|comm| comm.observation))
                {
                    match link {
                        NativeObservationLink::Attempt(index) => {
                            assert!(links.insert((0, index)));
                            assert!((row.budget_start..row.budget_end).contains(&index));
                            assert_eq!(budget.attempts[index].occurrence.path, row.occurrence.path);
                        }
                        NativeObservationLink::Retry(index) => {
                            assert!(links.insert((1, index)));
                            assert!((row.budget_start..=row.budget_end)
                                .contains(&budget.retries[index].fresh_before));
                            assert_eq!(budget.retries[index].occurrence.path, row.occurrence.path);
                        }
                        // Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S4): this test
                        // defers no operation, so no row names a deferral row.
                        NativeObservationLink::Precharged(_) => panic!("no operation is deferred"),
                    }
                }
            }
            assert_eq!(links.len(), budget.attempts.len() + budget.retries.len());
        }
        assert_eq!(checkpoint.root, replay.create_checkpoint().await.root);
    }
}

#[tokio::test]
async fn native_runtime_ceiling_stops_comm_before_its_continuation_runs() {
    use std::collections::HashMap;

    use crypto::rust::hash::blake2b512_random::Blake2b512Random;
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::{Expr, Par};

    use crate::rust::interpreter::rho_runtime::RhoRuntime;
    use crate::rust::interpreter::test_utils::resources::with_runtime;

    with_runtime("native-limit-", |mut runtime| async move {
        runtime
            .cost
            .set_deploy_signature_funded(b"native-limit", Sig::Ground(vec![7]));
        let result = runtime
            .evaluate_with_native_phlo(
                r#"new x in { x!(7) | for (@value <- x) { @"native-result"!(value) } }"#,
                HashMap::new(),
                Blake2b512Random::create_from_bytes(b"native-limit"),
                None,
                config(0, [1, 0, 0, 0]),
            )
            .await
            .unwrap();
        assert!(
            result
                .errors
                .iter()
                .any(|error| matches!(error, InterpreterError::OutOfPhlogistonsError)),
            "{:?}",
            result.errors
        );
        assert_eq!(result.native_phlo_usage, Some(0));
        let recording = result.native_budget_recording.as_ref().unwrap();
        assert_eq!(recording.used, 0);
        let operations = result.native_operation_recording.as_ref().unwrap();
        with_contract(0, [1, 0, 0, 0], |contract| {
            let checked = contract.check_operation_journal(
                recording.session, recording, Arc::clone(operations), journal_limits(),
            ).unwrap();
            assert_eq!(checked.total(), 0);
        });
        let denied: Vec<_> = operations.iter().filter(|row| {
            row.completion == rspace_plus_plus::rspace::rspace_interface::RSpaceOperationCompletion::Rejected
        }).collect();
        assert_eq!(denied.len(), 1);
        let comm = denied[0].comm.as_ref().unwrap();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the link is optional (F7). It was:
        // let NativeObservationLink::Attempt(index) = comm.observation else {
        let Some(NativeObservationLink::Attempt(index)) = comm.observation else {
            panic!("denied COMM cannot reference an accepted retry");
        };
        assert!(!recording.attempts[index].granted);
        assert_eq!(comm.source.produces.len(), 1);
        assert!(!comm.source.consume.persistent);
        assert!(recording.attempts.iter().any(|row| {
            !row.granted
                && row.occurrence.stage == super::super::native_phlo_rules::NativeAttemptStage::Comm
        }));
        assert_eq!(
            recording.attempts.iter().filter(|row| row.granted).count(),
            result.byte_observations.rows.len()
        );
        assert!(result
            .byte_observations
            .rows
            .iter()
            .all(|row| row.kind != authority::AuthorityByteEventKind::Comm));
        let output = Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::GString("native-result".to_owned())),
        }]);
        assert!(runtime.get_data(&output).await.is_empty());
    })
    .await;
}

#[tokio::test]
async fn native_runtime_reuse_isolates_parse_failure_and_legacy_evaluation() {
    use std::collections::HashMap;

    use crypto::rust::hash::blake2b512_random::Blake2b512Random;

    use crate::rust::interpreter::rho_runtime::RhoRuntime;
    use crate::rust::interpreter::test_utils::resources::with_runtime;

    with_runtime("native-reuse-", |mut runtime| async move {
        runtime
            .cost
            .set_deploy_signature_funded(b"native-reuse", Sig::Ground(vec![7]));
        let term = r#"new x in { x!(7) | for (@value <- x) { @"native-result"!(value) } }"#;
        let rand = Blake2b512Random::create_from_bytes(b"native-reuse");
        let first = runtime
            .evaluate_with_native_phlo(
                term,
                HashMap::new(),
                rand.clone(),
                None,
                config(1_000_000, [2, 3, 5, 7]),
            )
            .await
            .unwrap();
        assert!(first.errors.is_empty(), "{:?}", first.errors);
        assert!(first.native_phlo_usage.unwrap() > 0);
        let saved = first.byte_observations.clone();
        let invalid = runtime
            .evaluate_with_native_phlo(
                "new {",
                HashMap::new(),
                rand.clone(),
                None,
                config(0, [1, 0, 0, 0]),
            )
            .await
            .unwrap();
        assert!(matches!(invalid.errors.as_slice(), [
            InterpreterError::ParserError(_)
        ]));
        assert_eq!(invalid.native_phlo_usage, None);
        assert!(invalid.native_budget_recording.is_none());
        assert!(invalid.byte_observations.rows.is_empty());
        assert_eq!(runtime.cost.native_phlo_usage(), Some(0));
        assert!(runtime.cost.byte_observations().rows.is_empty());
        let legacy = runtime
            .evaluate(term, Cost::unsafe_max(), HashMap::new(), rand)
            .await
            .unwrap();
        assert!(legacy.errors.is_empty(), "{:?}", legacy.errors);
        assert_eq!(legacy.native_phlo_usage, None);
        assert!(legacy.native_budget_recording.is_none());
        assert!(legacy.cost.value > 0);
        assert_eq!(first.byte_observations, saved);
    })
    .await;
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(256))]
    #[test]
    fn native_runtime_histories_refine_idempotent_and_nonpersistent_acceptance(
        limit in 0_u64..1000,
        operations in prop::collection::vec((0_u8..8, 0_u8..3, 0_u64..12), 0..40),
    ) {
        let budget = RuntimeBudget::new(Cost::unsafe_max());
        budget.reset_for_native_execution(config(limit, [2, 0, 5, 0])).unwrap();
        let _scope = budget.enter_comm_accounting_scope();
        let auth = authority(3);
        let mut expected_usage = 0_u64;
        // Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the client
        // part, which counts the region of the three-leaf authority once.
        let mut expected_client = 0_u64;
        let mut expected_rows = 0;
        let mut identities = BTreeMap::new();
        let mut invalid = false;
        for (id, kind, raw) in operations {
            let idempotent = kind == 2 || id.is_multiple_of(2);
            // Changed by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B''): the
            // bound decides on the cost counted once, and the native usage keeps the whole cost.
            // It was:
            // let cost = (u64::from(kind == 2) * 2 + raw * 5) * 3;
            // let prior = if idempotent { identities.get(&(id, kind)).copied() } else { None };
            // let accepted = !invalid && match prior {
            //     Some(old_raw) => old_raw == raw,
            //     None => expected_usage + cost <= limit,
            // };
            let once = u64::from(kind == 2) * 2 + raw * 5;
            let cost = once * 3;
            let prior = if idempotent { identities.get(&(id, kind)).copied() } else { None };
            let accepted = !invalid && match prior {
                Some(old_raw) => old_raw == raw,
                None => expected_client + once <= limit,
            };
            prop_assert_eq!(reserve(&budget, &auth, id, kind, raw).is_ok(), accepted);
            invalid |= prior.is_some_and(|old_raw| old_raw != raw);
            if accepted && prior.is_none() {
                expected_usage += cost;
                expected_client += once;
                expected_rows += 1;
                if idempotent { identities.insert((id, kind), raw); }
            }
            prop_assert_eq!(budget.native_phlo_usage(), Some(expected_usage));
            prop_assert_eq!(budget.byte_observations().rows.len(), expected_rows);
            if invalid {
                prop_assert!(budget.native_budget_recording().is_err());
            } else {
                let recording = budget.native_budget_recording().unwrap().unwrap();
                prop_assert_eq!(recording.used, expected_usage);
                prop_assert_eq!(recording.attempts.iter().filter(|attempt| attempt.granted).count(), expected_rows);
                for retry in recording.retries.iter() {
                    let original = &recording.attempts[retry.accepted_attempt];
                    prop_assert!(original.granted);
                    prop_assert_eq!(&original.observation, &retry.observation);
                    prop_assert_ne!(&original.occurrence, &retry.occurrence);
                    prop_assert!(retry.accepted_attempt < retry.fresh_before);
                    prop_assert!(retry.fresh_before <= recording.attempts.len());
                }
            }
        }
        if !invalid {
            let recording = budget.native_budget_recording().unwrap().unwrap();
            let settings = config(limit, [2, 0, 5, 0]);
            with_contract(limit, [2, 0, 5, 0], |contract| {
                let mut checked = contract.check_budget_trace(
                    recording.session,
                    recording.attempts.clone(),
                    settings.limits,
                ).unwrap();
                assert_eq!(checked.total(), recording.used);
                for attempt in recording.attempts.iter().rev() {
                    let decision = checked.consume(
                        &attempt.occurrence, &attempt.observation,
                    ).unwrap();
                    assert_eq!(
                        matches!(decision, super::super::native_phlo_rules::NativeBudgetReplayDecision::Accepted { .. }),
                        attempt.granted,
                    );
                }
                assert_eq!(checked.finish().unwrap(), recording.used);
            });
        }
    }
}

// Added by the ca-canary merge of 2026-11-30 (R-17, arbitration verdict B'', test (i)): play and
// the fold of replay (`check_budget_trace`, which runs `check_budget_evidence`) take the same
// decision for a lane of two leaves at the bound. The work counted once at the bound is granted,
// and one phlo more is refused. The native usage of a granted lane is twice its work, because each
// leaf pays the full charge (F:296).
#[test]
fn play_and_the_replay_fold_agree_on_a_two_leaf_lane_at_the_bound() {
    const BOUND: u64 = 30;
    const WEIGHTS: [u64; 4] = [2, 0, 1, 0];
    let auth = authority(2);
    for (transfer, granted) in [(BOUND - 2, true), (BOUND - 1, false)] {
        let work = 2 + transfer;
        let usage = if granted { 2 * work } else { 0 };
        let budget = RuntimeBudget::new(Cost::unsafe_max());
        budget
            .reset_for_native_execution(config(BOUND, WEIGHTS))
            .expect("the native budget resets");
        let _scope = budget.enter_comm_accounting_scope();
        assert_eq!(
            reserve(&budget, &auth, 2, 2, transfer).is_ok(),
            granted,
            "play decides the work {work} against the bound {BOUND}"
        );
        assert_eq!(budget.native_phlo_usage(), Some(usage));
        let recording = budget
            .native_budget_recording()
            .expect("the recording of play is valid")
            .expect("the run has a recording");
        assert_eq!(recording.used, usage);
        assert_eq!(recording.attempts.len(), 1);
        assert_eq!(recording.attempts[0].granted, granted);
        let settings = config(BOUND, WEIGHTS);
        with_contract(BOUND, WEIGHTS, |contract| {
            let mut checked = contract
                .check_budget_trace(
                    recording.session,
                    recording.attempts.clone(),
                    settings.limits,
                )
                .expect("the fold accepts the recording of play");
            assert_eq!(checked.total(), usage);
            let attempt = &recording.attempts[0];
            let decision = checked
                .consume(&attempt.occurrence, &attempt.observation)
                .expect("the fold consumes the recorded attempt");
            assert_eq!(
                matches!(
                    decision,
                    super::super::native_phlo_rules::NativeBudgetReplayDecision::Accepted { .. }
                ),
                granted,
                "the fold decides the work {work} as play does"
            );
            assert_eq!(checked.finish().expect("the fold finishes"), usage);
        });
    }
}

#[path = "tests/recording.rs"]
mod recording_tests;

#[path = "tests/operations.rs"]
mod operation_tests;

#[path = "tests/operation_sources.rs"]
mod operation_source_tests;

#[path = "tests/observation_construction.rs"]
mod observation_construction_tests;

#[path = "tests/history_decode.rs"]
mod history_decode_tests;

#[path = "tests/store_keys.rs"]
mod store_key_tests;

// Added by DR-129 (M34): F4-F6 of the random-order restoration.
#[path = "tests/random_candidate_order.rs"]
mod random_candidate_order_tests;

// Added for bugs 11451 to 11453 (DR-131): replay of a deploy that touches a
// channel with many stored records.
#[path = "tests/large_channel.rs"]
mod large_channel_tests;

// Added by DR-132: native evaluation without the deterministic scheduler.
#[path = "tests/racing_evaluation.rs"]
mod racing_evaluation_tests;

// Added by DR-132 (F4): native variants of dev's deferral specs, and the
// reply-chain and re-issue loops.
#[path = "tests/deferral.rs"]
mod deferral_tests;

// Added by G3 (DR-135): every region of a native run records the price of
// the context that created it (plan S2).
#[path = "tests/region_price.rs"]
mod region_price_tests;

// Added by G3 (DR-135): a fired body runs for the owner of its seal, and a
// system body for its caller (plan S3).
#[path = "tests/body_owner.rs"]
mod body_owner_tests;

// Added by the ca-canary merge of 2026-12-01 (DR-146; Greg's route matrix of received data
// (seal_record_spec.rs@3c5d4fe4c), the guard K1 and the stack part of A8: received data runs under
// the continuation's membrane, and code without a seal record has no authority).
#[path = "tests/received_data_routes.rs"]
mod received_data_route_tests;

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 6 and 17; step 5; round 3
// arbitration, F2): the close's owner-only mode, its hold and its observation window (S7, S7b).
#[path = "tests/close_hold.rs"]
mod close_hold_tests;

// Added by the ca-canary merge of 2026-11-28 (request R-11 of S5-C; C2-2 option α): the close's
// owner charges under the close budgets of its binding, in play and in replay.
#[path = "tests/close_budgets.rs"]
mod close_budget_tests;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 16; step 5): the public κ entry point
// of record tags 16 and 20 (S5).
#[path = "tests/native_kappa.rs"]
mod native_kappa_tests;

// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): the deferral rows and the
// tag-3 run rows of journal V4.
#[path = "tests/deferral_rows.rs"]
mod deferral_row_tests;

// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; point 5, S2 (b)): the firing field
// and the scope flag of budget V5.
#[path = "tests/firing_field.rs"]
mod firing_field_tests;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a): the play tests of the
// evidence limits (recording format F3, F5, F7).
#[path = "tests/evidence_limits.rs"]
mod evidence_limits_tests;

/// DR-113: a native charge past a signed limit is the classified user failure
/// `SignedLimitExhausted`, and its charge is retained. The same charge past a
/// certified bound stays the certificate failure `OutOfPhlogistonsError`.
#[test]
fn signed_limit_exhaustion_is_a_classified_user_failure() {
    use crate::rust::interpreter::accounting::economic_failure::classify_errors;
    use crate::rust::interpreter::accounting::phlo_execution::PhloFailure;
    for (source, class) in [
        (NativeBoundSource::SignedLimit, PhloFailure::User),
        (NativeBoundSource::Certificate, PhloFailure::Certificate),
    ] {
        let budget = RuntimeBudget::new(Cost::create(1, "native test"));
        budget
            .reset_for_native_execution(priced_config_from(u64::MAX, [0, 0, 1, 0], 0, source))
            .unwrap();
        let scope = budget.enter_comm_accounting_scope();
        let auth = authority(1);
        reserve(&budget, &auth, 0, 0, u64::MAX).unwrap();
        let error = reserve(&budget, &auth, 1, 2, 1).expect_err("the charge exceeds the bound");
        match source {
            NativeBoundSource::SignedLimit => {
                assert!(matches!(error, InterpreterError::SignedLimitExhausted))
            }
            NativeBoundSource::Certificate => {
                assert!(matches!(error, InterpreterError::OutOfPhlogistonsError))
            }
        }
        let summary = classify_errors(std::slice::from_ref(&error)).unwrap();
        assert!(summary.contains(class));
        assert_eq!(
            summary.permits_retained_charge(),
            class == PhloFailure::User
        );
        assert_eq!(budget.native_phlo_usage(), Some(u64::MAX));
        drop(scope);
    }
}

/// DR-113: a signed-limit contract requires its bound to equal the signed
/// limit. A certified bound below the limit stays admissible.
#[test]
fn a_signed_limit_bound_is_the_signed_limit() {
    with_priced_contract_from(
        10,
        9,
        [1; 4],
        0,
        NativeBoundSource::SignedLimit,
        |contract| {
            assert!(matches!(
                contract,
                Err(NativePhloExecutionError::BoundSourceMismatch)
            ));
        },
    );
    with_priced_contract_from(
        10,
        9,
        [1; 4],
        0,
        NativeBoundSource::Certificate,
        |contract| {
            assert_eq!(
                contract
                    .expect("a certified bound below the limit is admissible")
                    .bound_source(),
                NativeBoundSource::Certificate
            );
        },
    );
    with_priced_contract_from(
        10,
        10,
        [1; 4],
        0,
        NativeBoundSource::SignedLimit,
        |contract| {
            assert_eq!(
                contract
                    .expect("the signed limit is admissible")
                    .bound_source(),
                NativeBoundSource::SignedLimit
            );
        },
    );
}

// Added by G3 (DR-135): the owner ledger of the recorder and the owner fold
// (plan S4).
#[path = "tests/owner_ledger.rs"]
mod owner_ledger_tests;
mod residue_restore;
