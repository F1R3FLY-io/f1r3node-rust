// See See rholang/src/main/scala/coop/rchain/rholang/interpreter/Reduce.scala

use std::borrow::Cow;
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
    cost_signature, BindPattern, Bundle, CostSignature, CostSignatureCompound, CostSignedTerm,
    CostStack, EAnd, EDiv, EEq, EGt, EGte, EList, ELt, ELte, EMap, EMatches, EMethod, EMinus,
    EMinusMinus, EMod, EMult, ENeq, EOr, EPathMap, EPercentPercent, EPlus, EPlusPlus, ESet, ETuple,
    EVar, EZipper, Expr, GPrivate, GUnforgeable, If, KeyValuePair, ListParWithRandom, Match,
    MatchCase, New, Par, ParWithRandom, Receive, ReceiveBind, Send, TaggedContinuation, Var,
};
use models::rust::par_map_type_mapper::ParMapTypeMapper;
use models::rust::par_set::ParSet;
use models::rust::par_set_type_mapper::ParSetTypeMapper;
use models::rust::pathmap_crate_type_mapper::PathMapCrateTypeMapper;
use models::rust::pathmap_zipper::RholangReadZipper;
use models::rust::rholang::implicits::{concatenate_pars, single_bundle, single_expr};
use models::rust::rholang::value::{is_sorted_value, is_sorted_value_but_for_free};
use models::rust::sorted_par_hash_set::SortedParHashSet;
use models::rust::string_ops::StringOps;
use models::rust::utils::{
    new_elist_par, new_emap_par, new_gbigint_expr, new_gint_expr, new_gint_par, new_gstring_par,
    union,
};
use prost::Message;
use rspace_plus_plus::rspace::internal::RemovedDatum;
use rspace_plus_plus::rspace::merger::merging_logic::MergeType;
use rspace_plus_plus::rspace::rspace_interface::FiredContinuation;
use rspace_plus_plus::rspace::util::unpack_option_with_peek;
use shared::rust::stack::with_stack_headroom;
use tokio::sync::RwLock;
use tokio::task::{JoinError, JoinHandle};

use super::accounting::costs::{
    bigint_comparison_cost, bigint_division_cost, bigint_modulo_cost, bigint_multiplication_cost,
    bigint_negation_cost, bigint_subtraction_cost, bigint_sum_cost, bigrat_comparison_cost,
    bigrat_division_cost, bigrat_multiplication_cost, bigrat_negation_cost,
    bigrat_subtraction_cost, bigrat_sum_cost, boolean_and_cost, boolean_or_cost,
    byte_array_append_cost, collection_eval_cost, comparison_cost, division_cost,
    equality_check_cost, list_append_cost, match_steps_cost, method_call_cost, modulo_cost,
    multiplication_cost, new_bindings_cost, op_call_cost, receive_eval_cost, send_eval_cost,
    string_append_cost, string_comparison_cost, subtraction_cost, sum_cost, var_eval_cost,
};
use super::accounting::rev_stack::journal::{
    journal_open, journaled_transfers, record, JournalEntry,
};
use super::accounting::rev_stack::kind::{is_stack_body, stack_kind, KindStack, TokenKind};
use super::accounting::rev_stack::process::{hash_seal_admissible, split_hash_seals};
use super::accounting::rev_stack::region::{
    admissible, names_a_signer, signature_owner, signature_owner_among,
};
use super::accounting::rev_stack::reserve::reservation;
use super::accounting::rev_stack::seal::{self, Origin, SealKind, SealRecord};
use super::accounting::rev_stack::{RevAmount, RevStackError, RevStacks, WalletOwner};
use super::accounting::{_cost, membrane};
use super::dispatch::{DispatchType, RhoDispatch, RholangAndScalaDispatcher};
use super::env::Env;
use super::errors::InterpreterError;
use super::matcher::has_locally_free::HasLocallyFree;
use super::metrics_constants::{
    REDUCER_EVAL_MATCH_CALLS_METRIC, REDUCER_EVAL_MATCH_TIME_NS_METRIC,
    REDUCER_EVAL_NEW_CALLS_METRIC, REDUCER_EVAL_NEW_TIME_NS_METRIC,
    REDUCER_EVAL_RECEIVE_CALLS_METRIC, REDUCER_EVAL_RECEIVE_TIME_NS_METRIC,
    REDUCER_EVAL_SEND_CALLS_METRIC, REDUCER_EVAL_SEND_TIME_NS_METRIC, RHOLANG_METRICS_SOURCE,
};
use super::nesting::{check_nesting, MAX_EVALUATION_DEPTH};
use super::rho_runtime::RhoISpace;
use super::rho_type::{bigint_to_bytes, bytes_to_bigint, RhoExpression, RhoUnforgeable};
use super::storage::charging_rspace::{consume_issue, produce_issue, reissued};
use super::substitute::{Substitute, SubstituteTrait};
use super::system_processes::DeployData;
use super::util::GeneratedMessage;
use super::{unwrap_option_ref, unwrap_option_safe};
use crate::rust::interpreter::accounting::costs::{
    add_cost, bytes_to_hex_cost, concat_bytes_cost, decode_utf8_cost, diff_cost, hex_to_bytes_cost,
    interpolate_cost, keys_method_cost, length_method_cost, lookup_cost, match_eval_cost,
    nth_method_call_cost, remove_cost, size_method_cost, slice_cost, take_cost, to_byte_array_cost,
    to_list_cost, union_cost, valid_utf8_prefix_len_cost,
};
use crate::rust::interpreter::matcher::spatial_matcher::{SpatialMatcherContext, StepBudget};
use crate::rust::interpreter::rho_type::RhoTuple2;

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

/// The deferred COMM-body dispatches of one `inj` call.
///
/// A task registers the handle of every body it defers before the task itself
/// completes, so when the queue is empty and the drain in `inj` awaits nothing,
/// no deferred body is still running. After `close`, the queued handles are
/// dropped (which aborts their tasks) and a late registration aborts at once.
#[derive(Default)]
struct DeferredDispatches {
    state: std::sync::Mutex<DeferredState>,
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
        let handles = {
            let mut state = self.lock();
            state.closed = true;
            std::mem::take(&mut state.handles)
        };
        drop(handles);
    }
}

struct CloseOnDrop(Arc<DeferredDispatches>);

impl Drop for CloseOnDrop {
    fn drop(&mut self) { self.0.close(); }
}

tokio::task_local! {
    static DEFERRED_DISPATCHES: Arc<DeferredDispatches>;
}

/// Spawns a task that inherits the deferred-dispatch scope of the caller, if any.
/// Every spawn in the evaluator must go through this function: a task without
/// the scope runs COMM bodies inline and rebuilds the nested-future chain.
fn spawn_in_dispatch_scope<F>(future: F) -> AbortOnDrop<F::Output>
where
    F: Future + std::marker::Send + 'static,
    F::Output: std::marker::Send + 'static,
{
    let future = seal::inherit(future);
    let future = super::reified::seq::inherit(future);
    AbortOnDrop(match DEFERRED_DISPATCHES.try_with(Arc::clone) {
        Ok(scope) => tokio::spawn(DEFERRED_DISPATCHES.scope(scope, future)),
        Err(_) => tokio::spawn(future),
    })
}

fn restore_scope<F: Future>(_random_state: &[u8], future: F) -> impl Future<Output = F::Output> {
    membrane::settled(future)
}

fn split_kind(
    signature: &CostSignature,
) -> Result<Option<(KindStack, Option<CostSignature>)>, InterpreterError> {
    let elements = match &signature.value {
        Some(cost_signature::Value::Compound(compound)) => compound.elements.clone(),
        _ => vec![signature.clone()],
    };
    let (kinds, payers): (Vec<_>, Vec<_>) = elements
        .into_iter()
        .partition(|element| stack_kind(element).is_some());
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

type DispatchFuture = Pin<
    Box<dyn futures::Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send>,
>;

/// Runs a COMM's dispatch and the produces that accompany it (a persistent
/// retry, peek restorations) as parallel tasks. Only the dispatch can return
/// `FailedNonDeterministicCall`; it counts as a failure. On its own it is
/// returned unchanged, so `produce_inner` records the producing event as
/// failed; with other errors it is aggregated with them.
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

fn aggregate_evaluator_errors(
    errors: Vec<InterpreterError>,
) -> Result<DispatchType, InterpreterError> {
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

        // Rethrow single error
        [ex] => Err(ex.clone()),

        // Collect errors from parallel execution
        err_list => Err(InterpreterError::AggregateError {
            interpreter_errors: err_list.to_vec(),
        }),
    }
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
    pub dispatcher: RhoDispatch,
    pub urn_map: Arc<HashMap<String, Par>>,
    pub(crate) merge_chs: Arc<RwLock<HashMap<Par, MergeType>>>,
    pub(crate) mergeable_tags: Arc<HashMap<Par, MergeType>>,
    pub cost: _cost,
    pub substitute: Substitute,
    pub(crate) single_term_evaluations: Arc<AtomicU64>,
    pub(crate) yielded_single_term_evaluations: Arc<AtomicU64>,
    pub(crate) spawned_eval_tasks: Arc<AtomicU64>,
    pub(crate) space_ctx: super::reified::scope::SpaceCtx,
    pub(crate) reified: Arc<super::reified::runtime::ReifiedRuntime>,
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
    pub deploy_data: Arc<RwLock<DeployData>>,
    pub seal_records: Arc<std::sync::atomic::AtomicBool>,
    pub elaborate_next: Arc<std::sync::atomic::AtomicBool>,
    pub funding: Arc<std::sync::Mutex<Option<Arc<seal::MembraneMeter>>>>,
}

/// The channel, the matched and the removed datum of one bind of a COMM, and
/// whether the send stays.
type CommDatum = (
    Par,
    ListParWithRandom,
    RemovedDatum<ListParWithRandom>,
    bool,
);

type Application = Option<(
    FiredContinuation<BindPattern, TaggedContinuation>,
    Vec<CommDatum>,
    bool,
)>;

/// The terms of `par` that evaluation runs, in the order of their random states.
fn terms_of(par: Cow<'_, Par>) -> Vec<GeneratedMessage<'_>> {
    fn runs(expr: &Expr) -> bool {
        matches!(
            expr.expr_instance,
            Some(ExprInstance::EVarBody(_) | ExprInstance::EMethodBody(_))
        )
    }
    let mut terms = Vec::new();
    macro_rules! collect {
        ($par:ident, $iter:ident, $cow:path) => {
            terms.extend($par.sends.$iter().map($cow).map(GeneratedMessage::Send));
            terms.extend(
                $par.receives
                    .$iter()
                    .map($cow)
                    .map(GeneratedMessage::Receive),
            );
            terms.extend($par.news.$iter().map($cow).map(GeneratedMessage::New));
            terms.extend($par.matches.$iter().map($cow).map(GeneratedMessage::Match));
            terms.extend(
                $par.conditionals
                    .$iter()
                    .map($cow)
                    .map(GeneratedMessage::If),
            );
            terms.extend($par.bundles.$iter().map($cow).map(GeneratedMessage::Bundle));
            terms.extend(
                $par.cost_signed_terms
                    .$iter()
                    .map($cow)
                    .map(GeneratedMessage::CostSignedTerm),
            );
            terms.extend(
                $par.exprs
                    .$iter()
                    .filter(|expr| runs(expr))
                    .map($cow)
                    .map(GeneratedMessage::Expr),
            );
            terms.extend(
                $par.use_blocks
                    .$iter()
                    .map($cow)
                    .map(GeneratedMessage::UseBlock),
            );
        };
    }
    match par {
        Cow::Owned(par) => {
            collect!(par, into_iter, Cow::Owned);
        }
        Cow::Borrowed(par) => {
            collect!(par, iter, Cow::Borrowed);
        }
    }
    terms
}

/// A required part of `whole`: taken out of it, or borrowed as it is.
fn part<'a, T: Clone, P: Clone>(
    whole: Cow<'a, T>,
    take: impl FnOnce(T) -> Option<P>,
    borrow: impl FnOnce(&'a T) -> Option<&'a P>,
) -> Option<Cow<'a, P>> {
    match whole {
        Cow::Owned(whole) => take(whole).map(Cow::Owned),
        Cow::Borrowed(whole) => borrow(whole).map(Cow::Borrowed),
    }
}

