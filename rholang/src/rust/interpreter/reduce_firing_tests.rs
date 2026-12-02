//! Added by the ca-canary merge of 2026-11-25 (DR-140 items 8 and 9; step 6, part 2 items 3, 4, 6
//! and 8): the firing run of the reducer (`run_in_firing`) and the spawn of a firing's deferred
//! operations (`spawn_deferred_operations`). Revision 2 Part 4, step 6: the reducer's part of
//! `exhausted_firing_drops_deferred_ops_and_bills_bound` (the bill of the bound is the
//! recorder's fold), and the reducer's part of open question 16
//! (`deferred_ops_spawn_in_parallel_replay_does_not_stall`,
//! `sequential_deferred_runs_stall_native_replay` and
//! `deferred_ops_errors_are_drained_with_no_cut`). The native-replay forms of these rows need
//! S5-R's replay of deferral rows (lanes/S6/requests.md, R7) and its scope flags (B2).

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::CostSignature;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use shared::rust::u256::U256;

use super::*;
use crate::rust::interpreter::accounting::firing::{FiringHolder, FiringPlan};
use crate::rust::interpreter::accounting::owner_funding::{OwnerPurse, OwnerPurseSet};
use crate::rust::interpreter::rho_runtime::RhoRuntimeImpl;
use crate::rust::interpreter::test_utils::resources::create_runtimes;

/// The custody key of the one holder of the test firings, which also pays their charges.
const CUSTODY: [u8; 32] = [1; 32];

/// The bound of the test firings.
const FIRING_BOUND: u64 = 10;

/// The bound of a wait that ends when the code under test is correct.
const ENDS_WITHIN: Duration = Duration::from_secs(30);

/// How long a wait that must not end is observed.
const STAYS_OPEN_FOR: Duration = Duration::from_millis(200);

const FIRST_FAILURE: &str = "the first deferred operation fails";

const THIRD_FAILURE: &str = "the third deferred operation fails";

/// A plan with the bound `bound` and one holder, `CUSTODY`, which is also the payer.
fn plan(bound: u64) -> FiringPlan {
    let signature = CostSignature {
        value: Some(CostSignatureValue::Ground(vec![1; 4])),
    };
    FiringPlan {
        bound,
        payer: CUSTODY,
        holders: Arc::from([FiringHolder {
            custody: CUSTODY,
            signature: signature.clone(),
            purses: OwnerPurseSet::Single(OwnerPurse {
                custody: CUSTODY,
                signature,
            }),
            price: U256::from_u64(1),
        }]),
    }
}

async fn runtime() -> RhoRuntimeImpl {
    let mut manager = InMemoryStoreManager::new();
    let stores = manager.r_space_stores().await.expect("in-memory stores");
    let (runtime, _, _) = create_runtimes(stores, false, &mut Vec::new()).await;
    runtime
}

/// A deferred operation that sets `flag`.
fn flagging(flag: Arc<AtomicBool>) -> firing::Deferred {
    Box::new(move || {
        Box::pin(async move {
            flag.store(true, Ordering::SeqCst);
            Ok(())
        })
    })
}

/// Two deferred operations: the first waits for a signal that only the second sends. Each counts
/// in `ended` when it ends.
fn waiting_pair(ended: &Arc<AtomicUsize>) -> Vec<firing::Deferred> {
    let (signal, signalled) = tokio::sync::oneshot::channel::<()>();
    let (first_ended, second_ended) = (Arc::clone(ended), Arc::clone(ended));
    let waits: firing::Deferred = Box::new(move || {
        Box::pin(async move {
            signalled.await.map_err(|_| {
                InterpreterError::BugFoundError(
                    "the second operation dropped its signal".to_string(),
                )
            })?;
            first_ended.fetch_add(1, Ordering::SeqCst);
            Ok::<(), InterpreterError>(())
        })
    });
    let signals: firing::Deferred = Box::new(move || {
        Box::pin(async move {
            signal.send(()).map_err(|()| {
                InterpreterError::BugFoundError("the first operation stopped waiting".to_string())
            })?;
            second_ended.fetch_add(1, Ordering::SeqCst);
            Ok::<(), InterpreterError>(())
        })
    });
    vec![waits, signals]
}

