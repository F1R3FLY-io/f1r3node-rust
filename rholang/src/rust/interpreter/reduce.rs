// See See rholang/src/main/scala/coop/rchain/rholang/interpreter/Reduce.scala

// Changed by DR-132: the per-call scope of dev queues task handles.
// use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::var::VarInstance;
use models::rhoapi::{
    cost_signature, BindPattern, Bundle, CostAuthority, CostSignature, CostSignatureCompound,
    CostSignedTerm, CostStack, EAnd, EDiv, EEq, EGt, EGte, EList, ELt, ELte, EMap, EMatches,
    EMethod, EMinus, EMinusMinus, EMod, EMult, ENeq, EOr, EPathMap, EPercentPercent, EPlus,
    EPlusPlus, ESet, ETuple, EVar, EZipper, Expr, GUnforgeable, If, KeyValuePair,
    ListParWithRandom, Match, New, Par, ParWithRandom, Receive, ReceiveBind, Send,
    TaggedContinuation, Var,
};
use models::rust::par_map::ParMap;
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set::ParSet;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use models::rust::pathmap_crate_type_mapper::PathMapCrateTypeMapper;
use models::rust::pathmap_zipper::RholangReadZipper;
use models::rust::rholang::implicits::{concatenate_pars, single_bundle, single_expr};
use models::rust::sorted_par_hash_set::SortedParHashSet;
use models::rust::sorted_par_map::SortedParMap;
use models::rust::string_ops::StringOps;
use models::rust::utils::{
    new_elist_par, new_emap_par, new_gbigint_expr, new_gint_expr, new_gint_par, new_gstring_par,
    union,
};
use prost::Message;
use rspace_plus_plus::rspace::merger::merging_logic::MergeType;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 items 5 and 6).
use rspace_plus_plus::rspace::rspace_interface::DeferredOperation;
use rspace_plus_plus::rspace::trace::event::{Consume, Produce};
use rspace_plus_plus::rspace::util::unpack_option_with_peek;
use tokio::sync::RwLock;
// Added by DR-132: the per-call scope of dev holds task handles.
use tokio::task::{JoinError, JoinHandle};

// Changed by G3 (DR-135): every region that the reducer creates carries the
// price of its creating context (R4).
// use super::accounting::authority::{
//     cost_region, cost_signature_to_sig, extend_authority, resolve_system_residue,
//     sig_to_cost_signature, system_residue_authority, AuthorityError, ResidueContext,
// };
// Changed by G3 (DR-135): a system body seals its residue through
// `residue_seal_of`, which records its caller (A1).
// use super::accounting::authority::{
//     cost_signature_to_sig, extend_authority, priced_cost_region, resolve_system_residue,
//     system_residue_authority, AuthorityError, ResidueContext,
// };
// Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)): the
// reducer opens its signed regions through `signed_region`. It was:
// use super::accounting::authority::{
//     extend_authority, priced_cost_region, resolve_system_residue, AuthorityError, ResidueContext,
// };
use super::accounting::authority::{
    extend_authority, resolve_system_residue, AuthorityError, ResidueContext,
};
use super::accounting::byte_accounting::{
    message_field_bytes, par_with_random_bytes, IntroductionMeasurement,
};
// Changed by DR-134 (DR-66 item 3): `equality_check_cost_legacy` is deleted with
// the legacy meter.
use super::accounting::costs::{
    bigint_comparison_cost, bigint_division_cost, bigint_modulo_cost, bigint_multiplication_cost,
    bigint_negation_cost, bigint_subtraction_cost, bigint_sum_cost, bigrat_comparison_cost,
    bigrat_division_cost, bigrat_multiplication_cost, bigrat_negation_cost,
    bigrat_subtraction_cost, bigrat_sum_cost, boolean_and_cost, boolean_or_cost,
    byte_array_append_cost, comparison_cost, division_cost, equality_check_cost, list_append_cost,
    method_call_cost, modulo_cost, multiplication_cost, new_bindings_cost, op_call_cost,
    receive_eval_cost, send_eval_cost, string_append_cost, subtraction_cost, sum_cost,
    var_eval_cost,
};
// Added by DR-132: the per-call scope records the failure classes.
use super::accounting::economic_failure::{
    classify_errors, EvaluationFailureSummary, FailureRecorder,
};
// Added by the ca-canary merge of 2026-11-25 (DR-140 items 8 and 9; step 6, part 2 items 3-6).
use super::accounting::firing::{self, Finished, FiringScope, ScopeTask};
// Added by G3 (DR-135): the context of a fired body (R1, A1).
// Changed by G3 (DR-135, S3b): the context also holds the held map, and the
// sends of Rule H record the holder of their datum.
// use super::accounting::owner_funding::{BodyContext, RegionOwner};
// Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): Rule H is removed, so the context
// holds no held map and a send records no holder. It was:
// use super::accounting::owner_funding::{
//     held_term_holder, strip_held_markers, BodyContext, HeldMap, RegionOwner, SendRecord,
// };
use super::accounting::owner_funding::{BodyContext, RegionOwner};
use super::accounting::phlo_execution::PhloFailure;
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5; round 3 arbitration,
// F2): a stack payment keeps `kept`, which reads the reservation. It was:
// use super::accounting::rev_stack::reserve::reservation;
use super::accounting::rev_stack::close_hold::kept;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 6, request R-8).
use super::accounting::rev_stack::close_order::CloseHandle;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::accounting::rev_stack::close_order::{close_call_active, in_close_call, CloseCall};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order)
use super::accounting::rev_stack::close_steps::{mint_in_close, pay_stacks_in_close};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; F8,
// C2-7).
use super::accounting::rev_stack::close_steps::{
    mint_in_close_charged, pay_stacks_in_close_charged,
};
// Changed by DR-132: the per-call scope of dev replaces the deterministic
// scheduler, which D3-A deletes.
// use super::deterministic_reduction::{self, DeterministicRSpace, ReductionCoordinator};
// Added by the ca-canary merge of 2026-11-25 (ruling 2, plan D.4): the REV
// stack hooks of the reducer read the branch's CostAuthority. Greg's seal
// records (G6) and membranes (G1) are not adopted. Restore command:
// git show 3c5d4fe4c:rholang/src/rust/interpreter/reduce.rs
use super::accounting::rev_stack::journal::{
    journal_open, journaled_transfers, record, JournalEntry,
};
// Added by the ca-canary merge of 2026-12-01 (R-18; arbitration of 2026-11-30, section 1, R18-a).
use super::accounting::rev_stack::kind::signature_names_a_kind;
use super::accounting::rev_stack::kind::{is_stack_body, stack_kind, KindStack, TokenKind};
use super::accounting::rev_stack::process::{hash_seal_admissible, split_hash_seals};
use super::accounting::rev_stack::region::{admissible, signature_owner};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; F8,
// C2-7).
use super::accounting::rev_stack::store_meter::{
    charge_move, move_charge, MoveCharge, NativeStoreMeter, SpaceStoreMeter, StoreCharge,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 24; step 6, part 2 item 7; F8).
use super::accounting::rev_stack::CellStore;
use super::accounting::rev_stack::{RevAmount, RevStackError, RevStacks, WalletOwner};
use super::accounting::RuntimeBudget;
use super::dispatch::{DispatchType, RhoDispatch, RholangAndScalaDispatcher};
use super::env::Env;
use super::errors::InterpreterError;
// Changed by DR-132 (D2-B): the per-call scope counts the tasks of a native
// replay evaluation.
// use super::execution_space::ExecutionSpace;
use super::execution_space::{EvaluationProgress, ExecutionSpace};
use super::matcher::has_locally_free::HasLocallyFree;
use super::metering::MeteredMachine;
use super::metrics_constants::{
    REDUCER_EVAL_MATCH_CALLS_METRIC, REDUCER_EVAL_MATCH_TIME_NS_METRIC,
    REDUCER_EVAL_NEW_CALLS_METRIC, REDUCER_EVAL_NEW_TIME_NS_METRIC,
    REDUCER_EVAL_RECEIVE_CALLS_METRIC, REDUCER_EVAL_RECEIVE_TIME_NS_METRIC,
    REDUCER_EVAL_SEND_CALLS_METRIC, REDUCER_EVAL_SEND_TIME_NS_METRIC, RHOLANG_METRICS_SOURCE,
};
use super::nesting::{check_nesting, MAX_EVALUATION_DEPTH};
use super::rho_runtime::RhoISpace;
use super::rho_type::{bigint_to_bytes, bytes_to_bigint};
use super::substitute::{Substitute, SubstituteTrait};
use super::util::{
    allocate_new_bindings, evaluation_random, owned_evaluation_terms, GeneratedMessage,
};
use super::{unwrap_option_ref, unwrap_option_safe};
use crate::rust::interpreter::accounting::costs::{
    add_cost, bytes_to_hex_cost, concat_bytes_cost, decode_utf8_cost, diff_cost, hex_to_bytes_cost,
    interpolate_cost, keys_method_cost, length_method_cost, lookup_cost, match_eval_cost,
    nth_method_call_cost, remove_cost, size_method_cost, slice_cost, take_cost, to_byte_array_cost,
    to_list_cost, union_cost, valid_utf8_prefix_len_cost,
};
use crate::rust::interpreter::matcher::spatial_matcher::{SpatialMatcherContext, StepBudget};
use crate::rust::interpreter::rho_type::RhoTuple2;
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; F8,
// C2-1).
use crate::rust::interpreter::rho_type::{RhoBoolean, RhoString};

/// Minimum remaining stack space (in bytes) before growing.
/// When the current stack has less than this amount remaining, a new stack segment is allocated.
// 128 KB is too small: a single recursion frame in the Rholang interpreter
// (eval → produce/consume → dispatch → eval) consumes more than 128 KB between
// stacker checks, so the overflow happens before stacker can grow the stack.
const STACK_RED_ZONE: usize = 1024 * 1024; // 1 MB

/// Size of each new stack segment allocated when the red zone is reached.
const STACK_GROW_SIZE: usize = 2 * 1024 * 1024; // 2 MB
const SINGLE_TERM_YIELD_INTERVAL: u64 = 256;

// Synchronous expression evaluation never awaits, so the nesting it reaches on
// a thread depends only on the expression and its values.
thread_local! {
    static EVALUATION_DEPTH: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

struct EvaluationDepth;

impl EvaluationDepth {
    fn enter() -> Result<Self, InterpreterError> {
        EVALUATION_DEPTH.with(|depth| {
            let next = depth.get() + 1;
            if next > MAX_EVALUATION_DEPTH {
                Err(InterpreterError::NestingLimitExceeded {
                    limit: MAX_EVALUATION_DEPTH,
                })
            } else {
                depth.set(next);
                Ok(EvaluationDepth)
            }
        })
    }
}

impl Drop for EvaluationDepth {
    fn drop(&mut self) { EVALUATION_DEPTH.with(|depth| depth.set(depth.get() - 1)); }
}

/// A Future wrapper that dynamically grows the thread stack during polling.
///
/// The Rholang interpreter uses deep async recursion: eval → produce/consume → dispatch → eval.
/// Each poll of this recursive future chain adds stack frames. In debug builds, unoptimized
/// async state machines consume ~1-2KB per recursion level, causing stack overflow with the
/// default 2MB thread stack.
///
/// `StackGrowingFuture` wraps each recursive entry point (eval, produce, consume, dispatch).
/// On each poll, `stacker::maybe_grow` checks remaining stack space. If below STACK_RED_ZONE,
/// it allocates a new STACK_GROW_SIZE segment and runs the poll there. This allows arbitrarily
/// deep Rholang recursion (e.g., longslow.rho with 32768 iterations) without stack overflow.
///
/// See: https://github.com/F1R3FLY-io/f1r3node/issues/305
/// See: https://github.com/F1R3FLY-io/f1r3node/issues/306
struct StackGrowingFuture<F> {
    inner: F,
}

impl<F: Future> Future for StackGrowingFuture<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: Structural pin projection on a single-field struct with no Drop impl.
        // `inner` is only accessed through this pinned projection, and StackGrowingFuture
        // does not implement Unpin when F doesn't, preserving pin guarantees.
        let inner = unsafe { self.map_unchecked_mut(|s| &mut s.inner) };
        stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || inner.poll(cx))
    }
}

/// A spawned task handle that aborts the task when the handle is dropped before
/// the task completes, so cancelling an owner cancels the tasks it spawned.
struct AbortOnDrop<T>(JoinHandle<T>);

impl<T> Future for AbortOnDrop<T> {
    type Output = Result<T, JoinError>;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        Pin::new(&mut self.get_mut().0).poll(cx)
    }
}

impl<T> Drop for AbortOnDrop<T> {
    fn drop(&mut self) { self.0.abort(); }
}

type DispatchHandle = AbortOnDrop<Result<DispatchType, InterpreterError>>;

/// Returns the current deferred-dispatch scope when the dispatch of
/// `continuation` can be deferred. It cannot for a system-process continuation
/// (its `DispatchType` updates the produce event) or without a scope (a direct
/// `eval` call without `inj`); such a dispatch runs inline.
fn deferral_scope(continuation: &TaggedContinuation) -> Option<Arc<DeferredDispatches>> {
    match continuation.tagged_cont {
        Some(TaggedCont::ParBody(_)) => DEFERRED_DISPATCHES.try_with(Arc::clone).ok(),
        _ => None,
    }
}

#[derive(Default)]
struct DeferredState {
    handles: VecDeque<DispatchHandle>,
    closed: bool,
}

/// Added by DR-132 (dev `reduce.rs:146-187`): the deferred tasks of one `inj`
/// call.
///
/// A task registers the handle of every task it defers before the task itself
/// completes, so when the queue is empty and the drain in `inj` awaits nothing,
/// no deferred task is still running. After `close`, the queued handles are
/// dropped (which aborts their tasks) and a late registration aborts at once.
///
/// The scope also holds the failure recorder of the call (§3.5 of the DR-132
/// plan). A reducer clone cannot carry the recorder, because the dispatcher
/// evaluates each body through the root reducer cell.
#[derive(Default)]
struct DeferredDispatches {
    state: std::sync::Mutex<DeferredState>,
    failures: FailureRecorder,
    /// Added by DR-132 (D2-B): the progress of a native replay evaluation,
    /// which counts every task of the scope for the stall rule.
    progress: Option<Arc<dyn EvaluationProgress>>,
    /// Added by the ca-canary merge of 2026-11-28 (open question 16; model NativeFiringRecord
    /// control `SequentialDeferredRuns`): in a test, the deferred operations of the firings of
    /// this evaluation run one at a time in deferral order. Production builds have no such
    /// field.
    #[cfg(test)]
    sequential_deferred_runs: bool,
}

impl DeferredDispatches {
    fn lock(&self) -> std::sync::MutexGuard<'_, DeferredState> {
        self.state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    fn push(&self, handle: DispatchHandle) {
        let mut state = self.lock();
        if !state.closed {
            state.handles.push_back(handle);
        }
    }

    fn pop(&self) -> Option<DispatchHandle> { self.lock().handles.pop_front() }

    fn close(&self) {
        // Added by DR-132 (D2-B): the progress word closes before any handle
        // aborts its task, so the aborts declare no stall.
        self.close_progress();
        let handles = {
            let mut state = self.lock();
            state.closed = true;
            std::mem::take(&mut state.handles)
        };
        drop(handles);
    }

    /// Added by DR-132 (D2-B): closes the progress word of a native replay
    /// evaluation.
    fn close_progress(&self) {
        if let Some(progress) = &self.progress {
            progress.close();
        }
    }

    /// Records the failure classes of `errors`, as the session of the
    /// scheduler did. A classification that cannot allocate counts as a
    /// platform failure.
    fn record(&self, errors: &[InterpreterError]) {
        if errors.is_empty() {
            return;
        }
        let summary = classify_errors(errors)
            .unwrap_or_else(|_| EvaluationFailureSummary::single(PhloFailure::Platform));
        self.failures.record(summary);
    }
}

struct CloseOnDrop(Arc<DeferredDispatches>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) { self.0.close(); }
}

/// Added by DR-132 (D2-B): the live count of one task of a native replay
/// evaluation. It drops when the future of the task ends: normally, by a
/// panic or by an abort.
struct LiveToken(Arc<dyn EvaluationProgress>);

impl Drop for LiveToken {
    fn drop(&mut self) { self.0.finish(); }
}

/// Added by DR-132 (D2-B): whether the current task is counted by the
/// evaluation of the replay `identity`. The root and every task of the
/// per-call scope are counted.
pub(crate) fn counted_task(identity: usize) -> bool {
    DEFERRED_DISPATCHES
        .try_with(|scope| {
            scope
                .progress
                .as_ref()
                .is_some_and(|progress| progress.identity() == identity)
        })
        .unwrap_or(false)
}

tokio::task_local! {
    static DEFERRED_DISPATCHES: Arc<DeferredDispatches>;
}

// Added by the ca-canary merge of 2026-11-28 (open question 16; model NativeFiringRecord control
// `SequentialDeferredRuns`): the test-only switch of the sequential mode of
// `spawn_deferred_operations`. Production builds have no switch.
#[cfg(test)]
tokio::task_local! {
    static SEQUENTIAL_DEFERRED_RUNS: bool;
}

/// Added by the ca-canary merge of 2026-11-28 (open question 16; model NativeFiringRecord control
/// `SequentialDeferredRuns`): runs `future` so that each evaluation that it starts runs the
/// deferred operations of its firings one at a time in deferral order. The evaluation reads the
/// switch when it opens its deferred-dispatch scope, so `future` must start the evaluation in
/// its own task.
#[cfg(test)]
pub(crate) async fn with_sequential_deferred_runs<F: Future>(future: F) -> F::Output {
    SEQUENTIAL_DEFERRED_RUNS.scope(true, future).await
}

/// Added by the ca-canary merge of 2026-11-28 (open question 16): whether the running test
/// asks for the sequential mode.
#[cfg(test)]
fn sequential_deferred_runs_requested() -> bool {
    SEQUENTIAL_DEFERRED_RUNS
        .try_with(|sequential| *sequential)
        .unwrap_or(false)
}

/// Added by the ca-canary merge of 2026-11-28 (open question 16): whether the deferred-dispatch
/// scope of the running task is in the sequential mode.
#[cfg(test)]
fn sequential_deferred_runs() -> bool {
    DEFERRED_DISPATCHES
        .try_with(|scope| scope.sequential_deferred_runs)
        .unwrap_or(false)
}

/// Spawns a task that inherits the deferred-dispatch scope of the caller, if any.
/// Every spawn in the evaluator must go through this function: a task without
/// the scope runs COMM bodies inline and rebuilds the nested-future chain.
fn spawn_in_dispatch_scope<F>(future: F) -> AbortOnDrop<F::Output>
where
    F: Future + std::marker::Send + 'static,
    F::Output: std::marker::Send + 'static,
{
    // Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 items 3 and 6):
    // a task started in a firing scope runs in it and counts in it until it ends.
    let future = firing::inherit(future);
    // Changed by DR-132 (D2-B): a task of a native replay evaluation counts
    // as live from before its spawn until its future ends. The token is bound
    // first, so it drops after the future and after any wait inside it.
    // AbortOnDrop(match DEFERRED_DISPATCHES.try_with(Arc::clone) {
    //     Ok(scope) => tokio::spawn(DEFERRED_DISPATCHES.scope(scope, future)),
    //     Err(_) => tokio::spawn(future),
    // })
    AbortOnDrop(match DEFERRED_DISPATCHES.try_with(Arc::clone) {
        Ok(scope) => match scope.progress.clone() {
            Some(progress) => {
                progress.enter();
                let token = LiveToken(progress);
                tokio::spawn(DEFERRED_DISPATCHES.scope(scope, async move {
                    let _live = token;
                    future.await
                }))
            }
            None => tokio::spawn(DEFERRED_DISPATCHES.scope(scope, future)),
        },
        Err(_) => tokio::spawn(future),
    })
}

fn split_kind(
    signature: &CostSignature,
) -> Result<Option<(KindStack, Option<CostSignature>)>, InterpreterError> {
    let elements = match &signature.value {
        Some(cost_signature::Value::Compound(compound)) => compound.elements.clone(),
        _ => vec![signature.clone()],
    };
    // Changed by the ca-canary merge of 2026-12-01 (R-18; arbitration of 2026-11-30, section 1,
    // R18-a): the kind elements are those of `signature_names_a_kind`, the predicate that A5
    // (`comm_transferee`) shares, so that the two cannot drift apart. It was:
    // let (kinds, payers): (Vec<_>, Vec<_>) = elements
    //     .into_iter()
    //     .partition(|element| stack_kind(element).is_some());
    let (kinds, payers): (Vec<_>, Vec<_>) = elements.into_iter().partition(signature_names_a_kind);
    let stack = match kinds.as_slice() {
        [] => return Ok(None),
        [kind] => stack_kind(kind).expect("a kind element"),
        _ => {
            return Err(InterpreterError::ReduceError(
                "a token stack may name only one kind".to_string(),
            ))
        }
    };
    let payer = match payers.len() {
        0 => None,
        1 => payers.into_iter().next(),
        _ => Some(CostSignature {
            value: Some(cost_signature::Value::Compound(CostSignatureCompound {
                elements: payers,
            })),
        }),
    };
    Ok(Some((stack, payer)))
}

fn join_error(err: JoinError) -> InterpreterError {
    if err.is_cancelled() {
        InterpreterError::ReduceError(format!("task cancelled: {}", err))
    } else {
        InterpreterError::ReduceError(format!("task panicked: {}", err))
    }
}

/// Added by DR-132 (F5): awaits the tasks of `scope` until none is left, and
/// adds the error of each failed task to `errors`. A task that panicked or
/// was cancelled adds its join error. Then it records the failure classes of
/// the whole list into the scope, before an aggregate collapses the list.
// Changed by DR-132 (D2-B): the drain holds the awaited handle in `InFlight`,
// so a cancelled drain closes the progress word before the handle aborts its
// task.
// async fn drain_dispatch_scope(scope: &DeferredDispatches, errors: &mut Vec<InterpreterError>) {
//     while let Some(handle) = scope.pop() {
//         match handle.await {
//             Ok(Err(err)) => errors.push(err),
//             Err(join_err) => errors.push(join_error(join_err)),
//             Ok(Ok(_)) => {}
//         }
//     }
//     scope.record(errors);
// }
async fn drain_dispatch_scope(scope: &DeferredDispatches, errors: &mut Vec<InterpreterError>) {
    while let Some(handle) = scope.pop() {
        let mut in_flight = InFlight { scope, handle };
        match (&mut in_flight.handle).await {
            Ok(Err(err)) => errors.push(err),
            Err(join_err) => errors.push(join_error(join_err)),
            Ok(Ok(_)) => {}
        }
    }
    scope.record(errors);
}

/// Added by DR-132 (D2-B): the handle that the drain awaits. When the drain
/// is dropped while the task runs, the evaluation is cancelled: the progress
/// word closes before the handle field aborts the task, so the abort declares
/// no stall.
struct InFlight<'a> {
    scope: &'a DeferredDispatches,
    handle: DispatchHandle,
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if !self.handle.0.is_finished() {
            self.scope.close_progress();
        }
    }
}

/// Added by DR-132 (P13): records the failure classes of `errors` into the
/// scope of the current call. Without a scope nothing records, as the
/// scheduler recorded nothing without a session.
fn record_evaluator_failures(errors: &[InterpreterError]) {
    let _ = DEFERRED_DISPATCHES.try_with(|scope| scope.record(errors));
}

/// Added by DR-132 (T6): runs `future` inside a new per-call scope, as
/// `inj_with_observation` does, and then drains the tasks of the scope. It
/// returns the result of `future`, the failure classes of the scope and the
/// errors of the drained tasks.
#[cfg(test)]
async fn with_dispatch_scope<T>(
    future: impl Future<Output = T>,
) -> (T, EvaluationFailureSummary, Vec<InterpreterError>) {
    let scope = Arc::new(DeferredDispatches::default());
    let _close_on_drop = CloseOnDrop(scope.clone());
    let result = DEFERRED_DISPATCHES.scope(scope.clone(), future).await;
    let mut errors = Vec::new();
    drain_dispatch_scope(&scope, &mut errors).await;
    (result, scope.failures.snapshot(), errors)
}

/// Added by DR-132 (D2-B): runs `root` as the root of a counted evaluation of
/// `progress`, as `inj_with_observation` does, and then drains the tasks that
/// `spawn_counted` started. It returns the result of the root and the errors
/// of the drained tasks, or the error of `begin`.
#[cfg(test)]
pub(crate) async fn with_counted_evaluation<T>(
    progress: Arc<dyn EvaluationProgress>,
    root: impl Future<Output = T>,
) -> Result<(T, Vec<InterpreterError>), rspace_plus_plus::rspace::errors::RSpaceError> {
    progress.begin()?;
    let token = LiveToken(progress.clone());
    let scope = Arc::new(DeferredDispatches {
        progress: Some(progress),
        ..DeferredDispatches::default()
    });
    let _close_on_drop = CloseOnDrop(scope.clone());
    let result = DEFERRED_DISPATCHES.scope(scope.clone(), root).await;
    drop(token);
    let mut errors = Vec::new();
    drain_dispatch_scope(&scope, &mut errors).await;
    Ok((result, errors))
}

/// Added by DR-132 (D2-B): spawns `task` as a counted task of the current
/// evaluation of `with_counted_evaluation`. The handle aborts the task.
#[cfg(test)]
pub(crate) fn spawn_counted<F>(task: F) -> tokio::task::AbortHandle
where F: Future<Output = Result<(), InterpreterError>> + std::marker::Send + 'static {
    DEFERRED_DISPATCHES.with(|scope| {
        let handle =
            spawn_in_dispatch_scope(async move { task.await.map(|()| DispatchType::Skip) });
        let abort = handle.0.abort_handle();
        scope.push(handle);
        abort
    })
}

type DispatchFuture = Pin<
    Box<dyn futures::Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send>,
>;