fn cases_of(mat: Cow<'_, Match>) -> impl Iterator<Item = Cow<'_, MatchCase>> {
    let (own, borrowed) = match mat {
        Cow::Owned(mat) => (mat.cases, &[][..]),
        Cow::Borrowed(mat) => (Vec::new(), &mat.cases[..]),
    };
    (own.into_iter().map(Cow::Owned)).chain(borrowed.iter().map(Cow::Borrowed))
}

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
impl DebruijnInterpreter {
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
        Box::pin(StackGrowingFuture {
            inner: self.eval_inner(Cow::Owned(par), env, rand),
        })
    }

    /// Evaluates `par`, which stays where it is if it is borrowed: only what
    /// the evaluation keeps is copied, not the cases that do not match.
    pub(super) fn eval_shared<'a>(
        &'a self,
        par: Cow<'a, Par>,
        env: &'a Env<Par>,
        rand: Blake2b512Random,
    ) -> Pin<Box<dyn Future<Output = Result<(), InterpreterError>> + std::marker::Send + 'a>> {
        Box::pin(StackGrowingFuture {
            inner: self.eval_inner(par, env, rand),
        })
    }

    async fn eval_inner(
        &self,
        par: Cow<'_, Par>,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        for stack in &par.cost_stacks {
            self.eval_cost_stack(stack, env).await?;
        }
        let terms = terms_of(par);
        fn split(id: i32, term_count: usize, rand: Blake2b512Random) -> Blake2b512Random {
            if term_count == 1 {
                rand
            } else if term_count > 256 {
                rand.split_short(id.try_into().unwrap())
            } else {
                rand.split_byte(id.try_into().unwrap())
            }
        }

        let term_count = terms.len();
        let term_split_limit = i16::MAX;
        if term_count > term_split_limit.try_into().unwrap() {
            Err(InterpreterError::ReduceError(format!(
                "The number of terms in the Par is {}, which exceeds the limit of {}",
                term_count, term_split_limit
            )))
        } else {
            metrics::counter!("reducer.eval_par.calls", "source" => "rholang").increment(1);
            metrics::counter!("reducer.eval_par.term_count", "source" => "rholang")
                .increment(term_count as u64);

            let terms = match <[GeneratedMessage; 1]>::try_from(terms) {
                Ok([term]) => {
                    let evaluation =
                        self.single_term_evaluations.fetch_add(1, Ordering::Relaxed) + 1;
                    if evaluation.is_multiple_of(SINGLE_TERM_YIELD_INTERVAL) {
                        self.yielded_single_term_evaluations
                            .fetch_add(1, Ordering::Relaxed);
                        tokio::task::yield_now().await;
                    }
                    return self.generated_message_eval(term, env, rand).await;
                }
                Err(terms) => terms,
            };

            // Collect errors from all parallel execution paths (pars)
            // parTraverseSafe
            let futures: Vec<
                Pin<
                    Box<
                        dyn futures::Future<Output = Result<(), InterpreterError>>
                            + std::marker::Send,
                    >,
                >,
            > = terms
                .into_iter()
                .enumerate()
                .map(|(index, term)| {
                    let term = term.into_owned();
                    let self_clone = self.clone();
                    let env_clone = env.clone();
                    let rand_split = split(index.try_into().unwrap(), term_count, rand.clone());
                    Box::pin(async move {
                        self_clone
                            .generated_message_eval(term, &env_clone, rand_split)
                            .await
                    })
                        as Pin<
                            Box<
                                dyn futures::Future<Output = Result<(), InterpreterError>>
                                    + std::marker::Send,
                            >,
                        >
                })
                .collect();

            self.spawned_eval_tasks
                .fetch_add(futures.len() as u64, Ordering::Relaxed);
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

            match aggregate_evaluator_errors(flattened_results) {
                Ok(_) => Ok(()),
                Err(e) => Err(e),
            }
        }
    }

    /// Evaluates a deploy term inside a deferred-dispatch scope.
    ///
    /// A COMM whose continuation is a Rholang body does not evaluate the body
    /// inside the produce or consume that fired it: `spawn_deferred_dispatch` runs the
    /// body as a task of this scope. After the root `eval` returns, `inj` awaits
    /// the deferred tasks until none is left and aggregates all their errors.
    /// The old code did not cancel other work on an error either, so the set of
    /// evaluated operations and the charged cost do not change. If this future
    /// is dropped, the scope closes and every deferred task is aborted.
    pub async fn inj(&self, par: Par, rand: Blake2b512Random) -> Result<(), InterpreterError> {
        let scope = Arc::new(DeferredDispatches::default());
        let _close_on_drop = CloseOnDrop(scope.clone());
        let env = Env::new();
        let reified_root = self.begin_root_evaluation();

        let record = self.deployment_record().await;
        let funding = self.funding.lock().map(|f| f.clone()).unwrap_or(None);
        let mut errors: Vec<InterpreterError> = Vec::new();
        if let Err(err) = DEFERRED_DISPATCHES
            .scope(
                scope.clone(),
                super::reified::seq::with_history(
                    super::reified::seq::SeqHistory::default(),
                    seal::funded_by(funding, seal::within(record, self.eval(par, &env, rand))),
                ),
            )
            .await
        {
            errors.push(err);
        }

        while let Some(handle) = scope.pop() {
            match handle.await {
                Ok(Err(err)) => errors.push(err),
                Err(join_err) => errors.push(join_error(join_err)),
                Ok(Ok(_)) => {}
            }
        }

        let result = aggregate_evaluator_errors(errors).map(|_| ());
        self.end_root_evaluation(reified_root, result).await
    }

    /// Spawns the dispatch of a Rholang-body continuation as a task of `scope`
    /// (from `deferral_scope`). A `ParBody` dispatch always returns
    /// `DispatchType::DeterministicCall` or an error, so the caller does not need
    /// its result.
    fn spawn_deferred_dispatch(
        &self,
        scope: Arc<DeferredDispatches>,
        continuation: FiredContinuation<BindPattern, TaggedContinuation>,
        data_list: Vec<CommDatum>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) {
        let reducer = self.clone();
        let handle = AbortOnDrop(tokio::spawn(DEFERRED_DISPATCHES.scope(
            scope.clone(),
            seal::keep_funding(async move {
                reducer
                    .dispatch(continuation, data_list, is_replay, previous_output)
                    .await
            }),
        )));
        scope.push(handle);
    }

    /// Defers the dispatch when `deferral_scope` allows it; otherwise returns
    /// it as a future for `join_comm_tasks`.
    fn dispatch_task(
        &self,
        continuation: FiredContinuation<BindPattern, TaggedContinuation>,
        data_list: Vec<CommDatum>,
        is_replay: bool,
        previous_output: Vec<Par>,
    ) -> Option<DispatchFuture> {
        if let Some(scope) = deferral_scope(&continuation) {
            self.spawn_deferred_dispatch(
                scope,
                continuation,
                data_list,
                is_replay,
                previous_output,
            );
            return None;
        }
        let reducer = self.clone();
        Some(Box::pin(async move {
            reducer
                .dispatch(continuation, data_list, is_replay, previous_output)
                .await
        }))
    }

    async fn dispatch_or_defer(
        &self,
        continuation: FiredContinuation<BindPattern, TaggedContinuation>,
        data_list: Vec<CommDatum>,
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
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<DispatchType, InterpreterError>>
                + std::marker::Send
                + 'a,
        >,
    > {
        Box::pin(StackGrowingFuture {
            inner: self.produce_inner(chan, data, persistent, false),
        })
    }

    /// Issues a persistent send again after its COMM fired.
    fn reissue_produce(
        &self,
        chan: Par,
        data: ListParWithRandom,
    ) -> Pin<
        Box<dyn Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + '_>,
    > {
        Box::pin(StackGrowingFuture {
            inner: self.produce_inner(chan, data, true, true),
        })
    }

    async fn produce_inner(
        &self,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        reissue: bool,
    ) -> Result<DispatchType, InterpreterError> {
        if let Some(firing) = membrane::firing() {
            let (storage, reserve) = produce_issue(&chan, &data, persistent);
            self.cost.charge_reserving(storage, reserve)?;
            let reducer = self.clone();
            firing.defer(Box::pin(seal::within(
                seal::current(),
                membrane::precharged(async move {
                    reducer
                        .produce_now(chan, data, persistent, reissue)
                        .await
                        .map(|_| ())
                }),
            )));
            return Ok(DispatchType::Skip);
        }
        self.produce_now(chan, data, persistent, reissue).await
    }

    async fn produce_now(
        &self,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        reissue: bool,
    ) -> Result<DispatchType, InterpreterError> {
        self.update_mergeable_channels(&chan).await;
        let retry = persistent.then(|| (chan.clone(), data.clone()));
        let produce = self.space.produce(chan, data, persistent);
        let produce_result = if reissue {
            reissued(produce).await?
        } else {
            produce.await?
        };
        let is_replay = self.space.is_replay().await;

        match produce_result {
            Some((c, s, produce_event)) => {
                let dispatch_type = self
                    .continue_produce_process(
                        unpack_option_with_peek(Some((c, s))),
                        retry,
                        is_replay,
                        produce_event.clone().output_value,
                        produce_event.failed,
                    )
                    .await?;

                match dispatch_type {
                    DispatchType::NonDeterministicCall(ref output) => {
                        let produce1 = produce_event.mark_as_non_deterministic(output.clone());
                        self.space.update_produce(produce1).await;
                        Ok(dispatch_type)
                    }

                    DispatchType::FailedNonDeterministicCall(error) => {
                        // Mark the produce as failed for replay safety
                        let failed_produce = produce_event.with_error();
                        self.space.update_produce(failed_produce).await;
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
    ) -> Pin<
        Box<
            dyn std::future::Future<Output = Result<DispatchType, InterpreterError>>
                + std::marker::Send
                + 'a,
        >,
    > {
        Box::pin(StackGrowingFuture {
            inner: self.consume_inner(binds, body, persistent, peek, guard, false),
        })
    }

    /// Issues a persistent receive again after its COMM fired.
    fn reissue_consume(
        &self,
        binds: Vec<(BindPattern, Par)>,
        body: ParWithRandom,
        peek: bool,
        guard: Option<Par>,
    ) -> Pin<
        Box<dyn Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + '_>,
    > {
        Box::pin(StackGrowingFuture {
            inner: self.consume_inner(binds, body, true, peek, guard, true),
        })
    }

    async fn consume_inner(
        &self,
        binds: Vec<(BindPattern, Par)>,
        body: ParWithRandom,
        persistent: bool,
        peek: bool,
        guard: Option<Par>,
        reissue: bool,
    ) -> Result<DispatchType, InterpreterError> {
        if let Some(firing) = membrane::firing() {
            let continuation = TaggedContinuation {
                tagged_cont: Some(TaggedCont::ParBody(body.clone())),
                guard: guard.clone(),
                seal: self.continuation_seal(&body)?,
            };
            let (patterns, sources): (Vec<BindPattern>, Vec<Par>) = binds.iter().cloned().unzip();
            let (storage, reserve) = consume_issue(&sources, &patterns, &continuation, persistent);
            self.cost.charge_reserving(storage, reserve)?;
            let reducer = self.clone();
            firing.defer(Box::pin(seal::within(
                seal::current(),
                membrane::precharged(async move {
                    reducer
                        .consume_now(binds, body, persistent, peek, guard, reissue)
                        .await
                        .map(|_| ())
                }),
            )));
            return Ok(DispatchType::Skip);
        }
        self.consume_now(binds, body, persistent, peek, guard, reissue)
            .await
    }

    async fn consume_now(
        &self,
        binds: Vec<(BindPattern, Par)>,
        body: ParWithRandom,
        persistent: bool,
        peek: bool,
        guard: Option<Par>,
        reissue: bool,
    ) -> Result<DispatchType, InterpreterError> {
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
        let consume = self.space.consume(
            sources,
            patterns,
            TaggedContinuation {
                seal: self.continuation_seal(&body)?,
                tagged_cont: Some(TaggedCont::ParBody(body)),
                guard,
            },
            persistent,
            peeks,
        );
        let consume_result = if reissue {
            reissued(consume).await?
        } else {
            consume.await?
        };
        let is_replay = self.space.is_replay().await;

        self.continue_consume_process(
            unpack_option_with_peek(consume_result),
            retry,
            peek,
            is_replay,
            Vec::new(),
        )
        .await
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
            Some((continuation, mut data_list, peek)) => {
                self.register_bitmask_channels(&data_list).await;
                if let Some((chan, data)) = retry {
                    // When a persistent produce triggers a peek COMM, the non-persistent
                    // peeked data on other channels was removed by RSpace. Re-issue it
                    // to preserve peek semantics (data should remain after peek read).
                    let peeks = if peek {
                        self.produce_peeks(&mut data_list)
                    } else {
                        Vec::new()
                    };
                    let mut futures: Vec<DispatchFuture> = self
                        .dispatch_task(continuation, data_list, is_replay, previous_output_as_par)
                        .into_iter()
                        .collect();
                    let reducer = self.clone();
                    let restored = data.random_state.clone();
                    futures.push(Box::pin(restore_scope(&restored, async move {
                        reducer.reissue_produce(chan, data).await
                    })));
                    futures.extend(peeks);
                    join_comm_tasks(futures).await
                } else if peek {
                    let peeks = self.produce_peeks(&mut data_list);
                    let mut futures: Vec<DispatchFuture> = self
                        .dispatch_task(continuation, data_list, is_replay, previous_output_as_par)
                        .into_iter()
                        .collect();
                    futures.extend(peeks);
                    join_comm_tasks(futures).await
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
    ) -> Result<DispatchType, InterpreterError> {
        let previous_output_as_par = previous_output
            .into_iter()
            .map(|bytes| {
                Par::decode(&bytes[..]).map_err(|e| InterpreterError::DecodeError(e.to_string()))
            })
            .collect::<Result<Vec<_>, _>>()?;

        match res {
            Some((continuation, mut data_list, _peek)) => {
                if let Some((binds, body, guard)) = retry {
                    let mut futures: Vec<DispatchFuture> = self
                        .dispatch_task(continuation, data_list, is_replay, previous_output_as_par)
                        .into_iter()
                        .collect();
                    let reducer = self.clone();
                    let restored = body.random_state.clone();
                    futures.push(Box::pin(restore_scope(&restored, async move {
                        reducer.reissue_consume(binds, body, peek, guard).await
                    })));
                    join_comm_tasks(futures).await
                } else if _peek {
                    let peeks = self.produce_peeks(&mut data_list);
                    let mut futures: Vec<DispatchFuture> = self
                        .dispatch_task(continuation, data_list, is_replay, previous_output_as_par)
                        .into_iter()
                        .collect();
                    futures.extend(peeks);
                    join_comm_tasks(futures).await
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
        continuation: FiredContinuation<BindPattern, TaggedContinuation>,
        data_list: Vec<CommDatum>,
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
        continuation: FiredContinuation<BindPattern, TaggedContinuation>,
        data_list: Vec<CommDatum>,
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

    /// Puts back what a peek removed. The dispatch needs only the matched data,
    /// so the channels and the removed data move out of `data_list`.
    fn produce_peeks(&self, data_list: &mut [CommDatum]) -> Vec<DispatchFuture> {
        data_list
            .iter_mut()
            .filter(|(_, _, _, persist)| !persist)
            .map(|(chan, _, removed_data, _)| {
                let self_clone = self.clone();
                let chan = std::mem::take(chan);
                let removed_data =
                    std::mem::replace(removed_data, ListParWithRandom::default().into())
                        .into_owned();
                let restored = removed_data.random_state.clone();
                Box::pin(restore_scope(&restored, async move {
                    self_clone.produce(chan, removed_data, false).await
                }))
                    as Pin<
                        Box<
                            dyn futures::Future<Output = Result<DispatchType, InterpreterError>>
                                + std::marker::Send,
                        >,
                    >
            })
            .collect()
    }

    /* Collect mergeable channels */

    async fn update_mergeable_channels(&self, chan: &Par) -> () {
        if let Some(merge_type) = self.is_mergeable_channel(chan) {
            let mut merge_chs_write = self.merge_chs.write().await;
            merge_chs_write.insert(chan.clone(), merge_type);
        }
    }

    async fn register_bitmask_channels(&self, data_list: &[CommDatum]) {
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

    async fn generated_message_eval(
        &self,
        term: GeneratedMessage<'_>,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        self.generated_message_step(term, env, rand).await
    }

    async fn generated_message_step(
        &self,
        term: GeneratedMessage<'_>,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        match term {
            GeneratedMessage::UseBlock(term) => {
                self.eval_use_block(term.into_owned(), env, rand).await
            }
            GeneratedMessage::Send(term) => {
                metrics::counter!(REDUCER_EVAL_SEND_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_send(&term, env, rand).await;
                metrics::counter!(REDUCER_EVAL_SEND_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::Receive(term) => {
                metrics::counter!(REDUCER_EVAL_RECEIVE_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_receive(term.into_owned(), env, rand).await;
                metrics::counter!(REDUCER_EVAL_RECEIVE_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::New(term) => {
                metrics::counter!(REDUCER_EVAL_NEW_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_new(term, env.clone(), rand).await;
                metrics::counter!(REDUCER_EVAL_NEW_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::Match(term) => {
                metrics::counter!(REDUCER_EVAL_MATCH_CALLS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(1);
                let start = std::time::Instant::now();
                let result = self.eval_match(term, env, rand).await;
                metrics::counter!(REDUCER_EVAL_MATCH_TIME_NS_METRIC, "source" => RHOLANG_METRICS_SOURCE)
                    .increment(start.elapsed().as_nanos() as u64);
                result
            }
            GeneratedMessage::If(term) => self.eval_if(term, env, rand).await,
            GeneratedMessage::Bundle(term) => self.eval_bundle(term.into_owned(), env, rand).await,
            GeneratedMessage::CostSignedTerm(term) => {
                self.eval_cost_signed_term(term.into_owned(), env, rand)
                    .await
            }
            GeneratedMessage::Expr(term) => match &term.expr_instance {
                Some(expr_instance) => match expr_instance {
                    ExprInstance::EVarBody(e) => {
                        let var = e.v.as_ref().expect("an EVar always holds a variable");
                        let res = self.eval_var(var, env)?;
                        self.eval(res, env, rand).await
                    }
                    ExprInstance::EMethodBody(_) => {
                        let res = self.eval_expr_to_par(&term, env)?;
                        self.eval(res, env, rand).await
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
        send: &Send,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        self.cost.charge(send_eval_cost())?;
        let eval_chan = self.eval_expr(unwrap_option_ref(&send.chan)?, env)?;
        let sub_chan = self.substitute.substitute_and_charge(eval_chan, 0, env)?;
        let unbundled = match single_bundle(&sub_chan) {
            Some(value) => {
                if !value.write_flag {
                    return Err(InterpreterError::ReduceError(
                        "Trying to send on non-writeable channel.".to_string(),
                    ));
                } else {
                    unwrap_option_safe(value.body)?
                }
            }
            None => sub_chan,
        };

        let subst_data = send
            .data
            .iter()
            .map(|expr| {
                let evaluated = self.eval_expr(expr, env)?;
                self.substitute.substitute_and_charge(evaluated, 0, env)
            })
            .collect::<Result<Vec<_>, InterpreterError>>()?;
        let params = send
            .params
            .as_ref()
            .map(|params| self.evaluated_send_params(params, env))
            .transpose()?;

        self.reified_produce(
            unbundled,
            ListParWithRandom {
                pars: subst_data,
                random_state: rand.to_bytes(),
                seal: self.stored_seal(),
            },
            send.persistent,
            params,
        )
        .await?;
        Ok(())
    }

    async fn eval_receive(
        &self,
        receive: Receive,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        self.cost.charge(receive_eval_cost())?;

        for signature in receive
            .binds
            .iter()
            .filter_map(|b| b.cost_signature.clone())
        {
            self.check_region_signature(signature, None, env).await?;
        }

        // Optional `where`-clause guard. The normalizer gives it the scope
        // of the body, so the first substitution replaces the variables
        // around the receive with their values and leaves pattern-bound
        // variables for the matcher to fill in. The second one gives the
        // stored form and its charge. Stored once on the TaggedContinuation
        // so it sees every bound variable across every bind. Plan §7.12.
        let subst_guard = match receive.condition {
            Some(c) if c != Par::default() => {
                let scoped = self
                    .substitute
                    .substitute(c, 0, &env.shift(receive.bind_count))?;
                Some(self.substitute.substitute_and_charge(scoped, 1, env)?)
            }
            _ => None,
        };

        let (binds, queries): (Vec<_>, Vec<_>) = receive
            .binds
            .into_iter()
            .map(|rb| {
                let q = self.unbundle_receive(&rb, env)?;
                let subst_patterns = rb
                    .patterns
                    .into_iter()
                    .map(|pattern| self.substitute.substitute_and_charge(pattern, 1, env))
                    .collect::<Result<Vec<_>, InterpreterError>>()?;
                let query = rb
                    .query_spec
                    .as_ref()
                    .map(|query| self.evaluated_query(query, env))
                    .transpose()?;

                Ok((
                    (
                        BindPattern {
                            patterns: subst_patterns,
                            remainder: rb.remainder,
                            free_count: rb.free_count,
                        },
                        q,
                    ),
                    query,
                ))
            })
            .collect::<Result<Vec<_>, InterpreterError>>()?
            .into_iter()
            .unzip();

        // A join in which any two channels resolve to the same name never matches:
        // the runtime counterpart of the normalizer's ReceiveOnSameChannelsError.
        let mut channels = HashSet::with_capacity(binds.len());
        if !binds.iter().all(|(_, channel)| channels.insert(channel)) {
            return Ok(());
        }

        // TODO: Allow for the environment to be stored with the body in the Tuplespace - OLD
        let subst_body = self.substitute.substitute_no_sort_and_charge(
            receive
                .body
                .expect("Receive.body: normalizer post-condition"),
            0,
            &env.shift(receive.bind_count),
        )?;

        self.reified_consume(
            binds,
            ParWithRandom {
                body: Some(subst_body),
                random_state: rand.to_bytes(),
            },
            receive.persistent,
            receive.peek,
            subst_guard,
            queries,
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
        match valproc.var_instance {
            Some(VarInstance::BoundVar(level)) => match env.get(&level) {
                Some(p) => {
                    self.cost.charge(var_eval_cost(&p))?;
                    Ok(p)
                }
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

    /// Matches `target` against `pattern` within the phlo the deploy has left,
    /// charging a phlo per match step. A match that runs out fails the deploy
    /// with out-of-phlo rather than reading as no match.
    fn charged_match(
        &self,
        target: &Par,
        pattern: Par,
    ) -> Result<Option<models::rust::utils::FreeMap>, InterpreterError> {
        let available = self.cost.get().value.max(0) as usize;
        let budget = StepBudget::new(available);
        let matched =
            SpatialMatcherContext::with_budget(budget.clone()).match_result(target, &pattern);
        self.cost
            .charge(match_steps_cost(available - budget.left()))?;
        if matched.is_none() && budget.exhausted() {
            return Err(InterpreterError::OutOfPhlogistonsError);
        }
        Ok(matched)
    }

    // TODO: review 'loop' matches 'tailRecM'
    async fn eval_match(
        &self,
        mat: Cow<'_, Match>,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        fn add_to_env(env: &Env<Par>, free_map: BTreeMap<i32, Par>, free_count: i32) -> Env<Par> {
            env.extended((0..free_count).map(|e| free_map.get(&e).cloned().unwrap_or_default()))
        }

        self.cost.charge(match_eval_cost())?;
        let evaled_target = self.eval_expr(
            mat.target
                .as_ref()
                .expect("Match.target: normalizer post-condition"),
            env,
        )?;
        let target = self
            .substitute
            .substitute_and_charge(evaled_target, 0, env)?;

        for mut case in cases_of(mat) {
            let pattern = match &mut case {
                Cow::Owned(case) => case.pattern.take(),
                Cow::Borrowed(case) => case.pattern.clone(),
            };
            let pattern =
                self.substitute
                    .substitute_and_charge(unwrap_option_safe(pattern)?, 1, env)?;
            let Some(free_map) = self.charged_match(&target, pattern)? else {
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

            return self
                .eval_shared(
                    part(case, |case| case.source, |case| case.source.as_ref())
                        .expect("MatchCase.source: protobuf no_box invariant"),
                    &case_env,
                    rand,
                )
                .await;
        }
        Ok(())
    }

    async fn eval_if(
        &self,
        conditional: Cow<'_, If>,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        self.cost.charge(match_eval_cost())?;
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
                self.eval_shared(
                    part(conditional, |c| c.if_true, |c| c.if_true.as_ref())
                        .expect("If.if_true: normalizer post-condition"),
                    env,
                    rand,
                )
                .await
            }
            Some(false) => {
                self.eval_shared(
                    part(conditional, |c| c.if_false, |c| c.if_false.as_ref())
                        .expect("If.if_false: normalizer post-condition"),
                    env,
                    rand,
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
        new: Cow<'_, New>,
        env: Env<Par>,
        mut rand: Blake2b512Random,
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
        let in_process_region = super::system_processes::in_process_region();
        for urn in &new.uri {
            if let Some(reason) = super::system_processes::urn_refusal(
                urn,
                self.urn_map.get(urn),
                fs_native_filtered,
                genesis,
                in_process_region,
            ) {
                return Err(InterpreterError::ReduceError(reason));
            }
        }

        self.cost.charge(new_bindings_cost(new.bind_count as i64))?;

        // Scope-trapped GC: for each rand-allocated binder, check whether its
        // bound variable in the body appears only in channel positions. If so,
        // record the fresh GPrivate.id in the per-deploy trapped set so the
        // checkpoint-time sweep can retire rspace entries keyed on it. URN
        // injections are system unforgeables and are deliberately excluded.
        // See docs/rholang/garbage-collection.md.
        let n_rand: usize = new.bind_count as usize - new.uri.len();
        let body_for_scan: &Par = new.p.as_ref().ok_or_else(|| {
            InterpreterError::BugFoundError("New body missing in eval_new".to_string())
        })?;
        let mut rand_ids: Vec<Vec<u8>> = Vec::with_capacity(n_rand);
        for i in 0..n_rand {
            let id: Vec<u8> = rand.next().iter().map(|&x| x as u8).collect();
            // The i-th rand.next() is pushed first in the env.extended loop
            // below, so it sits at the deepest level of the n_rand-slot batch
            // and resolves to de Bruijn index `bind_count - 1 - i` in the body.
            let body_db_index = (new.bind_count as usize) - 1 - i;
            if crate::rust::interpreter::garbage::is_scope_trapped(body_db_index, body_for_scan) {
                self.trapped_gprivates
                    .lock()
                    .expect("trapped_gprivates lock")
                    .insert(id.clone());
            }
            rand_ids.push(id);
        }
        let mut rand_ids_iter = rand_ids.into_iter();

        let mut alloc = |count: usize, urns: Vec<String>| {
            let simple_news = env.extended((0..(count - urns.len())).map(|_| {
                let id = rand_ids_iter
                    .next()
                    .expect("rand_ids pre-allocated for every rand slot");
                Par::default().with_unforgeables(vec![GUnforgeable {
                    unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id })),
                }])
            }));

            let add_urn = |new_env: Env<Par>, urn: String| match self.urn_map.get(&urn) {
                None => match new.injections.get(&urn) {
                    Some(p) => {
                        if p == &Par::default() {
                            Ok(new_env.put(Par::default()))
                        } else if let Some(gunf) = RhoUnforgeable::unapply(p) {
                            if let Some(instance) = gunf.unf_instance {
                                Ok(new_env.put(Par::default().with_unforgeables(vec![
                                    GUnforgeable {
                                        unf_instance: Some(instance),
                                    },
                                ])))
                            } else {
                                Err(InterpreterError::BugFoundError(
                                    "unf_instance field is None".to_string(),
                                ))
                            }
                        } else if let Some(expr) = RhoExpression::unapply(p) {
                            if let Some(instance) = expr.expr_instance {
                                Ok(new_env.put(Par::default().with_exprs(vec![Expr {
                                    expr_instance: Some(instance),
                                }])))
                            } else {
                                Err(InterpreterError::BugFoundError(
                                    "expr_instance field is None".to_string(),
                                ))
                            }
                        } else {
                            Err(InterpreterError::BugFoundError(
                                "invalid injection".to_string(),
                            ))
                        }
                    }
                    None => Err(InterpreterError::UnknownUrnError { urn }),
                },
                Some(p) => {
                    if urn == "rho:system:bitmaskMergeableTag"
                        && tracing::enabled!(
                            target: "f1r3fly.merge.tag_check.validation",
                            tracing::Level::DEBUG
                        )
                    {
                        use prost::Message;
                        let bytes = p.encode_to_vec();
                        let hex: String = bytes.iter().map(|b| format!("{:02x}", b)).collect();
                        tracing::debug!(
                            target: "f1r3fly.merge.tag_check.validation",
                            "URI lookup at deploy: rho:system:bitmaskMergeableTag -> Par hex={}",
                            hex,
                        );
                    }
                    Ok(new_env.put(p.clone()))
                }
            };

            urns.iter()
                .try_fold(simple_news, |acc, urn| add_urn(acc, urn.to_string()))
        };

        match alloc(new.bind_count as usize, new.uri.clone()) {
            Ok(bound) if new.space_types.is_empty() && self.space_ctx.is_none() => {
                let body = part(new, |new| new.p, |new| new.p.as_ref());
                self.eval_shared(unwrap_option_safe(body)?, &bound, rand)
                    .await
            }
            Ok(bound) => self.reified_new(new.into_owned(), &env, bound, rand).await,
            Err(e) => Err(e),
        }
    }

    fn unbundle_receive(&self, rb: &ReceiveBind, env: &Env<Par>) -> Result<Par, InterpreterError> {
        let eval_src = self.eval_expr(unwrap_option_ref(&rb.source)?, env)?;
        let subst = self.substitute.substitute_and_charge(eval_src, 0, env)?;
        reified_hooks::reject_query_source(rb.query_spec.as_ref())?;
        // Check if we try to read from bundled channel
        let unbndl = match single_bundle(&subst) {
            Some(value) => {
                if !value.read_flag {
                    return Err(InterpreterError::ReduceError(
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
    ) -> Result<(), InterpreterError> {
        self.eval(unwrap_option_safe(bundle.body)?, env, rand).await
    }

    fn seals_recorded(&self) -> bool { self.seal_records.load(Ordering::Relaxed) }

    fn stored_seal(&self) -> Option<models::rhoapi::SealRecordProto> {
        if self.seals_recorded() {
            seal::current().map(|record| record.to_proto())
        } else {
            None
        }
    }

    fn continuation_seal(
        &self,
        body: &ParWithRandom,
    ) -> Result<Option<models::rhoapi::SealRecordProto>, InterpreterError> {
        if !self.seals_recorded() {
            return Ok(None);
        }
        let Some(record) = seal::current() else {
            return Ok(None);
        };
        let mut stored = record.to_proto();
        let Some(term_seal) = elaborated_continuation(body.body.as_ref()) else {
            return Ok(Some(stored));
        };
        if record.origin_digest() != term_seal.origin.as_slice() {
            return Ok(Some(stored));
        }
        if let Some(origin) = stored.origin.as_mut() {
            origin.phlo_limit = term_seal.phlo_limit;
        }
        Ok(Some(stored))
    }

    pub fn request_elaboration(&self) { self.elaborate_next.store(true, Ordering::Relaxed) }

    pub fn take_elaboration(&self) -> bool {
        self.seals_recorded() && self.elaborate_next.swap(false, Ordering::Relaxed)
    }

    pub async fn elaboration_origin(&self) -> Option<models::rhoapi::SealOrigin> {
        self.deployment_record()
            .await
            .and_then(|record| record.to_proto().origin)
    }

    async fn deployment_record(&self) -> Option<SealRecord> {
        if !self.seals_recorded() {
            return None;
        }
        let data = self.deploy_data.read().await;
        let signers = std::iter::once(&data.deployer_id)
            .chain(data.cosigners.iter())
            .map(WalletOwner::from_public_key)
            .collect::<Result<Vec<_>, _>>()
            .ok()?;
        Some(SealRecord::deployment(signers.first()?.clone(), Origin {
            envelope: data.deploy_id.clone(),
            signers,
            phlo_price: data.phlo_price,
            phlo_limit: data.phlo_limit,
        }))
    }

    async fn region_signers(
        &self,
        refused: &(dyn Fn(String) -> InterpreterError + Sync),
    ) -> Result<Vec<WalletOwner>, InterpreterError> {
        if let Some(record) = seal::current() {
            return Ok(record.origin.signers.clone());
        }
        if self.seals_recorded() {
            return Err(refused("the code runs outside every seal".to_string()));
        }
        let data = self.deploy_data.read().await;
        std::iter::once(&data.deployer_id)
            .chain(data.cosigners.iter())
            .map(WalletOwner::from_public_key)
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| refused(e.to_string()))
    }

    async fn stack_writer(
        &self,
        refused: &(dyn Fn(String) -> InterpreterError + Sync),
    ) -> Result<WalletOwner, InterpreterError> {
        if let Some(record) = seal::current() {
            return Ok(record.owner.clone());
        }
        if self.seals_recorded() {
            return Err(refused(
                "a stack outside every seal has no payer".to_string(),
            ));
        }
        WalletOwner::from_public_key(&self.deploy_data.read().await.deployer_id)
            .map_err(|e| refused(e.to_string()))
    }

    async fn check_region_signature(
        &self,
        signature: CostSignature,
        body: Option<&Par>,
        env: &Env<Par>,
    ) -> Result<(WalletOwner, SealKind), InterpreterError> {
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
        let signers = if others.is_empty() {
            Vec::new()
        } else {
            self.region_signers(&refused).await?
        };
        for component in &others {
            let owner =
                signature_owner_among(component, &signers).map_err(|e| refused(e.to_string()))?;
            if !held_or_signed(&owner, &signers) {
                return Err(refused(format!("{owner:?}")));
            }
        }
        let owner =
            signature_owner_among(&signature, &signers).map_err(|e| refused(e.to_string()))?;
        let kind = if others.is_empty() {
            SealKind::Process
        } else {
            SealKind::Signed
        };
        Ok((owner, kind))
    }

    async fn eval_cost_stack(
        &self,
        stack: &CostStack,
        env: &Env<Par>,
    ) -> Result<(), InterpreterError> {
        self.pay_stacks_from(TokenKind::rev(), None, std::slice::from_ref(stack), env)
            .await
    }

    async fn pay_stacks_from(
        &self,
        kind: TokenKind,
        writer: Option<WalletOwner>,
        stacks: &[CostStack],
        env: &Env<Par>,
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
            Some(writer) => writer,
            None => self.stack_writer(&refused).await?,
        };
        let payees = self.stack_payees(stacks, env, &refused)?;
        let store = self
            .space
            .hot_store()
            .ok_or_else(|| refused("the native token layer is unavailable".to_string()))?;
        let wallets = RevStacks::over_hot_store(store).of_kind(&kind);
        let held = if kind.is_rev() {
            reservation(wallets.cells(), &writer)
                .map_err(|e| refused(e.to_string()))?
                .held
        } else {
            RevAmount::ZERO
        };
        let total = RevAmount::checked_sum(payees.iter().map(|(_, units)| *units))
            .ok_or_else(|| refused("the stack total overflows".to_string()))?;
        let balance = wallets
            .balance(&writer)
            .map_err(|e| refused(e.to_string()))?;
        if journal_open(wallets.cells()) {
            return journaled_transfers(wallets.cells(), balance, held, &kind, &writer, &payees)
                .map_err(|e| refused(e.to_string()));
        }
        if balance < total.saturating_add(held) {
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

    async fn mint_stacks(
        &self,
        kind: TokenKind,
        stacks: &[CostStack],
        env: &Env<Par>,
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
        let store = self
            .space
            .hot_store()
            .ok_or_else(|| refused("the native token layer is unavailable".to_string()))?;
        let wallets = RevStacks::over_hot_store(store).of_kind(&kind);
        let minted = payees
            .into_iter()
            .map(|(payee, units)| JournalEntry::mint(kind.clone(), payee, units))
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| refused(e.to_string()))?;
        let journaled = journal_open(wallets.cells());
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
            match payees.iter_mut().find(|(payee, _)| *payee == owner) {
                Some((_, units)) => *units = units.saturating_add(RevAmount::from(1u64)),
                None => payees.push((owner, RevAmount::from(1u64))),
            }
        }
        Ok(payees)
    }

    async fn eval_cost_signed_term(
        &self,
        term: CostSignedTerm,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        let term_seal = term.seal;
        let signature = unwrap_option_safe(term.signature)?;
        let body = unwrap_option_safe(term.body)?;
        if is_stack_body(&body) {
            let resolved = self
                .substitute
                .substitute_cost_signature(signature.clone(), 0, env)?;
            if let Some((stack, payer)) = split_kind(&resolved)? {
                let writer = match payer {
                    Some(payer) => Some(self.check_region_signature(payer, None, env).await?.0),
                    None => None,
                };
                return if stack.mint {
                    self.mint_stacks(stack.kind, &body.cost_stacks, env).await
                } else {
                    self.pay_stacks_from(stack.kind, writer, &body.cost_stacks, env)
                        .await
                };
            }
        }
        let span = membrane::AttributionSpan::start();
        let refused = |reason: &str| {
            InterpreterError::ReduceError(format!("an elaborated seal is refused: {reason}"))
        };
        let from_deployment = term_seal.is_some();
        if from_deployment && self.seals_recorded() && seal::current().is_none() {
            return Err(refused("a term from a deployment runs outside every seal"));
        }
        let own_seal = match (seal::current(), term_seal) {
            (Some(record), Some(term_seal))
                if term_seal.origin.as_slice() == record.origin_digest() =>
            {
                Some(term_seal)
            }
            _ => None,
        };
        if own_seal.is_none() && names_a_signer(&signature) {
            return Err(refused(
                "it names a signer by index outside the origin that wrote it",
            ));
        }
        // A signature that names only signers by index is closed: what it
        // enters depends on the running record and the term's seal alone, so
        // the check is made once per run and its result reused.
        let closed = match (&own_seal, seal::current()) {
            (Some(term_seal), Some(record)) => signers_only(&signature)
                .map(|signers| (record, signers, term_seal.kind, term_seal.phlo_limit)),
            _ => None,
        };
        if let Some((record, signers, kind, phlo_limit)) = &closed {
            if let Some(entered) = seal::entered(record, signers, *kind, *phlo_limit) {
                drop(span);
                return seal::within(Some(entered), self.eval(body, env, rand)).await;
            }
        }
        let (owner, kind) = self
            .check_region_signature(signature, Some(&body), env)
            .await?;
        match (seal::current(), own_seal) {
            (Some(record), Some(term_seal)) => {
                let kind = SealKind::from_tag(term_seal.kind)
                    .ok_or_else(|| refused("it names no kind"))?;
                let entered = record.enter(owner, kind).with_limit(term_seal.phlo_limit);
                if let Some((from, signers, kind, phlo_limit)) = &closed {
                    seal::remember_entered(from, signers, *kind, *phlo_limit, &entered);
                }
                drop(span);
                seal::within(Some(entered), self.eval(body, env, rand)).await
            }
            (Some(record), None) => {
                let entered = record.enter(owner, kind);
                drop(span);
                seal::within(Some(entered), self.eval(body, env, rand)).await
            }
            (None, _) => {
                drop(span);
                self.eval(body, env, rand).await
            }
        }
    }

    // Public here for testing purposes
    pub fn eval_expr_to_par(&self, expr: &Expr, env: &Env<Par>) -> Result<Par, InterpreterError> {
        match unwrap_option_ref(&expr.expr_instance)? {
            ExprInstance::EVarBody(evar) => {
                let p = self.eval_var(unwrap_option_ref(&evar.v)?, env)?;
                if is_sorted_value(&p) {
                    self.charge_value(&p)?;
                    return Ok(p);
                }
                self.eval_expr(&p, env)
            }
            ExprInstance::EMethodBody(emethod) => {
                self.cost.charge(method_call_cost())?;
                let evaled_target = self.eval_expr(unwrap_option_ref(&emethod.target)?, env)?;
                let evaled_args: Vec<Par> = emethod
                    .arguments
                    .iter()
                    .map(|arg| self.eval_expr(arg, env))
                    .collect::<Result<Vec<_>, InterpreterError>>()?;

                let result_par = match self.method(&emethod.method_name) {
                    Some(_method) => _method.apply(evaled_target, evaled_args, env)?,
                    None => {
                        return Err(InterpreterError::ReduceError(format!(
                            "Unimplemented method: {}",
                            emethod.method_name
                        )));
                    }
                };

                Ok(result_par)
            }
            _ => Ok(Par::default().with_exprs(vec![self.eval_expr_to_expr(expr, env)?])),
        }
    }

    fn eval_expr_to_expr(&self, expr: &Expr, env: &Env<Par>) -> Result<Expr, InterpreterError> {
        let _level = EvaluationDepth::enter()?;
        with_stack_headroom(|| self.eval_expr_to_expr_at_level(expr, env))
    }

    fn eval_expr_to_expr_at_level(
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
                    self.cost.charge(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopb(b1, b2))),
                    })
                }

                (ExprInstance::GInt(i1), ExprInstance::GInt(i2)) => {
                    self.cost.charge(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(i1, i2))),
                    })
                }

                (ExprInstance::GUint64(u1), ExprInstance::GUint64(u2)) => {
                    self.cost.charge(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GInt32(u1), ExprInstance::GInt32(u2)) => {
                    self.cost.charge(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GUint32(u1), ExprInstance::GUint32(u2)) => {
                    self.cost.charge(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GUint16(u1), ExprInstance::GUint16(u2)) => {
                    self.cost.charge(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GUint8(u1), ExprInstance::GUint8(u2)) => {
                    self.cost.charge(comparison_cost())?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(u1.cmp(&u2) as i64, 0))),
                    })
                }

                (ExprInstance::GString(s1), ExprInstance::GString(s2)) => {
                    self.cost
                        .charge(string_comparison_cost(s1.len(), s2.len()))?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relops(s1, s2))),
                    })
                }

                (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                    self.cost.charge(comparison_cost())?;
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
                    self.cost.charge(comparison_cost())?;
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
                    self.cost
                        .charge(bigint_comparison_cost(b1.len(), b2.len()))?;
                    let cmp = compare_twos_complement_bytes(&b1, &b2);
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(cmp as i64, 0))),
                    })
                }

                (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                    self.cost.charge(bigrat_comparison_cost(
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
                    self.cost.charge(bigint_comparison_cost(
                        fp1.unscaled.len(),
                        fp2.unscaled.len(),
                    ))?;
                    let cmp = compare_fixed_points(&fp1, &fp2)?;
                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(relopi(cmp as i64, 0))),
                    })
                }

                _ => Err(InterpreterError::ReduceError(format!(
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
                                InterpreterError::ReduceError(
                                    "Arithmetic overflow in negation".to_string(),
                                )
                            })?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(result)),
                            })
                        }
                        ExprInstance::GInt32(i) => {
                            let result = i.checked_neg().ok_or_else(|| {
                                InterpreterError::ReduceError(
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
                            self.cost.charge(bigint_negation_cost(bytes.len()))?;
                            make_bigint_expr(negate_twos_complement(&bytes), "negation")
                        }
                        ExprInstance::GBigRat(rat) => {
                            self.cost
                                .charge(bigrat_negation_cost(rat.numerator.len()))?;
                            make_bigrat_expr(
                                models::rhoapi::GBigRational {
                                    numerator: negate_twos_complement(&rat.numerator),
                                    denominator: rat.denominator,
                                },
                                "negation",
                            )
                        }
                        ExprInstance::GFixedPoint(fp) => {
                            self.cost.charge(bigint_negation_cost(fp.unscaled.len()))?;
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
                            self.cost.charge(multiplication_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Mul, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.cost.charge(multiplication_cost())?;
                            let result = lhs.checked_mul(rhs).ok_or_else(|| {
                                InterpreterError::ReduceError(format!(
                                    "Arithmetic overflow in multiplication: {} * {}",
                                    lhs, rhs
                                ))
                            })?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(result)),
                            })
                        }
                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.cost.charge(multiplication_cost())?;
                            let result = f64::from_bits(d1) * f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }
                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.cost.charge(multiplication_cost())?;
                            let result = f32::from_bits(d1) * f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }
                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.cost
                                .charge(bigint_multiplication_cost(b1.len(), b2.len()))?;
                            make_bigint_expr(multiply_twos_complement(&b1, &b2), "multiplication")
                        }
                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.cost.charge(bigrat_multiplication_cost(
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
                            self.cost.charge(bigint_multiplication_cost(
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
                            self.cost.charge(division_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Div, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.cost.charge(division_cost())?;
                            if rhs == 0 {
                                return Err(InterpreterError::ReduceError(
                                    "Division by zero".to_string(),
                                ));
                            }
                            if lhs == i64::MIN && rhs == -1 {
                                return Err(InterpreterError::ReduceError(
                                    "Arithmetic overflow in division".to_string(),
                                ));
                            }
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs / rhs)),
                            })
                        }
                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.cost.charge(division_cost())?;
                            let result = f64::from_bits(d1) / f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }
                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.cost.charge(division_cost())?;
                            let result = f32::from_bits(d1) / f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }
                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.cost.charge(bigint_division_cost(b1.len(), b2.len()))?;
                            if is_zero_twos_complement(&b2) {
                                return Err(InterpreterError::ReduceError(
                                    "Division by zero".to_string(),
                                ));
                            }
                            make_bigint_expr(divide_twos_complement(&b1, &b2), "division")
                        }
                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.cost.charge(bigrat_division_cost(
                                r1.numerator.len(),
                                r1.denominator.len(),
                                r2.numerator.len(),
                                r2.denominator.len(),
                            ))?;
                            if is_zero_twos_complement(&r2.numerator) {
                                return Err(InterpreterError::ReduceError(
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
                            self.cost.charge(bigint_division_cost(
                                fp1.unscaled.len(),
                                fp2.unscaled.len(),
                            ))?;
                            if is_zero_twos_complement(&fp2.unscaled) {
                                return Err(InterpreterError::ReduceError(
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
                            self.cost.charge(modulo_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Mod, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.cost.charge(modulo_cost())?;
                            if rhs == 0 {
                                return Err(InterpreterError::ReduceError(
                                    "Modulo by zero".to_string(),
                                ));
                            }
                            if lhs == i64::MIN && rhs == -1 {
                                return Err(InterpreterError::ReduceError(
                                    "Arithmetic overflow in modulo".to_string(),
                                ));
                            }
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs % rhs)),
                            })
                        }
                        (ExprInstance::GDouble(_), ExprInstance::GDouble(_))
                        | (ExprInstance::GFloat32(_), ExprInstance::GFloat32(_)) => {
                            Err(InterpreterError::ReduceError(
                                "Modulus not defined on floating point".to_string(),
                            ))
                        }
                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.cost.charge(bigint_modulo_cost(b1.len(), b2.len()))?;
                            if is_zero_twos_complement(&b2) {
                                return Err(InterpreterError::ReduceError(
                                    "Modulo by zero".to_string(),
                                ));
                            }
                            make_bigint_expr(modulo_twos_complement(&b1, &b2), "%")
                        }
                        (ExprInstance::GBigRat(_), ExprInstance::GBigRat(r2)) => {
                            if is_zero_twos_complement(&r2.numerator) {
                                return Err(InterpreterError::ReduceError(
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
                            self.cost.charge(bigint_modulo_cost(
                                fp1.unscaled.len(),
                                fp2.unscaled.len(),
                            ))?;
                            if is_zero_twos_complement(&fp2.unscaled) {
                                return Err(InterpreterError::ReduceError(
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
                            self.cost.charge(sum_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Add, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.cost.charge(sum_cost())?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs.wrapping_add(rhs))),
                            })
                        }

                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.cost.charge(sum_cost())?;
                            let result = f64::from_bits(d1) + f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }

                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.cost.charge(sum_cost())?;
                            let result = f32::from_bits(d1) + f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }

                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.cost.charge(bigint_sum_cost(b1.len(), b2.len()))?;
                            make_bigint_expr(add_twos_complement(&b1, &b2), "+")
                        }

                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.cost.charge(bigrat_sum_cost(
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
                            self.cost
                                .charge(bigint_sum_cost(fp1.unscaled.len(), fp2.unscaled.len()))?;
                            make_fixedpoint_expr(
                                models::rhoapi::GFixedPoint {
                                    unscaled: add_twos_complement(&fp1.unscaled, &fp2.unscaled),
                                    scale: fp1.scale,
                                },
                                "+",
                            )
                        }

                        (ExprInstance::ESetBody(lhs), rhs) => {
                            self.cost.charge(op_call_cost())?;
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
                            self.cost.charge(subtraction_cost())?;
                            return Ok(Expr {
                                expr_instance: Some(eval_sized_int_op(SizedIntOp::Sub, lhs, rhs)?),
                            });
                        }
                    }

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GInt(lhs), ExprInstance::GInt(rhs)) => {
                            self.cost.charge(subtraction_cost())?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GInt(lhs.wrapping_sub(rhs))),
                            })
                        }

                        (ExprInstance::GDouble(d1), ExprInstance::GDouble(d2)) => {
                            self.cost.charge(subtraction_cost())?;
                            let result = f64::from_bits(d1) - f64::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GDouble(result.to_bits())),
                            })
                        }

                        (ExprInstance::GFloat32(d1), ExprInstance::GFloat32(d2)) => {
                            self.cost.charge(subtraction_cost())?;
                            let result = f32::from_bits(d1) - f32::from_bits(d2);
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GFloat32(result.to_bits())),
                            })
                        }

                        (ExprInstance::GBigInt(b1), ExprInstance::GBigInt(b2)) => {
                            self.cost
                                .charge(bigint_subtraction_cost(b1.len(), b2.len()))?;
                            make_bigint_expr(subtract_twos_complement(&b1, &b2), "-")
                        }

                        (ExprInstance::GBigRat(r1), ExprInstance::GBigRat(r2)) => {
                            self.cost.charge(bigrat_subtraction_cost(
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
                            self.cost.charge(bigint_subtraction_cost(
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
                            self.cost.charge(op_call_cost())?;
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
                            self.cost.charge(op_call_cost())?;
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
                    self.cost.charge(equality_check_cost(&sv1, &sv2))?;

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
                    self.cost.charge(equality_check_cost(&sv1, &sv2))?;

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
                    self.cost.charge(boolean_and_cost())?;

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::GBool(b1 && b2)),
                    })
                }

                ExprInstance::EOrBody(EOr { p1, p2 }) => {
                    let b1 = self.eval_to_bool(p1.as_ref().unwrap(), env)?;
                    let b2 = self.eval_to_bool(p2.as_ref().unwrap(), env)?;
                    self.cost.charge(boolean_or_cost())?;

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

                    let matched = self.charged_match(&subst_target, subst_pattern)?.is_some();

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
                                Err(InterpreterError::ReduceError(format!(
                                    "Error: interpolation doesn't support {:?}",
                                    get_type(value),
                                )))
                            }

                            _ => Err(InterpreterError::ReduceError(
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

                    self.cost.charge(op_call_cost())?;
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

                                self.cost.charge(interpolate_cost(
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
                    self.cost.charge(op_call_cost())?;
                    let v1 = self.eval_single_expr(p1.as_ref().unwrap(), env)?;
                    let v2 = self.eval_single_expr(p2.as_ref().unwrap(), env)?;

                    match (v1.expr_instance.unwrap(), v2.expr_instance.unwrap()) {
                        (ExprInstance::GString(lhs), ExprInstance::GString(rhs)) => {
                            self.cost
                                .charge(string_append_cost(lhs.len() as i64, rhs.len() as i64))?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GString(lhs + &rhs)),
                            })
                        }

                        (ExprInstance::GByteArray(lhs), ExprInstance::GByteArray(rhs)) => {
                            self.cost
                                .charge(byte_array_append_cost(lhs.len(), rhs.len()))?;
                            Ok(Expr {
                                expr_instance: Some(ExprInstance::GByteArray(
                                    lhs.into_iter().chain(rhs.into_iter()).collect(),
                                )),
                            })
                        }

                        (ExprInstance::EListBody(lhs), ExprInstance::EListBody(rhs)) => {
                            self.cost.charge(list_append_cost(lhs.ps.len()))?;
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
                    self.cost.charge(op_call_cost())?;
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
                    self.cost.charge(collection_eval_cost(e1.ps.len()))?;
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
                    self.cost.charge(collection_eval_cost(e1.ps.len()))?;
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

                ExprInstance::EFreeBody(free) => {
                    self.cost.charge(collection_eval_cost(free.args.len()))?;
                    let args = free
                        .args
                        .iter()
                        .map(|p| {
                            self.eval_expr(p, env)
                                .map(|p| self.update_locally_free_par(p))
                        })
                        .collect::<Result<Vec<_>, InterpreterError>>()?;

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::EFreeBody(models::rhoapi::EFree {
                            theory: free.theory.clone(),
                            args,
                        })),
                    })
                }

                ExprInstance::EParamsBody(params) => {
                    self.cost.charge(collection_eval_cost(
                        params.positional.len() + params.named.len(),
                    ))?;
                    let positional = params
                        .positional
                        .iter()
                        .map(|p| {
                            self.eval_expr(p, env)
                                .map(|p| self.update_locally_free_par(p))
                        })
                        .collect::<Result<Vec<_>, InterpreterError>>()?;
                    let named = params
                        .named
                        .iter()
                        .map(|(key, p)| {
                            self.eval_expr(p, env)
                                .map(|p| (key.clone(), self.update_locally_free_par(p)))
                        })
                        .collect::<Result<BTreeMap<_, _>, InterpreterError>>()?;

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::EParamsBody(
                            models::rhoapi::SendParams { positional, named },
                        )),
                    })
                }

                ExprInstance::ESetBody(eset) => {
                    self.cost.charge(collection_eval_cost(eset.ps.len()))?;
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
                    self.cost.charge(collection_eval_cost(2 * emap.kvs.len()))?;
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

                    Ok(Expr {
                        expr_instance: Some(ExprInstance::EMapBody(EMap {
                            kvs: ParMapTypeMapper::sorted_kvs(evaled_ps),
                            connective_used: emap.connective_used,
                            locally_free: emap.locally_free.clone(),
                            remainder: emap.remainder.clone(),
                        })),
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
                    self.cost.charge(method_call_cost())?;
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
                            return Err(InterpreterError::ReduceError(format!(
                                "Unimplemented method: {:?}",
                                method_name
                            )));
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
            outer: &'a DebruijnInterpreter,
        }

        impl<'a> NthMethod<'a> {
            fn local_nth(&self, ps: &[Par], nth: usize) -> Result<Par, InterpreterError> {
                if ps.len() > nth {
                    Ok(ps[nth].clone())
                } else {
                    Err(InterpreterError::ReduceError(format!(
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

                self.outer.cost.charge(nth_method_call_cost())?;
                let nth = self.outer.eval_to_i64(&args[0], env)? as usize;
                let v = self.outer.eval_own_single_expr(p, env)?;

                match v.expr_instance.unwrap() {
                    ExprInstance::EListBody(EList { ps, .. }) => self.local_nth(&ps, nth),
                    ExprInstance::ETupleBody(ETuple { ps, .. }) => self.local_nth(&ps, nth),
                    ExprInstance::GByteArray(bs) => {
                        if nth < bs.len() {
                            let b = bs[nth]; // Convert to unsigned;
                            let p = new_gint_par(b as i64, Vec::new(), false);
                            Ok(p)
                        } else {
                            Err(InterpreterError::ReduceError(format!(
                                "Error: index out of bound: {}",
                                nth
                            )))
                        }
                    }
                    _ => Err(InterpreterError::ReduceError(String::from(
                        "Error: nth applied to something that wasn't a list or tuple.",
                    ))),
                }
            }
        }

        Box::new(NthMethod { outer: self })
    }

    fn to_byte_array_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToByteArrayMethod<'a> {
            outer: &'a DebruijnInterpreter,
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

                self.outer.cost.charge(to_byte_array_cost(&expr_subst))?;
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
            outer: &'a DebruijnInterpreter,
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
                                self.outer.cost.charge(hex_to_bytes_cost(&encoded))?;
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

                        None => Err(InterpreterError::ReduceError(String::from(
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
            outer: &'a DebruijnInterpreter,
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
                                self.outer.cost.charge(bytes_to_hex_cost(&bytes))?;

                                let str =
                                    bytes.iter().map(|byte| format!("{:02x}", byte)).collect();

                                Ok(new_gstring_par(str, Vec::new(), false))
                            }

                            other => Err(InterpreterError::MethodNotDefined {
                                method: String::from("BytesToHex"),
                                other_type: get_type(other),
                            }),
                        },

                        None => Err(InterpreterError::ReduceError(String::from(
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
            outer: &'a DebruijnInterpreter,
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
                            self.outer.cost.charge(concat_bytes_cost(total))?;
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
            outer: &'a DebruijnInterpreter,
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
                            self.outer.cost.charge(valid_utf8_prefix_len_cost(&bytes))?;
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
            outer: &'a DebruijnInterpreter,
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
                            self.outer.cost.charge(decode_utf8_cost(&bytes))?;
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
            outer: &'a DebruijnInterpreter,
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
                                self.outer.cost.charge(hex_to_bytes_cost(&utf8_string))?;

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

                        None => Err(InterpreterError::ReduceError(String::from(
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
            outer: &'a DebruijnInterpreter,
        }

        impl<'a> UnionMethod<'a> {
            fn union(&self, base_expr: &Expr, other_expr: &Expr) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    other_expr.expr_instance.clone().unwrap(),
                ) {
                    (ExprInstance::ESetBody(base_set), ExprInstance::ESetBody(other_set)) => {
                        self.outer
                            .cost
                            .charge(union_cost(other_set.ps.len() as i64))?;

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
                            .cost
                            .charge(union_cost(other_map.kvs.len() as i64))?;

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
                            .cost
                            .charge(union_cost(other_pathmap.ps.len() as i64))?;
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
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
            outer: &'a DebruijnInterpreter,
        }

        impl<'a> DiffMethod<'a> {
            fn diff(&self, base_expr: &Expr, other_expr: &Expr) -> Result<Expr, InterpreterError> {
                match (
                    base_expr.expr_instance.clone().unwrap(),
                    other_expr.expr_instance.clone().unwrap(),
                ) {
                    (ExprInstance::ESetBody(base_set), ExprInstance::ESetBody(other_set)) => {
                        self.outer
                            .cost
                            .charge(diff_cost(other_set.ps.len() as i64))?;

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
                            .cost
                            .charge(diff_cost(other_emap.kvs.len() as i64))?;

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
                            .cost
                            .charge(diff_cost(other_pathmap.ps.len() as i64))?;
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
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
            outer: &'a DebruijnInterpreter,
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
                            .cost
                            .charge(union_cost(other_pathmap.ps.len() as i64))?;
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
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
            outer: &'a DebruijnInterpreter,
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
                            .cost
                            .charge(union_cost(other_pathmap.ps.len() as i64))?;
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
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
            outer: &'a DebruijnInterpreter,
        }

        impl<'a> DropHeadMethod<'a> {
            fn drop_head(&self, base_expr: &Expr, n: i64) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(base_pathmap) => {
                        let base_rmap =
                            PathMapCrateTypeMapper::e_pathmap_to_rholang_pathmap(&base_pathmap);
                        if n < 0 {
                            return Err(InterpreterError::ReduceError(format!(
                                "dropHead argument must be non-negative, got: {}",
                                n
                            )));
                        }
                        self.outer.cost.charge(union_cost(n))?;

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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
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
            outer: &'a DebruijnInterpreter,
        }

        impl<'a> RunMethod<'a> {
            fn run(&self, base_expr: &Expr, _other_expr: &Expr) -> Result<Expr, InterpreterError> {
                match base_expr.expr_instance.clone().unwrap() {
                    ExprInstance::EPathmapBody(base_pathmap) => {
                        // For run method, we ignore the other parameter and return self
                        self.outer.cost.charge(union_cost(1))?;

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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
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
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.create_read_zipper(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(ReadZipperMethod { outer: self })
    }

    fn read_zipper_at_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ReadZipperAtMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let path = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.create_read_zipper_at(&base_expr, &path)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(ReadZipperAtMethod { outer: self })
    }

    fn write_zipper_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct WriteZipperMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.create_write_zipper(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(WriteZipperMethod { outer: self })
    }

    fn write_zipper_at_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct WriteZipperAtMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let path = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.create_write_zipper_at(&base_expr, &path)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(WriteZipperAtMethod { outer: self })
    }

    fn descend_to_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DescendToMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let path = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.descend_to(&base_expr, &path)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(DescendToMethod { outer: self })
    }

    fn get_leaf_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetLeafMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(lookup_cost())?;
                self.get_leaf(&base_expr)
            }
        }

        Box::new(GetLeafMethod { outer: self })
    }

    fn get_subtrie_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetSubtrieMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(lookup_cost())?;
                self.get_subtrie(&base_expr)
            }
        }

        Box::new(GetSubtrieMethod { outer: self })
    }

    fn set_leaf_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SetLeafMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let value = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(add_cost())?;
                let result = self.set_leaf(&base_expr, &value)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(SetLeafMethod { outer: self })
    }

    fn set_subtrie_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SetSubtrieMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let source_par = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.set_subtrie(&base_expr, &source_par)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(SetSubtrieMethod { outer: self })
    }

    fn remove_leaf_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct RemoveLeafMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(remove_cost())?;
                let result = self.remove_leaf(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(RemoveLeafMethod { outer: self })
    }

    fn remove_branches_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct RemoveBranchesMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(remove_cost())?;
                let result = self.remove_branches(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(RemoveBranchesMethod { outer: self })
    }

    fn graft_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GraftMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let source_expr = self.outer.eval_single_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.graft(&base_expr, &source_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(GraftMethod { outer: self })
    }

    fn join_into_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct JoinIntoMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                            .cost
                            .charge(union_cost(source_pathmap.ps.len() as i64))?;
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
                            .cost
                            .charge(union_cost(source_pathmap.ps.len() as i64))?;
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
                            .cost
                            .charge(union_cost(source_pathmap.ps.len() as i64))?;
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
                            .cost
                            .charge(union_cost(source_pathmap.ps.len() as i64))?;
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let source_expr = self.outer.eval_single_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.join_into(&base_expr, &source_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(JoinIntoMethod { outer: self })
    }

    fn at_path_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AtPathMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let path_par = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                self.at_path(&base_expr, &path_par)
            }
        }

        Box::new(AtPathMethod { outer: self })
    }

    fn path_exists_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct PathExistsMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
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
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let path_par = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.create_path(&base_expr, &path_par)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(CreatePathMethod { outer: self })
    }

    fn prune_path_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct PrunePathMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(remove_cost())?;
                let result = self.prune_path(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(PrunePathMethod { outer: self })
    }

    fn reset_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ResetMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
                let result = self.reset(&base_expr)?;
                Ok(Par::default().with_exprs(vec![result]))
            }
        }

        Box::new(ResetMethod { outer: self })
    }

    fn ascend_one_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AscendOneMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
                self.ascend_one(&base_expr)
            }
        }

        Box::new(AscendOneMethod { outer: self })
    }

    fn ascend_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AscendMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let steps_par = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                self.ascend(&base_expr, &steps_par)
            }
        }

        Box::new(AscendMethod { outer: self })
    }

    fn child_count_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ChildCountMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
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
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
                self.descend_first(&base_expr)
            }
        }

        Box::new(DescendFirstMethod { outer: self })
    }

    fn descend_indexed_branch_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DescendIndexedBranchMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                let idx_par = self.outer.eval_expr(&args[0], env)?;
                self.outer.cost.charge(union_cost(1))?;
                self.descend_indexed(&base_expr, &idx_par)
            }
        }

        Box::new(DescendIndexedBranchMethod { outer: self })
    }

    fn to_next_sibling_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToNextSiblingMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
                self.to_next_sibling(&base_expr)
            }
        }

        Box::new(ToNextSiblingMethod { outer: self })
    }

    fn to_prev_sibling_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToPrevSiblingMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
                self.outer.cost.charge(union_cost(1))?;
                self.to_prev_sibling(&base_expr)
            }
        }

        Box::new(ToPrevSiblingMethod { outer: self })
    }

    // ============ END ZIPPER METHODS ============

    fn add_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct AddMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let element = self.outer.eval_expr(&args[0], env)?;
                    self.outer.cost.charge(add_cost())?;
                    let result = self.add(base_expr, element)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(AddMethod { outer: self })
    }

    fn delete_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct DeleteMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let element = self.outer.eval_expr(&args[0], env)?;
                    //TODO(mateusz.gorski): think whether deletion of an element from the collection should dependent on the collection type/size - OLD
                    self.outer.cost.charge(remove_cost())?;
                    let result = self.delete(base_expr, element)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(DeleteMethod { outer: self })
    }

    fn contains_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ContainsMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let element = self.outer.eval_expr(&args[0], env)?;
                    self.outer.cost.charge(lookup_cost())?;
                    let result = self.contains(base_expr, element)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(ContainsMethod { outer: self })
    }

    fn get_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let key = self.outer.eval_expr(&args[0], env)?;
                    self.outer.cost.charge(lookup_cost())?;
                    let result = self.get(base_expr, key)?;
                    Ok(result)
                }
            }
        }

        Box::new(GetMethod { outer: self })
    }

    fn get_or_else_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct GetOrElseMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let key = self.outer.eval_expr(&args[0], env)?;
                    let default = self.outer.eval_expr(&args[1], env)?;
                    self.outer.cost.charge(lookup_cost())?;
                    let result = self.get_or_else(base_expr, key, default)?;
                    Ok(result)
                }
            }
        }

        Box::new(GetOrElseMethod { outer: self })
    }

    fn set_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SetMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let key = self.outer.eval_expr(&args[0], env)?;
                    let value = self.outer.eval_expr(&args[1], env)?;
                    self.outer.cost.charge(add_cost())?;
                    let result = self.set(base_expr, key, value)?;
                    Ok(result)
                }
            }
        }

        Box::new(SetMethod { outer: self })
    }

    fn keys_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct KeysMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    self.outer.cost.charge(keys_method_cost())?;
                    let result = self.keys(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(KeysMethod { outer: self })
    }

    fn size_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct SizeMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let result = self.size(base_expr)?;
                    self.outer.cost.charge(size_method_cost(result.0))?;
                    Ok(result.1)
                }
            }
        }

        Box::new(SizeMethod { outer: self })
    }

    fn length_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct LengthMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    self.outer.cost.charge(length_method_cost())?;
                    let result = self.length(base_expr)?;
                    Ok(Par::default().with_exprs(vec![result]))
                }
            }
        }

        Box::new(LengthMethod { outer: self })
    }

    fn to_bigint_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToBigIntMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                let base_expr = self.outer.eval_own_single_expr(p, env)?;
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
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let from_arg = self.outer.eval_to_i64(&args[0], env)?;
                    let to_arg = self.outer.eval_to_i64(&args[1], env)?;
                    self.outer.cost.charge(slice_cost(to_arg))?;
                    let result = self.slice(
                        base_expr,
                        if from_arg > 0 { from_arg as usize } else { 0 },
                        if to_arg > 0 { to_arg as usize } else { 0 },
                    )?;
                    Ok(result)
                }
            }
        }

        Box::new(SliceMethod { outer: self })
    }

    fn take_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct TakeMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let n_arg = self.outer.eval_to_i64(&args[0], env)?;
                    self.outer.cost.charge(take_cost(n_arg))?;
                    let result = self.take(base_expr, n_arg as usize)?;
                    Ok(result)
                }
            }
        }

        Box::new(TakeMethod { outer: self })
    }

    fn to_list_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToListMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                            self.outer.cost.charge(to_list_cost(eset.ps.len() as i64))?;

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
                                .cost
                                .charge(to_list_cost(emap.kvs.len() as i64))?;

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
                            self.outer.cost.charge(to_list_cost(ps.len() as i64))?;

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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let result = self.to_list(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(ToListMethod { outer: self })
    }

    fn to_set_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToSetMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let result = self.to_set(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(ToSetMethod { outer: self })
    }

    fn to_map_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToMapMethod<'a> {
            outer: &'a DebruijnInterpreter,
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
                    let base_expr = self.outer.eval_own_single_expr(p, env)?;
                    let result = self.to_map(base_expr)?;
                    Ok(result)
                }
            }
        }

        Box::new(ToMapMethod { outer: self })
    }

    fn to_string_method<'a>(&'a self) -> Box<dyn Method + 'a> {
        struct ToStringMethod<'a> {
            outer: &'a DebruijnInterpreter,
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

    /// [`Self::eval_single_expr`] of a term that is not needed any more: a finished
    /// value is taken out of it as it is.
    fn eval_own_single_expr(&self, mut p: Par, env: &Env<Par>) -> Result<Expr, InterpreterError> {
        if p.exprs.len() == 1 && is_sorted_value_but_for_free(&p) {
            let _level = EvaluationDepth::enter()?;
            self.charge_value(&p)?;
            return Ok(p.exprs.pop().expect("the only expression"));
        }
        self.eval_single_expr(&p, env)
    }

    fn eval_single_expr(&self, p: &Par, env: &Env<Par>) -> Result<Expr, InterpreterError> {
        if !p.sends.is_empty()
            || !p.receives.is_empty()
            || !p.news.is_empty()
            || !p.matches.is_empty()
            || !p.unforgeables.is_empty()
            || !p.bundles.is_empty()
            || !p.use_blocks.is_empty()
        {
            Err(InterpreterError::ReduceError(String::from(
                "Error: parallel or non expression found where expression expected.",
            )))
        } else {
            match p.exprs.as_slice() {
                [e] => Ok(self.eval_expr_to_expr(e, env)?),

                _ => Err(InterpreterError::ReduceError(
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
            || !p.use_blocks.is_empty()
        {
            Err(InterpreterError::ReduceError(String::from(
                "Error: non unforgeable found where unforgeable expected.",
            )))
        } else {
            match p.unforgeables.as_slice() {
                [e] => Ok(e),

                _ => Err(InterpreterError::ReduceError(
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
            || !p.use_blocks.is_empty()
        {
            Err(InterpreterError::ReduceError(String::from(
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

                            _ => Err(InterpreterError::ReduceError(
                                "Error: expression didn't evaluate to integer.".to_string(),
                            )),
                        },
                        None => Err(InterpreterError::MethodNotDefined {
                            method: String::from("expr_instance"),
                            other_type: String::from("None"),
                        }),
                    }
                }

                _ => Err(InterpreterError::ReduceError(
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
            || !p.use_blocks.is_empty()
        {
            Err(InterpreterError::ReduceError(String::from(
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

                            _ => Err(InterpreterError::ReduceError(
                                "Error: expression didn't evaluate to boolean.".to_string(),
                            )),
                        },
                        None => Err(InterpreterError::MethodNotDefined {
                            method: String::from("expr_instance"),
                            other_type: String::from("None"),
                        }),
                    }
                }

                _ => Err(InterpreterError::ReduceError(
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

        locally_free = union(
            locally_free,
            par.use_blocks
                .iter()
                .flat_map(|block| block.space.iter().chain(block.body.iter()))
                .fold(Vec::new(), |acc, part| {
                    union(acc, part.locally_free.clone())
                }),
        );

        par.locally_free = locally_free;
        par
    }

    /// Charges what the evaluation of a finished value charges, in its order.
    fn charge_value(&self, value: &Par) -> Result<(), InterpreterError> {
        let Some(instance) = value.exprs.first().and_then(|e| e.expr_instance.as_ref()) else {
            return Ok(());
        };
        match instance {
            ExprInstance::EListBody(EList { ps, .. })
            | ExprInstance::ETupleBody(ETuple { ps, .. })
            | ExprInstance::ESetBody(ESet { ps, .. }) => {
                self.cost.charge(collection_eval_cost(ps.len()))?;
                with_stack_headroom(|| ps.iter().try_for_each(|p| self.charge_value(p)))
            }
            ExprInstance::EMapBody(EMap { kvs, .. }) => {
                self.cost.charge(collection_eval_cost(2 * kvs.len()))?;
                let mut parts = kvs.iter().flat_map(|kv| kv.key.iter().chain(&kv.value));
                with_stack_headroom(|| parts.try_for_each(|p| self.charge_value(p)))
            }
            _ => Ok(()),
        }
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
        if is_sorted_value(par) {
            self.charge_value(par)?;
            return Ok(par.clone());
        }
        let evaled_exprs = par
            .exprs
            .iter()
            .map(|expr| self.eval_expr_to_par(expr, env))
            .collect::<Result<Vec<_>, InterpreterError>>()?;

        // The locally_free cache carried over from `par` may now be stale;
        // the matcher substitutes before it relies on it.
        let mut rest = par.clone_with_exprs(Vec::new());
        // Methods compare their arguments as they are, so the variables of a bundle are resolved
        // here. The substitution that follows charges for the result as before.
        rest.bundles = rest
            .bundles
            .into_iter()
            .map(|bundle| self.substitute.substitute_no_sort(bundle, 0, env))
            .collect::<Result<_, _>>()?;
        Ok(evaled_exprs.into_iter().fold(rest, concatenate_pars))
    }

    pub fn new(
        space: RhoISpace,
        urn_map: Arc<HashMap<String, Par>>,
        merge_chs: Arc<RwLock<HashMap<Par, MergeType>>>,
        mergeable_tags: Arc<HashMap<Par, MergeType>>,
        cost: _cost,
    ) -> Arc<Self> {
        let reducer_cell = Arc::new(std::sync::OnceLock::new());
        let dispatcher = Arc::new(RholangAndScalaDispatcher {
            _dispatch_table: Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            reducer: reducer_cell.clone(),
        });

        let reducer = Arc::new(DebruijnInterpreter {
            space,
            dispatcher: dispatcher.clone(),
            urn_map,
            merge_chs,
            mergeable_tags,
            cost: cost.clone(),
            substitute: Substitute { cost: cost.clone() },
            single_term_evaluations: Arc::new(AtomicU64::new(0)),
            yielded_single_term_evaluations: Arc::new(AtomicU64::new(0)),
            spawned_eval_tasks: Arc::new(AtomicU64::new(0)),
            space_ctx: Default::default(),
            reified: super::reified::runtime::unavailable(),
            // Default: reject fs native URNs.  Genesis composition
            // flips the flag off via a yet-to-land runtime slice.
            filter_fs_native_urns: Arc::new(std::sync::atomic::AtomicBool::new(true)),
            trapped_gprivates: Arc::new(std::sync::Mutex::new(std::collections::HashSet::new())),
            genesis_phase: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            deploy_data: Arc::new(RwLock::new(DeployData::empty())),
            seal_records: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            elaborate_next: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            funding: Arc::new(std::sync::Mutex::new(None)),
        });

        reducer_cell.set(Arc::downgrade(&reducer)).ok().unwrap();
        reducer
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
        ExprInstance::EFreeBody(_) => String::from("free"),
        ExprInstance::EParamsBody(_) => String::from("params"),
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
            InterpreterError::ReduceError(format!(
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
                    return Err(InterpreterError::ReduceError(
                        "Division by zero".to_string(),
                    ));
                }
                a.checked_div(b).ok_or_else(overflow)?
            }
            SizedIntOp::Mod => {
                if b == 0 {
                    return Err(InterpreterError::ReduceError("Modulo by zero".to_string()));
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
        Some(ExprInstance::EFreeBody(free)) => free.args.iter().any(par_contains_nan_double),
        Some(ExprInstance::EParamsBody(params)) => params
            .positional
            .iter()
            .chain(params.named.values())
            .any(par_contains_nan_double),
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
        || !par.use_blocks.is_empty()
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
        && par.use_blocks.is_empty()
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

fn solely_term(body: &Par) -> Option<&CostSignedTerm> {
    let [term] = body.cost_signed_terms.as_slice() else {
        return None;
    };
    let rest_empty = body.sends.is_empty()
        && body.receives.is_empty()
        && body.news.is_empty()
        && body.exprs.is_empty()
        && body.matches.is_empty()
        && body.bundles.is_empty()
        && body.conditionals.is_empty()
        && body.cost_stacks.is_empty()
        && body.use_blocks.is_empty();
    if !rest_empty {
        return None;
    }
    Some(term)
}

/// The signer indices of a signature that names nothing else, as a key.
fn signers_only(signature: &CostSignature) -> Option<Vec<u8>> {
    use models::rhoapi::cost_signature::Value;
    fn write(signature: &CostSignature, key: &mut Vec<u8>) -> Option<()> {
        match signature.value.as_ref()? {
            Value::Signer(index) => {
                key.push(0);
                key.extend(index.to_le_bytes());
                Some(())
            }
            Value::Compound(compound) => {
                key.push(1);
                key.extend((compound.elements.len() as u32).to_le_bytes());
                compound
                    .elements
                    .iter()
                    .try_for_each(|element| write(element, key))
            }
            _ => None,
        }
    }
    let mut key = Vec::new();
    write(signature, &mut key)?;
    Some(key)
}

pub(crate) fn own_seal_owner(body: Option<&Par>, record: &SealRecord) -> Option<WalletOwner> {
    let term = solely_term(body?)?;
    let seal = term.seal.as_ref()?;
    if seal.kind == 3 || seal.origin.as_slice() != record.origin_digest() {
        return None;
    }
    if term.body.as_ref().is_some_and(is_stack_body) {
        return None;
    }
    signature_owner_among(term.signature.as_ref()?, &record.origin.signers).ok()
}

fn elaborated_continuation(body: Option<&Par>) -> Option<&models::rhoapi::ElaboratedSeal> {
    let term = solely_term(body?)?;
    if term.body.as_ref().is_some_and(is_stack_body) {
        return None;
    }
    let seal = term.seal.as_ref()?;
    if seal.kind == 3 {
        return None;
    }
    Some(seal)
}

pub fn is_elaborated_deployment(par: &Par, origin: &models::rhoapi::SealOrigin) -> bool {
    solely_term(par)
        .and_then(|term| term.seal.as_ref())
        .is_some_and(|seal| seal.kind == 1 && seal.origin == seal::origin_digest(origin))
}

#[path = "reified/reducer_hooks.rs"]
mod reified_hooks;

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

#[cfg(test)]
mod use_block_predicate_tests {
    use models::rhoapi::{GPrivate, UseBlock};
    use models::rust::utils::new_gbool_par;
    use rspace_plus_plus::rspace::rspace::RSpace;

    use super::*;
    use crate::rust::interpreter::test_utils::persistent_store_tester::create_test_space;

    fn with_a_use_block(value: Par) -> Par {
        Par {
            use_blocks: vec![UseBlock {
                space: Some(Par::default()),
                body: Some(Par::default()),
            }],
            ..value
        }
    }

    #[tokio::test]
    async fn each_reducer_predicate_treats_a_use_block_as_a_process() {
        let (_, reducer) =
            create_test_space::<RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>>()
                .await;
        let env = Env::new();
        let integer = new_gint_par(1, Vec::new(), false);
        let boolean = new_gbool_par(true, Vec::new(), false);
        let name = Par::default().with_unforgeables(vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
        }]);
        assert!(reducer.eval_single_expr(&integer, &env).is_ok());
        assert!(reducer.eval_single_unforgeable(&name).is_ok());
        assert_eq!(reducer.eval_to_i64(&integer, &env).expect("an integer"), 1);
        assert!(reducer.eval_to_bool(&boolean, &env).expect("a boolean"));
        assert_eq!(extract_bool(&boolean), Some(true));
        assert_eq!(describe_par_type(&boolean), "Bool");
        let integer = with_a_use_block(integer);
        let boolean = with_a_use_block(boolean);
        let name = with_a_use_block(name);
        assert!(matches!(
            reducer.eval_single_expr(&integer, &env),
            Err(InterpreterError::ReduceError(_))
        ));
        assert!(matches!(
            reducer.eval_single_unforgeable(&name),
            Err(InterpreterError::ReduceError(_))
        ));
        assert!(matches!(
            reducer.eval_to_i64(&integer, &env),
            Err(InterpreterError::ReduceError(_))
        ));
        assert!(matches!(
            reducer.eval_to_bool(&boolean, &env),
            Err(InterpreterError::ReduceError(_))
        ));
        assert_eq!(extract_bool(&boolean), None);
        assert_eq!(describe_par_type(&boolean), "non-boolean process");
    }
}