/// Three deferred operations: the first and the third fail, and the second sets `flag`.
fn failing_around(flag: &Arc<AtomicBool>) -> Vec<firing::Deferred> {
    let first: firing::Deferred = Box::new(|| {
        Box::pin(async {
            Err::<(), InterpreterError>(InterpreterError::ReduceError(FIRST_FAILURE.to_string()))
        })
    });
    let third: firing::Deferred = Box::new(|| {
        Box::pin(async {
            Err::<(), InterpreterError>(InterpreterError::ReduceError(THIRD_FAILURE.to_string()))
        })
    });
    vec![first, flagging(Arc::clone(flag)), third]
}

/// The messages of `errors`, sorted.
fn messages(errors: &[InterpreterError]) -> Vec<String> {
    let mut messages = Vec::with_capacity(errors.len());
    for error in errors {
        messages.push(match error {
            InterpreterError::ReduceError(message) => message.clone(),
            other => format!("{other:?}"),
        });
    }
    messages.sort_unstable();
    messages
}

/// Open question 16 (P; the reducer's part of
/// `deferred_ops_spawn_in_parallel_replay_does_not_stall`): a firing's deferred operations are
/// spawned in parallel, so an operation that waits for a later one ends.
#[tokio::test]
async fn deferred_operations_run_in_parallel_so_one_that_waits_for_a_later_one_ends() {
    let ended = Arc::new(AtomicUsize::new(0));
    let errors = tokio::time::timeout(ENDS_WITHIN, spawn_deferred_operations(waiting_pair(&ended)))
        .await
        .expect("the deferred operations end");
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(ended.load(Ordering::SeqCst), 2);
}

/// Open question 16 (NC; the reducer's part of `sequential_deferred_runs_stall_native_replay`):
/// run one after the other, the same operations never end, because the first waits for the
/// second, which has not started. So the parallel test above needs the parallel spawn.
#[tokio::test]
async fn sequential_deferred_operations_never_end_when_one_waits_for_a_later_one() {
    let ended = Arc::new(AtomicUsize::new(0));
    let sequential = async {
        for operation in waiting_pair(&ended) {
            operation().await?;
        }
        Ok::<(), InterpreterError>(())
    };
    assert!(
        tokio::time::timeout(STAYS_OPEN_FOR, sequential)
            .await
            .is_err(),
        "the first operation waits for the second forever"
    );
    assert_eq!(ended.load(Ordering::SeqCst), 0);
}

/// Open question 16 (P; `deferred_ops_errors_are_drained_with_no_cut`): no error of a deferred
/// operation cuts the others. Without a deferred-dispatch scope the spawn awaits every operation
/// and returns every error; with one, the evaluation's drain does the same.
#[tokio::test]
async fn deferred_operation_errors_are_drained_with_no_cut() {
    let flag = Arc::new(AtomicBool::new(false));
    let errors = tokio::time::timeout(
        ENDS_WITHIN,
        spawn_deferred_operations(failing_around(&flag)),
    )
    .await
    .expect("the deferred operations end");
    assert_eq!(messages(&errors), [FIRST_FAILURE, THIRD_FAILURE]);
    assert!(
        flag.load(Ordering::SeqCst),
        "the first failure does not cut the second operation"
    );

    let flag = Arc::new(AtomicBool::new(false));
    let scope = Arc::new(DeferredDispatches::default());
    let returned = DEFERRED_DISPATCHES
        .scope(
            Arc::clone(&scope),
            spawn_deferred_operations(failing_around(&flag)),
        )
        .await;
    assert!(
        returned.is_empty(),
        "the evaluation's drain collects the errors"
    );
    let mut drained = Vec::new();
    tokio::time::timeout(ENDS_WITHIN, drain_dispatch_scope(&scope, &mut drained))
        .await
        .expect("the drain ends");
    assert_eq!(messages(&drained), [FIRST_FAILURE, THIRD_FAILURE]);
    assert!(flag.load(Ordering::SeqCst));
}