/// Runs a COMM's dispatch and the produces that accompany it (a persistent
/// retry, peek restorations) as parallel tasks. Only the dispatch can return
/// `FailedNonDeterministicCall`; it counts as a failure. On its own it is
/// returned unchanged, so `produce_inner` records the producing event as
/// failed; with other errors it is aggregated with them.
/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 3): the progress
/// of the evaluation in which the running task counts, if it is counted.
fn current_progress() -> Option<Arc<dyn EvaluationProgress>> {
    DEFERRED_DISPATCHES
        .try_with(|scope| scope.progress.clone())
        .ok()
        .flatten()
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 4; open question
/// 16): spawns the deferred operations of a firing in parallel, outside its scope. In an
/// evaluation with a deferred-dispatch scope the drain of the evaluation awaits them with every
/// other task and collects their errors; without one they are awaited here. No error cuts the
/// others.
async fn spawn_deferred_operations(deferred: Vec<firing::Deferred>) -> Vec<InterpreterError> {
    // Added by the ca-canary merge of 2026-11-28 (open question 16; model NativeFiringRecord
    // control `SequentialDeferredRuns`): in the test-only sequential mode, the operations run one
    // at a time. Non-test builds do not have the mode.
    #[cfg(test)]
    if sequential_deferred_runs() {
        return run_deferred_operations_in_sequence(deferred).await;
    }
    let mut handles = Vec::with_capacity(deferred.len());
    handles.extend(deferred.into_iter().map(|operation| {
        spawn_in_dispatch_scope(async move {
            firing::dispatching(None, operation())
                .await
                .map(|()| DispatchType::Skip)
        })
    }));
    match DEFERRED_DISPATCHES.try_with(Arc::clone) {
        Ok(scope) => {
            for handle in handles {
                scope.push(handle);
            }
            Vec::new()
        }
        Err(_) => {
            let mut errors = Vec::with_capacity(handles.len());
            for handle in handles {
                match handle.await {
                    Ok(Ok(_)) => {}
                    Ok(Err(error)) => errors.push(error),
                    Err(error) => errors.push(join_error(error)),
                }
            }
            errors
        }
    }
}

/// Added by the ca-canary merge of 2026-11-28 (open question 16; recording-format revision 2,
/// Part 4, step 6; model NativeFiringRecord control `SequentialDeferredRuns`, the `DStall` part):
/// the test-only sequential mode of `spawn_deferred_operations`. The deferred operations run one
/// at a time in deferral order, in the task that finishes the firing, and no error cuts the
/// others.
#[cfg(test)]
async fn run_deferred_operations_in_sequence(
    deferred: Vec<firing::Deferred>,
) -> Vec<InterpreterError> {
    let mut errors = Vec::with_capacity(deferred.len());
    for operation in deferred {
        if let Err(error) = firing::dispatching(None, operation()).await {
            errors.push(error);
        }
    }
    errors
}

async fn join_comm_tasks(futures: Vec<DispatchFuture>) -> Result<DispatchType, InterpreterError> {
    let handles: Vec<AbortOnDrop<Result<DispatchType, InterpreterError>>> =
        futures.into_iter().map(spawn_in_dispatch_scope).collect();
    let mut errors = Vec::new();
    let mut non_deterministic_failure = false;
    for handle in handles {
        match handle.await {
            Ok(Ok(DispatchType::FailedNonDeterministicCall(error))) => {
                non_deterministic_failure = true;
                errors.push(error);
            }
            Ok(Err(error)) => errors.push(error),
            Err(error) => errors.push(join_error(error)),
            Ok(Ok(_)) => {}
        }
    }
    if non_deterministic_failure && errors.len() == 1 {
        return Ok(DispatchType::FailedNonDeterministicCall(errors.remove(0)));
    }
    aggregate_evaluator_errors(errors)
}

// Changed by the dev merge of 2026-11-18 (DR-138): dev made the reducer method
// a free function, which `join_comm_tasks` calls. It keeps the branch's
// DR-132 (P13) recording and DR-113 signed-limit collapse.
fn aggregate_evaluator_errors(
    errors: Vec<InterpreterError>,
) -> Result<DispatchType, InterpreterError> {
    // Changed by DR-132 (P13): the per-call scope records the classes.
    // deterministic_reduction::record_evaluator_failures(&errors);
    record_evaluator_failures(&errors);
    match errors.as_slice() {
        // No errors
        [] => Ok(DispatchType::Skip),

        // Out Of Phlogiston or User Abort error is always single
        // - if one execution path hits these, the whole evaluation stops as well
        // UserAbortError takes precedence over OutOfPhlogistonsError
        // Use single-pass find() to avoid double iteration
        err_list
            if err_list
                .iter()
                .find(|e| matches!(e, InterpreterError::UserAbortError))
                .is_some() =>
        {
            Err(InterpreterError::UserAbortError)
        }

        err_list
            if err_list
                .iter()
                .find(|e| matches!(e, InterpreterError::OutOfPhlogistonsError))
                .is_some() =>
        {
            Err(InterpreterError::OutOfPhlogistonsError)
        }

        // Added by DR-113: exhaustion of the signed limit also stops the
        // whole evaluation. It collapses after the non-user exhaustion, so
        // a mixed failure still reports the non-user error. The full list
        // is recorded above for the classification.
        err_list
            if err_list
                .iter()
                .any(|error| matches!(error, InterpreterError::SignedLimitExhausted)) =>
        {
            Err(InterpreterError::SignedLimitExhausted)
        }

        // Rethrow single error
        [ex] => Err(ex.clone()),

        // Collect errors from parallel execution
        err_list => Err(InterpreterError::AggregateError {
            interpreter_errors: err_list.to_vec(),
        }),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; F8, R8): the
/// reason of a stack payment or a mint whose owner cannot pay the stored bytes, the reason of
/// `store_meter::refused_reply`.
const STORED_BYTES_REFUSED: &str = "the owner cannot pay the stored bytes of this move";

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; F8,
/// C2-1): a native reply, `(true, Nil)` or `(false, reason)`.
fn native_reply(result: Result<(), String>) -> Par {
    match result {
        Ok(()) => RhoTuple2::create_par((RhoBoolean::create_par(true), Par::default())),
        Err(reason) => {
            RhoTuple2::create_par((RhoBoolean::create_par(false), RhoString::create_par(reason)))
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; F8,
/// C2-1): the journal-closed effect of a stack payment on `wallets`, as a native reply. It is the
/// direct path of `pay_stacks_from`, which `move_charge` runs on an overlay to find the datums that
/// the payment writes (N1).
fn stack_payment_reply(
    wallets: &RevStacks,
    writer: &WalletOwner,
    held: RevAmount,
    total: RevAmount,
    payees: &[(WalletOwner, RevAmount)],
) -> Par {
    let effect = || -> Result<(), String> {
        let balance = wallets.balance(writer).map_err(|e| e.to_string())?;
        let needed = total
            .checked_add(held)
            .ok_or_else(|| RevStackError::Overflow.to_string())?;
        if balance < needed {
            return Err(format!(
                "the writer's wallet holds {balance}, of which {held} is committed, and the stack needs {total}"
            ));
        }
        for (payee, units) in payees {
            wallets
                .transfer_keeping(writer, payee, *units, held)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    native_reply(effect())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 19; step 6, part 2 item 7; C2-1): the
/// journal-closed effect of a mint on `wallets`, its deposits, as a native reply.
fn mint_reply(wallets: &RevStacks, minted: &[JournalEntry]) -> Par {
    let effect = || -> Result<(), String> {
        for entry in minted {
            wallets
                .deposit(&entry.to, entry.amount)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    };
    native_reply(effect())
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; F8,
/// C2-7, Rule A): the rest of `pay_stacks_from` in the close, with the charge of the payment's
/// stored bytes. The payment's dry run on the close's pre-state decides the charge (`move_charge`),
/// and the payment's first accepted write pays it (C2-6). A dry run that refuses, or an owner who
/// cannot pay (R8), fails the close (C2-7). A payment that the meter does not charge runs as
/// before.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn pay_stacks_in_close_metered(
    wallets: &RevStacks,
    cells: &Arc<dyn CellStore>,
    writer: &WalletOwner,
    held: RevAmount,
    total: RevAmount,
    payees: Vec<(WalletOwner, RevAmount)>,
    refused: &(dyn Fn(String) -> InterpreterError + std::marker::Send + Sync),
    meter: &dyn NativeStoreMeter,
) -> Result<(), InterpreterError> {
    let dry_run = |overlay: Arc<dyn CellStore>| {
        Some(stack_payment_reply(
            &RevStacks::new(overlay).of_kind(wallets.kind()),
            writer,
            held,
            total,
            &payees,
        ))
    };
    match move_charge(cells, meter, dry_run)? {
        MoveCharge::Free => {
            pay_stacks_in_close(wallets, writer, held, total, payees, refused).await
        }
        charge => {
            pay_stacks_in_close_charged(
                wallets,
                writer,
                held,
                total,
                payees,
                refused,
                Some(meter),
                charge,
            )
            .await
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2 item 7; C2-7,
/// Rule A): the deposits of `mint_stacks` in the close, with the charge of the mint's stored bytes,
/// decided and paid as `pay_stacks_in_close_metered` decides and pays a payment's.
pub(crate) async fn mint_in_close_metered(
    wallets: &RevStacks,
    cells: &Arc<dyn CellStore>,
    minted: Vec<JournalEntry>,
    journaled: bool,
    refused: &(dyn Fn(String) -> InterpreterError + std::marker::Send + Sync),
    meter: &dyn NativeStoreMeter,
) -> Result<(), InterpreterError> {
    let dry_run = |overlay: Arc<dyn CellStore>| {
        Some(mint_reply(
            &RevStacks::new(overlay).of_kind(wallets.kind()),
            &minted,
        ))
    };
    match move_charge(cells, meter, dry_run)? {
        MoveCharge::Free => mint_in_close(wallets, minted, journaled, refused).await,
        charge => {
            mint_in_close_charged(wallets, minted, journaled, refused, Some(meter), charge).await
        }
    }
}

/// Added by the dev merge of 2026-11-18 (DR-138): the allocation positions of
/// the fresh binders of `new` that dev's `is_scope_trapped` reports trapped in
/// the body. `allocate_new_bindings` pushes fresh binder `i` before the later
/// binders, so the body sees it at de Bruijn index `bind_count - 1 - i`. A
/// malformed `new` gives no positions, and the allocation reports it.
fn scope_trapped_positions(new: &New) -> Vec<usize> {
    let Ok(bind_count) = usize::try_from(new.bind_count) else {
        return Vec::new();
    };
    let Some(fresh) = bind_count.checked_sub(new.uri.len()) else {
        return Vec::new();
    };
    let Some(body) = new.p.as_ref() else {
        return Vec::new();
    };
    (0..fresh)
        .filter(|&position| {
            crate::rust::interpreter::garbage::is_scope_trapped(bind_count - 1 - position, body)
        })
        .collect()
}

/**
 * Reduce is the interface for evaluating Rholang expressions.
 */
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct EvalWorkStats {
    pub single_term_evaluations: u64,
    pub yielded_single_term_evaluations: u64,
    pub spawned_eval_tasks: u64,
}

#[derive(Clone)]
pub struct DebruijnInterpreter {
    pub space: RhoISpace,
    pub(crate) core: Arc<ReducerCore>,
}

impl std::ops::Deref for DebruijnInterpreter {
    type Target = ReducerCore;

    fn deref(&self) -> &Self::Target { &self.core }
}

#[derive(Clone)]
pub struct ReducerCore {
    pub space: ExecutionSpace,
    pub dispatcher: RhoDispatch,
    pub urn_map: Arc<HashMap<String, Par>>,
    pub merge_chs: Arc<RwLock<HashMap<Par, MergeType>>>,
    pub mergeable_tags: Arc<HashMap<Par, MergeType>>,
    pub metering: MeteredMachine,
    pub substitute: Substitute,
    pub(crate) single_term_evaluations: Arc<AtomicU64>,
    pub(crate) yielded_single_term_evaluations: Arc<AtomicU64>,
    pub(crate) spawned_eval_tasks: Arc<AtomicU64>,
    // Changed by DR-132 (P4): the scheduler and its coordinator are gone
    // (D3-A).
    // pub(crate) reduction_coordinator: ReductionCoordinator,
    /// DR-101: set while a system body runs, so its residue keeps the system seal.
    pub(crate) residue_seal: bool,
    /// Added by G3 (DR-135): the owner of a fired owner body. Its unsigned
    /// surfaces open regions of the owner at the owner's price (R1).
    pub(crate) owner: Option<RegionOwner>,
    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a system body has
    // no caller and runs in residue mode with no owner, and a body holds no held map. It was:
    // /// Added by G3 (DR-135): the caller of a system body. Its residue records
    // /// the caller, and a process that it holds runs for the caller (A1).
    // pub(crate) caller: Option<RegionOwner>,
    // /// Added by G3 (DR-135, S3b): the holders of the values that the fired
    // /// body binds, by env position (Rule H, H0 and H3). Empty without a
    // /// binding.
    // pub(crate) held: HeldMap,
    /// Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii);
    /// decision 2): whether this reducer runs the top level of the running deployment or a fired
    /// body whose seal has a region of identity (i) with the running deploy id. Only then do the
    /// regions that its code opens take identity (i).
    pub(crate) own_origin: bool,
    /// Slice 31: phase-scoped URN visibility.  When `true` (the
    /// default), `eval_new` refuses to resolve any URN whose
    /// string starts with `FS_NATIVE_URN_PREFIX`
    /// (`rho:io:fs:native:1.0.0/`).  Genesis composition needs
    /// those URNs to bind the raw fs primitives into FsGenesis's
    /// new-scope; user deploys must not, because that would bypass
    /// Fs.rho's sandbox / mode-cap / bundle checks.  A yet-to-land
    /// runtime slice will toggle the flag off before running
    /// genesis-time deploys and back on afterwards; state-execution
    /// deploys leave it at the default.
    ///
    /// `Arc<AtomicBool>` so the flag is shared with dispatcher /
    /// system-process closures that clone the reducer.
    pub filter_fs_native_urns: Arc<std::sync::atomic::AtomicBool>,
    /// Scope-trapped `GPrivate.id` bytes accumulated during this deploy.
    /// Populated in `eval_new` for rand-allocated binders whose variable
    /// is used only in channel positions of the new's body. Drained at
    /// deploy boundary (checkpoint / reset / soft-revert) so the sweep
    /// in `RhoRuntimeImpl::create_checkpoint` can retire the matching
    /// rspace entries before the hot-store delta reaches the radix trie.
    /// See docs/rholang/garbage-collection.md.
    pub(crate) trapped_gprivates: Arc<std::sync::Mutex<std::collections::HashSet<Vec<u8>>>>,
    pub genesis_phase: Arc<std::sync::atomic::AtomicBool>,
}

type Application = Option<(
    TaggedContinuation,
    Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>,
    bool,
)>;

trait Method {
    fn apply(&self, p: Par, args: Vec<Par>, env: &Env<Par>) -> Result<Par, InterpreterError>;
}

/**
 * Materialize a send in the store, optionally returning the matched continuation.
 *
 * @param chan  The channel on which data is being sent.
 * @param data  The par objects holding the processes being sent.
 * @param persistent  True if the write should remain in the tuplespace indefinitely.
 */
impl ReducerCore {
    pub fn eval_work_stats(&self) -> EvalWorkStats {
        EvalWorkStats {
            single_term_evaluations: self.single_term_evaluations.load(Ordering::Relaxed),
            yielded_single_term_evaluations: self
                .yielded_single_term_evaluations
                .load(Ordering::Relaxed),
            spawned_eval_tasks: self.spawned_eval_tasks.load(Ordering::Relaxed),
        }
    }

    pub fn reset_eval_work_stats(&self) {
        self.single_term_evaluations.store(0, Ordering::Relaxed);
        self.yielded_single_term_evaluations
            .store(0, Ordering::Relaxed);
        self.spawned_eval_tasks.store(0, Ordering::Relaxed);
    }

    // Changed by G3 (DR-135): the held-process context moved to
    // `held_process_reducer`, which keeps this DR-101 rule and adds A1.
    // /// DR-101: this reducer outside a system body.
    // fn without_residue_seal(&self) -> std::borrow::Cow<'_, Self> {
    //     if self.residue_seal {
    //         std::borrow::Cow::Owned(ReducerCore {
    //             residue_seal: false,
    //             ..self.clone()
    //         })
    //     } else {
    //         std::borrow::Cow::Borrowed(self)
    //     }
    // }

    // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a system body
    // runs a process that it holds in residue mode, as itself, so no reducer switches for a held
    // process (`held_process_reducer`). Restore (the pre-merge text):
    // git show 14b867d52:rholang/src/rust/interpreter/reduce.rs | sed -n '679,712p'

    fn with_metering_child(&self, component: usize) -> Self {
        let metering = self.metering.child(component.min(u32::MAX as usize) as u32);
        let mut child = self.clone();
        child.metering = metering.clone();
        child.substitute = Substitute { metering };
        child
    }

    /// Take ownership of the deploy's scope-trapped `GPrivate.id` set.
    /// Call at deploy boundary (checkpoint / reset / soft-revert) to
    /// hand the ids to the rspace sweep and leave an empty set behind.
    pub(crate) fn drain_trapped(&self) -> Vec<Vec<u8>> {
        let mut g = self
            .trapped_gprivates
            .lock()
            .expect("trapped_gprivates lock");
        let drained: Vec<Vec<u8>> = g.drain().collect();
        drained
    }

    /// Added by the dev merge of 2026-11-18 (DR-138): records in the trapped
    /// set the identifiers that `allocate_new_bindings` gave the fresh binders
    /// at `positions`. Fresh binder `i` is at env level `base + i`. A level
    /// that does not hold a bare `GPrivate` records nothing, so the sweep
    /// misses it; a missed sweep is safe.
    fn record_scope_trapped(&self, env: &Env<Par>, base: i32, positions: &[usize]) {
        if positions.is_empty() {
            return;
        }
        let mut trapped = self
            .trapped_gprivates
            .lock()
            .expect("trapped_gprivates lock");
        for &position in positions {
            let id = i32::try_from(position)
                .ok()
                .and_then(|position| base.checked_add(position))
                .and_then(|level| env.get_at(level))
                .and_then(crate::rust::interpreter::garbage::gprivate_bytes_if_bare);
            if let Some(id) = id {
                trapped.insert(id.to_vec());
            }
        }
    }

    pub fn eval<'a>(
        &'a self,
        par: Par,
        env: &'a Env<Par>,
        rand: Blake2b512Random,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<(), InterpreterError>> + std::marker::Send + 'a,
        >,
    > {
        // Changed by DR-132 (P5): dev's form. The per-call scope of `inj`
        // drains the tasks that the evaluation defers.
        // Box::pin(StackGrowingFuture {
        //     inner: async move {
        //         let (result, _, errors) = deterministic_reduction::root_with_observation(
        //             self.space.clone(),
        //             self.metering.budget(),
        //             self.reduction_coordinator.clone(),
        //             self.eval_inner(par, env, rand, CostAuthority::default()),
        //         )
        //         .await;
        //         self.finish_detached_errors(result, errors)
        //     },
        // })
        Box::pin(StackGrowingFuture {
            inner: self.eval_inner(par, env, rand, CostAuthority::default()),
        })
    }

    pub(crate) fn eval_with_authority<'a>(
        &'a self,
        par: Par,
        env: &'a Env<Par>,
        rand: Blake2b512Random,
        authority: CostAuthority,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<(), InterpreterError>> + std::marker::Send + 'a,
        >,
    > {
        // Changed by DR-132 (P5): dev's form, as `eval`.
        // Box::pin(StackGrowingFuture {
        //     inner: async move {
        //         let (result, _, errors) = deterministic_reduction::root_with_observation(
        //             self.space.clone(),
        //             self.metering.budget(),
        //             self.reduction_coordinator.clone(),
        //             self.eval_inner(par, env, rand, authority),
        //         )
        //         .await;
        //         self.finish_detached_errors(result, errors)
        //     },
        // })
        Box::pin(StackGrowingFuture {
            inner: self.eval_inner(par, env, rand, authority),
        })
    }

    // Changed by G3 (DR-135): the body runs in its context: the DR-101 system
    // flag, the owner of an owner body and the caller of a system body (R1,
    // A1). The reducer is reused only when all three match.
    // pub(crate) async fn eval_continuation(
    //     self: &Arc<Self>,
    //     par: Par,
    //     env: Env<Par>,
    //     rand: Blake2b512Random,
    //     system_body: bool,
    // ) -> Result<(), InterpreterError> {
    //     let reducer = if system_body == self.residue_seal {
    //         self.clone()
    //     } else {
    //         Arc::new(ReducerCore {
    //             residue_seal: system_body,
    //             ..(**self).clone()
    //         })
    //     };
    pub(crate) async fn eval_continuation(
        self: &Arc<Self>,
        par: Par,
        env: Env<Par>,
        rand: Blake2b512Random,
        context: BodyContext,
    ) -> Result<(), InterpreterError> {
        // Changed by G3 (DR-135, S3b): the held map is part of the context.
        // let reducer = if context.system == self.residue_seal
        //     && context.owner == self.owner
        //     && context.caller == self.caller
        // {
        //     self.clone()
        // } else {
        //     Arc::new(ReducerCore {
        //         residue_seal: context.system,
        //         owner: context.owner,
        //         caller: context.caller,
        //         ..(**self).clone()
        //     })
        // };
        // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii);
        // decision 2): the context also says whether the body is own-origin, so a body that is not
        // never reuses the root reducer of the top level. It was:
        // let reducer = if context.system == self.residue_seal
        //     && context.owner == self.owner
        //     && context.caller == self.caller
        //     && context.held == self.held
        // {
        //     self.clone()
        // } else {
        //     Arc::new(ReducerCore {
        //         residue_seal: context.system,
        //         owner: context.owner,
        //         caller: context.caller,
        //         held: context.held,
        //         ..(**self).clone()
        //     })
        // };
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a context has
        // no caller and no held map. It was:
        // let reducer = if context.system == self.residue_seal
        //     && context.owner == self.owner
        //     && context.caller == self.caller
        //     && context.held == self.held
        //     && context.own_origin == self.own_origin
        // {
        //     self.clone()
        // } else {
        //     Arc::new(ReducerCore {
        //         residue_seal: context.system,
        //         owner: context.owner,
        //         caller: context.caller,
        //         held: context.held,
        //         own_origin: context.own_origin,
        //         ..(**self).clone()
        //     })
        // };
        let reducer = if context.system == self.residue_seal
            && context.owner == self.owner
            && context.own_origin == self.own_origin
        {
            self.clone()
        } else {
            Arc::new(ReducerCore {
                residue_seal: context.system,
                owner: context.owner,
                own_origin: context.own_origin,
                ..(**self).clone()
            })
        };
        // Changed by DR-132 (F2): inside the per-call scope of `inj`, the body
        // runs as a task of the scope, so a chain of bodies never nests. This
        // covers the bodies that system-process replies fire. Without a scope
        // the body runs inline, as on dev.
        // if deterministic_reduction::current().is_none() {
        //     return reducer.eval(par, &env, rand).await;
        // }
        // deterministic_reduction::spawn_detached(async move {
        //     reducer
        //         .eval_inner(par, &env, rand, CostAuthority::default())
        //         .await
        // });
        // Ok(())
        match DEFERRED_DISPATCHES.try_with(Arc::clone) {
            Ok(scope) => {
                scope.push(spawn_in_dispatch_scope(async move {
                    reducer
                        .eval(par, &env, rand)
                        .await
                        .map(|()| DispatchType::DeterministicCall)
                }));
                Ok(())
            }
            Err(_) => reducer.eval(par, &env, rand).await,
        }
    }

    // Changed by DR-132 (P7): errors return through the drain of `inj`, and
    // through the joins of a call without a scope, so no detached error list
    // remains.
    // fn finish_detached_errors(
    //     &self,
    //     result: Result<(), InterpreterError>,
    //     mut errors: Vec<InterpreterError>,
    // ) -> Result<(), InterpreterError> {
    //     if errors.is_empty() {
    //         return result;
    //     }
    //     if let Err(error) = result {
    //         errors.insert(0, error);
    //     }
    //     self.aggregate_evaluator_errors(errors).map(|_| ())
    // }

    async fn eval_inner(
        &self,
        par: Par,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: CostAuthority,
    ) -> Result<(), InterpreterError> {
        let terms = owned_evaluation_terms(par);
        if terms.len() > i16::MAX as usize {
            // Changed by DR-128 (bug 11414): a user failure with the same text.
            // Err(InterpreterError::ReduceError(format!(
            Err(InterpreterError::TermStructureError(format!(
                "The number of terms in the Par is {}, which exceeds the limit of {}",
                terms.len(),
                i16::MAX
            )))
        } else {
            let term_count = terms.len();
            let (stack_terms, reduction_terms): (Vec<_>, Vec<_>) = terms
                .into_iter()
                .enumerate()
                .partition(|(_, term)| matches!(term, GeneratedMessage::CostStack(_)));

            let mut declaration_errors = Vec::new();
            for (index, term) in stack_terms {
                let reducer = self.with_metering_child(index);
                let rand_split = evaluation_random(&rand, index, term_count)
                    .expect("term count and index were validated");
                if let Err(error) = reducer
                    .generated_message_eval(term, env, rand_split, &authority)
                    .await
                {
                    declaration_errors.push(error);
                }
            }
            self.aggregate_evaluator_errors(declaration_errors)?;

            metrics::counter!("reducer.eval_par.calls", "source" => "rholang").increment(1);
            metrics::counter!("reducer.eval_par.term_count", "source" => "rholang")
                .increment(term_count as u64);

            let reduction_terms = match <[(usize, GeneratedMessage); 1]>::try_from(reduction_terms)
            {
                Ok([(index, term)]) => {
                    let evaluation =
                        self.single_term_evaluations.fetch_add(1, Ordering::Relaxed) + 1;
                    if evaluation.is_multiple_of(SINGLE_TERM_YIELD_INTERVAL) {
                        self.yielded_single_term_evaluations
                            .fetch_add(1, Ordering::Relaxed);
                        tokio::task::yield_now().await;
                    }
                    let reducer = self.with_metering_child(index);
                    let rand_split = evaluation_random(&rand, index, term_count)
                        .expect("term count and index were validated");
                    return reducer
                        .generated_message_eval(term, env, rand_split, &authority)
                        .await;
                }
                Err(terms) => terms,
            };

            // Collect errors from all parallel execution paths (pars)
            // parTraverseSafe
            let futures: Vec<
                Pin<
                    Box<
                        dyn futures::Future<Output = Result<(), InterpreterError>>
                            + std::marker::Send
                            + 'static,
                    >,
                >,
            > = reduction_terms
                .into_iter()
                .map(|(index, term)| {
                    let self_clone = self.with_metering_child(index);
                    let env_clone = env.clone();
                    let authority_clone = authority.clone();
                    let rand_split = evaluation_random(&rand, index, term_count)
                        .expect("term count and index were validated");
                    Box::pin(async move {
                        self_clone
                            .generated_message_eval(term, &env_clone, rand_split, &authority_clone)
                            .await
                    })
                        as Pin<
                            Box<
                                dyn futures::Future<Output = Result<(), InterpreterError>>
                                    + std::marker::Send
                                    + 'static,
                            >,
                        >
                })
                .collect();

            self.spawned_eval_tasks
                .fetch_add(futures.len() as u64, Ordering::Relaxed);
            // Changed by DR-132 (A1, A2): inside the per-call scope of `inj`,
            // each child runs as a task of the scope and the parent returns at
            // once, so nested errors never aggregate level by level. Without a
            // scope the parent awaits every child and aggregates, as on dev
            // (dev `reduce.rs:425-448`).
            // let parent_context = deterministic_reduction::current()
            //     .expect("parallel evaluation requires a reduction context");
            // let child_contexts = parent_context.split(futures.len());
            // for (fut, child_context) in futures.into_iter().zip(child_contexts) {
            //     deterministic_reduction::spawn_detached_in_context(child_context, fut);
            // }
            // Ok(())
            match DEFERRED_DISPATCHES.try_with(Arc::clone) {
                Ok(scope) => {
                    for future in futures {
                        scope.push(spawn_in_dispatch_scope(async move {
                            future.await.map(|()| DispatchType::Skip)
                        }));
                    }
                    Ok(())
                }
                Err(_) => {
                    let spawn_start = std::time::Instant::now();
                    let handles: Vec<AbortOnDrop<Result<(), InterpreterError>>> =
                        futures.into_iter().map(spawn_in_dispatch_scope).collect();
                    metrics::counter!("reducer.eval_par.spawn_ns", "source" => "rholang")
                        .increment(spawn_start.elapsed().as_nanos() as u64);

                    let join_start = std::time::Instant::now();
                    let mut flattened_results: Vec<InterpreterError> = Vec::new();
                    for handle in handles {
                        match handle.await {
                            Ok(Err(err)) => flattened_results.push(err),
                            Err(join_err) => flattened_results.push(InterpreterError::ReduceError(
                                format!("task panicked: {}", join_err),
                            )),
                            Ok(Ok(())) => {}
                        }
                    }
                    metrics::counter!("reducer.eval_par.join_ns", "source" => "rholang")
                        .increment(join_start.elapsed().as_nanos() as u64);

                    self.aggregate_evaluator_errors(flattened_results)
                        .map(|_| ())
                }
            }
        }
    }

    // Changed by DR-132 (P9): dev's `inj` runs through the observed form.
    // pub async fn inj(&self, par: Par, rand: Blake2b512Random) -> Result<(), InterpreterError> {
    //     self.eval(par, &Env::new(), rand).await
    // }
    pub async fn inj(&self, par: Par, rand: Blake2b512Random) -> Result<(), InterpreterError> {
        self.inj_with_observation(par, rand).await.0
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 6, request R-8): the
    /// progress that counts the tasks of an evaluation (C1): the progress of the space, else the
    /// close turns of a close replay, so that a forged close order stalls and ends Differs. The
    /// play of the close and every run outside the close arm no close turns.
    fn armed_progress(&self) -> Option<Arc<dyn EvaluationProgress>> {
        match self.space.evaluation_progress() {
            Some(progress) => Some(progress),
            None => match self
                .metering
                .budget()
                .close_holds()
                .and_then(|holds| holds.close_order())
            {
                Some(CloseHandle::Replay(turns)) => Some(turns as Arc<dyn EvaluationProgress>),
                Some(CloseHandle::Play(_)) | None => None,
            },
        }
    }

    /// Changed by DR-132 (P10, F5): dev's `inj` (dev `reduce.rs:452-483`) with
    /// the failure recorder of the per-call scope. The deploy term runs inside
    /// the scope. Each continuation body, re-issue and parallel child runs as
    /// a task of the scope. After the root evaluation returns, the drain
    /// awaits the tasks until none is left. The full error list, with each
    /// task failure, is recorded before the final aggregate, because that
    /// aggregate runs outside the scope. If this future is dropped, the scope
    /// closes and every task of the scope is aborted.
    pub(crate) async fn inj_with_observation(
        &self,
        par: Par,
        rand: Blake2b512Random,
    ) -> (
        Result<(), InterpreterError>,
        super::accounting::economic_failure::EvaluationFailureSummary,
    ) {
        // let env = Env::new();
        // let (result, summary, errors) = StackGrowingFuture {
        //     inner: deterministic_reduction::root_with_observation(
        //         self.space.clone(),
        //         self.metering.budget(),
        //         self.reduction_coordinator.clone(),
        //         async {
        //             let result = self
        //                 .eval_inner(par, &env, rand, CostAuthority::default())
        //                 .await;
        //             if let Err(error) = &result {
        //                 deterministic_reduction::record_evaluator_failures(std::slice::from_ref(
        //                     error,
        //                 ));
        //             }
        //             result
        //         },
        //     ),
        // }
        // .await;
        // (self.finish_detached_errors(result, errors), summary)
        // Changed by DR-132 (D2-B): a native replay evaluation begins its
        // progress word, and the root counts as live until its evaluation
        // returns. The root token is declared before `_close_on_drop`, so a
        // cancel closes the word before the root finishes.
        // let scope = Arc::new(DeferredDispatches::default());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 6, request R-8): a
        // close replay counts its tasks through its close turns (C1). It was:
        // let (progress, root) = match self.space.evaluation_progress() {
        let (progress, root) = match self.armed_progress() {
            Some(progress) => match progress.begin() {
                Ok(()) => (Some(progress.clone()), Some(LiveToken(progress))),
                Err(err) => {
                    return (
                        Err(err.into()),
                        EvaluationFailureSummary::single(PhloFailure::Platform),
                    );
                }
            },
            None => (None, None),
        };
        let scope = Arc::new(DeferredDispatches {
            progress,
            // Added by the ca-canary merge of 2026-11-28 (open question 16; control
            // `SequentialDeferredRuns`): a test may ask for the sequential mode.
            #[cfg(test)]
            sequential_deferred_runs: sequential_deferred_runs_requested(),
            ..DeferredDispatches::default()
        });
        let _close_on_drop = CloseOnDrop(scope.clone());
        let env = Env::new();

        let mut errors: Vec<InterpreterError> = Vec::new();
        if let Err(err) = DEFERRED_DISPATCHES
            .scope(scope.clone(), self.eval(par, &env, rand))
            .await
        {
            errors.push(err);
        }
        // Added by DR-132 (D2-B): the root stops counting before the drain,
        // which runs no operation.
        drop(root);

        drain_dispatch_scope(&scope, &mut errors).await;
        let summary = scope.failures.snapshot();
        (self.aggregate_evaluator_errors(errors).map(|_| ()), summary)
    }

    /// Spawns the dispatch of a Rholang-body continuation as a task of `scope`
    /// (from `deferral_scope`). A `ParBody` dispatch always returns
    /// `DispatchType::DeterministicCall` or an error, so the caller does not need
    /// its result.
    fn spawn_deferred_dispatch(
        &self,
        scope: Arc<DeferredDispatches>,
        continuation: TaggedContinuation,
        data_list: Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) {
        let reducer = self.clone();
        let handle = spawn_in_dispatch_scope(async move {
            reducer
                .dispatch(continuation, data_list, is_replay, previous_output)
                .await
        });
        scope.push(handle);
    }

    // Disabled by the dev merge of 2026-11-18 (DR-138): dev's COMM paths build
    // their dispatch with this helper, which clones the reducer. The branch's
    // COMM paths dispatch on metering child 0, so they keep their own
    // construction, and the helper has no caller.
    // /// Defers the dispatch when `deferral_scope` allows it; otherwise returns
    // /// it as a future for `join_comm_tasks`.
    // fn dispatch_task(
    //     &self,
    //     continuation: TaggedContinuation,
    //     data_list: Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>,
    //     is_replay: bool,
    //     previous_output: Vec<Par>,
    // ) -> Option<DispatchFuture> {
    //     if let Some(scope) = deferral_scope(&continuation) {
    //         self.spawn_deferred_dispatch(
    //             scope,
    //             continuation,
    //             data_list,
    //             is_replay,
    //             previous_output,
    //         );
    //         return None;
    //     }
    //     let reducer = self.clone();
    //     Some(Box::pin(async move {
    //         reducer
    //             .dispatch(continuation, data_list, is_replay, previous_output)
    //             .await
    //     }))
    // }

    async fn dispatch_or_defer(
        &self,
        continuation: TaggedContinuation,
        data_list: Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        if let Some(scope) = deferral_scope(&continuation) {
            self.spawn_deferred_dispatch(
                scope,
                continuation,
                data_list,
                is_replay,
                previous_output,
            );
            return Ok(DispatchType::DeterministicCall);
        }
        self.dispatch(continuation, data_list, is_replay, previous_output)
            .await
    }

    /**
     * Materialize a send in the store, optionally returning the matched continuation.
     *
     * @param chan  The channel on which data is being sent.
     * @param data  The par objects holding the processes being sent.
     * @param persistent  True if the write should remain in the tuplespace indefinitely.
     */
    pub(super) fn produce<'a>(
        &'a self,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<DispatchType, InterpreterError>>
                + std::marker::Send
                + 'a,
        >,
    > {
        Box::pin(StackGrowingFuture {
            inner: self.produce_inner(chan, data, persistent, introduction_authority, measurement),
        })
    }

    async fn produce_inner(
        &self,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Result<DispatchType, InterpreterError> {
        check_nesting(&chan)?;
        check_nesting(&data)?;
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 6; design
        // item 9): inside a firing scope the produce leaves the tuple space alone.
        if let Some(scope) = firing::current() {
            return self
                .defer_produce(
                    scope,
                    chan,
                    data,
                    persistent,
                    introduction_authority,
                    measurement,
                )
                .await;
        }
        self.update_mergeable_channels(&chan).await;
        let source = Produce::create(&chan, &data, persistent);
        // Changed by D-F2 (DR-118): the registration also carries the
        // measurement of the datum, which the observers reuse.
        // self.metering.budget().register_introduction_authority(
        //     super::accounting::byte_accounting::produce_introduction_identity(&source),
        //     super::accounting::authority::AuthorityByteEventKind::ProduceIntroduction,
        //     &introduction_authority,
        // )?;
        self.metering.budget().register_introduction(
            super::accounting::byte_accounting::produce_introduction_identity(&source),
            super::accounting::authority::AuthorityByteEventKind::ProduceIntroduction,
            &introduction_authority,
            measurement,
        )?;
        let retry = persistent.then(|| (chan.clone(), data.clone()));
        // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6;
        // R3-8): the space operation also returns the link of the COMM that it forms. It was:
        // let produce_result = self.space.produce(chan, data, persistent).await?;
        let (produce_result, fired) =
            firing::fired_comm(self.space.produce(chan, data, persistent)).await;
        let produce_result = produce_result?;
        let is_replay = self.space.is_replay().await;

        match produce_result {
            Some((c, s, produce_event)) => {
                // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item
                // 6; R3-8): the dispatch of the COMM's continuation opens its firing with the
                // COMM's link. It was:
                // let dispatch_type = self
                //     .continue_produce_process(
                //         unpack_option_with_peek(Some((c, s))),
                //         retry,
                //         is_replay,
                //         produce_event.clone().output_value,
                //         produce_event.failed,
                //         introduction_authority,
                //         measurement,
                //     )
                //     .await?;
                let dispatch_type = firing::dispatching(
                    fired,
                    self.continue_produce_process(
                        unpack_option_with_peek(Some((c, s))),
                        retry,
                        is_replay,
                        produce_event.clone().output_value,
                        produce_event.failed,
                        introduction_authority,
                        measurement,
                    ),
                )
                .await?;

                match dispatch_type {
                    DispatchType::NonDeterministicCall(ref output) => {
                        let produce1 = produce_event
                            .clone()
                            .mark_as_non_deterministic(output.clone());
                        self.space.update_produce(&produce_event, produce1).await?;
                        Ok(dispatch_type)
                    }

                    // Added by DR-114 (gap G-A): in native funded execution a
                    // recorded reply whose produce failed keeps its record, so
                    // replay produces the same reply and meets the same denial.
                    // The cause is raised as is, so a signed-limit exhaustion
                    // stays a charged user failure (DR-113).
                    DispatchType::FailedNonDeterministicCall(
                        InterpreterError::ProduceFailureWithOutput {
                            cause,
                            output_not_produced,
                        },
                    ) if self.metering.budget().native_execution_active() => {
                        let recorded = produce_event
                            .clone()
                            .mark_as_non_deterministic(output_not_produced);
                        self.space.update_produce(&produce_event, recorded).await?;
                        Err(*cause)
                    }

                    DispatchType::FailedNonDeterministicCall(error) => {
                        // Mark the produce as failed for replay safety
                        let failed_produce = produce_event.with_error();
                        self.space
                            .update_produce(&produce_event, failed_produce)
                            .await?;
                        // Re-raise known error types as-is to preserve output_not_produced;
                        // wrap unknown errors in NonDeterministicProcessFailure.
                        match error {
                            InterpreterError::ProduceFailureWithOutput { .. }
                            | InterpreterError::NonDeterministicProcessFailure { .. } => Err(error),
                            _ => Err(InterpreterError::NonDeterministicProcessFailure {
                                cause: Box::new(error),
                                output_not_produced: vec![],
                            }),
                        }
                    }

                    _ => Ok(dispatch_type),
                }
            }
            None => Ok(DispatchType::Skip),
        }
    }

    fn consume<'a>(
        &'a self,
        binds: Vec<(BindPattern, Par)>,
        body: ParWithRandom,
        persistent: bool,
        peek: bool,
        guard: Option<Par>,
        authority: CostAuthority,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<DispatchType, InterpreterError>>
                + std::marker::Send
                + 'a,
        >,
    > {
        Box::pin(StackGrowingFuture {
            inner: self.consume_inner(
                binds,
                body,
                persistent,
                peek,
                guard,
                authority,
                introduction_authority,
                measurement,
            ),
        })
    }

    async fn consume_inner(
        &self,
        binds: Vec<(BindPattern, Par)>,
        body: ParWithRandom,
        persistent: bool,
        peek: bool,
        guard: Option<Par>,
        authority: CostAuthority,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Result<DispatchType, InterpreterError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 6; design
        // item 9): inside a firing scope the consume leaves the tuple space alone.
        if let Some(scope) = firing::current() {
            return self
                .defer_consume(
                    scope,
                    binds,
                    body,
                    persistent,
                    peek,
                    guard,
                    authority,
                    introduction_authority,
                    measurement,
                )
                .await;
        }
        let retry = persistent.then(|| (binds.clone(), body.clone(), guard.clone()));
        let (patterns, sources): (Vec<BindPattern>, Vec<Par>) = binds.into_iter().unzip();

        // Update mergeable channels
        for source in &sources {
            self.update_mergeable_channels(source).await;
        }

        let peeks = if peek {
            BTreeSet::from_iter(0..sources.len() as i32)
        } else {
            BTreeSet::new()
        };
        let continuation = TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(body)),
            guard,
            cost_authority: (!authority.regions.is_empty()).then_some(authority.clone()),
        };
        check_nesting(&sources)?;
        check_nesting(&patterns)?;
        check_nesting(&continuation)?;
        let source = Consume::create(&sources, &patterns, &continuation, persistent);
        // Changed by D-F2 (DR-118): the registration also carries the
        // measurement of the body and the guard, which the observers reuse.
        // self.metering.budget().register_introduction_authority(
        //     super::accounting::byte_accounting::consume_introduction_identity(&source),
        //     super::accounting::authority::AuthorityByteEventKind::ConsumeIntroduction,
        //     &introduction_authority,
        // )?;
        self.metering.budget().register_introduction(
            super::accounting::byte_accounting::consume_introduction_identity(&source),
            super::accounting::authority::AuthorityByteEventKind::ConsumeIntroduction,
            &introduction_authority,
            measurement,
        )?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6;
        // R3-8): the space operation also returns the link of the COMM that it forms. It was:
        // let consume_result = self
        //     .space
        //     .consume(sources, patterns, continuation, persistent, peeks)
        //     .await?;
        let (consume_result, fired) = firing::fired_comm(self.space.consume(
            sources,
            patterns,
            continuation,
            persistent,
            peeks,
        ))
        .await;
        let consume_result = consume_result?;
        let is_replay = self.space.is_replay().await;

        // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 8; step 6, part 2 item 6;
        // R3-8): the dispatch of the COMM's continuation opens its firing with the COMM's link. It
        // was:
        // self.continue_consume_process(
        //     unpack_option_with_peek(consume_result),
        //     retry,
        //     peek,
        //     is_replay,
        //     Vec::new(),
        //     authority,
        //     introduction_authority,
        //     measurement,
        // )
        // .await
        firing::dispatching(
            fired,
            self.continue_consume_process(
                unpack_option_with_peek(consume_result),
                retry,
                peek,
                is_replay,
                Vec::new(),
                authority,
                introduction_authority,
                measurement,
            ),
        )
        .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 items 5 and 6;
    /// design item 9): defers a produce inside the firing `scope`. The introduction of the datum
    /// is charged now, inside the scope, by the deferral row of the produce. The produce runs
    /// after the firing ends within its bound, marked with the deferral row, so that its
    /// introduction is not charged again. A refused introduction defers nothing.
    async fn defer_produce(
        &self,
        scope: Arc<FiringScope>,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Result<DispatchType, InterpreterError> {
        let source = Produce::create(&chan, &data, persistent);
        self.metering.budget().register_introduction(
            super::accounting::byte_accounting::produce_introduction_identity(&source),
            super::accounting::authority::AuthorityByteEventKind::ProduceIntroduction,
            &introduction_authority,
            measurement,
        )?;
        let operation = DeferredOperation::Produce {
            channel: chan.clone(),
            data: data.clone(),
            persistent,
        };
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (a); revision 1, Point 3): the deferral row completes as recorded, and then the produce
        // fails with `FiringExhausted` when the firing scope rejected its precharge. It was:
        // let deferral = match self
        //     .space
        //     .observe_deferred_operation(operation, scope.id())
        //     .await
        // {
        let (observed, rejected) = super::accounting::scope_verdict(
            self.space.observe_deferred_operation(operation, scope.id()),
        )
        .await;
        let deferral = match observed {
            // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
            // (a)).
            Ok(_) if rejected => return Err(InterpreterError::FiringExhausted),
            Ok(deferral) => deferral,
            Err(rspace_plus_plus::rspace::errors::RSpaceError::IntroductionRefused) => {
                return Ok(DispatchType::Skip)
            }
            Err(error) => return Err(error.into()),
        };
        let reducer = self.clone();
        scope.defer(Box::new(move || {
            Box::pin(async move {
                let run =
                    reducer.produce(chan, data, persistent, introduction_authority, measurement);
                match deferral {
                    Some(row) => super::accounting::precharged(row, run).await,
                    None => run.await,
                }
                .map(|_| ())
            })
        }));
        Ok(DispatchType::Skip)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 items 5 and 6;
    /// design item 9): defers a consume inside the firing `scope`, as `defer_produce` defers a
    /// produce.
    async fn defer_consume(
        &self,
        scope: Arc<FiringScope>,
        binds: Vec<(BindPattern, Par)>,
        body: ParWithRandom,
        persistent: bool,
        peek: bool,
        guard: Option<Par>,
        authority: CostAuthority,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Result<DispatchType, InterpreterError> {
        let mut patterns = Vec::with_capacity(binds.len());
        let mut sources = Vec::with_capacity(binds.len());
        for (pattern, source) in &binds {
            patterns.push(pattern.clone());
            sources.push(source.clone());
        }
        let peeks = if peek {
            BTreeSet::from_iter(0..sources.len() as i32)
        } else {
            BTreeSet::new()
        };
        let continuation = TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(body.clone())),
            guard: guard.clone(),
            cost_authority: (!authority.regions.is_empty()).then_some(authority.clone()),
        };
        check_nesting(&sources)?;
        check_nesting(&patterns)?;
        check_nesting(&continuation)?;
        let source = Consume::create(&sources, &patterns, &continuation, persistent);
        self.metering.budget().register_introduction(
            super::accounting::byte_accounting::consume_introduction_identity(&source),
            super::accounting::authority::AuthorityByteEventKind::ConsumeIntroduction,
            &introduction_authority,
            measurement,
        )?;
        let operation = DeferredOperation::Consume {
            channels: sources,
            patterns,
            continuation,
            persistent,
            peeks,
        };
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (a); revision 1, Point 3): the deferral row completes as recorded, and then the consume
        // fails with `FiringExhausted` when the firing scope rejected its precharge. It was:
        // let deferral = match self
        //     .space
        //     .observe_deferred_operation(operation, scope.id())
        //     .await
        // {
        let (observed, rejected) = super::accounting::scope_verdict(
            self.space.observe_deferred_operation(operation, scope.id()),
        )
        .await;
        let deferral = match observed {
            // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
            // (a)).
            Ok(_) if rejected => return Err(InterpreterError::FiringExhausted),
            Ok(deferral) => deferral,
            Err(rspace_plus_plus::rspace::errors::RSpaceError::IntroductionRefused) => {
                return Ok(DispatchType::Skip)
            }
            Err(error) => return Err(error.into()),
        };
        let reducer = self.clone();
        scope.defer(Box::new(move || {
            Box::pin(async move {
                let run = reducer.consume(
                    binds,
                    body,
                    persistent,
                    peek,
                    guard,
                    authority,
                    introduction_authority,
                    measurement,
                );
                match deferral {
                    Some(row) => super::accounting::precharged(row, run).await,
                    None => run.await,
                }
                .map(|_| ())
            })
        }));
        Ok(DispatchType::Skip)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 items 8 and 9; step 6, part 2 items 3,
    /// 4 and 6; design item 8): runs `body`, the evaluation of the continuation that a COMM fires,
    /// in the firing `scope`. The firing finishes after every task that inherited the scope has
    /// ended. Within its bound, its deferred operations are spawned in parallel and their errors
    /// are drained with the body's own error; over its bound, the run fails with
    /// `FiringExhausted` and the deferred operations are dropped.
    pub(super) async fn run_in_firing<F>(
        &self,
        scope: Arc<FiringScope>,
        body: F,
    ) -> Result<(), InterpreterError>
    where
        F: Future<Output = Result<(), InterpreterError>>,
    {
        let own = ScopeTask::enter(Arc::clone(&scope));
        let evaluated = firing::dispatching(None, firing::scope(Arc::clone(&scope), body)).await;
        drop(own);
        scope.tasks_ended(current_progress()).await;
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (c)): room for the error of the verdict check. It was:
        // let mut errors = Vec::with_capacity(2);
        let mut errors = Vec::with_capacity(3);
        // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (c)): in native replay, the live verdict of the firing equals the fold's
        // (`FiringVerdict`).
        if let Err(error) = self
            .metering
            .budget()
            .check_firing_verdict(scope.id(), scope.is_exhausted())
        {
            errors.push(error);
        }
        match scope.finish() {
            Finished::Within { deferred, .. } => {
                errors.extend(spawn_deferred_operations(deferred).await);
                errors.extend(evaluated.err());
            }
            Finished::Exhausted { .. } => {
                match evaluated {
                    Ok(()) | Err(InterpreterError::FiringExhausted) => {}
                    Err(error) => errors.push(error),
                }
                errors.push(InterpreterError::FiringExhausted);
            }
        }
        aggregate_evaluator_errors(errors).map(|_| ())
    }

    /// `retry` holds the channel and data of a persistent produce, which is
    /// issued again after its COMM fires; it is `None` for a linear produce.
    async fn continue_produce_process(
        &self,
        res: Application,
        retry: Option<(Par, ListParWithRandom)>,
        is_replay: bool,
        previous_output: Vec<Vec<u8>>,
        trace_failed: bool,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Result<DispatchType, InterpreterError> {
        // During replay, if the trace shows a failed non-deterministic process,
        // we cannot replay it - the external service call failed during original execution
        if is_replay && trace_failed {
            return Err(InterpreterError::CanNotReplayFailedNonDeterministicProcess);
        }

        let previous_output_as_par = previous_output
            .into_iter()
            .map(|bytes| {
                Par::decode(&bytes[..]).map_err(|e| InterpreterError::DecodeError(e.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?;

        match res {
            Some((continuation, data_list, peek)) => {
                self.register_bitmask_channels(&data_list).await;
                if let Some((chan, data)) = retry {
                    // Added by DR-114 (P2): a recorded external-service call is
                    // one linear request with one reply. A persistent send to
                    // one would call the service again on every iteration, and
                    // no iteration records its reply.
                    if let Some(models::rhoapi::tagged_continuation::TaggedCont::ScalaBodyRef(
                        body_ref,
                    )) = continuation.tagged_cont.as_ref()
                    {
                        if super::system_processes::is_native_recorded_op(*body_ref)
                            && self.metering.budget().native_execution_active()
                        {
                            return Err(InterpreterError::SystemProcessShapeError(
                                "a persistent send to a recorded system process".to_string(),
                            ));
                        }
                    }
                    // dispatchAndRun
                    let self_clone1 = self.with_metering_child(0);
                    let self_clone2 = self.with_metering_child(1);
                    let data_list_clone = data_list.clone();

                    let mut futures: Vec<
                        Pin<
                            Box<
                                dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                    + std::marker::Send
                                    + 'static,
                            >,
                        >,
                    > = vec![];

                    if let Some(scope) = deferral_scope(&continuation) {
                        self.spawn_deferred_dispatch(
                            scope,
                            continuation,
                            data_list_clone,
                            is_replay,
                            previous_output_as_par,
                        );
                    } else {
                        futures.push(Box::pin(async move {
                            self_clone1
                                .dispatch(
                                    continuation,
                                    data_list_clone,
                                    is_replay,
                                    previous_output_as_par,
                                )
                                .await
                        }));
                    }

                    futures.push(Box::pin(async move {
                        self_clone2
                            .produce(chan, data, true, introduction_authority, measurement)
                            .await
                    })
                        as Pin<
                            Box<
                                dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                    + std::marker::Send
                                    + 'static,
                            >,
                        >);

                    // When a persistent produce triggers a peek COMM, the non-persistent
                    // peeked data on other channels was removed by RSpace. Re-issue it
                    // to preserve peek semantics (data should remain after peek read).
                    if peek {
                        futures.extend(self.produce_peeks(data_list, 2));
                    }

                    self.run_parallel_dispatches(futures).await
                } else if peek {
                    // dispatchAndRun
                    let self_clone = self.with_metering_child(0);
                    let data_list_clone = data_list.clone();

                    let mut futures: Vec<
                        Pin<
                            Box<
                                dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                    + std::marker::Send
                                    + 'static,
                            >,
                        >,
                    > = vec![];
                    if let Some(scope) = deferral_scope(&continuation) {
                        self.spawn_deferred_dispatch(
                            scope,
                            continuation,
                            data_list_clone,
                            is_replay,
                            previous_output_as_par,
                        );
                    } else {
                        futures.push(Box::pin(async move {
                            self_clone
                                .dispatch(
                                    continuation,
                                    data_list_clone,
                                    is_replay,
                                    previous_output_as_par,
                                )
                                .await
                        }));
                    }
                    futures.extend(self.produce_peeks(data_list, 1));

                    self.run_parallel_dispatches(futures).await
                } else {
                    self.dispatch_or_defer(
                        continuation,
                        data_list,
                        is_replay,
                        previous_output_as_par,
                    )
                    .await
                }
            }
            None => Ok(DispatchType::Skip),
        }
    }

    /// `retry` holds the binds, body and guard of a persistent consume, which
    /// is issued again after its COMM fires; it is `None` for a linear consume.
    async fn continue_consume_process(
        &self,
        res: Application,
        retry: Option<(Vec<(BindPattern, Par)>, ParWithRandom, Option<Par>)>,
        peek: bool,
        is_replay: bool,
        previous_output: Vec<Vec<u8>>,
        authority: CostAuthority,
        introduction_authority: CostAuthority,
        measurement: Option<IntroductionMeasurement>,
    ) -> Result<DispatchType, InterpreterError> {
        let previous_output_as_par = previous_output
            .into_iter()
            .map(|bytes| {
                Par::decode(&bytes[..]).map_err(|e| InterpreterError::DecodeError(e.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?;

        match res {
            Some((continuation, data_list, _peek)) => {
                if let Some((binds, body, guard)) = retry {
                    // dispatchAndRun
                    let self_clone1 = self.with_metering_child(0);
                    let self_clone2 = self.with_metering_child(1);

                    let mut futures: Vec<
                        Pin<
                            Box<
                                dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                    + std::marker::Send
                                    + 'static,
                            >,
                        >,
                    > = vec![];

                    if let Some(scope) = deferral_scope(&continuation) {
                        self.spawn_deferred_dispatch(
                            scope,
                            continuation,
                            data_list,
                            is_replay,
                            previous_output_as_par,
                        );
                    } else {
                        futures.push(Box::pin(async move {
                            self_clone1
                                .dispatch(
                                    continuation,
                                    data_list,
                                    is_replay,
                                    previous_output_as_par,
                                )
                                .await
                        }));
                    }

                    futures.push(Box::pin(async move {
                        self_clone2
                            .consume(
                                binds,
                                body,
                                true,
                                peek,
                                guard,
                                authority,
                                introduction_authority,
                                measurement,
                            )
                            .await
                    })
                        as Pin<
                            Box<
                                dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                    + std::marker::Send
                                    + 'static,
                            >,
                        >);

                    self.run_parallel_dispatches(futures).await
                } else if _peek {
                    // dispatchAndRun
                    let self_clone = self.with_metering_child(0);
                    let data_list_clone = data_list.clone();

                    let mut futures: Vec<
                        Pin<
                            Box<
                                dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                    + std::marker::Send
                                    + 'static,
                            >,
                        >,
                    > = vec![];
                    if let Some(scope) = deferral_scope(&continuation) {
                        self.spawn_deferred_dispatch(
                            scope,
                            continuation,
                            data_list_clone,
                            is_replay,
                            previous_output_as_par,
                        );
                    } else {
                        futures.push(Box::pin(async move {
                            self_clone
                                .dispatch(
                                    continuation,
                                    data_list_clone,
                                    is_replay,
                                    previous_output_as_par,
                                )
                                .await
                        }));
                    }
                    futures.extend(self.produce_peeks(data_list, 1));

                    self.run_parallel_dispatches(futures).await
                } else {
                    self.dispatch_or_defer(
                        continuation,
                        data_list,
                        is_replay,
                        previous_output_as_par,
                    )
                    .await
                }
            }
            None => Ok(DispatchType::Skip),
        }
    }

    fn dispatch<'a>(
        &'a self,
        continuation: TaggedContinuation,
        data_list: Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<DispatchType, InterpreterError>>
                + std::marker::Send
                + 'a,
        >,
    > {
        Box::pin(StackGrowingFuture {
            inner: self.dispatch_inner(continuation, data_list, is_replay, previous_output),
        })
    }

    async fn dispatch_inner(
        &self,
        continuation: TaggedContinuation,
        data_list: Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        self.dispatcher
            .dispatch(
                continuation,
                data_list.into_iter().map(|tuple| tuple.1).collect(),
                is_replay,
                previous_output,
            )
            .await
    }

    /// Added by the dev merge of 2026-11-18 (DR-138): the introduction
    /// authority of a datum that stores `seal` and was produced with
    /// `entropy`, as this deployment resolves the seal (DR-101, DR-135 R4).
    /// A datum without a seal registers the fallback region. A send stores a
    /// seal that resolves to its introduction authority, so a peek that
    /// restores the datum registers the same authority again. A restored
    /// datum and a system reply (dev PR #856) both register this authority,
    /// so a reply that fires a peek also registers one authority for its
    /// identity.
    pub(super) fn seal_introduction_authority(
        &self,
        seal: Option<&CostAuthority>,
        entropy: &[u8],
    ) -> Result<CostAuthority, InterpreterError> {
        match seal {
            Some(seal) => {
                let budget = self.metering.budget();
                // Changed by the ca-canary merge of 2026-11-28 (R-1): the context also holds the
                // signed phloLimit of the deployment, so the residue that a system body stored
                // resolves to the region that the body opened and registered (DR-140 item 4). The
                // limit is the budget's, not the limit of this reducer's owner: only a system
                // body, which has no owner, stores residue. It was:
                // let context = ResidueContext::new(&budget.signature(), budget.deploy_id())
                //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
                //     .with_price(budget.region_price());
                let context = ResidueContext::new(&budget.signature(), budget.deploy_id())
                    .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
                    .with_price(budget.region_price())
                    .with_firing_limit(budget.signed_firing_limit());
                resolve_system_residue(seal, entropy, &context)
                    .map(std::borrow::Cow::into_owned)
                    .map_err(|error| InterpreterError::ReduceError(error.to_string()))
            }
            None => Ok(CostAuthority::default()),
        }
    }

    fn produce_peeks(
        &self,
        data_list: Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>,
        start_component: usize,
    ) -> Vec<
        Pin<
            Box<
                dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                    + std::marker::Send
                    + 'static,
            >,
        >,
    > {
        data_list
            .into_iter()
            .filter(|(_, _, _, persist)| !persist)
            .enumerate()
            .map(|(index, (chan, _, removed_data, _))| {
                let self_clone = self.with_metering_child(start_component + index);
                Box::pin(async move {
                    // Changed by DR-101: a restored datum charges its seal as this
                    // deployment resolves it, so earlier system residue stays free.
                    // let introduction_authority =
                    //     removed_data.cost_authority.clone().unwrap_or_default();
                    // Changed by the dev merge of 2026-11-18 (DR-138): the
                    // resolution moved to `seal_introduction_authority`, which a
                    // system reply also uses (dev PR #856).
                    // let introduction_authority = match removed_data.cost_authority.as_ref() {
                    //     Some(seal) => {
                    //         let budget = self_clone.metering.budget();
                    //         // Changed by G3 (DR-135): the resolved payer region
                    //         // carries the region price (R4).
                    //         // let context =
                    //         //     ResidueContext::new(&budget.signature(), budget.deploy_id())
                    //         //         .map_err(|error| {
                    //         //             InterpreterError::ReduceError(error.to_string())
                    //         //         })?;
                    //         let context =
                    //             ResidueContext::new(&budget.signature(), budget.deploy_id())
                    //                 .map_err(|error| {
                    //                     InterpreterError::ReduceError(error.to_string())
                    //                 })?
                    //                 .with_price(budget.region_price());
                    //         resolve_system_residue(seal, &removed_data.random_state, &context)
                    //             .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
                    //             .into_owned()
                    //     }
                    //     None => CostAuthority::default(),
                    // };
                    let introduction_authority = self_clone.seal_introduction_authority(
                        removed_data.cost_authority.as_ref(),
                        &removed_data.random_state,
                    )?;
                    // D-F2 (DR-118): a restored datum passes no measurement. A
                    // datum that this deployment produced keeps its first
                    // registration, and the observer walks any other one.
                    self_clone
                        .produce(chan, removed_data, false, introduction_authority, None)
                        .await
                })
                    as Pin<
                        Box<
                            dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                + std::marker::Send
                                + 'static,
                        >,
                    >
            })
            .collect()
    }

    async fn run_parallel_dispatches(
        &self,
        futures: Vec<
            Pin<
                Box<
                    dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                        + std::marker::Send
                        + 'static,
                >,
            >,
        >,
    ) -> Result<DispatchType, InterpreterError> {
        // Changed by DR-132 (F3, A1): inside the per-call scope of `inj`, each
        // future runs as a task of the scope and the caller returns at once, so
        // no re-issue parks its parent. Without a scope the caller awaits every
        // future in order and aggregates, as on dev (dev `reduce.rs:763-777`).
        // let parent_context = deterministic_reduction::current()
        //     .expect("parallel dispatch requires a reduction context");
        // let child_contexts = parent_context.split(futures.len());
        // for (fut, child_context) in futures.into_iter().zip(child_contexts) {
        //     deterministic_reduction::spawn_detached_in_context(child_context, async move {
        //         fut.await.map(|_| ())
        //     });
        // }
        // Ok(DispatchType::Skip)
        match DEFERRED_DISPATCHES.try_with(Arc::clone) {
            Ok(scope) => {
                for future in futures {
                    scope.push(spawn_in_dispatch_scope(future));
                }
                Ok(DispatchType::Skip)
            }
            // Changed by the dev merge of 2026-11-18 (DR-138): dev's
            // `join_comm_tasks` (PR #856) returns a lone failed
            // non-deterministic dispatch unchanged, so `produce_inner` marks
            // the producing event as failed instead of dropping the failure.
            // Err(_) => {
            //     let handles: Vec<AbortOnDrop<Result<DispatchType, InterpreterError>>> =
            //         futures.into_iter().map(spawn_in_dispatch_scope).collect();
            //
            //     let mut flattened_results: Vec<InterpreterError> = Vec::new();
            //     for handle in handles {
            //         match handle.await {
            //             Ok(Err(err)) => flattened_results.push(err),
            //             Err(join_err) => flattened_results.push(InterpreterError::ReduceError(
            //                 format!("task panicked: {}", join_err),
            //             )),
            //             Ok(Ok(_)) => {}
            //         }
            //     }
            //
            //     self.aggregate_evaluator_errors(flattened_results)
            // }
            Err(_) => join_comm_tasks(futures).await,
        }
    }

    /* Collect mergeable channels */

    async fn update_mergeable_channels(&self, chan: &Par) -> () {
        if let Some(merge_type) = self.is_mergeable_channel(chan) {
            let mut merge_chs_write = self.merge_chs.write().await;
            merge_chs_write.insert(chan.clone(), merge_type);
        }
    }

    async fn register_bitmask_channels(
        &self,
        data_list: &[(Par, ListParWithRandom, ListParWithRandom, bool)],
    ) {
        for (chan, _, _, _) in data_list {
            if self.is_mergeable_channel(chan) == Some(MergeType::BitmaskOr) {
                self.merge_chs
                    .write()
                    .await
                    .insert(chan.clone(), MergeType::BitmaskOr);
            }
        }
    }

    fn is_mergeable_channel(&self, chan: &Par) -> Option<MergeType> {
        // Hot path — runs on every channel produce/consume. Borrow the head
        // Par of the first ETupleBody expression without allocating.
        metrics::counter!("is-mergeable-channel.calls", "source" => "f1r3fly.rholang.reduce")
            .increment(1);

        let head: Option<&Par> = chan.exprs.iter().find_map(|y| match &y.expr_instance {
            Some(ExprInstance::ETupleBody(etuple)) => etuple.ps.first(),
            _ => None,
        });

        let result = head.and_then(|h| self.mergeable_tags.get(h).copied());

        if !tracing::enabled!(target: "f1r3fly.merge.tag_check.validation", tracing::Level::TRACE) {
            return result;
        }

        // Diagnostic trace: every channel write/consume invokes this. Logs
        // distinguish (a) tuple channels that match a registered tag (mergeable),
        // (b) tuple channels with a head that ISN'T in the tag registry
        // (potential bitmask-tag-binding miss), and (c) non-tuple channels
        // (most channels). Configure with `RUST_LOG=f1r3fly.merge.tag_check=trace`.
        if let Some(head_par) = head {
            match result {
                Some(mt) => tracing::trace!(
                    target: "f1r3fly.merge.tag_check.validation",
                    "mergeable channel detected: merge_type={:?}",
                    mt,
                ),
                None => {
                    use prost::Message;
                    let head_bytes = head_par.encode_to_vec();
                    let head_hex: String =
                        head_bytes.iter().map(|b| format!("{:02x}", b)).collect();
                    let tag_hexes: Vec<String> = self
                        .mergeable_tags
                        .keys()
                        .map(|k| {
                            let bs = k.encode_to_vec();
                            bs.iter().map(|b| format!("{:02x}", b)).collect()
                        })
                        .collect();
                    tracing::trace!(
                        target: "f1r3fly.merge.tag_check.validation",
                        "tuple channel with non-tag head: head_hex={}, registered_tag_hexes={:?}",
                        head_hex,
                        tag_hexes,
                    );
                }
            }
        }

        result
    }

    // Changed by the dev merge of 2026-11-18 (DR-138): the body moved to dev's
    // free `aggregate_evaluator_errors`, which `join_comm_tasks` also calls.
    fn aggregate_evaluator_errors(
        &self,
        errors: Vec<InterpreterError>,
    ) -> Result<DispatchType, InterpreterError> {
        aggregate_evaluator_errors(errors)
    }

    async fn generated_message_eval(
        &self,
        term: GeneratedMessage,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        match term {
            GeneratedMessage::Send(term) => {
                metrics::counter!(REDUCER_EVAL_SEND_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_send(term, env, rand, authority).await;
                metrics::counter!(REDUCER_EVAL_SEND_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::Receive(term) => {
                metrics::counter!(REDUCER_EVAL_RECEIVE_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_receive(term, env, rand, authority).await;
                metrics::counter!(REDUCER_EVAL_RECEIVE_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::New(term) => {
                metrics::counter!(REDUCER_EVAL_NEW_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_new(term, env.clone(), rand, authority).await;
                metrics::counter!(REDUCER_EVAL_NEW_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::Match(term) => {
                metrics::counter!(REDUCER_EVAL_MATCH_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_match(term, env, rand, authority).await;
                metrics::counter!(REDUCER_EVAL_MATCH_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::If(term) => self.eval_if(term, env, rand, authority).await,
            GeneratedMessage::Bundle(term) => self.eval_bundle(term, env, rand, authority).await,
            GeneratedMessage::CostSignedTerm(term) => {
                self.eval_cost_signed_term(&term, env, rand, authority)
                    .await
            }
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order):
            // the stack payment's close call context takes the term's random state (C3). It was:
            // GeneratedMessage::CostStack(term) => self.eval_cost_stack(&term, env, authority).await,
            GeneratedMessage::CostStack(term) => {
                self.eval_cost_stack(&term, env, rand, authority).await
            }
            GeneratedMessage::Expr(term) => match &term.expr_instance {
                Some(expr_instance) => match expr_instance {
                    // DR-101 (P1 rem:signed-subst): a process held in a variable
                    // keeps its sender's provenance, so it never runs as a system body.
                    // Changed by G3 (DR-135): both exits take the held-process
                    // context of `held_process_reducer` (A1).
                    // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:308): both
                    // exits run the value in this reducer, under the membrane of the body that
                    // received it; a system body runs it in residue mode, as itself.
                    ExprInstance::EVarBody(e) => {
                        let res = self.eval_var(
                            e.v.as_ref().expect("an EVar always holds a variable"),
                            env,
                        )?;
                        // self.without_residue_seal()
                        // Changed by G3 (DR-135, S3b H1): a value whose holder
                        // differs from the context signature runs for its
                        // holder, with an empty authority.
                        // self.held_process_reducer()
                        //     .eval_with_authority(res, env, rand, authority.clone())
                        //     .await
                        // Changed by the ca-canary merge of 2026-12-01 (R-19; arbitration of
                        // 2026-11-30, section 2, (a')): the switch takes the value. It was:
                        // match self.held_switch(self.var_exit_holder(e.v.as_ref(), env))? {
                        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:308). It
                        // was:
                        // match self.held_switch(self.var_exit_holder(e.v.as_ref(), env), &res)? {
                        //     Some(held) => {
                        //         held.eval_with_authority(res, env, rand, CostAuthority::default())
                        //             .await
                        //     }
                        //     None => {
                        //         self.held_process_reducer()?
                        //             .eval_with_authority(res, env, rand, authority.clone())
                        //             .await
                        //     }
                        // }
                        self.eval_with_authority(res, env, rand, authority.clone())
                            .await
                    }
                    ExprInstance::EMethodBody(e) => {
                        let res = self.eval_expr_to_par(
                            &Expr {
                                expr_instance: Some(ExprInstance::EMethodBody(e.clone())),
                            },
                            env,
                        )?;
                        // self.without_residue_seal()
                        // Changed by G3 (DR-135, S3b H1): a method on a held
                        // target runs for its holder, as a held variable does.
                        // self.held_process_reducer()
                        //     .eval_with_authority(res, env, rand, authority.clone())
                        //     .await
                        // Changed by the ca-canary merge of 2026-12-01 (R-19; arbitration of
                        // 2026-11-30, section 2, (a')): the switch takes the value. It was:
                        // match self.held_switch(self.method_exit_holder(e, env)?)? {
                        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305, F:308). It
                        // was:
                        // match self.held_switch(self.method_exit_holder(e, env)?, &res)? {
                        //     Some(held) => {
                        //         held.eval_with_authority(res, env, rand, CostAuthority::default())
                        //             .await
                        //     }
                        //     None => {
                        //         self.held_process_reducer()?
                        //             .eval_with_authority(res, env, rand, authority.clone())
                        //             .await
                        //     }
                        // }
                        self.eval_with_authority(res, env, rand, authority.clone())
                            .await
                    }
                    other => Err(InterpreterError::BugFoundError(format!(
                        "Undefined term: {:?}",
                        other
                    ))),
                },
                None => Err(InterpreterError::BugFoundError(
                    "Undefined term, expr_instance was None".to_string(),
                )),
            },
        }
    }

    /** Algorithm as follows:
     *
     * 1. Fully evaluate the channel in given environment.
     * 2. Substitute any variable references in the channel so that it can be
     *    correctly used as a key in the tuple space.
     * 3. Evaluate any top level expressions in the data being sent.
     * 4. Call produce
     *
     * @param send An output process
     * @param env An execution context
     *
     */
    async fn eval_send(
        &self,
        send: Send,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        self.metering.reserve_primitive(send_eval_cost())?;
        let opens_region =
            authority.regions.is_empty() && self.metering.budget().has_comm_accounting_scope();
        // Changed by G3 (DR-135, S3b H5): the opened region is kept, so that
        // the send can record the holder of its datum on it.
        // (The ca-canary merge of 2026-12-01, DR-146: the send records no holder, so the opened
        // region only extends the authority.)
        // let authority = if opens_region {
        //     // Changed by G3 (DR-135): the opened region carries the region
        //     // price (R4).
        //     // let signature = sig_to_cost_signature(&self.metering.budget().signature())
        //     //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        //     // let region = cost_region(&signature, &rand.to_bytes(), 0)
        //     //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        //     let region = self.opened_region(&rand.to_bytes(), 0)?;
        //     extend_authority(authority, region)
        //         .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
        // } else {
        //     authority.clone()
        // };
        let opened = match opens_region {
            true => Some(self.opened_region(&rand.to_bytes(), 0)?),
            false => None,
        };
        let authority = match opened.as_ref() {
            Some(region) => extend_authority(authority, region.clone())
                .map_err(|error| InterpreterError::ReduceError(error.to_string()))?,
            None => authority.clone(),
        };
        // DR-101: a system body pays through its payer region but stores system residue.
        // Changed by G3 (DR-135): the residue records the body's caller (A1).
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:308): a system body has no
        // caller, so its residue records none.
        let seal = if opens_region && self.residue_seal {
            // system_residue_authority(&authority, &self.metering.budget().deploy_id())
            //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
            self.residue_seal_of(&authority)?
        } else {
            authority.clone()
        };
        let eval_chan = self.eval_expr(unwrap_option_ref(&send.chan)?, env)?;
        let sub_chan = self.substitute.substitute_and_charge(eval_chan, 0, env)?;
        let unbundled = match single_bundle(&sub_chan) {
            Some(value) => {
                if !value.write_flag {
                    // Changed by DR-128 (bug 11414): a user failure with the same text.
                    // return Err(InterpreterError::ReduceError(
                    return Err(InterpreterError::BundlePermissionError(
                        "Trying to send on non-writeable channel.".to_string(),
                    ));
                } else {
                    unwrap_option_safe(value.body)?
                }
            }
            None => sub_chan,
        };

        // Changed by D-F2 (DR-118): the substitution also returns the prost
        // length of each datum, and the produce introduction reuses it.
        // let subst_data = send
        //     .data
        //     .iter()
        //     .map(|expr| {
        //         let evaluated = self.eval_expr(expr, env)?;
        //         self.substitute.substitute_and_charge(&evaluated, 0, env)
        //     })
        //     .collect::<Result<Vec<_>, InterpreterError>>()?;
        // Added by G3 (DR-135, S3b H5): every run strips the held markers of
        // the data before the evaluation and the measured fold, so no held
        // term reaches a datum. The strip charges no phlo.
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305): no stored body holds a held
        // marker, so no send strips one. It was:
        // let (data, markers) = strip_held_markers(&send.data)?;
        // Changed by G3 (DR-135, S3b H5): the fold reads the stripped data.
        // let measured_data = send
        //     .data
        //     .iter()
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the fold reads the data of
        // the send. It was:
        // let measured_data = data
        //     .iter()
        let measured_data = send
            .data
            .iter()
            .map(|expr| {
                let evaluated = self.eval_expr(expr, env)?;
                self.substitute.substitute_and_measure(&evaluated, 0, env)
            })
            .collect::<Result<Vec<_>, InterpreterError>>()?;
        let pars = measured_data.iter().try_fold(0_u64, |total, (_, bytes)| {
            message_field_bytes(1, *bytes)
                .ok()
                .and_then(|field| total.checked_add(field))
        });
        let subst_data = measured_data
            .into_iter()
            .map(|(par, _)| par)
            .collect::<Vec<_>>();
        // Added by G3 (DR-135, S3b H5): the datum records the holder of its
        // code: an owner body on its opened region, a system body on its
        // residue.
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308): a datum
        // records no holder and no caller. It takes the region that its context opens, and in a
        // system body the residue seal. It was:
        // let (authority, seal) =
        //     match self.held_send_record(&data, &markers, &subst_data, env, opens_region)? {
        //         SendRecord::Unchanged => (authority, seal),
        //         SendRecord::Caller(caller) => {
        //             // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution,
        //             // decision 1): the region that records a caller keeps the entropy identity of
        //             // its occurrence, so it never shares identity (i) with a region of other
        //             // terms (CanonicalIds). It was:
        //             // let mut region = opened.ok_or_else(|| {
        //             //     InterpreterError::BugFoundError(
        //             //         "a send records a holder without an opened region".to_string(),
        //             //     )
        //             // })?;
        //             let mut region = match opened {
        //                 Some(_) => self.entropy_opened_region(&rand.to_bytes(), 0)?,
        //                 None => {
        //                     return Err(InterpreterError::BugFoundError(
        //                         "a send records a holder without an opened region".to_string(),
        //                     ))
        //                 }
        //             };
        //             region.caller = Some(caller);
        //             let authority = extend_authority(&CostAuthority::default(), region)
        //                 .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
        //             (authority.clone(), authority)
        //         }
        //         SendRecord::Residue(caller) => {
        //             let seal = self.residue_seal_with(&authority, caller.as_ref())?;
        //             (authority, seal)
        //         }
        //     };

        self.produce(
            unbundled,
            ListParWithRandom {
                pars: subst_data,
                random_state: rand.to_bytes(),
                cost_authority: (!seal.regions.is_empty()).then_some(seal),
                cost_stack: None,
            },
            send.persistent,
            authority,
            pars.map(|pars| IntroductionMeasurement::Produce { pars }),
        )
        .await?;
        Ok(())
    }

    async fn eval_receive(
        &self,
        receive: Receive,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        self.metering.reserve_primitive(receive_eval_cost())?;
        let entropy = rand.to_bytes();
        let signed_binds = receive
            .binds
            .iter()
            .filter(|bind| bind.cost_signature.is_some())
            .count();
        if signed_binds != 0 && signed_binds != receive.binds.len() {
            return Err(InterpreterError::ReduceError(
                "cost-accounting: a join must sign either every receive clause or none".to_string(),
            ));
        }
        let opens_region =
            authority.regions.is_empty() && self.metering.budget().has_comm_accounting_scope();
        let introduction_authority = if opens_region {
            // Changed by G3 (DR-135): the opened region carries the region
            // price (R4).
            // let signature = sig_to_cost_signature(&self.metering.budget().signature())
            //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
            // let region = cost_region(&signature, &entropy, 0)
            //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
            let region = self.opened_region(&entropy, 0)?;
            extend_authority(authority, region)
                .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
        } else {
            authority.clone()
        };
        let authority = if signed_binds != 0 {
            authority.clone()
        } else if opens_region && self.residue_seal {
            // DR-101: a system body pays through its payer region but stores system residue.
            // Changed by G3 (DR-135): the residue records the body's caller (A1).
            // system_residue_authority(&introduction_authority, &self.metering.budget().deploy_id())
            //     .map_err(|error| InterpreterError::ReduceError(error.to_string()))?
            self.residue_seal_of(&introduction_authority)?
        } else {
            introduction_authority.clone()
        };
        let receive_authority =
            receive
                .binds
                .iter()
                .enumerate()
                .try_fold(authority, |authority, (index, bind)| {
                    match bind.cost_signature.as_ref() {
                        Some(signature) => {
                            let signature = self.substitute.substitute_cost_signature(
                                signature.clone(),
                                0,
                                env,
                            )?;
                            // Changed by G3 (DR-135): a bind region carries the
                            // region price (R4).
                            // let region = cost_region(&signature, &entropy, (index + 1) as u32)
                            //     .map_err(|error| {
                            //         InterpreterError::ReduceError(error.to_string())
                            //     })?;
                            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14;
                            // attribution, rule (ii); decision 2): at the top level and in an
                            // own-origin fired body, the bind region takes identity (i) with the
                            // running deploy id. It was:
                            // let region = priced_cost_region(
                            //     &signature,
                            //     &entropy,
                            //     (index + 1) as u32,
                            //     self.region_price(),
                            // )
                            // .map_err(|error| InterpreterError::ReduceError(error.to_string()))?;
                            let region = self
                                .signed_region(
                                    &signature,
                                    &entropy,
                                    (index + 1) as u32,
                                    self.region_price(),
                                    None,
                                )
                                .map_err(|error| {
                                    InterpreterError::ReduceError(error.to_string())
                                })?;
                            extend_authority(&authority, region)
                                .map_err(|error| InterpreterError::ReduceError(error.to_string()))
                        }
                        None => Ok(authority),
                    }
                })?;

        for signature in receive
            .binds
            .iter()
            .filter_map(|b| b.cost_signature.clone())
        {
            self.check_region_signature(signature, None, env).await?;
        }

        // Optional `where`-clause guard. Substituted at depth=1 so any
        // variables in scope at the receive site (but not pattern-bound)
        // get replaced with their values, while pattern-bound free vars
        // stay as free vars for the matcher to fill in. Stored once on
        // the TaggedContinuation so it sees every bound variable across
        // every bind. Plan §7.12.
        // Changed by D-F2 (DR-118): the substitution also returns the guard's
        // prost length, and the consume introduction reuses it.
        // let subst_guard = match receive.condition.as_ref() {
        //     Some(c) if c != &Par::default() => {
        //         Some(self.substitute.substitute_and_charge(c, 1, env)?)
        //     }
        //     _ => None,
        // };
        let (subst_guard, guard_bytes) = match receive.condition.as_ref() {
            Some(c) if c != &Par::default() => {
                let (guard, bytes) = self.substitute.substitute_and_measure(c, 1, env)?;
                (Some(guard), Some(bytes))
            }
            _ => (None, None),
        };

        let binds = receive
            .binds
            .into_iter()
            .map(|rb| {
                let q = self.unbundle_receive(&rb, env)?;
                let subst_patterns = rb
                    .patterns
                    .into_iter()
                    .map(|pattern| self.substitute.substitute_and_charge(pattern, 1, env))
                    .collect::<Result<Vec<_>, InterpreterError>>()?;

                Ok((
                    BindPattern {
                        patterns: subst_patterns,
                        remainder: rb.remainder,
                        free_count: rb.free_count,
                    },
                    q,
                ))
            })
            .collect::<Result<Vec<_>, InterpreterError>>()?;

        // A join in which any two channels resolve to the same name never matches:
        // the runtime counterpart of the normalizer's ReceiveOnSameChannelsError.
        let mut channels = HashSet::with_capacity(binds.len());
        if !binds.iter().all(|(_, channel)| channels.insert(channel)) {
            return Ok(());
        }

        // TODO: Allow for the environment to be stored with the body in the Tuplespace - OLD
        // Changed by D-F2 (DR-118): the substitution also returns the body's
        // prost length, and the consume introduction reuses it.
        // let subst_body = self.substitute.substitute_no_sort_and_charge(
        //     receive.body.as_ref().unwrap(),
        //     0,
        //     &env.shift(receive.bind_count),
        // )?;
        //
        // self.consume(
        //     binds,
        //     ParWithRandom {
        //         body: Some(subst_body),
        //         random_state: rand.to_bytes(),
        //     },
        //     receive.persistent,
        //     receive.peek,
        //     subst_guard,
        //     receive_authority,
        //     introduction_authority,
        // )
        // .await?;
        // Changed by G3 (DR-135, S3b H2): before the substitution, the held
        // uses of the body are wrapped in held terms, so the stored body keeps
        // the holders of the values that it captures.
        // let (subst_body, body_bytes) = self.substitute.substitute_no_sort_and_measure(
        //     receive.body.as_ref().unwrap(),
        //     0,
        //     &env.shift(receive.bind_count),
        // )?;
        let stored_body = receive
            .body
            .as_ref()
            .expect("Receive.body: normalizer post-condition");
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:264, F:305): the stored body
        // wraps no held use, so a captured value runs under the membrane of the stored receive.
        // It was:
        // let wrapped_body =
        //     self.wrap_held_uses(stored_body, receive.bind_count, env, &receive_authority)?;
        // let (subst_body, body_bytes) = self.substitute.substitute_no_sort_and_measure(
        //     wrapped_body.as_ref().unwrap_or(stored_body),
        //     0,
        //     &env.shift(receive.bind_count),
        // )?;
        let (subst_body, body_bytes) = self.substitute.substitute_no_sort_and_measure(
            stored_body,
            0,
            &env.shift(receive.bind_count),
        )?;
        let body = ParWithRandom {
            body: Some(subst_body),
            random_state: rand.to_bytes(),
        };
        let measurement = par_with_random_bytes(body_bytes, &body.random_state)
            .ok()
            .map(|body| IntroductionMeasurement::Consume {
                body,
                guard: guard_bytes,
            });

        self.consume(
            binds,
            body,
            receive.persistent,
            receive.peek,
            subst_guard,
            receive_authority,
            introduction_authority,
            measurement,
        )
        .await?;
        Ok(())
    }

    /**
     * Variable "evaluation" is an environment lookup, but
     * lookup of an unbound variable should be an error.
     *
     * @param valproc The variable to be evaluated
     * @param env  provides the environment (possibly) containing a binding for the given variable.
     * @return If the variable has a binding (par), lift the
     *                  binding into the monadic context, else signal
     *                  an exception.
     */
    fn eval_var(&self, valproc: &Var, env: &Env<Par>) -> Result<Par, InterpreterError> {
        self.metering.reserve_primitive(var_eval_cost())?;
        match valproc.var_instance {
            Some(VarInstance::BoundVar(level)) => match env.get(&level) {
                Some(p) => Ok(p),
                None => Err(InterpreterError::ReduceError(format!(
                    "Unbound variable: {} in {:?}",
                    level, env
                ))),
            },
            Some(VarInstance::Wildcard(_)) => Err(InterpreterError::ReduceError(
                "Unbound variable: attempting to evaluate a pattern".to_string(),
            )),
            Some(VarInstance::FreeVar(_)) => Err(InterpreterError::ReduceError(
                "Unbound variable: attempting to evaluate a pattern".to_string(),
            )),
            None => Err(InterpreterError::ReduceError(
                "Impossible var instance EMPTY".to_string(),
            )),
        }
    }

    // TODO: review 'loop' matches 'tailRecM'
    async fn eval_match(
        &self,
        mat: Match,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        fn add_to_env(env: &Env<Par>, free_map: BTreeMap<i32, Par>, free_count: i32) -> Env<Par> {
            env.extended((0..free_count).map(|e| free_map.get(&e).cloned().unwrap_or_default()))
        }

        self.metering.reserve_reduction(match_eval_cost())?;
        let evaled_target = self.eval_expr(
            mat.target
                .as_ref()
                .expect("Match.target: normalizer post-condition"),
            env,
        )?;
        let target = self
            .substitute
            .substitute_and_charge(evaled_target, 0, env)?;

        for case in mat.cases {
            let pattern =
                self.substitute
                    .substitute_and_charge(unwrap_option_safe(case.pattern)?, 1, env)?;
            let Some(free_map) = SpatialMatcherContext::with_budget(StepBudget::new(usize::MAX))
                .match_result(&target, pattern)
            else {
                continue;
            };
            let case_env = add_to_env(env, free_map, case.free_count);

            // Optional `where` guard: the case fires only when the guard
            // evaluates to GBool(true); anything else falls through to the
            // next case. `Some(empty Par)` means no guard, as in eval_receive
            // and Matcher::check_commit.
            let guard_passes = match &case.guard {
                Some(g) if g != &Par::default() => match rho_pure_eval::eval(g, &case_env) {
                    Ok(result) => extract_bool(&result) == Some(true),
                    Err(_) => false,
                },
                _ => true,
            };
            if !guard_passes {
                continue;
            }

            // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305): the case runs in this
            // reducer, so the parts of a received value run under the membrane of the body. It
            // was:
            // let case_reducer = self.match_case_reducer(mat.target.as_ref(), env, case.free_count);
            // return case_reducer
            //     .as_ref()
            //     .unwrap_or(self)
            //     .eval_with_authority(
            //         case.source
            //             .expect("MatchCase.source: protobuf no_box invariant"),
            //         &case_env,
            //         rand,
            //         authority.clone(),
            //     )
            //     .await;
            return self
                .eval_with_authority(
                    case.source
                        .expect("MatchCase.source: protobuf no_box invariant"),
                    &case_env,
                    rand,
                    authority.clone(),
                )
                .await;
        }
        Ok(())
    }

    async fn eval_if(
        &self,
        conditional: If,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        // D3 (DR-9, OD-3): `if` is a non-COMM structural reduction —
        // DIAGNOSTIC only (metered for fidelity, 0 toward consensus cost).
        self.metering.reserve_reduction(match_eval_cost())?;
        let evaled_cond = self.eval_expr(
            conditional
                .condition
                .as_ref()
                .expect("If.condition: normalizer post-condition"),
            env,
        )?;
        let subst_cond = self.substitute.substitute_and_charge(evaled_cond, 0, env)?;

        match extract_bool(&subst_cond) {
            Some(true) => {
                self.eval_with_authority(
                    conditional
                        .if_true
                        .expect("If.if_true: normalizer post-condition"),
                    env,
                    rand,
                    authority.clone(),
                )
                .await
            }
            Some(false) => {
                self.eval_with_authority(
                    conditional
                        .if_false
                        .expect("If.if_false: normalizer post-condition"),
                    env,
                    rand,
                    authority.clone(),
                )
                .await
            }
            None => Err(InterpreterError::IfConditionTypeError {
                actual_type: describe_par_type(&subst_cond),
            }),
        }
    }

    /**
     * Adds neu.bindCount new GPrivate from UUID's to the environment and then
     * proceeds to evaluate the body.
     */
    // TODO: Eliminate variable shadowing - OLD
    async fn eval_new(
        &self,
        new: New,
        env: Env<Par>,
        mut rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        // Slice 31: phase-scoped URN visibility.  Reject fs-native
        // URNs during state-execution deploys so user code cannot
        // bypass Fs.rho's sandbox by binding the raw primitives.
        // Genesis composition toggles the flag off (yet-to-land
        // runtime slice) so FsGenesis can bind `fsRead`/`fsWrite`/...
        // directly in its outer new-scope.
        let fs_native_filtered = self
            .filter_fs_native_urns
            .load(std::sync::atomic::Ordering::Acquire);
        let genesis = self
            .genesis_phase
            .load(std::sync::atomic::Ordering::Acquire);
        let in_process_region = super::system_processes::in_process_region(authority);
        for urn in &new.uri {
            if let Some(reason) = super::system_processes::urn_refusal(
                urn,
                self.urn_map.get(urn),
                fs_native_filtered,
                genesis,
                in_process_region,
            ) {
                return Err(InterpreterError::TermStructureError(reason));
            }
        }

        // D3 (DR-9, OD-3): `new` (name allocation) is a non-COMM structural
        // reduction — DIAGNOSTIC only (metered for fidelity, 0 toward the
        // consensus consumed cost). §7.4 re-pins 9→8 precisely because the
        // `new` no longer counts toward the per-COMM consensus cost.
        self.metering
            .reserve_reduction(new_bindings_cost(new.bind_count as i64))?;
        // Added by the dev merge of 2026-11-18 (DR-138): dev's scope-trapped
        // analysis (PR #1029) decides the fresh binders from the body, and the
        // identifiers come from the one allocation of `allocate_new_bindings`.
        let trapped = scope_trapped_positions(&new);
        let base = env.level();
        match allocate_new_bindings(&new, &env, &mut rand, &self.urn_map) {
            Ok(env) => {
                self.record_scope_trapped(&env, base, &trapped);
                self.eval_with_authority(unwrap_option_safe(new.p)?, &env, rand, authority.clone())
                    .await
            }
            Err(e) => Err(e),
        }
    }

    fn unbundle_receive(&self, rb: &ReceiveBind, env: &Env<Par>) -> Result<Par, InterpreterError> {
        let eval_src = self.eval_expr(unwrap_option_ref(&rb.source)?, env)?;
        let subst = self.substitute.substitute_and_charge(eval_src, 0, env)?;
        // Check if we try to read from bundled channel
        let unbndl = match single_bundle(&subst) {
            Some(value) => {
                if !value.read_flag {
                    // Changed by DR-128 (bug 11414): a user failure with the same text.
                    // return Err(InterpreterError::ReduceError(
                    return Err(InterpreterError::BundlePermissionError(
                        "Trying to read from non-readable channel.".to_string(),
                    ));
                } else {
                    value.body.unwrap()
                }
            }
            None => subst,
        };

        Ok(unbndl)
    }

    async fn eval_bundle(
        &self,
        bundle: Bundle,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        self.eval_with_authority(
            unwrap_option_safe(bundle.body)?,
            env,
            rand,
            authority.clone(),
        )
        .await
    }

    async fn eval_cost_signed_term(
        &self,
        term: &CostSignedTerm,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:305; RT3 Q4): no term is held, so
        // each signed term takes the surface path below, and its seal is checked against the
        // running membrane (F:306). It was:
        // // Added by G3 (DR-135, S3b H4): a held term runs for its holder with
        // // an empty authority, and opens no region of its own. Without a
        // // binding it runs as the current reducer runs its body. Its signature
        // // and price pass the guard in every run (T13, T14).
        // if let Some(holder) = held_term_holder(term)? {
        //     let body = unwrap_option_safe(term.body.clone())?;
        //     return match self.metering.budget().owner_binding() {
        //         Some(_) => {
        //             // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution,
        //             // decision 9): a held term carries no origin, so its held reducer keeps the
        //             // entropy identity (path 2, residual (g')). It was:
        //             // self.held_reducer(&holder)?
        //             self.held_reducer(&holder, false)?
        //                 .eval_with_authority(body, env, rand, CostAuthority::default())
        //                 .await
        //         }
        //         None => {
        //             self.eval_with_authority(body, env, rand, authority.clone())
        //                 .await
        //         }
        //     };
        // }
        let native_error = |error: AuthorityError| InterpreterError::ReduceError(error.to_string());
        let signature = unwrap_option_safe(term.signature.clone())?;
        let signature = self
            .substitute
            .substitute_cost_signature(signature, 0, env)?;
        let body = unwrap_option_safe(term.body.clone())?;
        if is_stack_body(&body) {
            if let Some((stack, payer)) = split_kind(&signature)? {
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close
                // order): in the close, the whole stack branch, `mint_stacks` included, runs in
                // its close call context, with the term's random state (C3, R3-7 (c)). It was:
                // let writer = match payer {
                //     Some(payer) => Some(self.check_region_signature(payer, None, env).await?),
                //     None => None,
                // };
                // return if stack.mint {
                //     self.mint_stacks(stack.kind, &body.cost_stacks, env).await
                // } else {
                //     self.pay_stacks_from(stack.kind, writer, &body.cost_stacks, env, authority)
                //         .await
                // };
                let close_holds = self.metering.budget().close_holds();
                let call = CloseCall::for_close(close_holds.as_deref(), || rand.to_bytes());
                // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item
                // 7; F8, C2-7): the payment and the mint take the term's random state, the source of
                // the datums that they write, and the mint takes the payer of its stored bytes, the
                // region of the term (N2). It was:
                // return in_close_call(call, async {
                //     let writer = match payer {
                //         Some(payer) => Some(self.check_region_signature(payer, None, env).await?),
                //         None => None,
                //     };
                //     if stack.mint {
                //         self.mint_stacks(stack.kind, &body.cost_stacks, env).await
                //     } else {
                //         self.pay_stacks_from(stack.kind, writer, &body.cost_stacks, env, authority)
                //             .await
                //     }
                // })
                // .await;
                return in_close_call(call, async {
                    let writer = match payer {
                        Some(payer) => Some(self.check_region_signature(payer, None, env).await?),
                        None => None,
                    };
                    if stack.mint {
                        self.mint_stacks(stack.kind, &body.cost_stacks, env, &rand, authority)
                            .await
                    } else {
                        self.pay_stacks_from(
                            stack.kind,
                            writer,
                            &body.cost_stacks,
                            env,
                            &rand,
                            authority,
                        )
                        .await
                    }
                })
                .await;
            }
        }
        self.check_region_signature(signature.clone(), Some(&body), env)
            .await?;
        let authority = {
            // Changed by G3 (DR-135): the region of a signed term carries the
            // price of the context that runs the term (R4).
            // let region = cost_region(&signature, &rand.to_bytes(), 0).map_err(native_error)?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-140 item 4; step 6): the region
            // takes the firing limit of its seal (F:366). It was:
            // let region = priced_cost_region(&signature, &rand.to_bytes(), 0, self.region_price())
            //     .map_err(native_error)?;
            // Changed by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii);
            // decision 2): at the top level and in an own-origin fired body, the region takes
            // identity (i) with the running deploy id. It was:
            // let mut region =
            //     priced_cost_region(&signature, &rand.to_bytes(), 0, self.region_price())
            //         .map_err(native_error)?;
            // region.firing_limit = term.firing_limit;
            let region = self
                .signed_region(
                    &signature,
                    &rand.to_bytes(),
                    0,
                    self.region_price(),
                    term.firing_limit,
                )
                .map_err(native_error)?;
            extend_authority(authority, region).map_err(native_error)?
        };
        self.eval_with_authority(body, env, rand, authority).await
    }

    // Changed by the ca-canary merge of 2026-11-25 (ruling 2, plan D.4): a
    // token stack is a native REV payment of one unit per cell to the owner of
    // each cell. The writer that `stack_writer` names pays (Greg's
    // `pay_stacks_from`). The reducer no longer stores the branch's stack datum
    // on the signature channel. The branch version before this merge:
    // git show 14b867d52:rholang/src/rust/interpreter/reduce.rs
    // async fn eval_cost_stack(
    //     &self,
    //     stack: &CostStack,
    //     env: &Env<Par>,
    //     rand: Blake2b512Random,
    //     authority: &CostAuthority,
    // ) -> Result<(), InterpreterError> {
    //     let native_error = |error: AuthorityError| InterpreterError::ReduceError(error.to_string());
    //     let stack = CostStack {
    //         cells: stack
    //             .cells
    //             .iter()
    //             .cloned()
    //             .map(|signature| self.substitute.substitute_cost_signature(signature, 0, env))
    //             .collect::<Result<Vec<_>, _>>()?,
    //     };
    //     let head = stack.cells.first().ok_or_else(|| {
    //         InterpreterError::ReduceError("cost-accounting: empty token stack".to_string())
    //     })?;
    //     for cell in &stack.cells {
    //         let cell_signature = cost_signature_to_sig(cell).map_err(native_error)?;
    //         if cell_signature == super::accounting::Sig::Unit {
    //             return Err(InterpreterError::ReduceError(
    //                 "cost-accounting: unit cannot be stored as a token-stack cell".to_string(),
    //             ));
    //         }
    //     }
    //     let signature = cost_signature_to_sig(head).map_err(native_error)?;
    //     let authority =
    //         if authority.regions.is_empty() && self.metering.budget().has_comm_accounting_scope() {
    //             // Changed by G3 (DR-135): the opened region carries the region
    //             // price (R4).
    //             // let payer = self.metering.budget().signature();
    //             // let signature = sig_to_cost_signature(&payer).map_err(native_error)?;
    //             // let region = cost_region(&signature, &rand.to_bytes(), 0).map_err(native_error)?;
    //             let region = self.opened_region(&rand.to_bytes(), 0)?;
    //             extend_authority(authority, region).map_err(native_error)?
    //         } else {
    //             authority.clone()
    //         };
    //     let channel = super::accounting::SignatureChannel::from_sig(&signature).par;
    //     let datum = ListParWithRandom {
    //         pars: Vec::new(),
    //         random_state: rand.to_bytes(),
    //         cost_authority: None,
    //         cost_stack: Some(stack),
    //     };
    //     let datum_cells = &datum.cost_stack.as_ref().expect("cost stack").cells;
    //     let cells = datum_cells.clone();
    //     let source = Produce::create(&channel, &datum, false);
    //     let produce_hash: [u8; 32] = source
    //         .hash
    //         .bytes()
    //         .try_into()
    //         .expect("RSpace produce hash length");
    //     let reservation = self.metering.budget().prepare_authority_stack_transfer(
    //         produce_hash,
    //         cells,
    //         &authority,
    //     )?;
    //     self.produce(channel, datum, false, authority, None).await?;
    //     // Changed by G3 (DR-135, S4, SA5): an owner that cannot pay for the
    //     // introduction refuses it, and the produce stores nothing. The stack
    //     // transfer is then aborted, so no birth lacks its stack.
    //     // reservation.commit();
    //     let identity = super::accounting::byte_accounting::produce_introduction_identity(&source);
    //     match self.metering.budget().introduction_refused(&identity) {
    //         true => drop(reservation),
    //         false => reservation.commit(),
    //     }
    //     Ok(())
    // }

    // Changed by the ca-canary merge of 2026-11-25 (F:307, Decisions 24 and
    // 112): a signer of the running context is an atom of its signature, and
    // the wallet owner that the atom names. A seal component that equals an
    // atom is that signer, so a context whose atoms name no wallet still has
    // its signers.
    fn context_signers(&self) -> Result<(Vec<CostSignature>, Vec<WalletOwner>), InterpreterError> {
        let mut atoms = Vec::new();
        let mut pending = vec![self.context_signature()?];
        while let Some(signature) = pending.pop() {
            match signature.value {
                Some(cost_signature::Value::Compound(compound)) => {
                    pending.extend(compound.elements)
                }
                _ => atoms.push(signature),
            }
        }
        let owners = atoms
            .iter()
            .filter_map(|atom| signature_owner(atom).ok())
            .collect();
        Ok((atoms, owners))
    }

    fn stack_writer(
        &self,
        authority: &CostAuthority,
        refused: &(dyn Fn(String) -> InterpreterError + Sync),
    ) -> Result<WalletOwner, InterpreterError> {
        let signature = match authority.regions.as_slice() {
            // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:308; RT3 Q4, change 4 (ii)): a
            // body without a seal record (residue mode with no owner) has no payer for a stack
            // outside every seal, and the refusal fails the deployment (DR-139 item 8). It was:
            // [] => self.context_signature()?,
            [] => match (self.residue_seal, self.owner.as_ref()) {
                (true, None) => {
                    return Err(refused(
                        "a stack outside every seal has no payer".to_string(),
                    ))
                }
                _ => self.context_signature()?,
            },
            [region] => region
                .signature
                .clone()
                .ok_or_else(|| refused("its region has no signature".to_string()))?,
            _ => {
                return Err(refused(
                    "a stack under more than one region has no single payer".to_string(),
                ))
            }
        };
        signature_owner(&signature).map_err(|e| refused(e.to_string()))
    }

    // Added by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q4): the payer of the stored
    // bytes of a stack payment or a mint. It is built as `eval_send` builds the authority of a
    // send: in a fired owner body, an authority without a region takes the region that the context
    // opens (`opened_region`), with the random state of the stack's term and the discriminator 0.
    // So the stored bytes go under the owner's region. A system body has no owner, so it keeps the
    // fallback to the firer (`register_introduction`). An authority with a region stays as it is.
    fn store_meter_authority(
        &self,
        authority: &CostAuthority,
        rand: &Blake2b512Random,
    ) -> Result<CostAuthority, InterpreterError> {
        match (authority.regions.as_slice(), self.owner.as_ref()) {
            ([], Some(_)) if self.metering.budget().has_comm_accounting_scope() => {
                extend_authority(authority, self.opened_region(&rand.to_bytes(), 0)?)
                    .map_err(|error| InterpreterError::ReduceError(error.to_string()))
            }
            _ => Ok(authority.clone()),
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (F:307): the check returns
    // the substituted signature. Only a stack payment needs its wallet owner,
    // and `pay_stacks_from` resolves it.
    async fn check_region_signature(
        &self,
        signature: CostSignature,
        body: Option<&Par>,
        env: &Env<Par>,
    ) -> Result<CostSignature, InterpreterError> {
        let refused = |reason: String| {
            InterpreterError::ReduceError(format!(
                "a signed term may name only the signatures of the deployment's signers: {reason}"
            ))
        };
        let signature = self
            .substitute
            .substitute_cost_signature(signature, 0, env)?;
        let (hashes, others) = split_hash_seals(&signature);
        if !hashes.is_empty() {
            let Some(body) = body else {
                return Err(InterpreterError::ReduceError(
                    "a signed term may name `# P` only when its body is P".to_string(),
                ));
            };
            let body = self.substitute.substitute(body.clone(), 0, env)?;
            for process in &hashes {
                hash_seal_admissible(process, &body).map_err(InterpreterError::ReduceError)?;
            }
        }
        if !others.is_empty() {
            // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:172, F:308; RT3 Q4, change 4
            // (i)): a body without a seal record (residue mode with no owner) has no signers, so
            // `held_or_signed` refuses each component that names a wallet and passes each
            // unforgeable name, and the refusal fails the deployment (DR-139 item 8). It was:
            // let (atoms, owners) = self.context_signers()?;
            let (atoms, owners) = match (self.residue_seal, self.owner.as_ref()) {
                (true, None) => (Vec::new(), Vec::new()),
                _ => self.context_signers()?,
            };
            for component in &others {
                if atoms.contains(component) {
                    continue;
                }
                let owner = signature_owner(component).map_err(|e| refused(e.to_string()))?;
                if !held_or_signed(&owner, &owners) {
                    return Err(refused(format!("{owner:?}")));
                }
            }
        }
        Ok(signature)
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): in the
    // close, the payment runs in its close call context, with the term's random state (C3,
    // R3-7). It was:
    // async fn eval_cost_stack(
    //     &self,
    //     stack: &CostStack,
    //     env: &Env<Par>,
    //     authority: &CostAuthority,
    // ) -> Result<(), InterpreterError> {
    //     self.pay_stacks_from(
    //         TokenKind::rev(),
    //         None,
    //         std::slice::from_ref(stack),
    //         env,
    //         authority,
    //     )
    //     .await
    // }
    async fn eval_cost_stack(
        &self,
        stack: &CostStack,
        env: &Env<Par>,
        rand: Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        let close_holds = self.metering.budget().close_holds();
        let call = CloseCall::for_close(close_holds.as_deref(), || rand.to_bytes());
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; F8):
        // the payment takes the term's random state, the source of the datums that it writes. It
        // was:
        // in_close_call(
        //     call,
        //     self.pay_stacks_from(
        //         TokenKind::rev(),
        //         None,
        //         std::slice::from_ref(stack),
        //         env,
        //         authority,
        //     ),
        // )
        // .await
        in_close_call(
            call,
            self.pay_stacks_from(
                TokenKind::rev(),
                None,
                std::slice::from_ref(stack),
                env,
                &rand,
                authority,
            ),
        )
        .await
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; F8): the
    // payment takes `rand`, the random state of its term. It was:
    // async fn pay_stacks_from(
    //     &self,
    //     kind: TokenKind,
    //     writer: Option<CostSignature>,
    //     stacks: &[CostStack],
    //     env: &Env<Par>,
    //     authority: &CostAuthority,
    // ) -> Result<(), InterpreterError> {
    async fn pay_stacks_from(
        &self,
        kind: TokenKind,
        writer: Option<CostSignature>,
        stacks: &[CostStack],
        env: &Env<Par>,
        rand: &Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        let what = if kind.is_rev() {
            "a token stack"
        } else {
            "a token stack of a kind"
        };
        let refused = |reason: String| {
            InterpreterError::ReduceError(format!("{what} cannot be paid: {reason}"))
        };
        let writer = match writer {
            Some(writer) => signature_owner(&writer).map_err(|e| refused(e.to_string()))?,
            None => self.stack_writer(authority, &refused)?,
        };
        let payees = self.stack_payees(stacks, env, &refused)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 24; step 6, part 2
        // item 7; F8): the wallets are the cells of the space, so native replay runs the payment on
        // the session's cell view (recfmt-design 9.7). It was:
        // let store = self
        //     .space
        //     .hot_store()
        //     .ok_or_else(|| refused("the native token layer is unavailable".to_string()))?;
        // let wallets = RevStacks::over_hot_store(store).of_kind(&kind);
        let cells = self
            .space
            .cells()
            .ok_or_else(|| refused("the native token layer is unavailable".to_string()))?;
        let wallets = RevStacks::new(Arc::clone(&cells)).of_kind(&kind);
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): the
        // amounts are token amounts, and an overflow refuses. It was:
        // let held = if kind.is_rev() {
        //     reservation(wallets.cells(), &writer)
        //         .map_err(|e| refused(e.to_string()))?
        //         .held
        // } else {
        //     0
        // };
        // let total: RevAmount = payees.iter().map(|(_, units)| units).sum();
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 17; step 5; round 3
        // arbitration, F2): a REV stack payment keeps `kept(W)`, the larger of the held
        // reservation and the close hold, with the journal open or closed, so that a stack
        // payment that the close fires cannot move REV that the close draws (S7b). It was:
        // let held = if kind.is_rev() {
        //     reservation(wallets.cells(), &writer)
        //         .map_err(|e| refused(e.to_string()))?
        //         .held
        // } else {
        //     RevAmount::ZERO
        // };
        let held = if kind.is_rev() {
            let close_holds = self.metering.budget().close_holds();
            kept(&wallets, &writer, close_holds.as_deref()).map_err(|e| refused(e.to_string()))?
        } else {
            RevAmount::ZERO
        };
        let total = payees
            .iter()
            .try_fold(RevAmount::ZERO, |sum, (_, units)| sum.checked_add(*units))
            .ok_or_else(|| refused(RevStackError::Overflow.to_string()))?;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; F8,
        // C2-7): the payment pays the stored bytes of the datums that it writes before it writes,
        // on both journal paths. The payer is `authority` (N2), the source of the i-th written
        // datum is `rand ‖ i` (N4), and the written datums are those of the payment's
        // journal-closed effect (N1).
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q4): the payer is
        // `store_meter_authority`, so in a fired owner body a payment outside every seal pays its
        // stored bytes under the owner's region. It was:
        // let meter = SpaceStoreMeter::new(
        //     self.space.clone(),
        //     self.metering.budget(),
        //     authority.clone(),
        //     rand.to_bytes(),
        // );
        let meter = SpaceStoreMeter::new(
            self.space.clone(),
            self.metering.budget(),
            self.store_meter_authority(authority, rand)?,
            rand.to_bytes(),
        );
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): in
        // the close, the balance read, each spend and each deposit take their turns, and each
        // payee's transfer is a spend and a deposit (C3).
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2
        // item 7; C2-7, Rule A): the payment in the close pays its stored bytes
        // (`pay_stacks_in_close_metered`). It was:
        // if close_call_active() {
        //     return pay_stacks_in_close(&wallets, &writer, held, total, payees, &refused).await;
        // }
        if close_call_active() {
            return pay_stacks_in_close_metered(
                &wallets, &cells, &writer, held, total, payees, &refused, &meter,
            )
            .await;
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; F8):
        // outside the close, a payment that its dry run refuses pays nothing and is refused below,
        // and an owner who cannot pay the stored bytes refuses the payment (R8).
        let dry_run = |overlay: Arc<dyn CellStore>| {
            Some(stack_payment_reply(
                &RevStacks::new(overlay).of_kind(&kind),
                &writer,
                held,
                total,
                &payees,
            ))
        };
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (a); revision 1, Point 3): every store charge of the payment is recorded, and then the
        // payment fails with `FiringExhausted`, before it moves anything, when the firing scope
        // rejected one of them. It was:
        // match charge_move(&cells, &meter, dry_run).await? {
        let (charged, rejected) =
            super::accounting::scope_verdict(charge_move(&cells, &meter, dry_run)).await;
        match charged? {
            // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
            // (a)).
            _ if rejected => return Err(InterpreterError::FiringExhausted),
            StoreCharge::Paid => {}
            StoreCharge::Refused => return Err(refused(STORED_BYTES_REFUSED.to_string())),
        }
        let balance = wallets
            .balance(&writer)
            .map_err(|e| refused(e.to_string()))?;
        if journal_open(wallets.cells()) {
            return journaled_transfers(wallets.cells(), balance, held, &kind, &writer, &payees)
                .map_err(|e| refused(e.to_string()));
        }
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3).
        // It was:
        // if balance < total.saturating_add(held) {
        let needed = total
            .checked_add(held)
            .ok_or_else(|| refused(RevStackError::Overflow.to_string()))?;
        if balance < needed {
            return Err(refused(format!(
                "the writer's wallet holds {balance}, of which {held} is committed, and the stack needs {total}"
            )));
        }
        for (payee, units) in payees {
            wallets
                .transfer_keeping(&writer, &payee, units, held)
                .map_err(|e| refused(e.to_string()))?;
        }
        Ok(())
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; C2-7):
    // the mint takes `rand`, the random state of its term, and `authority`, the payer of its
    // stored bytes (N2). It was:
    // async fn mint_stacks(
    //     &self,
    //     kind: TokenKind,
    //     stacks: &[CostStack],
    //     env: &Env<Par>,
    // ) -> Result<(), InterpreterError> {
    async fn mint_stacks(
        &self,
        kind: TokenKind,
        stacks: &[CostStack],
        env: &Env<Par>,
        rand: &Blake2b512Random,
        authority: &CostAuthority,
    ) -> Result<(), InterpreterError> {
        let refused = |reason: String| {
            InterpreterError::ReduceError(format!(
                "a token stack of a kind cannot be minted: {reason}"
            ))
        };
        if kind.is_rev() {
            return Err(refused(RevStackError::RevMint.to_string()));
        }
        let payees = self.stack_payees(stacks, env, &refused)?;
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 24; step 6, part 2
        // item 7; F8): the wallets are the cells of the space, as for a payment. It was:
        // let store = self
        //     .space
        //     .hot_store()
        //     .ok_or_else(|| refused("the native token layer is unavailable".to_string()))?;
        // let wallets = RevStacks::over_hot_store(store).of_kind(&kind);
        let cells = self
            .space
            .cells()
            .ok_or_else(|| refused("the native token layer is unavailable".to_string()))?;
        let wallets = RevStacks::new(Arc::clone(&cells)).of_kind(&kind);
        let minted = payees
            .into_iter()
            .map(|(payee, units)| JournalEntry::mint(kind.clone(), payee, units))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| refused(e.to_string()))?;
        let journaled = journal_open(wallets.cells());
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; C2-7):
        // the mint pays the stored bytes of its deposits before it writes, on both journal paths,
        // as a payment does (F:288).
        // Changed by the ca-canary merge of 2026-12-01 (DR-146; F:305; ARB3 Q4): the payer is
        // `store_meter_authority`, so in a fired owner body a mint outside every seal pays the
        // stored bytes of its deposits under the owner's region. It was:
        // let meter = SpaceStoreMeter::new(
        //     self.space.clone(),
        //     self.metering.budget(),
        //     authority.clone(),
        //     rand.to_bytes(),
        // );
        let meter = SpaceStoreMeter::new(
            self.space.clone(),
            self.metering.budget(),
            self.store_meter_authority(authority, rand)?,
            rand.to_bytes(),
        );
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 5, close order): in
        // the close, each mint deposit takes its turn (R3-7 (c)).
        // Changed by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 19; step 6, part 2
        // item 7; C2-7, Rule A): the mint in the close pays its stored bytes
        // (`mint_in_close_metered`). It was:
        // if close_call_active() {
        //     return mint_in_close(&wallets, minted, journaled, &refused).await;
        // }
        if close_call_active() {
            return mint_in_close_metered(&wallets, &cells, minted, journaled, &refused, &meter)
                .await;
        }
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 18; step 6, part 2 item 7; C2-7):
        // outside the close, an owner who cannot pay the stored bytes refuses the mint (R8).
        let dry_run = |overlay: Arc<dyn CellStore>| {
            Some(mint_reply(&RevStacks::new(overlay).of_kind(&kind), &minted))
        };
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
        // (a); revision 1, Point 3): every store charge of the mint is recorded, and then the mint
        // fails with `FiringExhausted`, before it deposits anything, when the firing scope rejected
        // one of them. It was:
        // match charge_move(&cells, &meter, dry_run).await? {
        let (charged, rejected) =
            super::accounting::scope_verdict(charge_move(&cells, &meter, dry_run)).await;
        match charged? {
            // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1
            // (a)).
            _ if rejected => return Err(InterpreterError::FiringExhausted),
            StoreCharge::Paid => {}
            StoreCharge::Refused => return Err(refused(STORED_BYTES_REFUSED.to_string())),
        }
        for entry in minted {
            if journaled {
                record(wallets.cells(), &entry)
            } else {
                wallets.deposit(&entry.to, entry.amount)
            }
            .map_err(|e| refused(e.to_string()))?;
        }
        Ok(())
    }

    fn stack_payees(
        &self,
        stacks: &[CostStack],
        env: &Env<Par>,
        refused: &dyn Fn(String) -> InterpreterError,
    ) -> Result<Vec<(WalletOwner, RevAmount)>, InterpreterError> {
        let mut payees: Vec<(WalletOwner, RevAmount)> = Vec::new();
        for cell in stacks.iter().flat_map(|stack| &stack.cells) {
            let signature = self
                .substitute
                .substitute_cost_signature(cell.clone(), 0, env)?;
            let owner = signature_owner(&signature).map_err(|e| refused(e.to_string()))?;
            // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 3, step 3): a
            // cell adds one unit, checked. It was:
            // match payees.iter_mut().find(|(payee, _)| *payee == owner) {
            //     Some((_, units)) => *units += 1,
            //     None => payees.push((owner, 1)),
            // }
            match payees.iter_mut().find(|(payee, _)| *payee == owner) {
                Some((_, units)) => {
                    *units = units
                        .checked_add(RevAmount::ONE)
                        .ok_or_else(|| refused(RevStackError::Overflow.to_string()))?
                }
                None => payees.push((owner, RevAmount::ONE)),
            }
        }
        Ok(payees)
    }

    // Public here for testing purposes
    pub fn eval_expr_to_par(&self, expr: &Expr, env: &Env<Par>) -> Result<Par, InterpreterError> {
        match unwrap_option_ref(&expr.expr_instance)? {
            ExprInstance::EVarBody(evar) => {
                let p = self.eval_var(unwrap_option_ref(&evar.v)?, env)?;
                self.eval_expr(&p, env)
            }
            ExprInstance::EMethodBody(emethod) => {
                self.metering.reserve_primitive(method_call_cost())?;
                let evaled_target = self.eval_expr(unwrap_option_ref(&emethod.target)?, env)?;
                let evaled_args: Vec<Par> = emethod
                    .arguments
                    .iter()
                    .map(|arg| self.eval_expr(arg, env))
                    .collect::<Result<Vec<_>, InterpreterError>>()?;

                let result_par = match self.method(&emethod.method_name) {
                    Some(_method) => _method.apply(evaled_target, evaled_args, env)?,
                    None => {
                        // Changed by DR-125 (bug 11008): a method that the
                        // table lacks is the user failure MethodNotDefined.
                        // The reducer does not inspect the receiver to name
                        // its type, so the error adds no unmetered host work.
                        // return Err(InterpreterError::ReduceError(format!(
                        //     "Unimplemented method: {}",
                        //     emethod.method_name
                        // )));
                        return Err(InterpreterError::MethodNotDefined {
                            method: emethod.method_name.clone(),
                            other_type: "any type".to_string(),
                        });
                    }
                };

                Ok(result_par)
            }
            _ => Ok(Par::default().with_exprs(vec![self.eval_expr_to_expr(expr, env)?])),
        }
    }

    fn eval_expr_to_expr(&self, expr: &Expr, env: &Env<Par>) -> Result<Expr, InterpreterError> {
        let _level = EvaluationDepth::enter()?;
        stacker::maybe_grow(STACK_RED_ZONE, STACK_GROW_SIZE, || {
            self.eval_expr_to_expr_inner(expr, env)
        })
    }

    fn eval_expr_to_expr_inner(
        &self,
        expr: &Expr,
        env: &Env<Par>,
    ) -> Result<Expr, InterpreterError> {
        let relop = |p1: &Par,
                     p2: &Par,
                     relopb: fn(bool, bool) -> bool,
                     relopi: fn(i64, i64) -> bool,
                     relops: fn(String, String) -> bool| {
            let v1 = self.eval_single_expr(p1, env)?;
            let v2 = self.eval_single_expr(p2, env)?;

            match (
                v1.expr_instance.clone().unwrap(),
                v2.expr_instance.clone().unwrap(),
            ) {
                (ExprInstance::GBool(b1), ExprInstance::GBool(b2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopb(b1, b2))),
                    })
                }

                (ExprInstance::GInt(i1), ExprInstance::GInt(i2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(i1, i2))),
                    })
                }

                (ExprInstance::GUint64(u1), ExprInstance::GUint64(u2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GInt32(u1), ExprInstance::GInt32(u2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GUint32(u1), ExprInstance::GUint32(u2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GUint16(u1), ExprInstance::GUint16(u2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GUint8(u1), ExprInstance::GUint8(u2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GString(s1), ExprInstance::GString(s2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relops(s1, s2))),
                    })
                }

                (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    let f1 = f64::from_bits(d1);
                    let f2 = f64::from_bits(d2);
                    if f1.is_nan() || f2.is_nan() {
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::GBool(false)),
                        })
                    } else {
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::GBool(relopi(
                                f1.partial_cmp(&f2).map_or(0, |o| o as i64),
                                0,
                            ))),
                        })
                    }
                }

                (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                    self.metering.reserve_primitive(comparison_cost())?;
                    let f1 = f32::from_bits(d1);
                    let f2 = f32::from_bits(d2);
                    if f1.is_nan() || f2.is_nan() {
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::GBool(false)),
                        })
                    } else {
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::GBool(relopi(
                                f1.partial_cmp(&f2).map_or(0, |o| o as i64),
                                0,
                            ))),
                        })
                    }
                }

                (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                    self.metering
                        .reserve_primitive(bigint_comparison_cost(b1.len(), b2.len()))?;
                    let cmp = compare_twos_complement_bytes(&b1, &b2);
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(cmp as i64, 0))),
                    })
                }

                (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                    self.metering.reserve_primitive(bigrat_comparison_cost(
                        r1.numerator.len(),
                        r1.denominator.len(),
                        r2.numerator.len(),
                        r2.denominator.len(),
                    ))?;
                    let cmp = compare_big_rationals(&r1, &r2);
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(cmp as i64, 0))),
                    })
                }

                (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
                    self.metering.reserve_primitive(bigint_comparison_cost(
                        fp1.unscaled.len(),
                        fp2.unscaled.len(),
                    ))?;
                    let cmp = compare_fixed_points(&fp1, &fp2)?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(cmp as i64, 0))),
                    })
                }

                // Changed by DR-128 (bug 11414): a user failure with the same text.
                // _ => Err(InterpreterError::ReduceError(format!(
                _ => Err(InterpreterError::ValueTypeError(format!(
                    "Unexpected compare: {:?} vs. {:?}",
                    v1, v2
                ))),
            }
        };

        match &expr.expr_instance {
            Some(expr_instance) => match expr_instance {
                ExprInstance::GBool(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GBool(*x)),
                }),

                ExprInstance::GInt(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GInt(*x)),
                }),

                ExprInstance::GUint64(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GUint64(*x)),
                }),

                ExprInstance::GInt32(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GInt32(*x)),
                }),

                ExprInstance::GUint32(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GUint32(*x)),
                }),

                ExprInstance::GUint16(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GUint16(*x)),
                }),

                ExprInstance::GUint8(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GUint8(*x)),
                }),

                ExprInstance::GString(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GString(x.clone())),
                }),

                ExprInstance::GUri(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GUri(x.clone())),
                }),

                ExprInstance::GByteArray(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GByteArray(x.clone())),
                }),

                ExprInstance::GDouble(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GDouble(*x)),
                }),

                ExprInstance::GFloat32(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GFloat32(*x)),
                }),

                ExprInstance::GBigInt(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GBigInt(x.clone())),
                }),

                ExprInstance::GBigRat(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GBigRat(x.clone())),
                }),

                ExprInstance::GFixedPoint(x) => Ok(Expr {
                    expr_instance: Some(ExprInstance::GFixedPoint(x.clone())),
                }),

                ExprInstance::ENotBody(enot) => {
                    let b = self.eval_to_bool(enot.p.as_ref().unwrap(), env)?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(!b)),
                    })
                }

                ExprInstance::ENegBody(eneg) => {
                    let v = self.eval_single_expr(eneg.p.as_ref().unwrap(), env)?;
                    match v.expr_instance.unwrap() {
                        ExprInstance::GInt(i) => {
                            let result = i.checked_neg().ok_or_else(|| {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // InterpreterError::ReduceError(
                                InterpreterError::ArithmeticOverflow(
                                    "Arithmetic overflow in negation".to_string(),
                                )
                            })?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(result)),
                            })
                        }
                        ExprInstance::GInt32(i) => {
                            let result = i.checked_neg().ok_or_else(|| {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // InterpreterError::ReduceError(
                                InterpreterError::ArithmeticOverflow(
                                    "Arithmetic overflow in negation".to_string(),
                                )
                            })?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt32(result)),
                            })
                        }
                        ExprInstance::GDouble(bits) => {
                            let f = f64::from_bits(bits);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble((-f).to_bits())),
                            })
                        }
                        ExprInstance::GFloat32(bits) => {
                            let f = f32::from_bits(bits);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32((-f).to_bits())),
                            })
                        }
                        ExprInstance::GBigInt(bytes) => {
                            self.metering
                                .reserve_primitive(bigint_negation_cost(bytes.len()))?;
                            make_bigint_expr(negate_twos_complement(&bytes), "negation")
                        }
                        ExprInstance::GBigRat(rat) => {
                            self.metering
                                .reserve_primitive(bigrat_negation_cost(rat.numerator.len()))?;
                            make_bigrat_expr(
                                models::rhoapi::GBigRational {
                                    numerator: negate_twos_complement(&rat.numerator),
                                    denominator: rat.denominator,
                                },
                                "negation",
                            )
                        }
                        ExprInstance::GFixedPoint(fp) => {
                            self.metering
                                .reserve_primitive(bigint_negation_cost(fp.unscaled.len()))?;
                            make_fixedpoint_expr(
                                models::rhoapi::GFixedPoint {
                                    unscaled: negate_twos_complement(&fp.unscaled),
                                    scale: fp.scale,
                                },
                                "negation",
                            )
                        }
                        other => Err(InterpreterError::OperatorNotDefined {
                            op: "neg".to_string(),
                            other_type: get_type(other),
                        }),
                    }
                }

                ExprInstance::EMultBody(EMult { p1, p2 }) => {
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    if let (Some(lhs), Some(rhs)) = (&v1.expr_instance, &v2.expr_instance) {
                        if is_sized_int_pair(lhs, rhs) {
                            self.metering.reserve_primitive(multiplication_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Mul, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.metering.reserve_primitive(multiplication_cost())?;
                            let result = lhs.checked_mul(rhs).ok_or_else(|| {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // InterpreterError::ReduceError(format!(
                                InterpreterError::ArithmeticOverflow(format!(
                                    "Arithmetic overflow in multiplication: {} * {}",
                                    lhs, rhs
                                ))
                            })?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(result)),
                            })
                        }
                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.metering.reserve_primitive(multiplication_cost())?;
                            let result = f64::from_bits(d1) * f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }
                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.metering.reserve_primitive(multiplication_cost())?;
                            let result = f32::from_bits(d1) * f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }
                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.metering.reserve_primitive(bigint_multiplication_cost(
                                b1.len(),
                                b2.len(),
                            ))?;
                            make_bigint_expr(multiply_twos_complement(&b1, &b2), "multiplication")
                        }
                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.metering.reserve_primitive(bigrat_multiplication_cost(
                                r1.numerator.len(),
                                r1.denominator.len(),
                                r2.numerator.len(),
                                r2.denominator.len(),
                            ))?;
                            make_bigrat_expr(multiply_big_rationals(&r1, &r2), "multiplication")
                        }
                        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
                            if fp1.scale != fp2.scale {
                                return Err(InterpreterError::OperatorExpectedError {
                                    op: "*".to_string(),
                                    expected: format!("FixedPoint(p{})", fp1.scale),
                                    other_type: format!("FixedPoint(p{})", fp2.scale),
                                });
                            }
                            self.metering.reserve_primitive(bigint_multiplication_cost(
                                fp1.unscaled.len(),
                                fp2.unscaled.len(),
                            ))?;
                            make_fixedpoint_expr(
                                multiply_fixed_points(&fp1, &fp2),
                                "multiplication",
                            )
                        }
                        (lhs, rhs) => {
                            let lhs_type = get_type(lhs);
                            let rhs_type = get_type(rhs);
                            if lhs_type == rhs_type {
                                Err(InterpreterError::OperatorNotDefined {
                                    op: "*".to_string(),
                                    other_type: lhs_type,
                                })
                            } else {
                                Err(InterpreterError::OperatorExpectedError {
                                    op: "*".to_string(),
                                    expected: lhs_type,
                                    other_type: rhs_type,
                                })
                            }
                        }
                    }
                }

                ExprInstance::EDivBody(EDiv { p1, p2 }) => {
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    if let (Some(lhs), Some(rhs)) = (&v1.expr_instance, &v2.expr_instance) {
                        if is_sized_int_pair(lhs, rhs) {
                            self.metering.reserve_primitive(division_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Div, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.metering.reserve_primitive(division_cost())?;
                            if rhs == 0 {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Division by zero".to_string(),
                                ));
                            }
                            if lhs == i64::MIN && rhs == -1 {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::ArithmeticOverflow(
                                    "Arithmetic overflow in division".to_string(),
                                ));
                            }
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs / rhs)),
                            })
                        }
                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.metering.reserve_primitive(division_cost())?;
                            let result = f64::from_bits(d1) / f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }
                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.metering.reserve_primitive(division_cost())?;
                            let result = f32::from_bits(d1) / f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }
                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.metering
                                .reserve_primitive(bigint_division_cost(b1.len(), b2.len()))?;
                            if is_zero_twos_complement(&b2) {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Division by zero".to_string(),
                                ));
                            }
                            make_bigint_expr(divide_twos_complement(&b1, &b2), "division")
                        }
                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.metering.reserve_primitive(bigrat_division_cost(
                                r1.numerator.len(),
                                r1.denominator.len(),
                                r2.numerator.len(),
                                r2.denominator.len(),
                            ))?;
                            if is_zero_twos_complement(&r2.numerator) {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Division by zero".to_string(),
                                ));
                            }
                            make_bigrat_expr(divide_big_rationals(&r1, &r2), "division")
                        }
                        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
                            if fp1.scale != fp2.scale {
                                return Err(InterpreterError::OperatorExpectedError {
                                    op: "/".to_string(),
                                    expected: format!("FixedPoint(p{})", fp1.scale),
                                    other_type: format!("FixedPoint(p{})", fp2.scale),
                                });
                            }
                            self.metering.reserve_primitive(bigint_division_cost(
                                fp1.unscaled.len(),
                                fp2.unscaled.len(),
                            ))?;
                            if is_zero_twos_complement(&fp2.unscaled) {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Division by zero".to_string(),
                                ));
                            }
                            make_fixedpoint_expr(divide_fixed_points(&fp1, &fp2), "division")
                        }
                        (lhs, rhs) => {
                            let lhs_type = get_type(lhs);
                            let rhs_type = get_type(rhs);
                            if lhs_type == rhs_type {
                                Err(InterpreterError::OperatorNotDefined {
                                    op: "/".to_string(),
                                    other_type: lhs_type,
                                })
                            } else {
                                Err(InterpreterError::OperatorExpectedError {
                                    op: "/".to_string(),
                                    expected: lhs_type,
                                    other_type: rhs_type,
                                })
                            }
                        }
                    }
                }

                ExprInstance::EModBody(EMod { p1, p2 }) => {
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    if let (Some(lhs), Some(rhs)) = (&v1.expr_instance, &v2.expr_instance) {
                        if is_sized_int_pair(lhs, rhs) {
                            self.metering.reserve_primitive(modulo_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Mod, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.metering.reserve_primitive(modulo_cost())?;
                            if rhs == 0 {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Modulo by zero".to_string(),
                                ));
                            }
                            if lhs == i64::MIN && rhs == -1 {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::ArithmeticOverflow(
                                    "Arithmetic overflow in modulo".to_string(),
                                ));
                            }
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs % rhs)),
                            })
                        }
                        // Changed by DR-128 (bug 11414): two floats reach the arm of equal
                        // types below, which raises the user failure `OperatorNotDefined`.
                        // (ExprInstance::GDouble(_), ExprInstance::GDouble(_))
                        // | (ExprInstance::GFloat32(_), ExprInstance::GFloat32(_)) => {
                        //     Err(InterpreterError::ReduceError(
                        //         "Modulus not defined on floating point".to_string(),
                        //     ))
                        // }
                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.metering
                                .reserve_primitive(bigint_modulo_cost(b1.len(), b2.len()))?;
                            if is_zero_twos_complement(&b2) {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Modulo by zero".to_string(),
                                ));
                            }
                            make_bigint_expr(modulo_twos_complement(&b1, &b2), "%")
                        }
                        (ExprInstance::GBigRat(_), ExprInstance::GBigRat(r2)) => {
                            if is_zero_twos_complement(&r2.numerator) {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Modulo by zero".to_string(),
                                ));
                            }
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GBigRat(
                                    models::rhoapi::GBigRational {
                                        numerator: vec![0],
                                        denominator: vec![1],
                                    },
                                )),
                            })
                        }
                        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
                            if fp1.scale != fp2.scale {
                                return Err(InterpreterError::OperatorExpectedError {
                                    op: "%".to_string(),
                                    expected: format!("FixedPoint(p{})", fp1.scale),
                                    other_type: format!("FixedPoint(p{})", fp2.scale),
                                });
                            }
                            self.metering.reserve_primitive(bigint_modulo_cost(
                                fp1.unscaled.len(),
                                fp2.unscaled.len(),
                            ))?;
                            if is_zero_twos_complement(&fp2.unscaled) {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // return Err(InterpreterError::ReduceError(
                                return Err(InterpreterError::DivisionByZero(
                                    "Modulo by zero".to_string(),
                                ));
                            }
                            let ua = bytes_to_bigint(&fp1.unscaled);
                            let ub = bytes_to_bigint(&fp2.unscaled);
                            let remainder = &ua % &ub;
                            make_fixedpoint_expr(
                                models::rhoapi::GFixedPoint {
                                    unscaled: bigint_to_bytes(&remainder),
                                    scale: fp1.scale,
                                },
                                "%",
                            )
                        }
                        (lhs, rhs) => {
                            let lhs_type = get_type(lhs);
                            let rhs_type = get_type(rhs);
                            if lhs_type == rhs_type {
                                Err(InterpreterError::OperatorNotDefined {
                                    op: "%".to_string(),
                                    other_type: lhs_type,
                                })
                            } else {
                                Err(InterpreterError::OperatorExpectedError {
                                    op: "%".to_string(),
                                    expected: lhs_type,
                                    other_type: rhs_type,
                                })
                            }
                        }
                    }
                }

                ExprInstance::EPlusBody(EPlus { p1, p2 }) => {
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    if let (Some(lhs), Some(rhs)) = (&v1.expr_instance, &v2.expr_instance) {
                        if is_sized_int_pair(lhs, rhs) {
                            self.metering.reserve_primitive(sum_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Add, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.metering.reserve_primitive(sum_cost())?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs.wrapping_add(rhs))),
                            })
                        }

                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.metering.reserve_primitive(sum_cost())?;
                            let result = f64::from_bits(d1) + f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }

                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.metering.reserve_primitive(sum_cost())?;
                            let result = f32::from_bits(d1) + f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }

                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.metering
                                .reserve_primitive(bigint_sum_cost(b1.len(), b2.len()))?;
                            make_bigint_expr(add_twos_complement(&b1, &b2), "+")
                        }

                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.metering.reserve_primitive(bigrat_sum_cost(
                                r1.numerator.len(),
                                r1.denominator.len(),
                                r2.numerator.len(),
                                r2.denominator.len(),
                            ))?;
                            make_bigrat_expr(add_big_rationals(&r1, &r2), "+")
                        }

                        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
                            if fp1.scale != fp2.scale {
                                return Err(InterpreterError::OperatorExpectedError {
                                    op: "+".to_string(),
                                    expected: format!("FixedPoint(p{})", fp1.scale),
                                    other_type: format!("FixedPoint(p{})", fp2.scale),
                                });
                            }
                            self.metering.reserve_primitive(bigint_sum_cost(
                                fp1.unscaled.len(),
                                fp2.unscaled.len(),
                            ))?;
                            make_fixedpoint_expr(
                                models::rhoapi::GFixedPoint {
                                    unscaled: add_twos_complement(&fp1.unscaled, &fp2.unscaled),
                                    scale: fp1.scale,
                                },
                                "+",
                            )
                        }

                        (ExprInstance::ESetBody(lhs), rhs) => {
                            self.metering.reserve_primitive(op_call_cost())?;
                            let result_par = self.add_method().apply(
                                Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::ESetBody(lhs)),
                                }]),
                                vec![Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(rhs),
                                }])],
                                env,
                            )?;

                            let result_expr = self.eval_single_expr(&result_par, env)?;
                            Ok(result_expr)
                        }

                        (ExprInstance::GInt(_), other)
                        | (ExprInstance::GUint64(_), other)
                        | (ExprInstance::GInt32(_), other)
                        | (ExprInstance::GUint32(_), other)
                        | (ExprInstance::GUint16(_), other)
                        | (ExprInstance::GUint8(_), other)
                        | (ExprInstance::GDouble(_), other)
                        | (ExprInstance::GFloat32(_), other)
                        | (ExprInstance::GBigInt(_), other)
                        | (ExprInstance::GBigRat(_), other)
                        | (ExprInstance::GFixedPoint(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "+".to_string(),
                                expected: "matching numeric types".to_string(),
                                other_type: get_type(other),
                            })
                        }

                        (other, _) => Err(InterpreterError::OperatorNotDefined {
                            op: "+".to_string(),
                            other_type: get_type(other),
                        }),
                    }
                }

                ExprInstance::EMinusBody(EMinus { p1, p2 }) => {
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    if let (Some(lhs), Some(rhs)) = (&v1.expr_instance, &v2.expr_instance) {
                        if is_sized_int_pair(lhs, rhs) {
                            self.metering.reserve_primitive(subtraction_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Sub, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.metering.reserve_primitive(subtraction_cost())?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs.wrapping_sub(rhs))),
                            })
                        }

                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.metering.reserve_primitive(subtraction_cost())?;
                            let result = f64::from_bits(d1) - f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }

                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.metering.reserve_primitive(subtraction_cost())?;
                            let result = f32::from_bits(d1) - f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }

                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.metering
                                .reserve_primitive(bigint_subtraction_cost(b1.len(), b2.len()))?;
                            make_bigint_expr(subtract_twos_complement(&b1, &b2), "-")
                        }

                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.metering.reserve_primitive(bigrat_subtraction_cost(
                                r1.numerator.len(),
                                r1.denominator.len(),
                                r2.numerator.len(),
                                r2.denominator.len(),
                            ))?;
                            make_bigrat_expr(subtract_big_rationals(&r1, &r2), "-")
                        }

                        (ExprInstance::GFixedPoint(fp1), ExprInstance::GFixedPoint(fp2)) => {
                            if fp1.scale != fp2.scale {
                                return Err(InterpreterError::OperatorExpectedError {
                                    op: "-".to_string(),
                                    expected: format!("FixedPoint(p{})", fp1.scale),
                                    other_type: format!("FixedPoint(p{})", fp2.scale),
                                });
                            }
                            self.metering.reserve_primitive(bigint_subtraction_cost(
                                fp1.unscaled.len(),
                                fp2.unscaled.len(),
                            ))?;
                            make_fixedpoint_expr(
                                models::rhoapi::GFixedPoint {
                                    unscaled: subtract_twos_complement(
                                        &fp1.unscaled,
                                        &fp2.unscaled,
                                    ),
                                    scale: fp1.scale,
                                },
                                "-",
                            )
                        }

                        (ExprInstance::EMapBody(lhs), rhs) => {
                            self.metering.reserve_primitive(op_call_cost())?;
                            let result_par = self.delete_method().apply(
                                Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::EMapBody(lhs)),
                                }]),
                                vec![Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(rhs),
                                }])],
                                env,
                            )?;

                            let result_expr = self.eval_single_expr(&result_par, env)?;
                            Ok(result_expr)
                        }

                        (ExprInstance::ESetBody(lhs), rhs) => {
                            self.metering.reserve_primitive(op_call_cost())?;
                            let result_par = self.delete_method().apply(
                                Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::ESetBody(lhs)),
                                }]),
                                vec![Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(rhs),
                                }])],
                                env,
                            )?;

                            let result_expr = self.eval_single_expr(&result_par, env)?;
                            Ok(result_expr)
                        }

                        (ExprInstance::GInt(_), other)
                        | (ExprInstance::GUint64(_), other)
                        | (ExprInstance::GInt32(_), other)
                        | (ExprInstance::GUint32(_), other)
                        | (ExprInstance::GUint16(_), other)
                        | (ExprInstance::GUint8(_), other)
                        | (ExprInstance::GDouble(_), other)
                        | (ExprInstance::GFloat32(_), other)
                        | (ExprInstance::GBigInt(_), other)
                        | (ExprInstance::GBigRat(_), other)
                        | (ExprInstance::GFixedPoint(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "-".to_string(),
                                expected: "matching numeric types".to_string(),
                                other_type: get_type(other),
                            })
                        }

                        (other, _) => Err(InterpreterError::OperatorNotDefined {
                            op: "-".to_string(),
                            other_type: get_type(other),
                        }),
                    }
                }

                ExprInstance::ELtBody(ELt { p1, p2 }) => relop(
                    p1.as_ref().unwrap(),
                    p2.as_ref().unwrap(),
                    |b1: bool, b2: bool| !b1 & b2,
                    |i1: i64, i2: i64| i1 < i2,
                    |s1: String, s2: String| s1 < s2,
                ),

                ExprInstance::ELteBody(ELte { p1, p2 }) => relop(
                    p1.as_ref().unwrap(),
                    p2.as_ref().unwrap(),
                    |b1: bool, b2: bool| b1 <= b2,
                    |i1: i64, i2: i64| i1 <= i2,
                    |s1: String, s2: String| s1 <= s2,
                ),

                ExprInstance::EGtBody(EGt { p1, p2 }) => relop(
                    p1.as_ref().unwrap(),
                    p2.as_ref().unwrap(),
                    |b1: bool, b2: bool| b1 & !b2,
                    |i1: i64, i2: i64| i1 > i2,
                    |s1: String, s2: String| s1 > s2,
                ),

                ExprInstance::EGteBody(EGte { p1, p2 }) => relop(
                    p1.as_ref().unwrap(),
                    p2.as_ref().unwrap(),
                    |b1: bool, b2: bool| b1 >= b2,
                    |i1: i64, i2: i64| i1 >= i2,
                    |s1: String, s2: String| s1 >= s2,
                ),

                ExprInstance::EEqBody(EEq { p1, p2 }) => {
                    let v1 = self.eval_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_expr(p2.as_ref().unwrap(), env)?;
                    // TODO: build an equality operator that takes in an environment. - OLD
                    let sv1 = self.substitute.substitute_and_charge(v1, 0, env)?;
                    let sv2 = self.substitute.substitute_and_charge(v2, 0, env)?;
                    self.metering
                        .reserve_primitive(equality_check_cost(&sv1, &sv2))?;

                    let result = if par_contains_nan_double(&sv1) || par_contains_nan_double(&sv2) {
                        false
                    } else {
                        sv1 == sv2
                    };
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(result)),
                    })
                }

                ExprInstance::ENeqBody(ENeq { p1, p2 }) => {
                    let v1 = self.eval_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_expr(p2.as_ref().unwrap(), env)?;
                    let sv1 = self.substitute.substitute_and_charge(v1, 0, env)?;
                    let sv2 = self.substitute.substitute_and_charge(v2, 0, env)?;
                    self.metering
                        .reserve_primitive(equality_check_cost(&sv1, &sv2))?;

                    let result = if par_contains_nan_double(&sv1) || par_contains_nan_double(&sv2) {
                        true
                    } else {
                        sv1 != sv2
                    };
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(result)),
                    })
                }

                ExprInstance::EAndBody(EAnd { p1, p2 }) => {
                    let b1 = self.eval_to_bool(p1.as_ref().unwrap(), env)?;
                    let b2 = self.eval_to_bool(p2.as_ref().unwrap(), env)?;
                    self.metering.reserve_primitive(boolean_and_cost())?;

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(b1 && b2)),
                    })
                }

                ExprInstance::EOrBody(EOr { p1, p2 }) => {
                    let b1 = self.eval_to_bool(p1.as_ref().unwrap(), env)?;
                    let b2 = self.eval_to_bool(p2.as_ref().unwrap(), env)?;
                    self.metering.reserve_primitive(boolean_or_cost())?;

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(b1 || b2)),
                    })
                }

                ExprInstance::EMatchesBody(EMatches { target, pattern }) => {
                    let evaled_target = self.eval_expr(target.as_ref().unwrap(), env)?;
                    let subst_target =
                        self.substitute
                            .substitute_and_charge(evaled_target, 0, env)?;
                    let subst_pattern =
                        self.substitute
                            .substitute_and_charge(pattern.clone().unwrap(), 1, env)?;

                    let matched = SpatialMatcherContext::with_budget(StepBudget::new(usize::MAX))
                        .into_match_result(subst_target, subst_pattern)
                        .is_some();

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(matched)),
                    })
                }

                ExprInstance::EPercentPercentBody(EPercentPercent { p1, p2 }) => {
                    fn eval_to_string_pair(
                        key_expr: Expr,
                        value_expr: Expr,
                    ) -> Result<(String, String), InterpreterError> {
                        match (
                            key_expr.expr_instance.unwrap(),
                            value_expr.expr_instance.unwrap(),
                        ) {
                            (
                                ExprInstance::GString(key_string),
                                ExprInstance::GString(value_string),
                            ) => Ok((key_string, value_string)),

                            (ExprInstance::GString(key_string), ExprInstance::GInt(value_int)) => {
                                Ok((key_string, value_int.to_string()))
                            }

                            (
                                ExprInstance::GString(key_string),
                                ExprInstance::GBool(value_bool),
                            ) => Ok((key_string, value_bool.to_string())),

                            (ExprInstance::GString(key_string), ExprInstance::GUri(uri)) => {
                                Ok((key_string, uri))
                            }

                            // TODO: Add cases for other ground terms as well? Maybe it would be better
                            // to implement cats.Show for all ground terms. - OLD
                            (ExprInstance::GString(_), value) => {
                                // Changed by DR-128 (bug 11414): a user failure with the same text.
                                // Err(InterpreterError::ReduceError(format!(
                                Err(InterpreterError::ValueTypeError(format!(
                                    "Error: interpolation doesn't support {:?}",
                                    get_type(value),
                                )))
                            }

                            // Changed by DR-128 (bug 11414): a user failure with the same text.
                            // _ => Err(InterpreterError::ReduceError(
                            _ => Err(InterpreterError::ValueTypeError(
                                "Error: interpolation Map should only contain String keys"
                                    .to_string(),
                            )),
                        }
                    }

                    fn interpolate(string: &str, key_value_pairs: &[(String, String)]) -> String {
                        let mut result = String::new();
                        let mut current = string.to_string();

                        while !current.is_empty() {
                            let mut found = false;

                            for (k, v) in key_value_pairs {
                                if current.starts_with(&format!("${{{}}}", k)) {
                                    result.push_str(v);
                                    current = current.split_at(k.len() + 3).1.to_string();
                                    found = true;

                                    break;
                                }
                            }

                            if !found {
                                result.push(current.chars().next().unwrap());
                                current.remove(0);
                            }
                        }

                        result
                    }

                    self.metering.reserve_primitive(op_call_cost())?;
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GString(lhs), ExprInstance::EMapBody(emap)) => {
                            if !lhs.is_empty() || !emap.kvs.is_empty() {
                                let key_value_pairs = emap
                                    .kvs
                                    .iter()
                                    .map(|kv| {
                                        let key_expr = self
                                            .eval_single_expr(unwrap_option_ref(&kv.key)?, env)?;
                                        let value_expr = self
                                            .eval_single_expr(unwrap_option_ref(&kv.value)?, env)?;
                                        let result = eval_to_string_pair(key_expr, value_expr)?;
                                        Ok(result)
                                    })
                                    .collect::<Result<Vec<_>, InterpreterError>>()?;

                                self.metering
                                    .reserve_incremental_primitive(interpolate_cost(
                                        lhs.len() as i64,
                                        emap.kvs.len() as i64,
                                    ))?;

                                Ok(Expr {
                                    expr_instance: Some(ExprInstance::GString(interpolate(
                                        &lhs,
                                        &key_value_pairs,
                                    ))),
                                })
                            } else {
                                Ok(Expr {
                                    expr_instance: Some(ExprInstance::GString(lhs)),
                                })
                            }
                        }

                        (ExprInstance::GString(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "%%".to_string(),
                                expected: String::from("Map"),
                                other_type: get_type(other),
                            })
                        }

                        (other, _) => Err(InterpreterError::OperatorNotDefined {
                            op: String::from("%%"),
                            other_type: get_type(other),
                        }),
                    }
                }

                ExprInstance::EPlusPlusBody(EPlusPlus { p1, p2 }) => {
                    self.metering.reserve_primitive(op_call_cost())?;
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GString(lhs), ExprInstance::GString(rhs)) => {
                            self.metering
                                .reserve_incremental_primitive(string_append_cost(
                                    lhs.len() as i64,
                                    rhs.len() as i64,
                                ))?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GString(lhs + &rhs)),
                            })
                        }

                        (ExprInstance::GByteArray(lhs), ExprInstance::GByteArray(rhs)) => {
                            self.metering
                                .reserve_incremental_primitive(byte_array_append_cost(lhs.len()))?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GByteArray(
                                    lhs.into_iter().chain(rhs.into_iter()).collect(),
                                )),
                            })
                        }

                        (ExprInstance::EListBody(lhs), ExprInstance::EListBody(rhs)) => {
                            self.metering
                                .reserve_incremental_primitive(list_append_cost(lhs.ps.len()))?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::EListBody(EList {
                                    ps: lhs.ps.into_iter().chain(rhs.ps.into_iter()).collect(),
                                    locally_free: union(lhs.locally_free, rhs.locally_free),
                                    connective_used: lhs.connective_used || rhs.connective_used,
                                    remainder: None,
                                })),
                            })
                        }

                        (ExprInstance::EMapBody(lhs), ExprInstance::EMapBody(rhs)) => {
                            let result_par = self.union_method().apply(
                                Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::EMapBody(lhs)),
                                }]),
                                vec![Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::EMapBody(rhs)),
                                }])],
                                env,
                            )?;
                            let result_expr = self.eval_single_expr(&result_par, env)?;
                            Ok(result_expr)
                        }

                        (ExprInstance::ESetBody(lhs), ExprInstance::ESetBody(rhs)) => {
                            let result_par = self.union_method().apply(
                                Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::ESetBody(lhs)),
                                }]),
                                vec![Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::ESetBody(rhs)),
                                }])],
                                env,
                            )?;
                            let result_expr = self.eval_single_expr(&result_par, env)?;
                            Ok(result_expr)
                        }

                        (ExprInstance::GString(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "++".to_string(),
                                expected: String::from("String"),
                                other_type: get_type(other),
                            })
                        }

                        (ExprInstance::EListBody(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "++".to_string(),
                                expected: String::from("List"),
                                other_type: get_type(other),
                            })
                        }

                        (ExprInstance::EMapBody(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "++".to_string(),
                                expected: String::from("Map"),
                                other_type: get_type(other),
                            })
                        }

                        (ExprInstance::ESetBody(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "++".to_string(),
                                expected: String::from("Set"),
                                other_type: get_type(other),
                            })
                        }

                        (other, _) => Err(InterpreterError::OperatorNotDefined {
                            op: String::from("++"),
                            other_type: get_type(other),
                        }),
                    }
                }

                ExprInstance::EMinusMinusBody(EMinusMinus { p1, p2 }) => {
                    self.metering.reserve_primitive(op_call_cost())?;
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::ESetBody(lhs), ExprInstance::ESetBody(rhs)) => {
                            let result_par = self.diff_method().apply(
                                Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::ESetBody(lhs)),
                                }]),
                                vec![Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::ESetBody(rhs)),
                                }])],
                                env,
                            )?;
                            let result_expr = self.eval_single_expr(&result_par, env)?;
                            Ok(result_expr)
                        }

                        (ExprInstance::ESetBody(_), other) => {
                            Err(InterpreterError::OperatorExpectedError {
                                op: "--".to_string(),
                                expected: String::from("Set"),
                                other_type: get_type(other),
                            })
                        }

                        (other, _) => Err(InterpreterError::OperatorNotDefined {
                            op: String::from("--"),
                            other_type: get_type(other),
                        }),
                    }
                }

                ExprInstance::EVarBody(EVar { v }) => {
                    let p = self.eval_var(v.as_ref().unwrap(), env)?;
                    let expr_val = self.eval_single_expr(&p, env)?;
                    Ok(expr_val)
                }

                ExprInstance::EListBody(e1) => {
                    let evaled_ps = e1
                        .ps
                        .iter()
                        .map(|p| self.eval_expr(p, env))
                        .collect::<Result<Vec<_>, InterpreterError>>()?;

                    let updated_ps: Vec<Par> = evaled_ps
                        .into_iter()
                        .map(|p| self.update_locally_free_par(p))
                        .collect();

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::EListBody(
                            self.update_locally_free_elist(EList {
                                ps: updated_ps,
                                locally_free: e1.locally_free.clone(),
                                connective_used: e1.connective_used,
                                remainder: None,
                            }),
                        )),
                    })
                }

                ExprInstance::ETupleBody(e1) => {
                    let evaled_ps = e1
                        .ps
                        .iter()
                        .map(|p| self.eval_expr(p, env))
                        .collect::<Result<Vec<_>, InterpreterError>>()?;

                    let updated_ps: Vec<Par> = evaled_ps
                        .into_iter()
                        .map(|p| self.update_locally_free_par(p))
                        .collect();

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::ETupleBody(
                            self.update_locally_free_etuple(ETuple {
                                ps: updated_ps,
                                locally_free: e1.locally_free.clone(),
                                connective_used: e1.connective_used,
                            }),
                        )),
                    })
                }

                ExprInstance::ESetBody(eset) => {
                    let evaled_ps = eset
                        .ps
                        .iter()
                        .map(|p| self.eval_expr(p, env))
                        .collect::<Result<Vec<_>, InterpreterError>>()?;

                    let updated_ps: Vec<Par> = evaled_ps
                        .into_iter()
                        .map(|p| self.update_locally_free_par(p))
                        .collect();

                    // Every set is built in canonical order, so a set whose
                    // elements all evaluate to themselves needs no re-sort.
                    if updated_ps == eset.ps {
                        return Ok(Expr {
                            expr_instance: Some(ExprInstance::ESetBody(eset.clone())),
                        });
                    }

                    let evaled_set = ParSet {
                        ps: SortedParHashSet::create_from_vec(updated_ps),
                        connective_used: eset.connective_used,
                        locally_free: eset.locally_free.clone(),
                        remainder: eset.remainder.clone(),
                    };
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::ESetBody(
                            ParSetTypeMapper::par_set_to_eset(evaled_set),
                        )),
                    })
                }

                ExprInstance::EMapBody(emap) => {
                    let evaled_ps = emap
                        .kvs
                        .iter()
                        .map(|kv| {
                            let e_key = self.eval_expr(unwrap_option_ref(&kv.key)?, env)?;
                            let e_value = self.eval_expr(unwrap_option_ref(&kv.value)?, env)?;
                            Ok((e_key, e_value))
                        })
                        .collect::<Result<Vec<_>, InterpreterError>>()?;

                    // Every map is built in canonical order, so a map whose
                    // entries all evaluate to themselves needs no re-sort.
                    let unchanged = evaled_ps.iter().zip(&emap.kvs).all(|((key, value), kv)| {
                        kv.key.as_ref() == Some(key) && kv.value.as_ref() == Some(value)
                    });
                    if unchanged {
                        return Ok(Expr {
                            expr_instance: Some(ExprInstance::EMapBody(emap.clone())),
                        });
                    }

                    let evaled_map = ParMap {
                        ps: SortedParMap::create_from_vec(evaled_ps),
                        connective_used: emap.connective_used,
                        locally_free: emap.locally_free.clone(),
                        remainder: emap.remainder.clone(),
                    };
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::EMapBody(
                            ParMapTypeMapper::par_map_to_emap(evaled_map),
                        )),
                    })
                }

                ExprInstance::EPathmapBody(e1) => {
                    // Similar to EListBody - evaluate all elements
                    let evaled_ps = e1
                        .ps
                        .iter()
                        .map(|p| self.eval_expr(p, env))
                        .collect::<Result<Vec<_>, InterpreterError>>()?;

                    let updated_ps: Vec<Par> = evaled_ps
                        .into_iter()
                        .map(|p| self.update_locally_free_par(p))
                        .collect();

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::EPathmapBody(EPathMap {
                            ps: updated_ps,
                            locally_free: e1.locally_free.clone(),
                            connective_used: e1.connective_used,
                            remainder: None,
                        })),
                    })
                }

                ExprInstance::EZipperBody(zipper) => {
                    // For zippers, just return them as-is (they're already evaluated)
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::EZipperBody(zipper.clone())),
                    })
                }

                ExprInstance::EMethodBody(EMethod {
                    method_name,
                    target,
                    arguments,
                    ..
                }) => {
                    self.metering.reserve_primitive(method_call_cost())?;
                    let evaled_target = self.eval_expr(target.as_ref().unwrap(), env)?;
                    let evaled_args = arguments
                        .iter()
                        .map(|arg| self.eval_expr(arg, env))
                        .collect::<Result<Vec<_>, InterpreterError>>()?;

                    let result_par = match self.method(method_name) {
                        Some(method_function) => {
                            method_function.apply(evaled_target, evaled_args, env)?
                        }
                        None => {
                            // Changed by DR-125 (bug 11008): a method that the
                            // table lacks is the user failure MethodNotDefined,
                            // as at the call site in process position.
                            // return Err(InterpreterError::ReduceError(format!(
                            //     "Unimplemented method: {:?}",
                            //     method_name
                            // )));
                            return Err(InterpreterError::MethodNotDefined {
                                method: method_name.clone(),
                                other_type: "any type".to_string(),
                            });
                        }
                    };

                    let result_expr = self.eval_single_expr(&result_par, env)?;
                    Ok(result_expr)
                }

                // CoC Phase 1a: lambda is a WHNF value; no reduction under
                // the binder. Returned unchanged.
                ExprInstance::ELambdaBody(lambda) => Ok(Expr {
                    expr_instance: Some(ExprInstance::ELambdaBody(lambda.clone())),
                }),

                // CoC Phase 2a: Pi is a WHNF value (a type-level process).
                // Treated opaquely until the typechecker phase lands.
                ExprInstance::EPiBody(pi) => Ok(Expr {
                    expr_instance: Some(ExprInstance::EPiBody(pi.clone())),
                }),

                // CoC Phase 1a: β-reduction. Evaluate the head to WHNF; if
                // it is an ELambda of matching arity, call-by-value the
                // arguments, extend env, substitute into the body, and
                // recursively evaluate the result.
                //
                // Convention: in a lambda of bind_count N, the surface order
                // `(x_0, x_1, ..., x_{N-1}) => body` binds x_i to BoundVar(i)
                // inside body. Pushing args in reverse into env yields that
                // numbering (env.put keeps a LIFO stack; most recent push is
                // BoundVar(0)).
                ExprInstance::EAppBody(app) => {
                    let fun_par = app.fun.as_ref().ok_or_else(|| {
                        InterpreterError::ReduceError("EApp.fun was None".to_string())
                    })?;
                    let fun_evaled = self.eval_expr(fun_par, env)?;
                    let fun_expr = self.eval_single_expr(&fun_evaled, env)?;

                    match fun_expr.expr_instance {
                        Some(ExprInstance::ELambdaBody(lambda)) => {
                            if app.args.len() as i32 != lambda.bind_count {
                                return Err(InterpreterError::ReduceError(format!(
                                    "Lambda arity mismatch: expected {} argument(s), got {}",
                                    lambda.bind_count,
                                    app.args.len(),
                                )));
                            }

                            let evaled_args: Vec<Par> = app
                                .args
                                .iter()
                                .map(|a| self.eval_expr(a, env))
                                .collect::<Result<Vec<_>, InterpreterError>>()?;
                            check_nesting(&evaled_args)?;

                            let new_env = env.extended(evaled_args.into_iter().rev());

                            let body = lambda.body.ok_or_else(|| {
                                InterpreterError::ReduceError("ELambda.body was None".to_string())
                            })?;
                            let reduced_body = self
                                .substitute
                                .substitute_no_sort_and_charge(body, 0, &new_env)?;

                            self.eval_single_expr(&reduced_body, env)
                        }
                        Some(other_expr) => Err(InterpreterError::ReduceError(format!(
                            "Application head is not a lambda: {}",
                            get_type(other_expr),
                        ))),
                        None => Err(InterpreterError::ReduceError(
                            "EApp fun evaluated to empty Expr".to_string(),
                        )),
                    }
                }
            },
            None => Err(InterpreterError::ReduceError(format!(
                "Unimplemented expression: {:?}",
                expr
            ))),
        }
    }

    fn nth_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct NthMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> NthMethod<'a> {
            fn local_nth(&self, ps: &[Par], nth: usize) -> Result<Par, InterpreterError> {
                if ps.len() > nth {
                    Ok(ps[nth].clone())
                } else {
                    // Changed by DR-128 (bug 11414): a user failure with the same text.
                    // Err(InterpreterError::ReduceError(format!(
                    Err(InterpreterError::ArgumentOutOfRange(format!(
                        "Error: index out of bound: {}",
                        nth
                    )))
                }
            }
        }

        impl<'a> Method for NthMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: "nth".to_string(),
                        expected: 1,
                        actual: args.len(),
                    });
                }

                self.outer
                    .metering
                    .reserve_primitive(nth_method_call_cost())?;
                let nth = self.outer.eval_to_i64(&args[0], env)? as usize;
                let v = self.outer.eval_single_expr(&p, env)?;

                match v.expr_instance.unwrap() {
                    ExprInstance::EListBody(EList { ps, .. }) => self.local_nth(&ps, nth),
                    ExprInstance::ETupleBody(ETuple { ps, .. }) => self.local_nth(&ps, nth),
                    ExprInstance::GByteArray(bs) => {
                        if nth < bs.len() {
                            let b = bs[nth]; // Convert to unsigned;
                            let p = new_gint_par(b as i64, Vec::new(), false);
                            Ok(p)
                        } else {
                            // Changed by DR-128 (bug 11414): a user failure with the same text.
                            // Err(InterpreterError::ReduceError(format!(
                            Err(InterpreterError::ArgumentOutOfRange(format!(
                                "Error: index out of bound: {}",
                                nth
                            )))
                        }
                    }
                    // Changed by DR-128 (bug 11414): the user failure `MethodNotDefined`,
                    // as other methods raise for a receiver of the wrong type.
                    // _ => Err(InterpreterError::ReduceError(String::from(
                    //     "Error: nth applied to something that wasn't a list or tuple.",
                    // ))),
                    other => Err(InterpreterError::MethodNotDefined {
                        method: "nth".to_string(),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        Box::new(NthMethod { outer: self })
    }

    fn to_byte_array_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToByteArrayMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ToByteArrayMethod<'a> {
            fn serialize(&self, p: &Par) -> Result<Vec<u8>, InterpreterError> {
                Ok(p.encode_to_vec())
            }
        }

        impl<'a> Method for ToByteArrayMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: "toByteArray".to_string(),
                        expected: 0,
                        actual: args.len(),
                    });
                }

                let expr_evaled = self.outer.eval_expr(&p, env)?;
                let expr_subst =
                    self.outer
                        .substitute
                        .substitute_and_charge(expr_evaled, 0, env)?;

                self.outer
                    .metering
                    .reserve_incremental_primitive(to_byte_array_cost(&expr_subst))?;
                let ba = self.serialize(&expr_subst)?;

                Ok(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::GByteArray(ba)),
                }]))
            }
        }

        Box::new(ToByteArrayMethod { outer: self })
    }

    fn hex_to_bytes_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct HexToBytesMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> Method for HexToBytesMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                _env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("hexToBytes"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    match single_expr(&p) {
                        Some(expr) => match unwrap_option_safe(expr.expr_instance)? {
                            ExprInstance::GString(encoded) => {
                                self.outer
                                    .metering
                                    .reserve_incremental_primitive(hex_to_bytes_cost(&encoded))?;
                                Ok(Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::GByteArray(
                                        StringOps::unsafe_decode_hex(encoded),
                                    )),
                                }]))
                            }

                            other => Err(InterpreterError::MethodNotDefined {
                                method: String::from("hexToBytes"),
                                other_type: get_type(other),
                            }),
                        },

                        // Changed by DR-128 (bug 11414): a user failure with the same text.
                        // None => Err(InterpreterError::ReduceError(String::from(
                        None => Err(InterpreterError::ValueTypeError(String::from(
                            "Error: Method can only be called on singular expressions.",
                        ))),
                    }
                }
            }
        }

        Box::new(HexToBytesMethod { outer: self })
    }

    fn bytes_to_hex_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct BytesToHexMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> Method for BytesToHexMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                _env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("bytesToHex"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    match single_expr(&p) {
                        Some(expr) => match expr.expr_instance.unwrap() {
                            ExprInstance::GByteArray(bytes) => {
                                self.outer
                                    .metering
                                    .reserve_incremental_primitive(bytes_to_hex_cost(&bytes))?;

                                let str =
                                    bytes.iter().map(|byte| format!("{:02x}", byte)).collect();

                                Ok(new_gstring_par(str, Vec::new(), false))
                            }

                            other => Err(InterpreterError::MethodNotDefined {
                                method: String::from("BytesToHex"),
                                other_type: get_type(other),
                            }),
                        },

                        // Changed by DR-128 (bug 11414): a user failure with the same text.
                        // None => Err(InterpreterError::ReduceError(String::from(
                        None => Err(InterpreterError::ValueTypeError(String::from(
                            "Error: Method can only be called on singular expressions.",
                        ))),
                    }
                }
            }
        }

        Box::new(BytesToHexMethod { outer: self })
    }

    // -------------------------------------------------------------------
    // concatBytes (on List of ByteArrays) — spec §Native buffer helpers.
    // Concatenates elements in order.  Empty list → zero-length ByteArray.
    // Non-List receiver or non-ByteArray element raises MethodNotDefined.
    // Ported from fileio (Wave 5 PR 5.73).
    // -------------------------------------------------------------------
    fn concat_bytes_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ConcatBytesMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> Method for ConcatBytesMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                _env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("concatBytes"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                match single_expr(&p) {
                    Some(expr) => match expr.expr_instance.unwrap() {
                        ExprInstance::EListBody(elist) => {
                            // Two-pass: total length, then a single allocation.
                            let mut segments: Vec<Vec<u8>> = Vec::with_capacity(elist.ps.len());
                            for elem in &elist.ps {
                                match single_expr(elem) {
                                    Some(Expr {
                                        expr_instance: Some(ExprInstance::GByteArray(bytes)),
                                    }) => segments.push(bytes),
                                    _ => {
                                        return Err(InterpreterError::MethodNotDefined {
                                            method: String::from("concatBytes"),
                                            other_type: String::from("non-ByteArray element"),
                                        });
                                    }
                                }
                            }
                            let total: usize = segments.iter().map(|s| s.len()).sum();
                            self.outer
                                .metering
                                .reserve_incremental_primitive(concat_bytes_cost(total))?;
                            let mut out = Vec::with_capacity(total);
                            for s in segments {
                                out.extend_from_slice(&s);
                            }
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::GByteArray(out)),
                            }]))
                        }
                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("concatBytes"),
                            other_type: get_type(other),
                        }),
                    },
                    None => Err(InterpreterError::ReduceError(String::from(
                        "Error: Method can only be called on singular expressions.",
                    ))),
                }
            }
        }

        Box::new(ConcatBytesMethod { outer: self })
    }

    // -------------------------------------------------------------------
    // validUtf8PrefixLen (on ByteArray) — spec §Native buffer helpers.
    // Total on ByteArray; never raises.  Returns the length of the
    // longest valid-UTF-8 prefix of the receiver.
    // Ported from fileio (Wave 5 PR 5.89).
    // -------------------------------------------------------------------
    fn valid_utf8_prefix_len_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ValidUtf8PrefixLenMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> Method for ValidUtf8PrefixLenMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                _env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("validUtf8PrefixLen"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                match single_expr(&p) {
                    Some(expr) => match expr.expr_instance.unwrap() {
                        ExprInstance::GByteArray(bytes) => {
                            self.outer.metering.reserve_incremental_primitive(
                                valid_utf8_prefix_len_cost(&bytes),
                            )?;
                            let prefix = match std::str::from_utf8(&bytes) {
                                Ok(_) => bytes.len(),
                                Err(e) => e.valid_up_to(),
                            };
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::GInt(prefix as i64)),
                            }]))
                        }
                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("validUtf8PrefixLen"),
                            other_type: get_type(other),
                        }),
                    },
                    None => Err(InterpreterError::ReduceError(String::from(
                        "Error: Method can only be called on singular expressions.",
                    ))),
                }
            }
        }

        Box::new(ValidUtf8PrefixLenMethod { outer: self })
    }

    // -------------------------------------------------------------------
    // decodeUtf8 (on ByteArray) — spec §Native buffer helpers.  Total on
    // ByteArray; ill-formed sequences substituted with U+FFFD, per Unicode
    // §3.9 (matches Rust `String::from_utf8_lossy`).
    // Ported from fileio (Wave 5 PR 5.89).
    // -------------------------------------------------------------------
    fn decode_utf8_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DecodeUtf8Method<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> Method for DecodeUtf8Method<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                _env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("decodeUtf8"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                match single_expr(&p) {
                    Some(expr) => match expr.expr_instance.unwrap() {
                        ExprInstance::GByteArray(bytes) => {
                            self.outer
                                .metering
                                .reserve_incremental_primitive(decode_utf8_cost(&bytes))?;
                            let decoded = String::from_utf8_lossy(&bytes).into_owned();
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::GString(decoded)),
                            }]))
                        }
                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("decodeUtf8"),
                            other_type: get_type(other),
                        }),
                    },
                    None => Err(InterpreterError::ReduceError(String::from(
                        "Error: Method can only be called on singular expressions.",
                    ))),
                }
            }
        }

        Box::new(DecodeUtf8Method { outer: self })
    }

    fn to_utf8_bytes_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToUtf8BytesMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> Method for ToUtf8BytesMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                _env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("toUtf8Bytes"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    match single_expr(&p) {
                        Some(expr) => match expr.expr_instance.unwrap() {
                            ExprInstance::GString(utf8_string) => {
                                self.outer.metering.reserve_incremental_primitive(
                                    hex_to_bytes_cost(&utf8_string),
                                )?;

                                Ok(Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::GByteArray(
                                        utf8_string.as_bytes().to_vec(),
                                    )),
                                }]))
                            }

                            other => Err(InterpreterError::MethodNotDefined {
                                method: String::from("toUtf8Bytes"),
                                other_type: get_type(other),
                            }),
                        },

                        // Changed by DR-128 (bug 11414): a user failure with the same text.
                        // None => Err(InterpreterError::ReduceError(String::from(
                        None => Err(InterpreterError::ValueTypeError(String::from(
                            "Error: Method can only be called on singular expressions.",
                        ))),
                    }
                }
            }
        }

        Box::new(ToUtf8BytesMethod { outer: self })
    }

    fn union_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct UnionMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> UnionMethod<'a> {
            fn union(&self, base_expr: &Expr, other_expr: &Expr) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    other_expr.expr_instance.clone().unwrap(),
                ) {
                    (ExprInstance::ESetBody(base_set), ExprInstance::ESetBody(other_set)) => {
                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(other_set.ps.len() as i64))?;

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::ESetBody(ESet {
                                ps: ParSetTypeMapper::union(base_set.ps, other_set.ps),
                                connective_used: base_set.connective_used
                                    || other_set.connective_used,
                                locally_free: union(base_set.locally_free, other_set.locally_free),
                                remainder: None,
                            })),
                        })
                    }

                    (ExprInstance::EMapBody(base_map), ExprInstance::EMapBody(other_map)) => {
                        self.outer
                            .metering
                            .reserve_incremental_primitive(
                                union_cost(other_map.kvs.len() as i64),
                            )?;

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EMapBody(EMap {
                                kvs: ParMapTypeMapper::union(base_map.kvs, other_map.kvs),
                                connective_used: base_map.connective_used
                                    || other_map.connective_used,
                                locally_free: union(base_map.locally_free, other_map.locally_free),
                                remainder: None,
                            })),
                        })
                    }

                    (
                        ExprInstance::EPathmapBody(base_pathmap),
                        ExprInstance::EPathmapBody(other_pathmap),
                    ) => {
                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let other_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&other_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(
                                other_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.join(&other_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used || other_rmap.connective_used,
                                    &union(base_rmap.locally_free, other_rmap.locally_free),
                                    None,
                                ),
                            )),
                        })
                    }

                    (other, _) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("union"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for UnionMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("union"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let other_expr = self.outer.eval_single_expr(&args[0], env)?;
                    let result = self.union(&base_expr, &other_expr)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(UnionMethod { outer: self })
    }

    fn diff_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DiffMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> DiffMethod<'a> {
            fn diff(&self, base_expr: &Expr, other_expr: &Expr) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    other_expr.expr_instance.clone().unwrap(),
                ) {
                    (ExprInstance::ESetBody(base_set), ExprInstance::ESetBody(other_set)) => {
                        self.outer
                            .metering
                            .reserve_incremental_primitive(diff_cost(other_set.ps.len() as i64))?;

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::ESetBody(
                                ParSetTypeMapper::canonical_eset(ParSetTypeMapper::diff(
                                    base_set.ps,
                                    &other_set.ps,
                                )),
                            )),
                        })
                    }

                    (ExprInstance::EMapBody(base_emap), ExprInstance::EMapBody(other_emap)) => {
                        self.outer
                            .metering
                            .reserve_incremental_primitive(
                                diff_cost(other_emap.kvs.len() as i64),
                            )?;

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EMapBody(
                                ParMapTypeMapper::canonical_emap(ParMapTypeMapper::diff(
                                    base_emap.kvs,
                                    &other_emap.kvs,
                                )),
                            )),
                        })
                    }

                    (
                        ExprInstance::EPathmapBody(base_pathmap),
                        ExprInstance::EPathmapBody(other_pathmap),
                    ) => {
                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let other_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&other_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(diff_cost(
                                other_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.subtract(&other_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used,
                                    &base_rmap.locally_free,
                                    None,
                                ),
                            )),
                        })
                    }

                    (other, _) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("diff"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for DiffMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("diff"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let other_expr = self.outer.eval_single_expr(&args[0], env)?;
                    let result = self.diff(&base_expr, &other_expr)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(DiffMethod { outer: self })
    }

    fn intersection_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct IntersectionMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> IntersectionMethod<'a> {
            fn intersection(
                &self,
                base_expr: &Expr,
                other_expr: &Expr,
            ) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    other_expr.expr_instance.clone().unwrap(),
                ) {
                    (
                        ExprInstance::EPathmapBody(base_pathmap),
                        ExprInstance::EPathmapBody(other_pathmap),
                    ) => {
                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let other_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&other_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(
                                other_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.meet(&other_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used || other_rmap.connective_used,
                                    &union(base_rmap.locally_free, other_rmap.locally_free),
                                    None,
                                ),
                            )),
                        })
                    }

                    (other, _) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("intersection"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for IntersectionMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("intersection"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let other_par = &args[0];
                    let other_expr = self.outer.eval_single_expr(other_par, env)?;
                    let result = self.intersection(&base_expr, &other_expr)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(IntersectionMethod { outer: self })
    }

    fn restriction_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct RestrictionMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> RestrictionMethod<'a> {
            fn restriction(
                &self,
                base_expr: &Expr,
                other_expr: &Expr,
            ) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    other_expr.expr_instance.clone().unwrap(),
                ) {
                    (
                        ExprInstance::EPathmapBody(base_pathmap),
                        ExprInstance::EPathmapBody(other_pathmap),
                    ) => {
                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let other_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&other_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(
                                other_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.restrict(&other_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used,
                                    &base_rmap.locally_free,
                                    None,
                                ),
                            )),
                        })
                    }

                    (other, _) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("restriction"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for RestrictionMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("restriction"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let other_par = &args[0];
                    let other_expr = self.outer.eval_single_expr(other_par, env)?;
                    let result = self.restriction(&base_expr, &other_expr)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(RestrictionMethod { outer: self })
    }

    fn drop_head_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DropHeadMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> DropHeadMethod<'a> {
            fn drop_head(&self, base_expr: &Expr, n: i64) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(base_pathmap) => {
                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        if n < 0 {
                            // Changed by DR-128 (bug 11414): a user failure with the same text.
                            // return Err(InterpreterError::ReduceError(format!(
                            return Err(InterpreterError::ArgumentOutOfRange(format!(
                                "dropHead argument must be non-negative, got: {}",
                                n
                            )));
                        }
                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(n))?;

                        // For dropHead, we need to return a new EPathMap with modified path elements
                        // Instead of using PathMap, directly construct the result elements
                        let mut result_elements = Vec::new();

                        for par in &base_pathmap.ps {
                            // Check if this Par is a list
                            if let Some(models::rhoapi::expr::ExprInstance::EListBody(list)) =
                                par.exprs.first().and_then(|e| e.expr_instance.as_ref())
                            {
                                // It's a list - drop n elements from the beginning
                                if list.ps.len() > n as usize {
                                    let remaining = list.ps[(n as usize)..].to_vec();
                                    let new_list = models::rhoapi::EList {
                                        ps: remaining,
                                        locally_free: list.locally_free.clone(),
                                        connective_used: list.connective_used,
                                        remainder: list.remainder.clone(),
                                    };
                                    let new_par = Par {
                                        exprs: vec![models::rhoapi::Expr {
                                            expr_instance: Some(
                                                models::rhoapi::expr::ExprInstance::EListBody(
                                                    new_list,
                                                ),
                                            ),
                                        }],
                                        ..par.clone()
                                    };
                                    result_elements.push(new_par);
                                }
                                // If not enough elements, skip this entry
                            } else {
                                // Not a list - can't drop head, skip or keep as-is based on n
                                if n == 0 {
                                    result_elements.push(par.clone());
                                }
                                // If n > 0, we skip non-list entries
                            }
                        }
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                models::rhoapi::EPathMap {
                                    ps: result_elements,
                                    locally_free: base_rmap.locally_free.clone(),
                                    connective_used: base_rmap.connective_used,
                                    remainder: None,
                                },
                            )),
                        })
                    }

                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("dropHead"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for DropHeadMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("dropHead"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let n_par = &args[0];
                    let n = self.outer.eval_to_i64(n_par, env)?;
                    let result = self.drop_head(&base_expr, n)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(DropHeadMethod { outer: self })
    }

    fn run_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct RunMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> RunMethod<'a> {
            fn run(&self, base_expr: &Expr, _other_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(base_pathmap) => {
                        // For run method, we ignore the other parameter and return self
                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(1))?;

                        // Simply return the base PathMap unchanged
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(base_pathmap)),
                        })
                    }

                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("run"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for RunMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("run"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let other_expr = self.outer.eval_single_expr(&args[0], env)?;
                    let result = self.run(&base_expr, &other_expr)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(RunMethod { outer: self })
    }

    // ============ ZIPPER METHODS ============

    fn read_zipper_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ReadZipperMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ReadZipperMethod<'a> {
            fn create_read_zipper(&self, base_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(pathmap) => {
                        // Create an EZipper from the PathMap
                        let ezipper = EZipper {
                            pathmap: Some(pathmap),
                            current_path: vec![], // Start at root
                            is_write_zipper: false,
                            locally_free: vec![],
                            connective_used: false,
                        };
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(ezipper)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("readZipper"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for ReadZipperMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("readZipper"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.create_read_zipper(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(ReadZipperMethod { outer: self })
    }

    fn read_zipper_at_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ReadZipperAtMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ReadZipperAtMethod<'a> {
            fn create_read_zipper_at(
                &self,
                base_expr: &Expr,
                path_par: &Par,
            ) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(pathmap) => {
                        use models::rust::pathmap_integration::par_to_path;

                        // Convert the path argument to byte segments
                        let path_segments = par_to_path(path_par);

                        // Store the COMPLETE ORIGINAL PathMap for correct operations
                        // Display will show absolute paths, but operations will work correctly
                        // TODO: To show relative paths in display, we'd need to modify serialization/display code
                        let complete_pathmap = pathmap.clone();

                        // Create an EZipper with the complete PathMap
                        // current_path indicates the position within the complete tree
                        let ezipper = EZipper {
                            pathmap: Some(complete_pathmap),
                            current_path: path_segments.clone(),
                            is_write_zipper: false,
                            locally_free: pathmap.locally_free.clone(),
                            connective_used: pathmap.connective_used,
                        };

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(ezipper)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("readZipperAt"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for ReadZipperAtMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("readZipperAt"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let path = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.create_read_zipper_at(&base_expr, &path)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(ReadZipperAtMethod { outer: self })
    }

    fn write_zipper_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct WriteZipperMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> WriteZipperMethod<'a> {
            fn create_write_zipper(&self, base_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(pathmap) => {
                        // Create an EZipper for writing
                        let ezipper = EZipper {
                            pathmap: Some(pathmap),
                            current_path: vec![], // Start at root
                            is_write_zipper: true,
                            locally_free: vec![],
                            connective_used: false,
                        };
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(ezipper)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("writeZipper"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for WriteZipperMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("writeZipper"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.create_write_zipper(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(WriteZipperMethod { outer: self })
    }

    fn write_zipper_at_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct WriteZipperAtMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> WriteZipperAtMethod<'a> {
            fn create_write_zipper_at(
                &self,
                base_expr: &Expr,
                path_par: &Par,
            ) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(pathmap) => {
                        use models::rust::pathmap_integration::par_to_path;

                        // Convert the path argument to byte segments
                        let path_segments = par_to_path(path_par);

                        // Store the COMPLETE ORIGINAL PathMap for correct operations
                        let complete_pathmap = pathmap.clone();

                        // Create an EZipper with the complete PathMap (write mode)
                        let ezipper = EZipper {
                            pathmap: Some(complete_pathmap),
                            current_path: path_segments.clone(),
                            is_write_zipper: true,
                            locally_free: pathmap.locally_free.clone(),
                            connective_used: pathmap.connective_used,
                        };

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(ezipper)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("writeZipperAt"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for WriteZipperAtMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("writeZipperAt"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let path = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.create_write_zipper_at(&base_expr, &path)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(WriteZipperAtMethod { outer: self })
    }

    fn descend_to_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DescendToMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> DescendToMethod<'a> {
            fn descend_to(
                &self,
                base_expr: &Expr,
                path_par: &Par,
            ) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        use models::rust::pathmap_integration::par_to_path;

                        // Convert the path argument to byte segments
                        let path_segments = par_to_path(path_par);

                        // Update the zipper's current_path to navigate to the new location
                        // Append the new path segments to the current path
                        zipper.current_path.extend(path_segments);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("descendTo"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for DescendToMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("descendTo"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let path = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.descend_to(&base_expr, &path)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(DescendToMethod { outer: self })
    }

    fn get_leaf_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetLeafMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> GetLeafMethod<'a> {
            fn get_leaf(&self, base_expr: &Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        // Get the pathmap from the zipper
                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Use the zipper's current_path to look up the value
                        // Build the key from current_path segments (same encoding as create_pathmap_from_elements)
                        let key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        // Look up value at this path
                        if let Some(value) = rholang_pathmap.get(&key) {
                            Ok(value.clone())
                        } else {
                            Ok(Par::default()) // Nil - no value at this path
                        }
                    }
                    ExprInstance::EPathmapBody(pathmap) => {
                        // Convert EPathMap to RholangPathMap
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Create a read zipper and get the value at current position
                        let read_zipper = RholangReadZipper::new(
                            &rholang_pathmap,
                            pathmap_result.connective_used,
                            pathmap_result.locally_free,
                        );

                        // Get value at current position (root)
                        if let Some(value) = read_zipper.get_val() {
                            Ok(value.clone())
                        } else {
                            Ok(Par::default()) // Nil
                        }
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("getLeaf"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for GetLeafMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("getLeaf"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer.metering.reserve_primitive(lookup_cost())?;
                self.get_leaf(&base_expr)
            }
        }

        Box::new(GetLeafMethod { outer: self })
    }

    fn get_subtrie_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetSubtrieMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> GetSubtrieMethod<'a> {
            fn get_subtrie(&self, base_expr: &Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        // Get the pathmap from the zipper
                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Build prefix key from current_path
                        let prefix_key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        // Collect all entries with this prefix
                        let mut subtrie_elements = Vec::new();
                        for (key, value) in rholang_pathmap.iter() {
                            if key.starts_with(&prefix_key) {
                                subtrie_elements.push(value.clone());
                            }
                        }

                        // Return as PathMap
                        Ok(Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(EPathMap {
                                ps: subtrie_elements,
                                locally_free: pathmap_result.locally_free,
                                connective_used: pathmap_result.connective_used,
                                remainder: None,
                            })),
                        }]))
                    }
                    ExprInstance::EPathmapBody(pathmap) => {
                        // For PathMap without zipper, return entire PathMap (all is subtrie at root)
                        Ok(Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(pathmap)),
                        }]))
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("getSubtrie"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for GetSubtrieMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("getSubtrie"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer.metering.reserve_primitive(lookup_cost())?;
                self.get_subtrie(&base_expr)
            }
        }

        Box::new(GetSubtrieMethod { outer: self })
    }

    fn set_leaf_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SetLeafMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> SetLeafMethod<'a> {
            fn set_leaf(&self, base_expr: &Expr, value: &Par) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        // For a write zipper, set value at current position
                        let mut pathmap = zipper.pathmap.expect("zipper pathmap was None");
                        pathmap.ps.push(value.clone());
                        // Return the modified PathMap (not zipper)
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(pathmap)),
                        })
                    }
                    ExprInstance::EPathmapBody(mut pathmap) => {
                        // For a write zipper, set value at current position
                        // For now, add to the pathmap
                        pathmap.ps.push(value.clone());
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(pathmap)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("setLeaf"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for SetLeafMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("setLeaf"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let value = self.outer.eval_expr(&args[0], env)?;
                self.outer.metering.reserve_primitive(add_cost())?;
                let result = self.set_leaf(&base_expr, &value)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(SetLeafMethod { outer: self })
    }

    fn set_subtrie_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SetSubtrieMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> SetSubtrieMethod<'a> {
            fn set_subtrie(
                &self,
                base_expr: &Expr,
                source_par: &Par,
            ) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    source_par
                        .exprs
                        .first()
                        .and_then(|e| e.expr_instance.clone()),
                ) {
                    // Only works on write zippers
                    (
                        ExprInstance::EZipperBody(zipper),
                        Some(ExprInstance::EPathmapBody(source)),
                    ) if zipper.is_write_zipper => {
                        // Step 1: Extract base PathMap and build prefix
                        let pathmap = zipper.pathmap.expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let mut rholang_pathmap = pathmap_result.map;

                        let prefix_key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF);
                                s
                            })
                            .collect();

                        // Step 2: Remove all entries with this prefix
                        let keys_to_remove: Vec<Vec<u8>> = rholang_pathmap
                            .iter()
                            .filter_map(|(key, _)| {
                                if key.starts_with(&prefix_key) {
                                    Some(key.clone())
                                } else {
                                    None
                                }
                            })
                            .collect();

                        for key in keys_to_remove {
                            rholang_pathmap.remove(&key);
                        }

                        // Step 3: Add source entries with prepended prefix
                        for source_entry in source.ps.iter() {
                            use models::rust::pathmap_integration::par_to_path;
                            let source_segments = par_to_path(source_entry);

                            // Prepend current_path to make absolute
                            let mut absolute_segments = zipper.current_path.clone();
                            absolute_segments.extend(source_segments.clone());

                            // Encode as key
                            let key: Vec<u8> = absolute_segments
                                .iter()
                                .flat_map(|seg| {
                                    let mut s = seg.clone();
                                    s.push(0xFF);
                                    s
                                })
                                .collect();

                            // Build the Par that represents the absolute path
                            // Extract elements from an existing entry to understand their structure
                            let mut absolute_elements = Vec::new();

                            // Find an existing entry that starts with current_path
                            let found_existing = if let Some(existing_entry) =
                                pathmap.ps.iter().find(|entry| {
                                    if let Some(ExprInstance::EListBody(existing_list)) =
                                        &entry.exprs.first().and_then(|e| e.expr_instance.as_ref())
                                    {
                                        if existing_list.ps.len() < zipper.current_path.len() {
                                            return false;
                                        }
                                        // Check if the entry actually starts with current_path
                                        use models::rust::pathmap_integration::par_to_path;
                                        let entry_segments = par_to_path(entry);
                                        entry_segments.starts_with(&zipper.current_path)
                                    } else {
                                        false
                                    }
                                }) {
                                if let Some(ExprInstance::EListBody(existing_list)) =
                                    &existing_entry
                                        .exprs
                                        .first()
                                        .and_then(|e| e.expr_instance.as_ref())
                                {
                                    // Take first N elements where N = current_path length
                                    absolute_elements.extend(
                                        existing_list.ps[..zipper.current_path.len()].to_vec(),
                                    );
                                }
                                true
                            } else {
                                false
                            };

                            // If no existing entry found, reconstruct Par elements from current_path bytes
                            if !found_existing {
                                use models::rust::path_map_encoder::SExpr;
                                for segment_bytes in &zipper.current_path {
                                    // Decode the S-expr bytes to extract the string
                                    if let Ok(sexpr) = SExpr::decode(segment_bytes) {
                                        if let SExpr::Symbol(mut s) = sexpr {
                                            // Strip quotes if present (S-expr includes them for string literals)
                                            if s.starts_with('"')
                                                && s.ends_with('"')
                                                && s.len() >= 2
                                            {
                                                s = s[1..s.len() - 1].to_string();
                                            }
                                            absolute_elements.push(new_gstring_par(
                                                s,
                                                vec![],
                                                false,
                                            ));
                                        }
                                    }
                                }
                            }

                            // Add source_entry's elements
                            if let Some(ExprInstance::EListBody(source_list)) = &source_entry
                                .exprs
                                .first()
                                .and_then(|e| e.expr_instance.as_ref())
                            {
                                absolute_elements.extend(source_list.ps.clone());
                            }

                            // Create the absolute path Par
                            let absolute_path_par = Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EListBody(
                                    models::rhoapi::EList {
                                        ps: absolute_elements,
                                        locally_free: vec![],
                                        connective_used: false,
                                        remainder: None,
                                    },
                                )),
                            }]);

                            rholang_pathmap.insert(key, absolute_path_par);
                        }

                        // Step 3b: If source is empty, add current_path as entry
                        if source.ps.is_empty() && !zipper.current_path.is_empty() {
                            // Encode current_path as key
                            let key: Vec<u8> = zipper
                                .current_path
                                .iter()
                                .flat_map(|seg| {
                                    let mut s = seg.clone();
                                    s.push(0xFF);
                                    s
                                })
                                .collect();

                            // Build the Par for current_path
                            let mut absolute_elements = Vec::new();

                            // Find an existing entry that starts with current_path
                            let found_existing = if let Some(existing_entry) =
                                pathmap.ps.iter().find(|entry| {
                                    if let Some(ExprInstance::EListBody(existing_list)) =
                                        &entry.exprs.first().and_then(|e| e.expr_instance.as_ref())
                                    {
                                        if existing_list.ps.len() < zipper.current_path.len() {
                                            return false;
                                        }
                                        // Check if the entry actually starts with current_path
                                        use models::rust::pathmap_integration::par_to_path;
                                        let entry_segments = par_to_path(entry);
                                        entry_segments.starts_with(&zipper.current_path)
                                    } else {
                                        false
                                    }
                                }) {
                                if let Some(ExprInstance::EListBody(existing_list)) =
                                    &existing_entry
                                        .exprs
                                        .first()
                                        .and_then(|e| e.expr_instance.as_ref())
                                {
                                    // Take first N elements where N = current_path length
                                    absolute_elements.extend(
                                        existing_list.ps[..zipper.current_path.len()].to_vec(),
                                    );
                                }
                                true
                            } else {
                                false
                            };

                            // If no existing entry found, reconstruct Par elements from current_path bytes
                            if !found_existing {
                                use models::rust::path_map_encoder::SExpr;
                                for segment_bytes in &zipper.current_path {
                                    // Decode the S-expr bytes to extract the string
                                    if let Ok(sexpr) = SExpr::decode(segment_bytes) {
                                        if let SExpr::Symbol(mut s) = sexpr {
                                            // Strip quotes if present (S-expr includes them for string literals)
                                            if s.starts_with('"')
                                                && s.ends_with('"')
                                                && s.len() >= 2
                                            {
                                                s = s[1..s.len() - 1].to_string();
                                            }
                                            absolute_elements.push(new_gstring_par(
                                                s,
                                                vec![],
                                                false,
                                            ));
                                        }
                                    }
                                }
                            }

                            // Create the Par for current_path
                            let current_path_par = Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EListBody(
                                    models::rhoapi::EList {
                                        ps: absolute_elements,
                                        locally_free: vec![],
                                        connective_used: false,
                                        remainder: None,
                                    },
                                )),
                            }]);

                            rholang_pathmap.insert(key, current_path_par);
                        }

                        // Step 4: Convert back to EPathMap
                        let result_pathmap = PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                            &rholang_pathmap,
                            pathmap_result.connective_used,
                            &pathmap_result.locally_free,
                            None,
                        );

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(result_pathmap)),
                        })
                    }

                    // Error cases
                    (ExprInstance::EZipperBody(zipper), _) if !zipper.is_write_zipper => {
                        Err(InterpreterError::MethodNotDefined {
                            method: String::from("setSubtrie (requires write zipper)"),
                            other_type: "read zipper".to_string(),
                        })
                    }
                    (other, _) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("setSubtrie"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for SetSubtrieMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("setSubtrie"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let source_par = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.set_subtrie(&base_expr, &source_par)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(SetSubtrieMethod { outer: self })
    }

    fn remove_leaf_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct RemoveLeafMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> RemoveLeafMethod<'a> {
            fn remove_leaf(&self, base_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        // Extract pathmap from zipper
                        let pathmap = zipper.pathmap.expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let mut rholang_pathmap = pathmap_result.map;

                        // Build key from current_path
                        let key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        // Remove value at this path
                        rholang_pathmap.remove(&key);

                        // Convert back to EPathMap
                        let result_pathmap = PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                            &rholang_pathmap,
                            pathmap_result.connective_used,
                            &pathmap_result.locally_free,
                            None,
                        );

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(result_pathmap)),
                        })
                    }
                    ExprInstance::EPathmapBody(mut pathmap) => {
                        // Remove value at current position (root)
                        pathmap.ps.pop();
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(pathmap)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("removeLeaf"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for RemoveLeafMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("removeLeaf"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer.metering.reserve_primitive(remove_cost())?;
                let result = self.remove_leaf(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(RemoveLeafMethod { outer: self })
    }

    fn remove_branches_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct RemoveBranchesMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> RemoveBranchesMethod<'a> {
            fn remove_branches(&self, base_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        // Extract pathmap from zipper
                        let pathmap = zipper.pathmap.expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let mut rholang_pathmap = pathmap_result.map;

                        // Build prefix key from current_path
                        let prefix_key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        // Remove all branches with this prefix
                        // Collect keys to remove (can't modify while iterating)
                        let keys_to_remove: Vec<Vec<u8>> = rholang_pathmap
                            .iter()
                            .filter_map(|(key, _)| {
                                if key.starts_with(&prefix_key) && key.len() > prefix_key.len() {
                                    Some(key.clone())
                                } else {
                                    None
                                }
                            })
                            .collect();

                        // Remove the collected keys
                        for key in keys_to_remove {
                            rholang_pathmap.remove(&key);
                        }

                        // Convert back to EPathMap
                        let result_pathmap = PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                            &rholang_pathmap,
                            pathmap_result.connective_used,
                            &pathmap_result.locally_free,
                            None,
                        );

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(result_pathmap)),
                        })
                    }
                    ExprInstance::EPathmapBody(pathmap) => {
                        // Remove all branches below current position (root = remove everything)
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                models::rhoapi::EPathMap {
                                    ps: vec![],
                                    locally_free: pathmap.locally_free,
                                    connective_used: pathmap.connective_used,
                                    remainder: pathmap.remainder,
                                },
                            )),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("removeBranches"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for RemoveBranchesMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("removeBranches"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer.metering.reserve_primitive(remove_cost())?;
                let result = self.remove_branches(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(RemoveBranchesMethod { outer: self })
    }

    fn graft_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GraftMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> GraftMethod<'a> {
            fn graft(
                &self,
                base_expr: &Expr,
                source_expr: &Expr,
            ) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    source_expr.expr_instance.clone().unwrap(),
                ) {
                    // Both are zippers
                    (
                        ExprInstance::EZipperBody(dest_zipper),
                        ExprInstance::EZipperBody(source_zipper),
                    ) => {
                        let mut dest_pathmap =
                            dest_zipper.pathmap.expect("dest zipper pathmap was None");
                        let source_pathmap = source_zipper
                            .pathmap
                            .expect("source zipper pathmap was None");

                        // Graft: copy subtrie from source to destination
                        dest_pathmap.ps.extend(source_pathmap.ps);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(dest_pathmap)),
                        })
                    }
                    // Destination is zipper, source is PathMap
                    (
                        ExprInstance::EZipperBody(dest_zipper),
                        ExprInstance::EPathmapBody(source_pathmap),
                    ) => {
                        let mut dest_pathmap =
                            dest_zipper.pathmap.expect("dest zipper pathmap was None");

                        // Graft: copy subtrie from source to destination
                        dest_pathmap.ps.extend(source_pathmap.ps);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(dest_pathmap)),
                        })
                    }
                    // Destination is PathMap, source is zipper
                    (
                        ExprInstance::EPathmapBody(mut dest_pathmap),
                        ExprInstance::EZipperBody(source_zipper),
                    ) => {
                        let source_pathmap = source_zipper
                            .pathmap
                            .expect("source zipper pathmap was None");

                        // Graft: copy subtrie from source to destination
                        dest_pathmap.ps.extend(source_pathmap.ps);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(dest_pathmap)),
                        })
                    }
                    // Both are PathMaps (existing case)
                    (
                        ExprInstance::EPathmapBody(mut dest_pathmap),
                        ExprInstance::EPathmapBody(source_pathmap),
                    ) => {
                        // Graft: copy subtrie from source to destination
                        dest_pathmap.ps.extend(source_pathmap.ps);
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(dest_pathmap)),
                        })
                    }
                    (other, _) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("graft"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for GraftMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("graft"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let source_expr = self.outer.eval_single_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.graft(&base_expr, &source_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(GraftMethod { outer: self })
    }

    fn join_into_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct JoinIntoMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> JoinIntoMethod<'a> {
            fn join_into(
                &self,
                base_expr: &Expr,
                source_expr: &Expr,
            ) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    source_expr.expr_instance.clone().unwrap(),
                ) {
                    // Both are zippers
                    (
                        ExprInstance::EZipperBody(base_zipper),
                        ExprInstance::EZipperBody(source_zipper),
                    ) => {
                        let base_pathmap =
                            base_zipper.pathmap.expect("base zipper pathmap was None");
                        let source_pathmap = source_zipper
                            .pathmap
                            .expect("source zipper pathmap was None");

                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let source_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&source_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(
                                source_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.join(&source_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used || source_rmap.connective_used,
                                    &union(base_rmap.locally_free, source_rmap.locally_free),
                                    None,
                                ),
                            )),
                        })
                    }
                    // Base is zipper, source is PathMap
                    (
                        ExprInstance::EZipperBody(base_zipper),
                        ExprInstance::EPathmapBody(source_pathmap),
                    ) => {
                        let base_pathmap =
                            base_zipper.pathmap.expect("base zipper pathmap was None");

                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let source_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&source_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(
                                source_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.join(&source_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used || source_rmap.connective_used,
                                    &union(base_rmap.locally_free, source_rmap.locally_free),
                                    None,
                                ),
                            )),
                        })
                    }
                    // Base is PathMap, source is zipper
                    (
                        ExprInstance::EPathmapBody(base_pathmap),
                        ExprInstance::EZipperBody(source_zipper),
                    ) => {
                        let source_pathmap = source_zipper
                            .pathmap
                            .expect("source zipper pathmap was None");

                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let source_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&source_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(
                                source_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.join(&source_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used || source_rmap.connective_used,
                                    &union(base_rmap.locally_free, source_rmap.locally_free),
                                    None,
                                ),
                            )),
                        })
                    }
                    // Both are PathMaps (existing case)
                    (
                        ExprInstance::EPathmapBody(base_pathmap),
                        ExprInstance::EPathmapBody(source_pathmap),
                    ) => {
                        // JoinInto: union-merge subtries
                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        let source_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&source_pathmap);

                        self.outer
                            .metering
                            .reserve_incremental_primitive(union_cost(
                                source_pathmap.ps.len() as i64
                            ))?;
                        let result_map = base_rmap.map.join(&source_rmap.map);

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(
                                PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                                    &result_map,
                                    base_rmap.connective_used || source_rmap.connective_used,
                                    &union(base_rmap.locally_free, source_rmap.locally_free),
                                    None,
                                ),
                            )),
                        })
                    }
                    (other, _) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("joinInto"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for JoinIntoMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("joinInto"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let source_expr = self.outer.eval_single_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.join_into(&base_expr, &source_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(JoinIntoMethod { outer: self })
    }

    fn at_path_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AtPathMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> AtPathMethod<'a> {
            fn at_path(&self, base_expr: &Expr, path_par: &Par) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        use models::rust::pathmap_integration::par_to_path;

                        // Get PathMap from zipper
                        let pathmap = zipper.pathmap.expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Combine current_path with requested path
                        let path_segments = par_to_path(path_par);
                        let mut full_path = zipper.current_path.clone();
                        full_path.extend(path_segments);

                        // Build key from full path
                        let key: Vec<u8> = full_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        // Get value at this path
                        match rholang_pathmap.get(&key) {
                            Some(val) => Ok(val.clone()),
                            None => Ok(Par::default()), // Return Nil if not found
                        }
                    }
                    ExprInstance::EPathmapBody(pathmap) => {
                        use models::rust::pathmap_integration::par_to_path;

                        // Get value at path from PathMap root
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        let path_segments = par_to_path(path_par);
                        let key: Vec<u8> = path_segments
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        match rholang_pathmap.get(&key) {
                            Some(val) => Ok(val.clone()),
                            None => Ok(Par::default()), // Return Nil if not found
                        }
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("atPath"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for AtPathMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("atPath"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let path_par = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                self.at_path(&base_expr, &path_par)
            }
        }

        Box::new(AtPathMethod { outer: self })
    }

    fn path_exists_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct PathExistsMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> PathExistsMethod<'a> {
            fn path_exists(&self, base_expr: &Expr) -> Result<bool, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        // Get PathMap from zipper
                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Build key from current_path
                        let key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        // Check if path exists (either has value or has children)
                        if key.is_empty() {
                            // Root always exists if PathMap is not empty
                            Ok(!pathmap.ps.is_empty())
                        } else {
                            // Check if exact path or any path with this prefix exists
                            Ok(rholang_pathmap.iter().any(|(k, _)| k.starts_with(&key)))
                        }
                    }
                    ExprInstance::EPathmapBody(pathmap) => {
                        // For PathMap at root, it exists if not empty
                        Ok(!pathmap.ps.is_empty())
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("pathExists"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for PathExistsMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("pathExists"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.path_exists(&base_expr)?;

                // Return as GBool
                Ok(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::GBool(result)),
                }]))
            }
        }

        Box::new(PathExistsMethod { outer: self })
    }

    fn create_path_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct CreatePathMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> CreatePathMethod<'a> {
            fn create_path(
                &self,
                base_expr: &Expr,
                path_par: &Par,
            ) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) if zipper.is_write_zipper => {
                        use models::rust::pathmap_integration::par_to_path;

                        // Get PathMap from zipper
                        let pathmap = zipper.pathmap.expect("zipper pathmap was None");

                        // Parse requested path to validate format
                        let _path_segments = par_to_path(path_par);

                        // Combine with current path
                        let _ = zipper.current_path.clone(); // Use for future implementation

                        // Create path structure by ensuring intermediate nodes exist
                        // We don't set values, just ensure the path structure exists
                        // In a trie, paths are implicitly created when you add values
                        // Since we want to create structure without values, we'll just
                        // return the PathMap as-is (the structure will be created when needed)
                        // Alternatively, we could insert empty markers but that changes semantics

                        // For now, just return the PathMap unchanged
                        // This is a no-op but validates the path format
                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(pathmap)),
                        })
                    }
                    ExprInstance::EZipperBody(_) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("createPath (requires write zipper)"),
                        other_type: "read zipper".to_string(),
                    }),
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("createPath"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for CreatePathMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("createPath"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let path_par = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.create_path(&base_expr, &path_par)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(CreatePathMethod { outer: self })
    }

    fn prune_path_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct PrunePathMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> PrunePathMethod<'a> {
            fn prune_path(&self, base_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) if zipper.is_write_zipper => {
                        // Get PathMap from zipper
                        let pathmap = zipper.pathmap.expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let mut rholang_pathmap = pathmap_result.map;

                        // Build key from current_path
                        let prefix_key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF); // separator
                                s
                            })
                            .collect();

                        // Remove all entries at and below this path
                        let keys_to_remove: Vec<Vec<u8>> = rholang_pathmap
                            .iter()
                            .filter_map(|(key, _)| {
                                if key.starts_with(&prefix_key) {
                                    Some(key.clone())
                                } else {
                                    None
                                }
                            })
                            .collect();

                        for key in keys_to_remove {
                            rholang_pathmap.remove(&key);
                        }

                        // Convert back to EPathMap
                        let result_pathmap = PathMapCrateTypeMapper::rholang_pathmap_to_e_pathmap(
                            &rholang_pathmap,
                            pathmap_result.connective_used,
                            &pathmap_result.locally_free,
                            None,
                        );

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EPathmapBody(result_pathmap)),
                        })
                    }
                    ExprInstance::EZipperBody(_) => Err(InterpreterError::MethodNotDefined {
                        method: String::from("prunePath (requires write zipper)"),
                        other_type: "read zipper".to_string(),
                    }),
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("prunePath"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for PrunePathMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("prunePath"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer.metering.reserve_primitive(remove_cost())?;
                let result = self.prune_path(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(PrunePathMethod { outer: self })
    }

    fn reset_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ResetMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ResetMethod<'a> {
            fn reset(&self, base_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        // Reset to root by clearing current_path
                        zipper.current_path = vec![];

                        Ok(Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                        })
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("reset"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for ResetMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("reset"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let result = self.reset(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(ResetMethod { outer: self })
    }

    fn ascend_one_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AscendOneMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> AscendOneMethod<'a> {
            fn ascend_one(&self, base_expr: &Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        // Check if at root
                        if zipper.current_path.is_empty() {
                            // At root, cannot ascend - return Nil
                            return Ok(Par::default());
                        }

                        // Remove last segment from current_path (ascend one level)
                        zipper.current_path.pop();

                        Ok(Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                        }]))
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("ascendOne"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for AscendOneMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("ascendOne"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                self.ascend_one(&base_expr)
            }
        }

        Box::new(AscendOneMethod { outer: self })
    }

    fn ascend_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AscendMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> AscendMethod<'a> {
            fn ascend(&self, base_expr: &Expr, steps_par: &Par) -> Result<Par, InterpreterError> {
                // Extract integer from Par
                let steps = match steps_par
                    .exprs
                    .first()
                    .and_then(|e| e.expr_instance.as_ref())
                {
                    Some(ExprInstance::GInt(n)) => *n,
                    _ => {
                        return Err(InterpreterError::MethodNotDefined {
                            method: String::from("ascend (requires integer argument)"),
                            other_type: "non-integer".to_string(),
                        })
                    }
                };

                if steps < 0 {
                    return Err(InterpreterError::MethodNotDefined {
                        method: String::from("ascend (steps must be non-negative)"),
                        other_type: format!("negative: {}", steps),
                    });
                }

                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        // Remove up to 'steps' segments, cap at root
                        let depth = zipper.current_path.len();
                        let actual_steps = std::cmp::min(steps as usize, depth);

                        // Remove segments from end
                        for _ in 0..actual_steps {
                            zipper.current_path.pop();
                        }

                        Ok(Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                        }]))
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("ascend"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for AscendMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("ascend"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let steps_par = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                self.ascend(&base_expr, &steps_par)
            }
        }

        Box::new(AscendMethod { outer: self })
    }

    fn child_count_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ChildCountMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ChildCountMethod<'a> {
            fn child_count(&self, base_expr: &Expr) -> Result<i64, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(zipper) => {
                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Build prefix from current_path
                        let prefix_key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF);
                                s
                            })
                            .collect();

                        // Find all unique immediate children
                        let mut children: Vec<Vec<u8>> = Vec::new();

                        for (key, _) in rholang_pathmap.iter() {
                            if key.starts_with(&prefix_key) && key.len() > prefix_key.len() {
                                // Extract first segment after prefix
                                let remaining = &key[prefix_key.len()..];
                                if let Some(pos) = remaining.iter().position(|&b| b == 0xFF) {
                                    let segment = remaining[..pos].to_vec();
                                    children.push(segment);
                                }
                            }
                        }

                        // Deduplicate
                        children.sort();
                        children.dedup();

                        Ok(children.len() as i64)
                    }
                    ExprInstance::EPathmapBody(pathmap) => {
                        // For PathMap at root, count top-level paths
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        let mut children: Vec<Vec<u8>> = Vec::new();

                        for (key, _) in rholang_pathmap.iter() {
                            // Extract first segment
                            if let Some(pos) = key.iter().position(|&b| b == 0xFF) {
                                let segment = key[..pos].to_vec();
                                children.push(segment);
                            }
                        }

                        children.sort();
                        children.dedup();

                        Ok(children.len() as i64)
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("childCount"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for ChildCountMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("childCount"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                let count = self.child_count(&base_expr)?;

                Ok(Par::default().with_exprs(vec![Expr {
                    expr_instance: Some(ExprInstance::GInt(count)),
                }]))
            }
        }

        Box::new(ChildCountMethod { outer: self })
    }

    fn descend_first_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DescendFirstMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> DescendFirstMethod<'a> {
            fn descend_first(&self, base_expr: &Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Build prefix from current_path
                        let prefix_key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF);
                                s
                            })
                            .collect();

                        // Find all unique immediate children
                        let mut children: Vec<Vec<u8>> = Vec::new();

                        for (key, _) in rholang_pathmap.iter() {
                            if key.starts_with(&prefix_key) && key.len() > prefix_key.len() {
                                // Extract first segment after prefix
                                let remaining = &key[prefix_key.len()..];
                                if let Some(pos) = remaining.iter().position(|&b| b == 0xFF) {
                                    let segment = remaining[..pos].to_vec();
                                    children.push(segment);
                                }
                            }
                        }

                        // Sort and deduplicate for deterministic ordering
                        children.sort();
                        children.dedup();

                        // Get first child
                        if let Some(first_child) = children.first() {
                            zipper.current_path.push(first_child.clone());
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                            }]))
                        } else {
                            // No children, return Nil
                            Ok(Par::default())
                        }
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("descendFirst"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for DescendFirstMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("descendFirst"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                self.descend_first(&base_expr)
            }
        }

        Box::new(DescendFirstMethod { outer: self })
    }

    fn descend_indexed_branch_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DescendIndexedBranchMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> DescendIndexedBranchMethod<'a> {
            fn descend_indexed(
                &self,
                base_expr: &Expr,
                idx_par: &Par,
            ) -> Result<Par, InterpreterError> {
                // Extract integer index
                let idx = match idx_par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
                    Some(ExprInstance::GInt(n)) => *n,
                    _ => {
                        return Err(InterpreterError::MethodNotDefined {
                            method: String::from(
                                "descendIndexedBranch (requires integer argument)",
                            ),
                            other_type: "non-integer".to_string(),
                        })
                    }
                };

                if idx < 0 {
                    // Negative index, return Nil
                    return Ok(Par::default());
                }

                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Build prefix from current_path
                        let prefix_key: Vec<u8> = zipper
                            .current_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF);
                                s
                            })
                            .collect();

                        // Find all unique immediate children
                        let mut children: Vec<Vec<u8>> = Vec::new();

                        for (key, _) in rholang_pathmap.iter() {
                            if key.starts_with(&prefix_key) && key.len() > prefix_key.len() {
                                // Extract first segment after prefix
                                let remaining = &key[prefix_key.len()..];
                                if let Some(pos) = remaining.iter().position(|&b| b == 0xFF) {
                                    let segment = remaining[..pos].to_vec();
                                    children.push(segment);
                                }
                            }
                        }

                        // Sort and deduplicate for deterministic ordering
                        children.sort();
                        children.dedup();

                        // Get child at index
                        if let Some(child) = children.get(idx as usize) {
                            zipper.current_path.push(child.clone());
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                            }]))
                        } else {
                            // Index out of bounds, return Nil
                            Ok(Par::default())
                        }
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("descendIndexedBranch"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for DescendIndexedBranchMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("descendIndexedBranch"),
                        expected: 1,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let idx_par = self.outer.eval_expr(&args[0], env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                self.descend_indexed(&base_expr, &idx_par)
            }
        }

        Box::new(DescendIndexedBranchMethod { outer: self })
    }

    fn to_next_sibling_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToNextSiblingMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ToNextSiblingMethod<'a> {
            fn to_next_sibling(&self, base_expr: &Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        // Check if at root (no siblings at root)
                        if zipper.current_path.is_empty() {
                            return Ok(Par::default());
                        }

                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Get parent path and current segment
                        let current_segment = zipper.current_path.last().unwrap().clone();
                        let parent_path = &zipper.current_path[..zipper.current_path.len() - 1];
                        let parent_key: Vec<u8> = parent_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF);
                                s
                            })
                            .collect();

                        // Find all siblings (children of parent)
                        let mut siblings: Vec<Vec<u8>> = Vec::new();

                        for (key, _) in rholang_pathmap.iter() {
                            if key.starts_with(&parent_key) && key.len() > parent_key.len() {
                                let remaining = &key[parent_key.len()..];
                                if let Some(pos) = remaining.iter().position(|&b| b == 0xFF) {
                                    let segment = remaining[..pos].to_vec();
                                    siblings.push(segment);
                                }
                            }
                        }

                        // Sort and deduplicate for deterministic ordering
                        siblings.sort();
                        siblings.dedup();

                        // Find current position and get next
                        if let Some(current_idx) =
                            siblings.iter().position(|s| s == &current_segment)
                        {
                            if current_idx + 1 < siblings.len() {
                                // Replace current segment with next sibling
                                zipper.current_path.pop();
                                zipper.current_path.push(siblings[current_idx + 1].clone());
                                Ok(Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                                }]))
                            } else {
                                // No next sibling, return Nil
                                Ok(Par::default())
                            }
                        } else {
                            // Current not found (shouldn't happen), return Nil
                            Ok(Par::default())
                        }
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("toNextSibling"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for ToNextSiblingMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("toNextSibling"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                self.to_next_sibling(&base_expr)
            }
        }

        Box::new(ToNextSiblingMethod { outer: self })
    }

    fn to_prev_sibling_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToPrevSiblingMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ToPrevSiblingMethod<'a> {
            fn to_prev_sibling(&self, base_expr: &Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EZipperBody(mut zipper) => {
                        // Check if at root (no siblings at root)
                        if zipper.current_path.is_empty() {
                            return Ok(Par::default());
                        }

                        let pathmap = zipper.pathmap.as_ref().expect("zipper pathmap was None");
                        let pathmap_result =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(pathmap);
                        let rholang_pathmap = pathmap_result.map;

                        // Get parent path and current segment
                        let current_segment = zipper.current_path.last().unwrap().clone();
                        let parent_path = &zipper.current_path[..zipper.current_path.len() - 1];
                        let parent_key: Vec<u8> = parent_path
                            .iter()
                            .flat_map(|seg| {
                                let mut s = seg.clone();
                                s.push(0xFF);
                                s
                            })
                            .collect();

                        // Find all siblings (children of parent)
                        let mut siblings: Vec<Vec<u8>> = Vec::new();

                        for (key, _) in rholang_pathmap.iter() {
                            if key.starts_with(&parent_key) && key.len() > parent_key.len() {
                                let remaining = &key[parent_key.len()..];
                                if let Some(pos) = remaining.iter().position(|&b| b == 0xFF) {
                                    let segment = remaining[..pos].to_vec();
                                    siblings.push(segment);
                                }
                            }
                        }

                        // Sort and deduplicate for deterministic ordering
                        siblings.sort();
                        siblings.dedup();

                        // Find current position and get previous
                        if let Some(current_idx) =
                            siblings.iter().position(|s| s == &current_segment)
                        {
                            if current_idx > 0 {
                                // Replace current segment with previous sibling
                                zipper.current_path.pop();
                                zipper.current_path.push(siblings[current_idx - 1].clone());
                                Ok(Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(ExprInstance::EZipperBody(zipper)),
                                }]))
                            } else {
                                // No previous sibling, return Nil
                                Ok(Par::default())
                            }
                        } else {
                            // Current not found (shouldn't happen), return Nil
                            Ok(Par::default())
                        }
                    }
                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("toPrevSibling"),
                        other_type: get_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for ToPrevSiblingMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("toPrevSibling"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                self.outer
                    .metering
                    .reserve_incremental_primitive(union_cost(1))?;
                self.to_prev_sibling(&base_expr)
            }
        }

        Box::new(ToPrevSiblingMethod { outer: self })
    }

    // ============ END ZIPPER METHODS ============

    fn add_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AddMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> AddMethod<'a> {
            fn add(&self, base_expr: Expr, par: Par) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::ESetBody(mut eset) => {
                            ParSetTypeMapper::insert(&mut eset.ps, &par);

                            Ok(Expr {
                                expr_instance: Some(ExprInstance::ESetBody(ESet {
                                    ps: eset.ps,
                                    connective_used: eset.connective_used || par.connective_used,
                                    locally_free: union(eset.locally_free, par.locally_free),
                                    remainder: None,
                                })),
                            })
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("add"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("add"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for AddMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("add"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let element = self.outer.eval_expr(&args[0], env)?;
                    self.outer.metering.reserve_primitive(add_cost())?;
                    let result = self.add(base_expr, element)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(AddMethod { outer: self })
    }

    fn delete_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DeleteMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> DeleteMethod<'a> {
            fn delete(&self, base_expr: Expr, par: Par) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::ESetBody(mut eset) => {
                            ParSetTypeMapper::remove(&mut eset.ps, &par);

                            Ok(Expr {
                                expr_instance: Some(ExprInstance::ESetBody(ESet {
                                    ps: eset.ps,
                                    connective_used: eset.connective_used || par.connective_used,
                                    locally_free: union(eset.locally_free, par.locally_free),
                                    remainder: None,
                                })),
                            })
                        }

                        ExprInstance::EMapBody(mut emap) => {
                            ParMapTypeMapper::remove(&mut emap.kvs, &par);

                            Ok(Expr {
                                expr_instance: Some(ExprInstance::EMapBody(EMap {
                                    kvs: emap.kvs,
                                    connective_used: emap.connective_used || par.connective_used,
                                    locally_free: union(emap.locally_free, par.locally_free),
                                    remainder: None,
                                })),
                            })
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("delete"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("delete"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for DeleteMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("delete"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let element = self.outer.eval_expr(&args[0], env)?;
                    //TODO(mateusz.gorski): think whether deletion of an element from the collection should dependent on the collection type/size - OLD
                    self.outer.metering.reserve_primitive(remove_cost())?;
                    let result = self.delete(base_expr, element)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(DeleteMethod { outer: self })
    }

    fn contains_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ContainsMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ContainsMethod<'a> {
            fn contains(&self, base_expr: Expr, par: Par) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::ESetBody(eset) => Ok(Expr {
                            expr_instance: Some(ExprInstance::GBool(ParSetTypeMapper::contains(
                                &eset, &par,
                            ))),
                        }),

                        ExprInstance::EMapBody(emap) => Ok(Expr {
                            expr_instance: Some(ExprInstance::GBool(
                                ParMapTypeMapper::contains_key(&emap, &par),
                            )),
                        }),

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("contains"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("contains"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for ContainsMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("contains"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let element = self.outer.eval_expr(&args[0], env)?;
                    self.outer.metering.reserve_primitive(lookup_cost())?;
                    let result = self.contains(base_expr, element)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(ContainsMethod { outer: self })
    }

    fn get_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> GetMethod<'a> {
            fn get(&self, base_expr: Expr, key: Par) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        // `get` answers Nil for a missing key.
                        ExprInstance::EMapBody(emap) => {
                            Ok(ParMapTypeMapper::lookup(&emap, &key).unwrap_or_default())
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("get"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("get"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for GetMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("get"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let key = self.outer.eval_expr(&args[0], env)?;
                    self.outer.metering.reserve_primitive(lookup_cost())?;
                    let result = self.get(base_expr, key)?;
                    Ok(result)
                }
            }
        }

        Box::new(GetMethod { outer: self })
    }

    fn get_or_else_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetOrElseMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> GetOrElseMethod<'a> {
            fn get_or_else(
                &self,
                base_expr: Expr,
                key: Par,
                default: Par,
            ) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::EMapBody(emap) => {
                            Ok(ParMapTypeMapper::lookup(&emap, &key).unwrap_or(default))
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("get_or_else"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("get_or_else"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for GetOrElseMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 2 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("get_or_else"),
                        expected: 2,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let key = self.outer.eval_expr(&args[0], env)?;
                    let default = self.outer.eval_expr(&args[1], env)?;
                    self.outer.metering.reserve_primitive(lookup_cost())?;
                    let result = self.get_or_else(base_expr, key, default)?;
                    Ok(result)
                }
            }
        }

        Box::new(GetOrElseMethod { outer: self })
    }

    fn set_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SetMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> SetMethod<'a> {
            fn set(&self, base_expr: Expr, key: Par, value: Par) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::EMapBody(mut emap) => {
                            ParMapTypeMapper::insert(&mut emap.kvs, &key, &value);

                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EMapBody(
                                    ParMapTypeMapper::canonical_emap(emap.kvs),
                                )),
                            }]))
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("set"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("set"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for SetMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 2 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("set"),
                        expected: 2,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let key = self.outer.eval_expr(&args[0], env)?;
                    let value = self.outer.eval_expr(&args[1], env)?;
                    self.outer.metering.reserve_primitive(add_cost())?;
                    let result = self.set(base_expr, key, value)?;
                    Ok(result)
                }
            }
        }

        Box::new(SetMethod { outer: self })
    }

    fn keys_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct KeysMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> KeysMethod<'a> {
            fn keys(&self, base_expr: Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        // A canonical map's keys are distinct and in canonical
                        // set order: sets and maps sort by the same score.
                        ExprInstance::EMapBody(emap) => {
                            let keys: Vec<Par> = emap
                                .kvs
                                .into_iter()
                                .map(|kv| kv.key.expect("EMap entry has a key"))
                                .collect();
                            let locally_free = keys
                                .iter()
                                .fold(Vec::new(), |acc, key| union(acc, key.locally_free.clone()));
                            let connective_used = keys.iter().any(|key| key.connective_used);

                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::ESetBody(ESet {
                                    ps: keys,
                                    locally_free,
                                    connective_used,
                                    remainder: None,
                                })),
                            }]))
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("keys"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("keys"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for KeysMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("keys"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    self.outer.metering.reserve_primitive(keys_method_cost())?;
                    let result = self.keys(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(KeysMethod { outer: self })
    }

    fn size_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SizeMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> SizeMethod<'a> {
            fn size(&self, base_expr: Expr) -> Result<(i64, Par), InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::EMapBody(emap) => {
                            let size = emap.kvs.len() as i64;
                            Ok((size, new_gint_par(size, Vec::new(), false)))
                        }

                        ExprInstance::ESetBody(eset) => {
                            let size = eset.ps.len() as i64;
                            Ok((size, new_gint_par(size, Vec::new(), false)))
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("size"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("size"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for SizeMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("size"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let result = self.size(base_expr)?;
                    self.outer
                        .metering
                        .reserve_incremental_primitive(size_method_cost(result.0))?;
                    Ok(result.1)
                }
            }
        }

        Box::new(SizeMethod { outer: self })
    }

    fn length_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct LengthMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> LengthMethod<'a> {
            fn length(&self, base_expr: Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::GString(string) => Ok(new_gint_expr(string.len() as i64)),

                        ExprInstance::GByteArray(bytes) => Ok(new_gint_expr(bytes.len() as i64)),

                        ExprInstance::EListBody(elist) => Ok(new_gint_expr(elist.ps.len() as i64)),

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("length"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("length"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for LengthMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("length"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    self.outer
                        .metering
                        .reserve_primitive(length_method_cost())?;
                    let result = self.length(base_expr)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(LengthMethod { outer: self })
    }

    fn to_bigint_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToBigIntMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> Method for ToBigIntMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    return Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("toBigInt"),
                        expected: 0,
                        actual: args.len(),
                    });
                }
                let base_expr = self.outer.eval_single_expr(&p, env)?;
                let result = match base_expr.expr_instance {
                    Some(ExprInstance::GInt(v)) => {
                        new_gbigint_expr(bigint_to_bytes(&num_bigint::BigInt::from(v)))
                    }
                    Some(ExprInstance::GBigInt(bytes)) => new_gbigint_expr(bytes),
                    Some(other) => {
                        return Err(InterpreterError::MethodNotDefined {
                            method: String::from("toBigInt"),
                            other_type: get_type(other),
                        })
                    }
                    None => {
                        return Err(InterpreterError::MethodNotDefined {
                            method: String::from("toBigInt"),
                            other_type: String::from("None"),
                        })
                    }
                };
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(ToBigIntMethod { outer: self })
    }

    fn slice_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SliceMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> SliceMethod<'a> {
            fn slice(
                &self,
                base_expr: Expr,
                from: usize,
                until: usize,
            ) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::GString(string) => Ok(new_gstring_par(
                            if from <= until && until <= string.len() {
                                string[from..until].to_string()
                            } else {
                                "".to_string()
                            },
                            Vec::new(),
                            false,
                        )),

                        ExprInstance::EListBody(elist) => Ok(new_elist_par(
                            if from <= until && until <= elist.ps.len() {
                                elist.ps[from..until].to_vec()
                            } else {
                                vec![]
                            },
                            elist.locally_free,
                            elist.connective_used,
                            elist.remainder,
                            Vec::new(),
                            false,
                        )),

                        ExprInstance::GByteArray(bytes) => {
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::GByteArray(
                                    if from <= until && until <= bytes.len() {
                                        bytes[from..until].to_vec()
                                    } else {
                                        vec![]
                                    },
                                )),
                            }]))
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("slice"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("slice"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for SliceMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 2 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("slice"),
                        expected: 2,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let from_arg = self.outer.eval_to_i64(&args[0], env)?;
                    let to_arg = self.outer.eval_to_i64(&args[1], env)?;
                    let from = from_arg.max(0) as usize;
                    let until = to_arg.max(0) as usize;
                    self.outer
                        .metering
                        .reserve_incremental_primitive(slice_cost(until as i64))?;
                    let result = self.slice(base_expr, from, until)?;
                    Ok(result)
                }
            }
        }

        Box::new(SliceMethod { outer: self })
    }

    fn take_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct TakeMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> TakeMethod<'a> {
            fn take(&self, base_expr: Expr, n: usize) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::EListBody(elist) => Ok(new_elist_par(
                            elist.ps.into_iter().take(n).collect(),
                            elist.locally_free,
                            elist.connective_used,
                            elist.remainder,
                            Vec::new(),
                            false,
                        )),

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("take"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("take"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for TakeMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if args.len() != 1 {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("take"),
                        expected: 1,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let n_arg = self.outer.eval_to_i64(&args[0], env)?;
                    let n = n_arg.max(0) as usize;
                    self.outer
                        .metering
                        .reserve_incremental_primitive(take_cost(n as i64))?;
                    let result = self.take(base_expr, n)?;
                    Ok(result)
                }
            }
        }

        Box::new(TakeMethod { outer: self })
    }

    fn to_list_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToListMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ToListMethod<'a> {
            fn to_list(&self, base_expr: Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::EListBody(elist) => {
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EListBody(elist)),
                            }]))
                        }

                        ExprInstance::ESetBody(eset) => {
                            self.outer
                                .metering
                                .reserve_incremental_primitive(
                                    to_list_cost(eset.ps.len() as i64),
                                )?;

                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EListBody(EList {
                                    ps: eset.ps,
                                    locally_free: Vec::new(),
                                    connective_used: false,
                                    remainder: None,
                                })),
                            }]))
                        }

                        ExprInstance::EMapBody(emap) => {
                            self.outer
                                .metering
                                .reserve_incremental_primitive(to_list_cost(
                                    emap.kvs.len() as i64
                                ))?;

                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EListBody(EList {
                                    ps: emap
                                        .kvs
                                        .into_iter()
                                        .map(|kv| {
                                            Par::default().with_exprs(vec![Expr {
                                                expr_instance: Some(ExprInstance::ETupleBody(
                                                    ETuple {
                                                        ps: vec![
                                                            kv.key.expect("EMap entry has a key"),
                                                            kv.value
                                                                .expect("EMap entry has a value"),
                                                        ],
                                                        locally_free: Vec::new(),
                                                        connective_used: false,
                                                    },
                                                )),
                                            }])
                                        })
                                        .collect(),
                                    locally_free: Vec::new(),
                                    connective_used: false,
                                    remainder: None,
                                })),
                            }]))
                        }

                        ExprInstance::ETupleBody(etuple) => {
                            let ps = etuple.ps;
                            self.outer
                                .metering
                                .reserve_incremental_primitive(to_list_cost(ps.len() as i64))?;

                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::EListBody(EList {
                                    ps,
                                    locally_free: Vec::new(),
                                    connective_used: false,
                                    remainder: None,
                                })),
                            }]))
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("to_list"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("to_list"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for ToListMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("to_list"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let result = self.to_list(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(ToListMethod { outer: self })
    }

    fn to_set_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToSetMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ToSetMethod<'a> {
            fn to_set(&self, base_expr: Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::ESetBody(eset) => Ok(Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(ExprInstance::ESetBody(eset)),
                        }])),

                        ExprInstance::EMapBody(emap) => {
                            let entries = emap
                                .kvs
                                .into_iter()
                                .map(|kv| {
                                    Par::default().with_exprs(vec![Expr {
                                        expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                                            ps: vec![
                                                kv.key.expect("EMap entry has a key"),
                                                kv.value.expect("EMap entry has a value"),
                                            ],
                                            locally_free: Vec::new(),
                                            connective_used: false,
                                        })),
                                    }])
                                })
                                .collect();

                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::ESetBody(ESet {
                                    ps: entries,
                                    connective_used: emap.connective_used,
                                    locally_free: emap.locally_free,
                                    remainder: emap.remainder,
                                })),
                            }]))
                        }

                        ExprInstance::EListBody(elist) => {
                            Ok(Par::default().with_exprs(vec![Expr {
                                expr_instance: Some(ExprInstance::ESetBody(
                                    ParSetTypeMapper::par_set_to_eset(ParSet::new(
                                        elist.ps,
                                        elist.connective_used,
                                        elist.locally_free,
                                        elist.remainder,
                                    )),
                                )),
                            }]))
                        }

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("to_set"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("to_set"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for ToSetMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("to_set"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let result = self.to_set(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(ToSetMethod { outer: self })
    }

    fn to_map_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToMapMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ToMapMethod<'a> {
            fn make_map(
                &self,
                ps: Vec<Par>,
                connective_used: bool,
                locally_free: Vec<u8>,
                remainder: Option<Var>,
            ) -> Result<Par, InterpreterError> {
                let key_pairs: Vec<Option<(Par, Par)>> =
                    ps.into_iter().map(|p| RhoTuple2::unapply(&p)).collect();

                if key_pairs.iter().any(|pair| !pair.is_some()) {
                    Err(InterpreterError::MethodNotDefined {
                        method: String::from("to_map"),
                        other_type: String::from("types except List[(K,V)]"),
                    })
                } else {
                    Ok(new_emap_par(
                        key_pairs
                            .into_iter()
                            .map(|pair| {
                                let (key, value) = pair.unwrap();
                                KeyValuePair {
                                    key: Some(key),
                                    value: Some(value),
                                }
                            })
                            .collect(),
                        locally_free,
                        connective_used,
                        remainder,
                        Vec::new(),
                        false,
                    ))
                }
            }

            fn to_map(&self, base_expr: Expr) -> Result<Par, InterpreterError> {
                match base_expr.expr_instance {
                    Some(expr_instance) => match expr_instance {
                        ExprInstance::EMapBody(emap) => Ok(Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(ExprInstance::EMapBody(emap)),
                        }])),

                        ExprInstance::ESetBody(eset) => self.make_map(
                            eset.ps,
                            eset.connective_used,
                            eset.locally_free,
                            eset.remainder,
                        ),

                        ExprInstance::EListBody(elist) => self.make_map(
                            elist.ps,
                            elist.connective_used,
                            elist.locally_free,
                            elist.remainder,
                        ),

                        other => Err(InterpreterError::MethodNotDefined {
                            method: String::from("to_map"),
                            other_type: get_type(other),
                        }),
                    },

                    None => Err(InterpreterError::MethodNotDefined {
                        method: String::from("to_map"),
                        other_type: String::from("None"),
                    }),
                }
            }
        }

        impl<'a> Method for ToMapMethod<'a> {
            fn apply(
                &self,
                p: Par,
                args: Vec<Par>,
                env: &Env<Par>,
            ) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("to_map"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    let base_expr = self.outer.eval_single_expr(&p, env)?;
                    let result = self.to_map(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(ToMapMethod { outer: self })
    }

    fn to_string_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToStringMethod<'a> {
            outer: &'a ReducerCore,
        }

        impl<'a> ToStringMethod<'a> {
            fn to_string(&self, un: &GUnforgeable) -> Result<Par, InterpreterError> {
                let unf_instance =
                    un.unf_instance
                        .as_ref()
                        .ok_or_else(|| InterpreterError::MethodNotDefined {
                            method: String::from("to_string"),
                            other_type: String::from("None"),
                        })?;

                match unf_instance {
                    UnfInstance::GDeployIdBody(deploy_id) => {
                        Ok(Par::default().with_exprs(vec![Expr {
                            expr_instance: Some(ExprInstance::GString(hex::encode(&deploy_id.sig))),
                        }]))
                    }

                    other => Err(InterpreterError::MethodNotDefined {
                        method: String::from("to_string"),
                        other_type: get_unforgeable_type(other),
                    }),
                }
            }
        }

        impl<'a> Method for ToStringMethod<'a> {
            fn apply(&self, p: Par, args: Vec<Par>, _: &Env<Par>) -> Result<Par, InterpreterError> {
                if !args.is_empty() {
                    Err(InterpreterError::MethodArgumentNumberMismatch {
                        method: String::from("to_map"),
                        expected: 0,
                        actual: args.len(),
                    })
                } else {
                    let un = self.outer.eval_single_unforgeable(&p)?;
                    let result = self.to_string(un)?;
                    Ok(result)
                }
            }
        }

        Box::new(ToStringMethod { outer: self })
    }

    fn method<'a>(&'a self, name: &str) -> Option<Box<dyn Method + 'a>> {
        let method = match name {
            "nth" => self.nth_method(),
            "toByteArray" => self.to_byte_array_method(),
            "hexToBytes" => self.hex_to_bytes_method(),
            "bytesToHex" => self.bytes_to_hex_method(),
            "concatBytes" => self.concat_bytes_method(),
            "validUtf8PrefixLen" => self.valid_utf8_prefix_len_method(),
            "decodeUtf8" => self.decode_utf8_method(),
            "toUtf8Bytes" => self.to_utf8_bytes_method(),
            "union" => self.union_method(),
            "diff" => self.diff_method(),
            "intersection" => self.intersection_method(),
            "restriction" => self.restriction_method(),
            "dropHead" => self.drop_head_method(),
            "run" => self.run_method(),
            "readZipper" => self.read_zipper_method(),
            "readZipperAt" => self.read_zipper_at_method(),
            "writeZipper" => self.write_zipper_method(),
            "writeZipperAt" => self.write_zipper_at_method(),
            "descendTo" => self.descend_to_method(),
            "getLeaf" => self.get_leaf_method(),
            "getSubtrie" => self.get_subtrie_method(),
            "setLeaf" => self.set_leaf_method(),
            "setSubtrie" => self.set_subtrie_method(),
            "removeLeaf" => self.remove_leaf_method(),
            "removeBranches" => self.remove_branches_method(),
            "graft" => self.graft_method(),
            "joinInto" => self.join_into_method(),
            "atPath" => self.at_path_method(),
            "pathExists" => self.path_exists_method(),
            "createPath" => self.create_path_method(),
            "prunePath" => self.prune_path_method(),
            "reset" => self.reset_method(),
            "ascendOne" => self.ascend_one_method(),
            "ascend" => self.ascend_method(),
            "toNextSibling" => self.to_next_sibling_method(),
            "toPrevSibling" => self.to_prev_sibling_method(),
            "descendFirst" => self.descend_first_method(),
            "descendIndexedBranch" => self.descend_indexed_branch_method(),
            "childCount" => self.child_count_method(),
            "add" => self.add_method(),
            "delete" => self.delete_method(),
            "contains" => self.contains_method(),
            "get" => self.get_method(),
            "getOrElse" => self.get_or_else_method(),
            "set" => self.set_method(),
            "keys" => self.keys_method(),
            "size" => self.size_method(),
            "length" => self.length_method(),
            "slice" => self.slice_method(),
            "take" => self.take_method(),
            "toList" => self.to_list_method(),
            "toSet" => self.to_set_method(),
            "toMap" => self.to_map_method(),
            "toString" => self.to_string_method(),
            "toBigInt" => self.to_bigint_method(),
            _ => return None,
        };
        Some(method)
    }

    fn eval_single_expr(&self, p: &Par, env: &Env<Par>) -> Result<Expr, InterpreterError> {
        if !p.sends.is_empty()
            || !p.receives.is_empty()
            || !p.news.is_empty()
            || !p.matches.is_empty()
            || !p.unforgeables.is_empty()
            || !p.bundles.is_empty()
        {
            // Changed by DR-128 (bug 11414): a user failure with the same text.
            // Err(InterpreterError::ReduceError(String::from(
            Err(InterpreterError::ValueTypeError(String::from(
                "Error: parallel or non expression found where expression expected.",
            )))
        } else {
            match p.exprs.as_slice() {
                [e] => Ok(self.eval_expr_to_expr(e, env)?),

                // Changed by DR-128 (bug 11414): a user failure with the same text.
                // _ => Err(InterpreterError::ReduceError(
                _ => Err(InterpreterError::ValueTypeError(
                    "Error: Multiple expressions given.".to_string(),
                )),
            }
        }
    }

    fn eval_single_unforgeable<'a>(
        &self,
        p: &'a Par,
    ) -> Result<&'a GUnforgeable, InterpreterError> {
        if !p.sends.is_empty()
            || !p.receives.is_empty()
            || !p.news.is_empty()
            || !p.matches.is_empty()
            || !p.exprs.is_empty()
            || !p.bundles.is_empty()
        {
            // Changed by DR-128 (bug 11414): a user failure with the same text.
            // Err(InterpreterError::ReduceError(String::from(
            Err(InterpreterError::ValueTypeError(String::from(
                "Error: non unforgeable found where unforgeable expected.",
            )))
        } else {
            match p.unforgeables.as_slice() {
                [e] => Ok(e),

                // Changed by DR-128 (bug 11414): a user failure with the same text.
                // _ => Err(InterpreterError::ReduceError(
                _ => Err(InterpreterError::ValueTypeError(
                    "Error: Multiple unforgeables given.".to_string(),
                )),
            }
        }
    }

    fn eval_to_i64(&self, p: &Par, env: &Env<Par>) -> Result<i64, InterpreterError> {
        if !p.sends.is_empty()
            && !p.receives.is_empty()
            && !p.news.is_empty()
            && !p.matches.is_empty()
            && !p.unforgeables.is_empty()
            && !p.bundles.is_empty()
        {
            // Changed by DR-128 (bug 11414): a user failure with the same text.
            // Err(InterpreterError::ReduceError(String::from(
            Err(InterpreterError::ValueTypeError(String::from(
                "Error: parallel or non expression found where expression expected.",
            )))
        } else {
            match p.exprs.as_slice() {
                [Expr {
                    expr_instance: Some(ExprInstance::GInt(v)),
                }] => Ok(*v),

                [Expr {
                    expr_instance: Some(ExprInstance::EVarBody(EVar { v })),
                }] => {
                    let p = self.eval_var(&unwrap_option_safe(v.clone())?, env)?;
                    self.eval_to_i64(&p, env)
                }

                [e] => {
                    let evaled = self.eval_expr_to_expr(e, env)?;

                    match evaled.expr_instance {
                        Some(expr_instance) => match expr_instance {
                            ExprInstance::GInt(v) => Ok(v),

                            // Changed by DR-128 (bug 11414): a user failure with the same text.
                            // _ => Err(InterpreterError::ReduceError(
                            _ => Err(InterpreterError::ValueTypeError(
                                "Error: expression didn't evaluate to integer.".to_string(),
                            )),
                        },
                        None => Err(InterpreterError::MethodNotDefined {
                            method: String::from("expr_instance"),
                            other_type: String::from("None"),
                        }),
                    }
                }

                // Changed by DR-128 (bug 11414): a user failure with the same text.
                // _ => Err(InterpreterError::ReduceError(
                _ => Err(InterpreterError::ValueTypeError(
                    "Error: Integer expected, or unimplemented expression.".to_string(),
                )),
            }
        }
    }

    fn eval_to_bool(&self, p: &Par, env: &Env<Par>) -> Result<bool, InterpreterError> {
        if !p.sends.is_empty()
            && !p.receives.is_empty()
            && !p.news.is_empty()
            && !p.matches.is_empty()
            && !p.unforgeables.is_empty()
            && !p.bundles.is_empty()
        {
            // Changed by DR-128 (bug 11414): a user failure with the same text.
            // Err(InterpreterError::ReduceError(String::from(
            Err(InterpreterError::ValueTypeError(String::from(
                "Error: parallel or non expression found where expression expected.",
            )))
        } else {
            match p.exprs.as_slice() {
                [Expr {
                    expr_instance: Some(ExprInstance::GBool(b)),
                }] => Ok(*b),

                [Expr {
                    expr_instance: Some(ExprInstance::EVarBody(EVar { v })),
                }] => {
                    let p = self.eval_var(&unwrap_option_safe(v.clone())?, env)?;
                    self.eval_to_bool(&p, env)
                }

                [e] => {
                    let evaled = self.eval_expr_to_expr(e, env)?;

                    match evaled.expr_instance {
                        Some(expr_instance) => match expr_instance {
                            ExprInstance::GBool(b) => Ok(b),

                            // Changed by DR-128 (bug 11414): a user failure with the same text.
                            // _ => Err(InterpreterError::ReduceError(
                            _ => Err(InterpreterError::ValueTypeError(
                                "Error: expression didn't evaluate to boolean.".to_string(),
                            )),
                        },
                        None => Err(InterpreterError::MethodNotDefined {
                            method: String::from("expr_instance"),
                            other_type: String::from("None"),
                        }),
                    }
                }

                // Changed by DR-128 (bug 11414): a user failure with the same text.
                // _ => Err(InterpreterError::ReduceError(
                _ => Err(InterpreterError::ValueTypeError(
                    "Error: Multiple expressions given.".to_string(),
                )),
            }
        }
    }

    fn update_locally_free_par(&self, mut par: Par) -> Par {
        let mut locally_free = Vec::new();

        locally_free = union(
            locally_free,
            par.sends
                .iter()
                .flat_map(|send| send.locally_free.clone())
                .collect(),
        );

        locally_free = union(
            locally_free,
            par.receives
                .iter()
                .flat_map(|receive| receive.locally_free.clone())
                .collect(),
        );

        locally_free = union(
            locally_free,
            par.news
                .iter()
                .flat_map(|new_proc| new_proc.locally_free.clone())
                .collect(),
        );

        locally_free = union(
            locally_free,
            par.exprs
                .iter()
                .flat_map(|expr| expr.locally_free(0))
                .collect(),
        );

        locally_free = union(
            locally_free,
            par.matches
                .iter()
                .flat_map(|match_proc| match_proc.locally_free.clone())
                .collect(),
        );

        locally_free = union(
            locally_free,
            par.bundles
                .iter()
                .flat_map(|bundle_proc| bundle_proc.body.clone().unwrap().locally_free.clone())
                .collect(),
        );

        par.locally_free = locally_free;
        par
    }

    fn update_locally_free_elist(&self, mut elist: EList) -> EList {
        elist.locally_free = elist
            .ps
            .iter()
            .map(|p| p.locally_free.clone())
            .fold(Vec::new(), |acc, locally_free| union(acc, locally_free));

        elist
    }

    fn update_locally_free_etuple(&self, mut etuple: ETuple) -> ETuple {
        etuple.locally_free = etuple
            .ps
            .iter()
            .map(|p| p.locally_free.clone())
            .fold(Vec::new(), |acc, locally_free| union(acc, locally_free));

        etuple
    }

    /**
     * Evaluate any top level expressions in @param Par .
     *
     * Public here to be used in tests / Scala code has it as private but still able to use in tests?
     */
    pub fn eval_expr(&self, par: &Par, env: &Env<Par>) -> Result<Par, InterpreterError> {
        let evaled_exprs = par
            .exprs
            .iter()
            .map(|expr| self.eval_expr_to_par(expr, env))
            .collect::<Result<Vec<_>, InterpreterError>>()?;

        // The locally_free cache carried over from `par` may now be stale;
        // the matcher substitutes before it relies on it.
        Ok(evaled_exprs
            .into_iter()
            .fold(par.clone_with_exprs(Vec::new()), concatenate_pars))
    }
}

impl DebruijnInterpreter {
    pub fn new(
        space: RhoISpace,
        urn_map: Arc<HashMap<String, Par>>,
        merge_chs: Arc<RwLock<HashMap<Par, MergeType>>>,
        mergeable_tags: Arc<HashMap<Par, MergeType>>,
        cost: RuntimeBudget,
    ) -> Arc<Self> {
        // Changed by DR-132 (P4): the reducer uses the space directly, as on
        // dev. The scheduler space and its coordinator are gone (D3-A).
        // let reduction_coordinator = ReductionCoordinator::default();
        // let space: RhoISpace = Arc::new(Box::new(DeterministicRSpace::new(
        //     space,
        //     reduction_coordinator.clone(),
        // )));
        // let core = ReducerCore::new(
        //     space.clone().into(),
        //     urn_map,
        //     merge_chs,
        //     mergeable_tags,
        //     cost,
        //     reduction_coordinator,
        // );
        let core = ReducerCore::new(
            space.clone().into(),
            urn_map,
            merge_chs,
            mergeable_tags,
            cost,
        );
        Arc::new(Self { space, core })
    }
}

impl ReducerCore {
    pub fn new(
        space: ExecutionSpace,
        urn_map: Arc<HashMap<String, Par>>,
        merge_chs: Arc<RwLock<HashMap<Par, MergeType>>>,
        mergeable_tags: Arc<HashMap<Par, MergeType>>,
        cost: RuntimeBudget,
        // Changed by DR-132 (P4): no coordinator (D3-A).
        // reduction_coordinator: ReductionCoordinator,
    ) -> Arc<Self> {
        let reducer_cell = Arc::new(std::sync::OnceLock::new());
        let dispatcher = Arc::new(RholangAndScalaDispatcher {
            _dispatch_table: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            reducer: reducer_cell.clone(),
        });

        let metering = MeteredMachine::new(cost.clone());
        let core = Arc::new(ReducerCore {
            space,
            dispatcher: dispatcher.clone(),
            urn_map,
            merge_chs,
            mergeable_tags,
            metering: metering.clone(),
            substitute: Substitute { metering },
            single_term_evaluations: Arc::new(AtomicU64::new(0)),
            yielded_single_term_evaluations: Arc::new(AtomicU64::new(0)),
            spawned_eval_tasks: Arc::new(AtomicU64::new(0)),
            // Changed by DR-132 (P4): no coordinator (D3-A).
            // reduction_coordinator,
            residue_seal: false,
            // Added by G3 (DR-135): the root reducer has no owner and no
            // caller.
            owner: None,
            // Removed by the ca-canary merge of 2026-12-01 (DR-146; F:267, F:305, F:308). It was:
            // caller: None,
            // // Added by G3 (DR-135, S3b): nor held values.
            // held: super::accounting::owner_funding::HeldMap::default(),
            // Added by the ca-canary merge of 2026-11-29 (DR-139 item 14; attribution, rule (ii)):
            // the root reducer runs the top level of each deployment.
            own_origin: true,
            // Default: reject fs native URNs.  Genesis composition
            // flips the flag off via a yet-to-land runtime slice.
            filter_fs_native_urns: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            trapped_gprivates: Arc::new(std::sync::Mutex::new(std::collections::HashSet::new())),
            genesis_phase: Arc::new(std::sync::atomic::AtomicBool::new(false)),
        });

        reducer_cell.set(Arc::downgrade(&core)).ok().unwrap();
        core
    }
}