/// Items 3, 4 and 6 (design item 8): the run of a firing finishes the firing only after every task
/// that inherited its scope has ended, here a task that the body spawned and left running, so the
/// task's charge counts in the firing. Within its bound, the firing then spawns its deferred
/// operations. While the task runs, the run does not end and the deferred operation has not run.
#[tokio::test]
async fn a_firing_run_finishes_after_its_inherited_tasks_then_spawns_its_deferred_operations() {
    let runtime = runtime().await;
    let scope = Arc::new(FiringScope::new(plan(FIRING_BOUND)));
    let (release, released) = tokio::sync::oneshot::channel::<()>();
    let deferred_ran = Arc::new(AtomicBool::new(false));
    let left_running = Arc::new(std::sync::Mutex::new(None));
    let body = {
        let deferred_ran = Arc::clone(&deferred_ran);
        let left_running = Arc::clone(&left_running);
        async move {
            let firing = firing::current().expect("the body runs in its firing");
            firing.defer(flagging(deferred_ran));
            let task = spawn_in_dispatch_scope(async move {
                released.await.map_err(|_| {
                    InterpreterError::BugFoundError("the test dropped the release".to_string())
                })?;
                firing::current()
                    .expect("the task inherits the firing")
                    .owner_charge(&[CUSTODY], 3, 0, Vec::new())?;
                Ok::<DispatchType, InterpreterError>(DispatchType::Skip)
            });
            *left_running.lock().expect("the task slot") = Some(task);
            Ok(())
        }
    };
    let run = runtime.reducer.run_in_firing(Arc::clone(&scope), body);
    tokio::pin!(run);
    assert!(
        tokio::time::timeout(STAYS_OPEN_FOR, &mut run)
            .await
            .is_err(),
        "the run waits for the task that inherited the firing"
    );
    assert!(
        !deferred_ran.load(Ordering::SeqCst),
        "the firing has not finished, so its deferred operation has not run"
    );
    release.send(()).expect("the task waits for its release");
    let result = tokio::time::timeout(ENDS_WITHIN, run)
        .await
        .expect("the run ends with its task");
    assert!(result.is_ok(), "{result:?}");
    assert!(deferred_ran.load(Ordering::SeqCst));
    let task = left_running
        .lock()
        .expect("the task slot")
        .take()
        .expect("the body left its task");
    let ended = tokio::time::timeout(ENDS_WITHIN, task)
        .await
        .expect("the task has ended")
        .expect("the task was not aborted");
    match ended {
        Ok(DispatchType::Skip) => {}
        Ok(_) => panic!("the task returns the dispatch type that it made"),
        Err(error) => panic!("the task ends without an error: {error:?}"),
    }
    match scope.finish() {
        Finished::Within { used, .. } => assert_eq!(used, 3, "the task's charge counts"),
        Finished::Exhausted { .. } => panic!("the firing stays within its bound"),
    }
}

/// Item 6 with design item 8 (the reducer's part of
/// `exhausted_firing_drops_deferred_ops_and_bills_bound`): a firing whose body passes its bound
/// fails the run with `FiringExhausted`, once, and drops the operations that it deferred, before
/// and after the exhaustion.
#[tokio::test]
async fn an_exhausted_firing_run_fails_once_and_drops_its_deferred_operations() {
    let runtime = runtime().await;
    let scope = Arc::new(FiringScope::new(plan(FIRING_BOUND)));
    let deferred_ran = Arc::new(AtomicBool::new(false));
    let body = {
        let (before, after) = (Arc::clone(&deferred_ran), Arc::clone(&deferred_ran));
        async move {
            let firing = firing::current().expect("the body runs in its firing");
            firing.defer(flagging(before));
            let exhausted = firing.owner_charge(&[CUSTODY], FIRING_BOUND + 1, 0, Vec::new());
            firing.defer(flagging(after));
            exhausted
        }
    };
    let result = tokio::time::timeout(
        ENDS_WITHIN,
        runtime.reducer.run_in_firing(Arc::clone(&scope), body),
    )
    .await
    .expect("the run ends");
    assert!(
        matches!(result, Err(InterpreterError::FiringExhausted)),
        "{result:?}"
    );
    tokio::task::yield_now().await;
    assert!(
        !deferred_ran.load(Ordering::SeqCst),
        "an exhausted firing drops its deferred operations"
    );
    match scope.finish() {
        Finished::Exhausted { payer, bound, .. } => {
            assert_eq!(payer, CUSTODY);
            assert_eq!(bound, FIRING_BOUND);
        }
        Finished::Within { .. } => panic!("the firing passed its bound"),
    }
}