fn get_type(expr_instance: ExprInstance) -> String {
    match expr_instance {
        ExprInstance::GBool(_) => String::from("bool"),
        ExprInstance::GInt(_) => String::from("int"),
        ExprInstance::GUint64(_) => String::from("uint64"),
        ExprInstance::GInt32(_) => String::from("int32"),
        ExprInstance::GUint32(_) => String::from("uint32"),
        ExprInstance::GUint16(_) => String::from("uint16"),
        ExprInstance::GUint8(_) => String::from("uint8"),
        ExprInstance::GDouble(_) => String::from("float"),
        ExprInstance::GFloat32(_) => String::from("float32"),
        ExprInstance::GBigInt(_) => String::from("bigint"),
        ExprInstance::GBigRat(_) => String::from("bigrat"),
        ExprInstance::GFixedPoint(_) => String::from("fixedpoint"),
        ExprInstance::GString(_) => String::from("string"),
        ExprInstance::GUri(_) => String::from("uri"),
        ExprInstance::GByteArray(_) => String::from("byte array"),
        ExprInstance::ENotBody(_) => String::from("enot"),
        ExprInstance::ENegBody(_) => String::from("eneg"),
        ExprInstance::EMultBody(_) => String::from("mult"),
        ExprInstance::EDivBody(_) => String::from("div"),
        ExprInstance::EPlusBody(_) => String::from("plus"),
        ExprInstance::EMinusBody(_) => String::from("minus"),
        ExprInstance::ELtBody(_) => String::from("elt"),
        ExprInstance::ELteBody(_) => String::from("elte"),
        ExprInstance::EGtBody(_) => String::from("egt"),
        ExprInstance::EGteBody(_) => String::from("egte"),
        ExprInstance::EEqBody(_) => String::from("eeq"),
        ExprInstance::ENeqBody(_) => String::from("eneq"),
        ExprInstance::EAndBody(_) => String::from("eand"),
        ExprInstance::EOrBody(_) => String::from("eor"),
        ExprInstance::EVarBody(_) => String::from("evar"),
        ExprInstance::EListBody(_) => String::from("list"),
        ExprInstance::ETupleBody(_) => String::from("tuple"),
        ExprInstance::ESetBody(_) => String::from("set"),
        ExprInstance::EMapBody(_) => String::from("map"),
        ExprInstance::EPathmapBody(_) => String::from("pathmap"),
        ExprInstance::EZipperBody(_) => String::from("zipper"),
        ExprInstance::EMethodBody(_) => String::from("emethod"),
        ExprInstance::EMatchesBody(_) => String::from("ematches"),
        ExprInstance::EPercentPercentBody(_) => String::from("epercent percent"),
        ExprInstance::EPlusPlusBody(_) => String::from("plus plus"),
        ExprInstance::EMinusMinusBody(_) => String::from("minus minus"),
        ExprInstance::EModBody(_) => String::from("mod"),
        ExprInstance::ELambdaBody(_) => String::from("lambda"),
        ExprInstance::EAppBody(_) => String::from("app"),
        ExprInstance::EPiBody(_) => String::from("pi"),
    }
}

#[derive(Clone, Copy)]
enum SizedIntOp {
    Add,
    Sub,
    Mul,
    Div,
    Mod,
}

impl SizedIntOp {
    fn name(self) -> &'static str {
        match self {
            SizedIntOp::Add => "addition",
            SizedIntOp::Sub => "subtraction",
            SizedIntOp::Mul => "multiplication",
            SizedIntOp::Div => "division",
            SizedIntOp::Mod => "modulo",
        }
    }

    fn symbol(self) -> &'static str {
        match self {
            SizedIntOp::Add => "+",
            SizedIntOp::Sub => "-",
            SizedIntOp::Mul => "*",
            SizedIntOp::Div => "/",
            SizedIntOp::Mod => "%",
        }
    }
}

fn is_sized_int_pair(lhs: &ExprInstance, rhs: &ExprInstance) -> bool {
    matches!(
        (lhs, rhs),
        (ExprInstance::GUint64(_), ExprInstance::GUint64(_))
            | (ExprInstance::GInt32(_), ExprInstance::GInt32(_))
            | (ExprInstance::GUint32(_), ExprInstance::GUint32(_))
            | (ExprInstance::GUint16(_), ExprInstance::GUint16(_))
            | (ExprInstance::GUint8(_), ExprInstance::GUint8(_))
    )
}

macro_rules! sized_int_op {
    ($t:ty, $suffix:literal, $op:expr, $lhs:expr, $rhs:expr) => {{
        let out_of_range = |v: String| {
            InterpreterError::ReduceError(format!("Value {} is out of range for {}", v, $suffix))
        };
        let a = <$t>::try_from($lhs).map_err(|_| out_of_range($lhs.to_string()))?;
        let b = <$t>::try_from($rhs).map_err(|_| out_of_range($rhs.to_string()))?;
        let overflow = || {
            // Changed by DR-128 (bug 11414): a user failure with the same text.
            // InterpreterError::ReduceError(format!(
            InterpreterError::ArithmeticOverflow(format!(
                "Arithmetic overflow in {}: {}{} {} {}{}",
                $op.name(),
                a,
                $suffix,
                $op.symbol(),
                b,
                $suffix
            ))
        };
        let result: $t = match $op {
            SizedIntOp::Add => a.wrapping_add(b),
            SizedIntOp::Sub => a.wrapping_sub(b),
            SizedIntOp::Mul => a.checked_mul(b).ok_or_else(overflow)?,
            SizedIntOp::Div => {
                if b == 0 {
                    // Changed by DR-128 (bug 11414): a user failure with the same text.
                    // return Err(InterpreterError::ReduceError(
                    return Err(InterpreterError::DivisionByZero(
                        "Division by zero".to_string(),
                    ));
                }
                a.checked_div(b).ok_or_else(overflow)?
            }
            SizedIntOp::Mod => {
                if b == 0 {
                    // Changed by DR-128 (bug 11414): a user failure with the same text.
                    // return Err(InterpreterError::ReduceError("Modulo by zero".to_string()));
                    return Err(InterpreterError::DivisionByZero(
                        "Modulo by zero".to_string(),
                    ));
                }
                a.checked_rem(b).ok_or_else(overflow)?
            }
        };
        result.into()
    }};
}

fn eval_sized_int_op(
    op: SizedIntOp,
    lhs: &ExprInstance,
    rhs: &ExprInstance,
) -> Result<ExprInstance, InterpreterError> {
    Ok(match (lhs, rhs) {
        (ExprInstance::GUint64(a), ExprInstance::GUint64(b)) => {
            ExprInstance::GUint64(sized_int_op!(u64, "u64", op, *a, *b))
        }
        (ExprInstance::GInt32(a), ExprInstance::GInt32(b)) => {
            ExprInstance::GInt32(sized_int_op!(i32, "i32", op, *a, *b))
        }
        (ExprInstance::GUint32(a), ExprInstance::GUint32(b)) => {
            ExprInstance::GUint32(sized_int_op!(u32, "u32", op, *a, *b))
        }
        (ExprInstance::GUint16(a), ExprInstance::GUint16(b)) => {
            ExprInstance::GUint16(sized_int_op!(u16, "u16", op, *a, *b))
        }
        (ExprInstance::GUint8(a), ExprInstance::GUint8(b)) => {
            ExprInstance::GUint8(sized_int_op!(u8, "u8", op, *a, *b))
        }
        _ => {
            return Err(InterpreterError::BugFoundError(
                "eval_sized_int_op called on operands that are not a sized integer pair"
                    .to_string(),
            ))
        }
    })
}

fn get_unforgeable_type(inf_instance: &UnfInstance) -> String {
    match inf_instance {
        UnfInstance::GPrivateBody(_) => String::from("PrivateBody"),
        UnfInstance::GDeployIdBody(_) => String::from("DeployId"),
        UnfInstance::GDeployerIdBody(_) => String::from("DeployerId"),
        UnfInstance::GAuthorityIdBody(_) => String::from("AuthorityId"),
        UnfInstance::GPrincipalIdBody(_) => String::from("PrincipalId"),
        UnfInstance::GSysAuthTokenBody(_) => String::from("SysAuthToken"),
    }
}

fn par_contains_nan_double(par: &Par) -> bool {
    par.exprs.iter().any(|e| match &e.expr_instance {
        Some(ExprInstance::GDouble(bits)) => f64::from_bits(*bits).is_nan(),
        Some(ExprInstance::GFloat32(bits)) => f32::from_bits(*bits).is_nan(),
        Some(ExprInstance::EListBody(list)) => list.ps.iter().any(par_contains_nan_double),
        Some(ExprInstance::ETupleBody(tuple)) => tuple.ps.iter().any(par_contains_nan_double),
        Some(ExprInstance::ESetBody(set)) => set.ps.iter().any(par_contains_nan_double),
        Some(ExprInstance::EMapBody(map)) => map.kvs.iter().any(|kv| {
            kv.key.as_ref().is_some_and(par_contains_nan_double)
                || kv.value.as_ref().is_some_and(par_contains_nan_double)
        }),
        _ => false,
    })
}

fn make_bigint_expr(bytes: Vec<u8>, _op: &str) -> Result<Expr, InterpreterError> {
    Ok(Expr {
        expr_instance: Some(ExprInstance::GBigInt(bytes)),
    })
}

fn make_bigrat_expr(
    rat: models::rhoapi::GBigRational,
    _op: &str,
) -> Result<Expr, InterpreterError> {
    Ok(Expr {
        expr_instance: Some(ExprInstance::GBigRat(rat)),
    })
}

fn make_fixedpoint_expr(
    fp: models::rhoapi::GFixedPoint,
    _op: &str,
) -> Result<Expr, InterpreterError> {
    Ok(Expr {
        expr_instance: Some(ExprInstance::GFixedPoint(fp)),
    })
}

fn is_zero_twos_complement(bytes: &[u8]) -> bool {
    bytes.is_empty() || bytes.iter().all(|&b| b == 0)
}

fn negate_twos_complement(bytes: &[u8]) -> Vec<u8> {
    let n = bytes_to_bigint(bytes);
    bigint_to_bytes(&(-n))
}

fn add_twos_complement(a: &[u8], b: &[u8]) -> Vec<u8> {
    let result = bytes_to_bigint(a) + bytes_to_bigint(b);
    bigint_to_bytes(&result)
}

fn subtract_twos_complement(a: &[u8], b: &[u8]) -> Vec<u8> {
    let result = bytes_to_bigint(a) - bytes_to_bigint(b);
    bigint_to_bytes(&result)
}

fn multiply_twos_complement(a: &[u8], b: &[u8]) -> Vec<u8> {
    let result = bytes_to_bigint(a) * bytes_to_bigint(b);
    bigint_to_bytes(&result)
}

fn divide_twos_complement(a: &[u8], b: &[u8]) -> Vec<u8> {
    let result = bytes_to_bigint(a) / bytes_to_bigint(b);
    bigint_to_bytes(&result)
}

fn modulo_twos_complement(a: &[u8], b: &[u8]) -> Vec<u8> {
    let result = bytes_to_bigint(a) % bytes_to_bigint(b);
    bigint_to_bytes(&result)
}

fn compare_twos_complement_bytes(a: &[u8], b: &[u8]) -> i32 {
    match bytes_to_bigint(a).cmp(&bytes_to_bigint(b)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

fn bytes_to_bigrat(rat: &models::rhoapi::GBigRational) -> num_rational::BigRational {
    num_rational::BigRational::new(
        bytes_to_bigint(&rat.numerator),
        bytes_to_bigint(&rat.denominator),
    )
}

fn bigrat_to_proto(r: &num_rational::BigRational) -> models::rhoapi::GBigRational {
    models::rhoapi::GBigRational {
        numerator: bigint_to_bytes(r.numer()),
        denominator: bigint_to_bytes(r.denom()),
    }
}

fn compare_big_rationals(
    a: &models::rhoapi::GBigRational,
    b: &models::rhoapi::GBigRational,
) -> i32 {
    match bytes_to_bigrat(a).cmp(&bytes_to_bigrat(b)) {
        std::cmp::Ordering::Less => -1,
        std::cmp::Ordering::Equal => 0,
        std::cmp::Ordering::Greater => 1,
    }
}

fn add_big_rationals(
    a: &models::rhoapi::GBigRational,
    b: &models::rhoapi::GBigRational,
) -> models::rhoapi::GBigRational {
    bigrat_to_proto(&(bytes_to_bigrat(a) + bytes_to_bigrat(b)))
}

fn subtract_big_rationals(
    a: &models::rhoapi::GBigRational,
    b: &models::rhoapi::GBigRational,
) -> models::rhoapi::GBigRational {
    bigrat_to_proto(&(bytes_to_bigrat(a) - bytes_to_bigrat(b)))
}

fn multiply_big_rationals(
    a: &models::rhoapi::GBigRational,
    b: &models::rhoapi::GBigRational,
) -> models::rhoapi::GBigRational {
    bigrat_to_proto(&(bytes_to_bigrat(a) * bytes_to_bigrat(b)))
}

fn divide_big_rationals(
    a: &models::rhoapi::GBigRational,
    b: &models::rhoapi::GBigRational,
) -> models::rhoapi::GBigRational {
    bigrat_to_proto(&(bytes_to_bigrat(a) / bytes_to_bigrat(b)))
}

fn compare_fixed_points(
    a: &models::rhoapi::GFixedPoint,
    b: &models::rhoapi::GFixedPoint,
) -> Result<i32, InterpreterError> {
    if a.scale != b.scale {
        return Err(InterpreterError::OperatorExpectedError {
            op: "cmp".to_string(),
            expected: format!("FixedPoint(p{})", a.scale),
            other_type: format!("FixedPoint(p{})", b.scale),
        });
    }
    Ok(compare_twos_complement_bytes(&a.unscaled, &b.unscaled))
}

fn multiply_fixed_points(
    a: &models::rhoapi::GFixedPoint,
    b: &models::rhoapi::GFixedPoint,
) -> models::rhoapi::GFixedPoint {
    // Caller-checked: the interpreter rejects mismatched scales typed.
    // Scale-preserving: (ua * ub) / 10^scale, using floor division
    let ua = bytes_to_bigint(&a.unscaled);
    let ub = bytes_to_bigint(&b.unscaled);
    let raw = &ua * &ub;
    let ten = num_bigint::BigInt::from(10);
    let scale_factor = num_traits::pow::pow(ten, a.scale as usize);
    let one = num_bigint::BigInt::from(1);
    let unscaled = if raw < num_bigint::BigInt::from(0) {
        // Floor division for negative values
        let abs_raw = -&raw;
        -((&abs_raw - &one) / &scale_factor + &one)
    } else {
        &raw / &scale_factor
    };
    models::rhoapi::GFixedPoint {
        unscaled: bigint_to_bytes(&unscaled),
        scale: a.scale,
    }
}

fn divide_fixed_points(
    a: &models::rhoapi::GFixedPoint,
    b: &models::rhoapi::GFixedPoint,
) -> models::rhoapi::GFixedPoint {
    // Caller-checked: the interpreter rejects mismatched scales typed.
    let ten = num_bigint::BigInt::from(10);
    let factor = num_traits::pow::pow(ten, b.scale as usize);
    let scaled = bytes_to_bigint(&a.unscaled) * factor;
    let result = scaled / bytes_to_bigint(&b.unscaled);
    models::rhoapi::GFixedPoint {
        unscaled: bigint_to_bytes(&result),
        scale: a.scale,
    }
}

/// Returns `Some(b)` iff `par` represents the bool value `b` —
/// exactly one Expr (a `GBool`) and nothing else of substance.
fn extract_bool(par: &Par) -> Option<bool> {
    if !par.sends.is_empty()
        || !par.receives.is_empty()
        || !par.news.is_empty()
        || !par.matches.is_empty()
        || !par.bundles.is_empty()
        || !par.unforgeables.is_empty()
        || !par.connectives.is_empty()
        || !par.conditionals.is_empty()
        || !par.cost_signed_terms.is_empty()
        || !par.cost_stacks.is_empty()
        || par.exprs.len() != 1
    {
        return None;
    }
    match par.exprs[0].expr_instance.as_ref()? {
        ExprInstance::GBool(b) => Some(*b),
        _ => None,
    }
}

fn describe_par_type(par: &Par) -> String {
    if par.exprs.len() == 1
        && par.sends.is_empty()
        && par.receives.is_empty()
        && par.news.is_empty()
        && par.matches.is_empty()
        && par.bundles.is_empty()
        && par.unforgeables.is_empty()
        && par.connectives.is_empty()
        && par.conditionals.is_empty()
    {
        match par.exprs[0].expr_instance.as_ref() {
            Some(ExprInstance::GBool(_)) => "Bool".to_string(),
            Some(ExprInstance::GInt(_)) => "Int".to_string(),
            Some(ExprInstance::GUint64(_)) => "UInt64".to_string(),
            Some(ExprInstance::GInt32(_)) => "Int32".to_string(),
            Some(ExprInstance::GUint32(_)) => "UInt32".to_string(),
            Some(ExprInstance::GUint16(_)) => "UInt16".to_string(),
            Some(ExprInstance::GUint8(_)) => "UInt8".to_string(),
            Some(ExprInstance::GDouble(_)) => "Float".to_string(),
            Some(ExprInstance::GBigInt(_)) => "BigInt".to_string(),
            Some(ExprInstance::GBigRat(_)) => "BigRat".to_string(),
            Some(ExprInstance::GFixedPoint(_)) => "FixedPoint".to_string(),
            Some(ExprInstance::GString(_)) => "String".to_string(),
            Some(ExprInstance::GUri(_)) => "Uri".to_string(),
            Some(ExprInstance::GByteArray(_)) => "ByteArray".to_string(),
            Some(ExprInstance::EListBody(_)) => "List".to_string(),
            Some(ExprInstance::ETupleBody(_)) => "Tuple".to_string(),
            Some(ExprInstance::ESetBody(_)) => "Set".to_string(),
            Some(ExprInstance::EMapBody(_)) => "Map".to_string(),
            Some(ExprInstance::EVarBody(_)) => "unbound variable".to_string(),
            _ => "non-boolean expression".to_string(),
        }
    } else {
        "non-boolean process".to_string()
    }
}

fn held_or_signed(owner: &WalletOwner, signers: &[WalletOwner]) -> bool {
    match owner {
        WalletOwner::Unforgeable(_) => true,
        WalletOwner::Compound(components) => components.iter().all(|c| held_or_signed(c, signers)),
        single => admissible(single, signers),
    }
}

#[cfg(test)]
#[path = "reduce_economic_failure_tests.rs"]
mod economic_failure_tests;

#[cfg(test)]
#[path = "reduce_byte_receipts_tests.rs"]
mod byte_receipts_tests;

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 26; step 6, request R-8): the close
// replay counts its tasks through its close turns (C1).
#[cfg(test)]
#[path = "reduce_close_replay_tests.rs"]
mod close_replay_tests;

// Added by the ca-canary merge of 2026-11-25 (DR-140 items 8 and 9; step 6, part 2 items 3, 4, 6
// and 8): the firing run of the reducer and its deferred operations (open question 16).
#[cfg(test)]
#[path = "reduce_firing_tests.rs"]
mod firing_tests;

#[cfg(test)]
mod join_comm_tasks_tests {
    use super::*;

    fn ready(result: Result<DispatchType, InterpreterError>) -> DispatchFuture {
        Box::pin(std::future::ready(result))
    }

    fn dispatch_failure() -> InterpreterError {
        InterpreterError::ReduceError("dispatch failed".to_string())
    }

    #[tokio::test]
    async fn a_failed_non_deterministic_dispatch_alone_is_returned_unchanged() {
        let result = join_comm_tasks(vec![
            ready(Ok(DispatchType::FailedNonDeterministicCall(
                dispatch_failure(),
            ))),
            ready(Ok(DispatchType::Skip)),
        ])
        .await;
        assert!(matches!(
            result,
            Ok(DispatchType::FailedNonDeterministicCall(error)) if error == dispatch_failure()
        ));
    }

    #[tokio::test]
    async fn a_failed_non_deterministic_dispatch_is_aggregated_with_a_restoration_error() {
        let restoration = InterpreterError::ReduceError("restoration failed".to_string());
        let result = join_comm_tasks(vec![
            ready(Ok(DispatchType::FailedNonDeterministicCall(
                dispatch_failure(),
            ))),
            ready(Err(restoration.clone())),
        ])
        .await;
        assert!(matches!(
            result,
            Err(InterpreterError::AggregateError { interpreter_errors })
                if interpreter_errors == vec![dispatch_failure(), restoration]
        ));
    }

    #[tokio::test]
    async fn a_restoration_error_after_a_successful_dispatch_is_returned() {
        let result = join_comm_tasks(vec![
            ready(Ok(DispatchType::DeterministicCall)),
            ready(Err(InterpreterError::OutOfPhlogistonsError)),
        ])
        .await;
        assert!(matches!(
            result,
            Err(InterpreterError::OutOfPhlogistonsError)
        ));
    }

    #[tokio::test]
    async fn a_user_abort_takes_priority_over_a_failed_non_deterministic_dispatch() {
        let result = join_comm_tasks(vec![
            ready(Ok(DispatchType::FailedNonDeterministicCall(
                InterpreterError::UserAbortError,
            ))),
            ready(Err(InterpreterError::OutOfPhlogistonsError)),
        ])
        .await;
        assert!(matches!(result, Err(InterpreterError::UserAbortError)));
    }
}

#[cfg(test)]
mod is_mergeable_channel_tests {
    use models::rhoapi::{ETuple, Expr};
    use models::rust::utils::new_gstring_par;

    use super::*;
    use crate::rust::interpreter::merging::mergeable_tags::bitmask_or_mergeable_tag_name;
    use crate::rust::interpreter::test_utils::resources::with_runtime;

    fn tuple(ps: Vec<Par>) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::ETupleBody(ETuple {
                ps,
                locally_free: vec![],
                connective_used: false,
            })),
        }])
    }

    async fn merge_type(chan: Par) -> Option<MergeType> {
        with_runtime("is-mergeable-channel-", |runtime| async move {
            runtime.reducer.is_mergeable_channel(&chan)
        })
        .await
    }

    fn other() -> Par { new_gstring_par("x".to_string(), vec![], false) }

    #[tokio::test]
    async fn a_channel_that_is_not_a_tuple_is_not_mergeable() {
        assert_eq!(merge_type(bitmask_or_mergeable_tag_name()).await, None);
    }

    #[tokio::test]
    async fn an_empty_tuple_is_not_mergeable() {
        assert_eq!(merge_type(tuple(vec![])).await, None);
    }

    #[tokio::test]
    async fn a_single_element_tuple_with_a_tag_is_mergeable() {
        assert_eq!(
            merge_type(tuple(vec![bitmask_or_mergeable_tag_name()])).await,
            Some(MergeType::BitmaskOr)
        );
    }

    #[tokio::test]
    async fn a_single_element_tuple_without_a_tag_is_not_mergeable() {
        assert_eq!(merge_type(tuple(vec![other()])).await, None);
    }

    #[tokio::test]
    async fn a_tuple_whose_head_is_a_tag_is_mergeable() {
        assert_eq!(
            merge_type(tuple(vec![bitmask_or_mergeable_tag_name(), other()])).await,
            Some(MergeType::BitmaskOr)
        );
    }

    #[tokio::test]
    async fn a_tag_after_the_head_is_not_matched() {
        assert_eq!(
            merge_type(tuple(vec![other(), bitmask_or_mergeable_tag_name()])).await,
            None
        );
    }
}
