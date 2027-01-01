//! Finalization runner — the one writer of the LFB.
//!
//! The LFB DECISION does not live here: it is `floor::floor_of_view` — the
//! one finality clock, shared with every block operation's floor
//! derivation. This module hosts the runner around it: pacing
//! (`finalization_rate`), the finalizer task with its timeout backstop, the
//! finalization effects (`record_directly_finalized`, event publication)
//! applied when the clock advances, and the deploy-lifecycle work that
//! follows each cycle.
//!
//! Every cycle runs on the casper instance's one `Finalizer` task, one cycle at
//! a time, so the LFB has exactly one writer. A cycle is requested from two
//! places:
//!   * `block_admission::admit_handle_valid_block` →
//!     `update_last_finalized_block`, which only wakes the task;
//!   * `MultiParentCasperImpl::finalize`, which waits for a cycle that started
//!     after the call.
//!
//! Reads of the LFB never compute it: `MultiParentCasper::last_finalized_block`
//! returns the persisted one.
//!
//! ── DO NOT re-add a finalization-time rejected-deploy-buffer purge ──────────
//!
//! There is deliberately NO `purge_finalized_deploys_from_buffer` here, and no
//! `rejected_deploy_buffer` handle in `FinalizationContext`. This looks like the
//! well-known "the casper_engine split dropped the DL-1 finalization purge"
//! regression. It is NOT. It was re-derived and MEASURED during the 2026-07-15
//! dev merge, and the purge is actively harmful against the current recovery
//! design:
//!
//!   run `casper::mod batch2::map_cell_convergence_spec::three_writers_converge_under_load`
//!     - purge present  ⇒ FAILS, deterministically, same keys every run:
//!                        "MISSING 2 of 9 keys: [(\"v1_0\", 1), (\"v2_0\", 2)]"
//!     - purge absent   ⇒ PASSES (308s)
//!
//! Why: `v1_0`/`v2_0` are the round-0 keep-one LOSERS. Their writes are supposed
//! to be re-proposed out of the per-node rejected-deploy buffer (record-driven
//! recovery). A finalization-time purge of `block.body.rejected_deploys` evicts
//! exactly those entries, so the losers can never be recovered and their writes
//! are lost permanently — silently, since the merge itself is still "valid".
//!
//! The double-apply hazard the purge originally guarded against is handled
//! ELSEWHERE now: `block_creator` drops already-canonical sigs at ADMISSION
//! (`remove_by_sig` + `canonical_won_sigs` + the `rejected_in_scope` exemption),
//! which is a strictly better place for it — a deploy stops being re-proposable
//! when it lands canonically, not when some later block finalizes.
//!
//! If you are here because a static diff told you a fix went missing: it didn't.
//! Re-run the test above before restoring anything.
//!
//! Deploy-STORAGE release keys on the deploy-lifecycle register's
//! write-once terminal verdicts, never on the finality marker itself: after
//! each cycle, `settle_after_cycle` writes every verdict the floor of the
//! persisted LFB decides and removes the pool copy of every terminal sig.

use std::sync::atomic::{AtomicBool, AtomicI64, Ordering};
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::BlockMessage;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use shared::rust::store::key_value_store::KvStoreError;

// Phase 7 (C-3): import the struct from its canonical sibling module
// instead of via the legacy shim — the previous import formed a circular
// path `engine::multi_parent_casper → engine::multi_parent_casper → engine::multi_parent_casper::types`.
use super::events::finalised_event;
use super::types::MultiParentCasperImpl;
use crate::rust::casper::CasperShardConf;
use crate::rust::errors::CasperError;
use crate::rust::finality::deploy_lifecycle::LineageMemo;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

/// Consecutive containment refusals of strictly rising derived floors
/// against one pinned LFB before the hold is declared a finality
/// divergence. Deliberately a constant, not configuration (the floor
/// walk-depth report sets the precedent): there is no per-topology trade
/// here — no operator wants detection later, and earlier than the
/// transient-recovery bound is false positives for every deployment
/// equally. The one legitimate transient — a rejected-then-recovered
/// deploy whose re-homed carrier has not finalized yet — resolves within a
/// few floor advances or not at all.
const DIVERGENCE_ESCALATION_REFUSALS: u64 = 10;

/// Detects a finality DIVERGENCE from the containment gate's refusals.
///
/// The gate itself is the last line of finality safety: it refuses to
/// designate a state that is missing effects settled under the current
/// LFB. This monitor makes a persistent refusal LOUD. The discriminator is
/// structural, not temporal: refusals whose derived floors keep RISING
/// against one pinned LFB mean the shard is finalizing without this node
/// (in CI instance ucc-i6 a wedged node logged 399 such refusals, derived
/// rising h294 -> h472, over 14.5 silent minutes). A class-A stall never
/// trips it — its derivations do not rise — and a transient re-homing
/// clears it by advancing. Escalation is one ERROR plus the
/// `finality.divergence.detected` counter; proposing is deliberately NOT
/// halted (a wedged node's proposals follow the estimator, not its LFB,
/// and remained valid throughout the observed incident — halting would
/// shrink the honest proposer set exactly when certification needs it).
pub struct DivergenceMonitor {
    state: std::sync::Mutex<HoldStreak>,
    diverged: AtomicBool,
}

#[derive(Default)]
struct HoldStreak {
    pinned_lfb: Option<BlockHash>,
    refusals: u64,
    first_derived_number: i64,
    latest_derived_number: i64,
}

impl Default for DivergenceMonitor {
    fn default() -> Self {
        Self {
            state: std::sync::Mutex::new(HoldStreak::default()),
            diverged: AtomicBool::new(false),
        }
    }
}

impl DivergenceMonitor {
    /// Lock the streak state, recovering from poison: the monitor is
    /// telemetry — a panic elsewhere while the lock was held must never
    /// escalate into a finalizer panic. The recovered state is at worst a
    /// stale streak, which the next advance or hold rewrites.
    fn streak(&self) -> std::sync::MutexGuard<'_, HoldStreak> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// A containing floor was adopted: any streak is over. If the monitor
    /// had escalated, the divergence resolved itself (a re-homed carrier
    /// finalized and containment passed) — say so at INFO.
    pub fn on_advance(&self) {
        *self.streak() = HoldStreak::default();
        if self.diverged.swap(false, Ordering::SeqCst) {
            tracing::info!(
                target: "f1r3fly.finalizer",
                "containment hold cleared: a containing floor was adopted; \
                 the finality divergence resolved"
            );
        }
    }

    /// The gate refused a strictly higher derived floor.
    pub fn on_containment_hold(&self, current_lfb: &BlockHash, derived_number: i64) {
        let escalate = {
            let mut streak = self.streak();
            if streak.pinned_lfb.as_ref() != Some(current_lfb) {
                *streak = HoldStreak {
                    pinned_lfb: Some(current_lfb.clone()),
                    refusals: 0,
                    first_derived_number: derived_number,
                    latest_derived_number: derived_number,
                };
            }
            streak.refusals += 1;
            streak.latest_derived_number = streak.latest_derived_number.max(derived_number);
            streak.refusals >= DIVERGENCE_ESCALATION_REFUSALS
                && streak.latest_derived_number > streak.first_derived_number
        };
        if escalate && !self.diverged.swap(true, Ordering::SeqCst) {
            metrics::counter!(
                crate::rust::metrics_constants::FINALITY_DIVERGENCE_DETECTED_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
            )
            .increment(1);
            tracing::error!(
                target: "f1r3fly.finalizer",
                pinned_lfb = %PrettyPrinter::build_string_bytes(current_lfb),
                latest_refused_floor = derived_number,
                "FINALITY DIVERGENCE: the shard keeps finalizing floors whose \
                 state is missing effects settled under this node's LFB floor. This \
                 node's finalized read surface is frozen and will not recover \
                 without operator action (resync from a peer snapshot); its \
                 block production continues and remains valid"
            );
        }
    }

    /// True while an escalated divergence stands unresolved.
    pub fn diverged(&self) -> bool { self.diverged.load(Ordering::SeqCst) }
}

/// What a finalizer cycle reads and writes: handles shared with the casper
/// instance the finalizer serves, and that instance's shard conf.
#[derive(Clone)]
pub struct FinalizationContext {
    /// Read every cycle, because the observer is attached after the casper
    /// instance, and so after its finalizer, is built.
    pub observer: Arc<std::sync::OnceLock<crate::rust::soak_observer::ObserverBinding>>,
    pub block_dag_storage: BlockDagKeyValueStorage,
    pub block_store: KeyValueBlockStore,
    pub runtime_manager: Arc<RuntimeManager>,
    pub event_publisher: F1r3flyEvents,
    pub divergence_monitor: Arc<DivergenceMonitor>,
    pub deploy_storage: Arc<KeyValueDeployStorage>,
    pub finalized_bond_cache: super::bond_cache::FinalizedBondCache,
    pub shard_conf: CasperShardConf,
    pub effective_anchor: Arc<AtomicI64>,
    pub v6: Option<Arc<crate::rust::v6::V6Engine>>,
}

impl FinalizationContext {
    fn alin(&self) -> ALinPolicy { ALinPolicy::for_protocol(self.shard_conf.casper_version) }

    /// The exact threshold, never the `f32` display field: it decides finality.
    fn ftt(&self) -> crate::rust::safety::clique_oracle::FtThreshold {
        crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
            self.shard_conf.fault_tolerance_threshold_ppm,
        )
    }

    fn citability_horizon(&self) -> Option<i64> {
        crate::rust::finality::deploy_lifecycle::citability_horizon(
            self.shard_conf.max_parent_depth,
        )
    }
}

type CycleFuture = std::pin::Pin<Box<dyn std::future::Future<Output = bool> + Send>>;
type Cycle = Box<dyn Fn() -> CycleFuture + Send>;

/// The one finalizer task of a casper instance. Its cycles run one at a time,
/// which is what makes it the one LFB writer. `Notify` holds at most one
/// permit, so a trigger is never lost and a burst of triggers coalesces into
/// one cycle. Dropping the handle stops the task.
pub struct Finalizer {
    wake: Arc<tokio::sync::Notify>,
    requested: Arc<std::sync::atomic::AtomicU64>,
    in_cycle: Arc<AtomicBool>,
    /// The `requested` value each completed cycle read when it started.
    completed: tokio::sync::watch::Receiver<u64>,
    _stop: tokio::sync::oneshot::Sender<()>,
}

impl Finalizer {
    /// Starts the finalizer task of the casper instance `ctx` belongs to.
    pub fn start(ctx: FinalizationContext) -> Self {
        let max_timeout_reruns = ctx.shard_conf.finalizer_timeout_reruns;
        Self::spawn(finalizer_cycle(ctx), max_timeout_reruns)
    }

    fn spawn(cycle: Cycle, max_timeout_reruns: u32) -> Self {
        let wake = Arc::new(tokio::sync::Notify::new());
        let requested = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let in_cycle = Arc::new(AtomicBool::new(false));
        let (completed_tx, completed) = tokio::sync::watch::channel(0);
        let (stop, stopped) = tokio::sync::oneshot::channel();
        tokio::spawn(finalizer_loop(
            cycle,
            max_timeout_reruns,
            wake.clone(),
            requested.clone(),
            in_cycle.clone(),
            completed_tx,
            stopped,
        ));
        Self {
            wake,
            requested,
            in_cycle,
            completed,
            _stop: stop,
        }
    }

    /// Asks for a cycle and returns at once.
    pub(crate) fn trigger(&self) {
        if self.in_cycle.load(Ordering::SeqCst) {
            metrics::counter!(
                crate::rust::metrics_constants::FINALIZER_RUN_QUEUED_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
            )
            .increment(1);
        }
        self.requested.fetch_add(1, Ordering::SeqCst);
        self.wake.notify_one();
    }

    /// Asks for a cycle and waits until a cycle that started after this call
    /// has completed.
    pub(crate) async fn run(&self) -> Result<(), CasperError> {
        let ticket = self.requested.fetch_add(1, Ordering::SeqCst) + 1;
        self.wake.notify_one();
        self.completed
            .clone()
            .wait_for(|started_with| *started_with >= ticket)
            .await
            .map(|_| ())
            .map_err(|_| CasperError::RuntimeError("the finalizer task has stopped".to_string()))
    }
}

/// A cycle reads `requested` before it starts, so a cycle that completes with a
/// value at or above a caller's ticket started after that caller asked.
async fn finalizer_loop(
    cycle: Cycle,
    max_timeout_reruns: u32,
    wake: Arc<tokio::sync::Notify>,
    requested: Arc<std::sync::atomic::AtomicU64>,
    in_cycle: Arc<AtomicBool>,
    completed: tokio::sync::watch::Sender<u64>,
    mut stopped: tokio::sync::oneshot::Receiver<()>,
) {
    use crate::rust::metrics_constants::{CASPER_METRICS_SOURCE, FINALIZER_RUN_RERUNS_METRIC};
    let mut timeout_reruns = 0u32;
    let mut resume = false;
    loop {
        if resume {
            if !matches!(
                stopped.try_recv(),
                Err(tokio::sync::oneshot::error::TryRecvError::Empty)
            ) {
                return;
            }
        } else {
            tokio::select! {
                _ = wake.notified() => {}
                _ = &mut stopped => return,
            }
        }
        let started_with = requested.load(Ordering::SeqCst);
        in_cycle.store(true, Ordering::SeqCst);
        // A subtask, so a panicking cycle costs that cycle, not finality.
        let timed_out = match tokio::spawn(cycle()).await {
            Ok(timed_out) => timed_out,
            Err(join_err) => {
                tracing::error!(
                    target: "f1r3fly.casper",
                    "finalizer cycle terminated abnormally: {}",
                    join_err
                );
                false
            }
        };
        in_cycle.store(false, Ordering::SeqCst);
        resume = timed_out && timeout_reruns < max_timeout_reruns;
        if resume {
            timeout_reruns += 1;
        } else if !timed_out {
            timeout_reruns = 0;
        }
        if resume || requested.load(Ordering::SeqCst) > started_with {
            metrics::counter!(FINALIZER_RUN_RERUNS_METRIC, "source" => CASPER_METRICS_SOURCE)
                .increment(1);
        }
        completed.send_replace(started_with);
    }
}

fn finalizer_cycle(ctx: FinalizationContext) -> Cycle {
    let memo = Arc::new(parking_lot::Mutex::new(LineageMemo::default()));
    let oracle_cache = crate::rust::safety::clique_oracle::CliqueOracle::new_shared_cache(
        ctx.shard_conf.finalizer_oracle_cache_bounds,
    );
    let cursor = crate::rust::finality::floor_runner::new_shared_cursor(
        ctx.shard_conf.finalizer_cursor_max_invalidations,
    );
    Box::new(move || {
        let ctx = ctx.clone();
        let memo = memo.clone();
        let oracle_cache = oracle_cache.clone();
        let cursor = cursor.clone();
        Box::pin(async move {
            let yielded = AtomicBool::new(false);
            let budget = crate::rust::finality::floor_runner::Budget::Until(
                std::time::Instant::now() + ctx.shard_conf.finalizer_derivation_budget,
            );
            let timed_out = run_cycle(
                ctx.shard_conf.finalizer_step_backstop,
                || async {
                    let derived =
                        derive_last_finalized_block(&ctx, &oracle_cache, &cursor, budget).await;
                    if matches!(derived, Ok(None)) {
                        yielded.store(true, Ordering::SeqCst);
                    }
                    derived
                },
                |derived| adopt_derived(&ctx, derived),
                |advanced| settle_after_cycle(ctx.clone(), memo, advanced),
            )
            .await;
            timed_out || yielded.load(Ordering::SeqCst)
        })
    })
}

/// One finalizer cycle, generic over its three steps so its accounting is
/// testable without a casper instance. Only `derive` runs under the timeout. A
/// derivation that times out never reaches `commit`, and `commit` is never
/// cancelled. `after` runs untimed with whether the LFB advanced. Returns
/// whether the derivation timed out.
pub(crate) async fn run_cycle<D, E, FD, FutD, FC, FutC, A, AFut>(
    timeout: std::time::Duration,
    derive: FD,
    commit: FC,
    after: A,
) -> bool
where
    E: std::fmt::Debug,
    FD: FnOnce() -> FutD,
    FutD: std::future::Future<Output = Result<D, E>>,
    FC: FnOnce(D) -> FutC,
    FutC: std::future::Future<Output = Result<bool, E>>,
    A: FnOnce(bool) -> AFut,
    AFut: std::future::Future<Output = ()>,
{
    use crate::rust::metrics_constants::{
        CASPER_METRICS_SOURCE, FINALIZER_RUN_FAILURES_METRIC, FINALIZER_RUN_TIMEOUTS_METRIC,
        FINALIZER_RUN_TIME_METRIC,
    };
    let cycle_started = std::time::Instant::now();
    let derived = tokio::time::timeout(timeout, derive()).await;
    let timed_out = derived.is_err();
    let outcome = match derived {
        Ok(Ok(derived)) => Ok(commit(derived).await),
        Ok(Err(err)) => Ok(Err(err)),
        Err(elapsed) => Err(elapsed),
    };
    metrics::histogram!(FINALIZER_RUN_TIME_METRIC, "source" => CASPER_METRICS_SOURCE)
        .record(cycle_started.elapsed().as_secs_f64());
    let advanced = match outcome {
        Ok(Ok(advanced)) => advanced,
        Ok(Err(err)) => {
            metrics::counter!(FINALIZER_RUN_FAILURES_METRIC, "source" => CASPER_METRICS_SOURCE)
                .increment(1);
            tracing::warn!("finalizer-run failed: {:?}", err);
            false
        }
        Err(_) => {
            metrics::counter!(FINALIZER_RUN_TIMEOUTS_METRIC, "source" => CASPER_METRICS_SOURCE)
                .increment(1);
            tracing::warn!(
                "finalizer derivation timed out after {:?}; its oracle facts are kept for the rerun",
                timeout
            );
            false
        }
    };
    after(advanced).await;
    timed_out
}

/// The work after one cycle that reads the persisted LFB: the bond-cache
/// refresh first, then on the blocking pool the deploy-verdict settle and the
/// pool release. They run every cycle, not only on an advance: each is
/// idempotent, and an advance persisted by a cycle that then failed, timed out
/// or crashed is otherwise not seen until the next advance. The carrier prune
/// is retention only, so it waits for an advance.
async fn settle_after_cycle(
    ctx: FinalizationContext,
    memo: Arc<parking_lot::Mutex<LineageMemo>>,
    advanced: bool,
) {
    if let Err(e) = ctx.finalized_bond_cache.refresh(&ctx.block_dag_storage) {
        tracing::error!(
            target: "f1r3fly.casper",
            error = %e,
            "finalized bond cache refresh failed; the next cycle retries"
        );
    }
    let basis = resolve_verdict_basis(&ctx).await;
    if advanced {
        if let Ok(floor) = &basis {
            if let Err(e) = prune_recorded_handoffs(&ctx, floor).await {
                tracing::warn!(
                    "committee-handoff index prune failed (retention only): {}",
                    e
                );
            }
        }
    }
    match tokio::task::spawn_blocking(move || {
        settle_blocking(&ctx, basis, &mut memo.lock(), advanced)
    })
    .await
    {
        Ok(Ok(())) => {}
        Ok(Err(e)) => tracing::error!(
            target: "f1r3fly.casper.lifecycle",
            error = %e,
            "deploy-lifecycle settle failed; the next cycle retries"
        ),
        Err(join_err) => tracing::error!(
            target: "f1r3fly.casper.lifecycle",
            "deploy-lifecycle settle task terminated abnormally: {}",
            join_err
        ),
    }
}

/// Drops the handoff rows of every epoch whose record the finalized floor's
/// state holds: no block on that floor makes or records those handoffs again.
/// PoS is read only while the index holds rows, around committee changes.
async fn prune_recorded_handoffs(
    ctx: &FinalizationContext,
    floor: &BlockHash,
) -> Result<(), CasperError> {
    let dag = ctx.block_dag_storage.get_representation()?;
    if dag.committee_handoffs.lowest_epoch()?.is_none() {
        return Ok(());
    }
    let floor_block = ctx.block_store.get(floor)?.ok_or_else(|| {
        CasperError::BlockNotHeld(
            floor.clone(),
            shared::rust::store::key_value_store::MissingBlockContext::new(
                "committee-handoff prune floor",
            ),
        )
    })?;
    // PoS keeps no committee older than the latest recorded handoff's.
    let committees = ctx
        .runtime_manager
        .committees(&floor_block.body.state.post_state_hash)
        .await?;
    if let Some(latest_recorded) = committees.keys().next() {
        dag.committee_handoffs.prune_below(latest_recorded + 1)?;
    }
    Ok(())
}

async fn resolve_verdict_basis(ctx: &FinalizationContext) -> Result<BlockHash, CasperError> {
    let dag = ctx.block_dag_storage.get_representation()?;
    crate::rust::finality::deploy_lifecycle::verdict_basis(&dag, &ctx.block_store, ctx.ftt()).await
}

fn settle_blocking(
    ctx: &FinalizationContext,
    basis: Result<BlockHash, CasperError>,
    memo: &mut LineageMemo,
    advanced: bool,
) -> Result<(), CasperError> {
    use crate::rust::finality::deploy_lifecycle::{
        carrier_prune_cutoff, record_settle_timing, release_settled, settle, Settled,
    };

    let dag = ctx.block_dag_storage.get_representation()?;
    let settle_started = std::time::Instant::now();
    let settled = match basis {
        Ok(basis) => settle(
            &dag,
            &ctx.block_store,
            &basis,
            ctx.shard_conf.deploy_lifespan,
            ctx.citability_horizon(),
            memo,
            ctx.v6.as_deref().map(|engine| {
                engine as &dyn crate::rust::finality::deploy_lifecycle::ExecutionFacts
            }),
        ),
        Err(CasperError::BlockNotHeld(missing, _)) => {
            tracing::warn!(
                target: "f1r3fly.casper.lifecycle",
                missing = %PrettyPrinter::build_string_bytes(&missing),
                "the adopted LFB's floor is below the blocks this node holds; \
                 verdicts wait until it is held"
            );
            Ok(Settled {
                terminal: Vec::new(),
                walked: 0,
            })
        }
        Err(e) => Err(e),
    };
    let settle_ms = settle_started.elapsed().as_millis();
    if let Ok(settled) = &settled {
        tracing::debug!(
            target: "f1r3fly.casper.lifecycle",
            terminal = settled.terminal.len(),
            walked = settled.walked,
            settle_ms,
            "deploy-lifecycle settle"
        );
        publish_verdicts(&ctx.event_publisher, &settled.terminal);
    }
    let prune_ms = if advanced {
        let prune_started = std::time::Instant::now();
        let lfb_height = dag.block_number_unsafe(&dag.last_finalized_block())?;
        let cutoff = carrier_prune_cutoff(
            lfb_height,
            ctx.shard_conf.deploy_lifespan,
            ctx.shard_conf.max_parent_depth,
        );
        if let Err(e) = dag.prune_carriers_below(cutoff) {
            tracing::warn!("carrier-index prune failed (retention only): {}", e);
        }
        let expired_through = lfb_height.saturating_sub(ctx.shard_conf.deploy_lifespan);
        if let Err(error) = ctx.deploy_storage.prune_local_evictions(expired_through) {
            tracing::warn!(%error, "Local deploy eviction marker cleanup failed");
        }
        Some(prune_started.elapsed().as_millis())
    } else {
        None
    };
    record_settle_timing(settle_ms, prune_ms);
    release_settled(&dag, &ctx.deploy_storage)?;
    settled.map(|_| ())
}

fn publish_verdicts(
    event_publisher: &F1r3flyEvents,
    terminal: &[(
        prost::bytes::Bytes,
        block_storage::rust::dag::deploy_lifecycle_types::TerminalRecord,
    )],
) {
    use block_storage::rust::dag::deploy_lifecycle_types::TerminalState;
    use shared::rust::shared::f1r3fly_event::{DeployVerdict, DeployVerdictState, F1r3flyEvent};

    if terminal.is_empty() {
        return;
    }
    let verdicts = terminal
        .iter()
        .map(|(sig, record)| DeployVerdict {
            deploy_id: hex::encode(sig),
            state: match record.state {
                TerminalState::Finalized => DeployVerdictState::Finalized,
                TerminalState::Expired => DeployVerdictState::Expired,
                TerminalState::Failed => DeployVerdictState::Failed,
            },
            rejection_count: record.rejection_count,
            block_hash: (!record.latest_block_hash.is_empty())
                .then(|| hex::encode(&record.latest_block_hash)),
        })
        .collect();
    if let Err(error) = event_publisher.publish(F1r3flyEvent::deploy_verdicts(verdicts)) {
        tracing::error!(
            target: "f1r3fly.casper.lifecycle",
            verdicts = terminal.len(),
            error = %error,
            "deploy verdicts event was not published"
        );
    }
}

/// One LFB decision and, on an advance, its finalization effects. Returns
/// whether the LFB advanced.
///
/// The decision is `floor_of_view` — the same derivation and exact `>= θ` test
/// every block operation uses. It advances the LFB only to a floor that
/// CAPTURES the current one, so the read surface never designates a state
/// missing settled content.
pub(crate) struct DerivedLfb {
    current: crate::rust::finality::floor::Floor,
    sigma: crate::rust::finality::floor_runner::SnapshotId,
    adopt: Option<(crate::rust::finality::floor::Floor, f32)>,
    started: std::time::Instant,
}

pub(crate) async fn derive_last_finalized_block(
    ctx: &FinalizationContext,
    oracle_cache: &Arc<crate::rust::safety::clique_oracle::SharedOracleCache>,
    cursor: &Arc<crate::rust::finality::floor_runner::SharedCursor>,
    budget: crate::rust::finality::floor_runner::Budget,
) -> Result<Option<DerivedLfb>, CasperError> {
    use crate::rust::finality::floor::Floor;
    use crate::rust::finality::floor_runner::{Advance, Preparation};
    use crate::rust::metrics_constants::{
        CASPER_METRICS_SOURCE, FINALIZER_CURSOR_FREEZES_METRIC,
        FINALIZER_CURSOR_INVALIDATIONS_METRIC, FINALIZER_CURSOR_RESUMES_METRIC,
        FINALIZER_CURSOR_YIELDS_METRIC,
    };
    use crate::rust::safety::clique_oracle::{CliqueOracle, OracleCacheMeter};

    let started = std::time::Instant::now();
    let mut slot = cursor.lock().await;
    let mut fresh = ctx.block_dag_storage.get_representation()?;
    if ctx.v6.is_some() {
        fresh.last_finalized_block_hash = ctx.block_dag_storage.order_floor()?;
    }
    let lfb_hash = fresh.last_finalized_block();
    let lfb_height = fresh.lookup_unsafe(&lfb_hash)?.block_number;
    let current = Floor {
        hash: lfb_hash,
        block_number: lfb_height,
    };
    let metric = match slot.prepare(fresh, current, ctx.ftt())? {
        Preparation::Fresh => None,
        Preparation::Resumed => Some(FINALIZER_CURSOR_RESUMES_METRIC),
        Preparation::Reset => Some(FINALIZER_CURSOR_INVALIDATIONS_METRIC),
        Preparation::Frozen => Some(FINALIZER_CURSOR_FREEZES_METRIC),
    };
    if let Some(metric) = metric {
        metrics::counter!(metric, "source" => CASPER_METRICS_SOURCE).increment(1);
    }
    let meter = OracleCacheMeter::new(oracle_cache.clone());
    let Some((advance, sigma, current, dag)) = slot.advance(&meter, &ctx.block_store, budget).await
    else {
        return Ok(None);
    };
    let progress = slot
        .cursor()
        .map(|cursor| (cursor.steps_taken(), cursor.phase_name()));
    let invalidations = slot.invalidations();
    drop(slot);
    let derivation = match advance {
        Advance::Yielded => {
            metrics::counter!(FINALIZER_CURSOR_YIELDS_METRIC, "source" => CASPER_METRICS_SOURCE)
                .increment(1);
            if let Some((steps, phase)) = progress {
                tracing::debug!(
                    target: "f1r3fly.finalizer",
                    steps,
                    phase,
                    invalidations,
                    "finalizer derivation yielded at its budget; the cursor is kept"
                );
            }
            return Ok(None);
        }
        Advance::Ready(derivation) => derivation,
    };
    let observer = ctx.observer.get().cloned();
    if let Some(observer) = &observer {
        emit_derivation(observer, observer.operation(), &derivation);
    }
    let adopt = match adoption(ctx, &current, derivation?) {
        Some(new_lfb) => {
            let ft_value = CliqueOracle::normalized_fault_tolerance(&new_lfb.hash, &dag)
                .await
                .map_err(CasperError::from)?;
            Some((new_lfb, ft_value))
        }
        None => None,
    };
    Ok(Some(DerivedLfb {
        current,
        sigma,
        adopt,
        started,
    }))
}

pub(crate) async fn adopt_derived(
    ctx: &FinalizationContext,
    derived: Option<DerivedLfb>,
) -> Result<bool, CasperError> {
    publish_pending_finalizations(ctx)?;
    let state_moved = match &ctx.v6 {
        Some(engine) => commit_state_floor(ctx, engine).await?,
        None => false,
    };
    let Some(derived) = derived else {
        return Ok(state_moved);
    };
    let observer = ctx.observer.get().cloned();
    let operation = observer.as_ref().and_then(|observer| observer.operation());
    let observed = observer.as_ref().map(|observer| (observer, operation));
    let adopted = match &derived.adopt {
        Some((new_lfb, ft_value)) => {
            adopt(
                ctx,
                &derived.current,
                derived.sigma,
                new_lfb,
                *ft_value,
                observed,
            )
            .await?
        }
        None => false,
    };
    if adopted || state_moved {
        if let Some(engine) = &ctx.v6 {
            engine.wake();
        }
    }
    tracing::debug!(
        target: "f1r3fly.casper.lfb.timing",
        "last_finalized_block timing: total_ms={}, new_lfb_found={}",
        derived.started.elapsed().as_millis(),
        adopted
    );
    Ok(adopted || state_moved)
}

async fn commit_state_floor(
    ctx: &FinalizationContext,
    engine: &crate::rust::v6::V6Engine,
) -> Result<bool, CasperError> {
    use block_storage::rust::dag::finalization_commit::{CommitOutcome, CommitRefusal};
    if ctx.ftt().num <= 0 {
        return Ok(false);
    }
    let Some(state) = engine.state_floor().await? else {
        return Ok(false);
    };
    let dag = ctx.block_dag_storage.get_representation()?;
    let ft_value =
        crate::rust::safety::clique_oracle::CliqueOracle::normalized_fault_tolerance(&state, &dag)
            .await
            .map_err(CasperError::from)?;
    let order = ctx.block_dag_storage.order_floor()?;
    let outcome = ctx
        .block_dag_storage
        .commit_lfb(state.clone(), ft_value, |dag_now, finalizing| {
            let lfb = dag_now.last_finalized_block();
            let on_chain = |lower: &BlockHash, upper: &BlockHash| {
                dag_now.is_in_main_chain(lower, upper).unwrap_or(false)
            };
            if !on_chain(&state, &order) || !on_chain(&lfb, &state) {
                return Err(CommitRefusal::StateChanged(
                    "the state floor is not on the main chain between the LFB and the order floor"
                        .to_string(),
                ));
            }
            require_bodies_above_anchor(
                dag_now,
                &ctx.block_store,
                &state,
                finalizing,
                ctx.effective_anchor.load(Ordering::Acquire),
            )
        })
        .map_err(CasperError::KvStoreError)?;
    match outcome {
        CommitOutcome::Committed(marker) => {
            publish_finalization(ctx, &marker).map_err(CasperError::KvStoreError)?;
            ctx.divergence_monitor.on_advance();
            Ok(true)
        }
        CommitOutcome::Refused(refusal) => {
            metrics::counter!(
                crate::rust::metrics_constants::COMMIT_LFB_REFUSALS_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE,
                "kind" => refusal.kind()
            )
            .increment(1);
            warn_if_body_not_held(&refusal, &state);
            Ok(false)
        }
    }
}

fn warn_if_body_not_held(
    refusal: &block_storage::rust::dag::finalization_commit::CommitRefusal,
    candidate: &BlockHash,
) {
    use block_storage::rust::dag::finalization_commit::CommitRefusal;
    if let CommitRefusal::BodyNotHeld {
        block,
        height,
        anchor,
    } = refusal
    {
        tracing::warn!(
            target: "f1r3fly.finalizer",
            block = %PrettyPrinter::build_string_bytes(block),
            height,
            anchor,
            candidate = %PrettyPrinter::build_string_bytes(candidate),
            "commit refused: a finalized block above the effective anchor has no body in the block store"
        );
    }
}

fn emit_derivation(
    observer: &crate::rust::soak_observer::ObserverBinding,
    operation: Option<u64>,
    derivation: &Result<crate::rust::finality::floor::FloorOfView, CasperError>,
) {
    use crate::rust::finality::floor::FloorOfView;
    use crate::rust::soak_observer::{EventKind, FloorOutcome};
    let (outcome, hash, height) = match derivation {
        Ok(FloorOfView::Advance(floor)) => (
            FloorOutcome::Advance,
            Some(floor.hash.as_ref()),
            Some(floor.block_number),
        ),
        Ok(FloorOfView::ContainmentHold { derived }) => (
            FloorOutcome::ContainmentHold,
            Some(derived.hash.as_ref()),
            Some(derived.block_number),
        ),
        Ok(FloorOfView::AbsenceHold { missing }) => {
            (FloorOutcome::AbsenceHold, Some(missing.as_ref()), None)
        }
        Ok(FloorOfView::NoAdvance) => (FloorOutcome::NoAdvance, None, None),
        Ok(FloorOfView::IncompatibilityHold { .. }) => {
            (FloorOutcome::IncompatibilityHold, None, None)
        }
        Err(_) => (FloorOutcome::Failed, None, None),
    };
    observer.emit(
        EventKind::LiveDerivation,
        operation,
        Some(outcome),
        hash,
        height,
        Some(derivation.is_ok()),
    );
}

/// The floor this cycle adopts, if any. A hold is reported here and adopts
/// nothing.
fn adoption(
    ctx: &FinalizationContext,
    current: &crate::rust::finality::floor::Floor,
    derivation: crate::rust::finality::floor::FloorOfView,
) -> Option<crate::rust::finality::floor::Floor> {
    use crate::rust::finality::floor::FloorOfView;
    match derivation {
        FloorOfView::Advance(floor) => Some(floor),
        FloorOfView::NoAdvance => None,
        FloorOfView::ContainmentHold { derived } => {
            ctx.divergence_monitor
                .on_containment_hold(&current.hash, derived.block_number);
            None
        }
        FloorOfView::AbsenceHold { missing } => {
            tracing::debug!(
                missing = %PrettyPrinter::build_string_bytes(&missing),
                "finalizer holds this cycle: the floor walk needs a block \
                 this node does not hold. Nothing requests it here, so the \
                 hold lasts until catch-up fetches it for another reason"
            );
            None
        }
        FloorOfView::IncompatibilityHold { detail } => {
            tracing::debug!(
                detail,
                "finalizer holds this cycle: incompatible majority-agreement \
                 candidates under a negative fault-tolerance threshold; the \
                 next merge spanning both branches reconciles them"
            );
            None
        }
    }
}

/// Persists `new_lfb` and applies the effects of everything it finalizes. The
/// divergence alarm tracks the PERSISTED LFB, so its streak clears only once
/// the persist succeeds.
async fn adopt(
    ctx: &FinalizationContext,
    current: &crate::rust::finality::floor::Floor,
    sigma: crate::rust::finality::floor_runner::SnapshotId,
    new_lfb: &crate::rust::finality::floor::Floor,
    ft_value: f32,
    observed: Option<(&crate::rust::soak_observer::ObserverBinding, Option<u64>)>,
) -> Result<bool, CasperError> {
    use block_storage::rust::dag::finalization_commit::{CommitOutcome, CommitRefusal};

    use crate::rust::soak_observer::EventKind;
    // `extends_previous_lfb` is true by construction (an adoption captures the
    // current LFB); soak dashboards alarm on the field, so it stays.
    tracing::info!(
        target: "f1r3fly.casper.finalization_lifecycle",
        event = "candidate_finalized",
        candidate_hash = %hex::encode(&new_lfb.hash),
        candidate_height = new_lfb.block_number,
        previous_lfb_hash = %hex::encode(&current.hash),
        previous_lfb_height = current.block_number,
        extends_previous_lfb = true,
        fault_tolerance = ft_value,
        "finalization lifecycle"
    );
    let emit = |kind, ok| {
        if let Some((observer, operation)) = observed {
            observer.emit(
                kind,
                operation,
                None,
                Some(&new_lfb.hash),
                Some(new_lfb.block_number),
                ok,
            );
        }
    };
    emit(EventKind::EffectAttempt, None);
    let effect_started = std::time::Instant::now();
    let ftt = ctx.ftt();
    let alin = ctx.alin();
    let outcome = if ctx.v6.is_some() {
        use block_storage::rust::dag::finalization_commit::OrderOutcome;
        ctx.block_dag_storage
            .commit_order(new_lfb.hash.clone(), |dag_now, order_now| {
                let mut ordered = dag_now.clone();
                ordered.last_finalized_block_hash = order_now.clone();
                validate_commit(
                    &ordered,
                    &ctx.block_store,
                    current,
                    sigma,
                    new_lfb,
                    ftt,
                    alin,
                )
            })
            .map(|outcome| match outcome {
                OrderOutcome::Committed(_) => None,
                OrderOutcome::Refused(refusal) => Some(CommitOutcome::Refused(refusal)),
            })
    } else {
        ctx.block_dag_storage
            .commit_lfb(new_lfb.hash.clone(), ft_value, |dag_now, finalizing| {
                validate_commit(
                    dag_now,
                    &ctx.block_store,
                    current,
                    sigma,
                    new_lfb,
                    ftt,
                    alin,
                )
                .and_then(|()| {
                    require_bodies_above_anchor(
                        dag_now,
                        &ctx.block_store,
                        &new_lfb.hash,
                        finalizing,
                        ctx.effective_anchor.load(Ordering::Acquire),
                    )
                })
            })
            .map(Some)
    };
    let persisted: Result<bool, KvStoreError> = match outcome {
        Ok(None) => Ok(true),
        Ok(Some(CommitOutcome::Committed(marker))) => {
            publish_finalization(ctx, &marker).map(|()| true)
        }
        Ok(Some(CommitOutcome::Refused(refusal))) => {
            metrics::counter!(
                crate::rust::metrics_constants::COMMIT_LFB_REFUSALS_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE,
                "kind" => refusal.kind()
            )
            .increment(1);
            match &refusal {
                CommitRefusal::ALinViolation(detail) => tracing::error!(
                    target: "f1r3fly.finalizer",
                    detail,
                    "commit refused: A-LIN violation"
                ),
                CommitRefusal::BodyNotHeld { .. } => warn_if_body_not_held(&refusal, &new_lfb.hash),
                other => tracing::info!(
                    target: "f1r3fly.finalizer",
                    refusal = ?other,
                    candidate = %PrettyPrinter::build_string_bytes(&new_lfb.hash),
                    "commit refused at validation; the next cycle derives again"
                ),
            }
            Ok(false)
        }
        Err(error) => Err(error),
    };
    emit(EventKind::EffectReturn, Some(matches!(persisted, Ok(true))));
    let committed = persisted.map_err(CasperError::KvStoreError)?;
    tracing::debug!(
        target: "f1r3fly.casper.finalizer.effect.timing",
        "commit_lfb_total_ms={}",
        effect_started.elapsed().as_millis()
    );
    if committed {
        ctx.divergence_monitor.on_advance();
    }
    Ok(committed)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ALinPolicy {
    Halt,
    Alarm,
}

impl ALinPolicy {
    pub fn for_protocol(casper_version: i64) -> Self {
        if casper_version == crate::rust::v6::resource_policy::PROTOCOL_V7 {
            ALinPolicy::Halt
        } else {
            ALinPolicy::Alarm
        }
    }
}

fn require_bodies_above_anchor(
    dag_now: &block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    candidate: &BlockHash,
    finalizing: Result<&std::collections::HashSet<BlockHash>, &KvStoreError>,
    effective_anchor: i64,
) -> Result<(), block_storage::rust::dag::finalization_commit::CommitRefusal> {
    use block_storage::rust::dag::finalization_commit::CommitRefusal;
    let finalizing = finalizing.map_err(|error| {
        CommitRefusal::StateChanged(format!(
            "cannot list the blocks the commit finalizes: {error}"
        ))
    })?;
    for hash in std::iter::once(candidate).chain(finalizing.iter()) {
        let number = dag_now.block_number_unsafe(hash).map_err(|error| {
            CommitRefusal::StateChanged(format!("cannot read a finalized block height: {error}"))
        })?;
        if number <= effective_anchor {
            continue;
        }
        let held = block_store.contains_key(hash).map_err(|error| {
            CommitRefusal::StateChanged(format!("cannot read the block store: {error}"))
        })?;
        if !held {
            return Err(CommitRefusal::BodyNotHeld {
                block: hash.clone(),
                height: number,
                anchor: effective_anchor,
            });
        }
    }
    Ok(())
}

pub fn validate_commit(
    dag_now: &block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation,
    block_store: &KeyValueBlockStore,
    derived_against: &crate::rust::finality::floor::Floor,
    sigma: crate::rust::finality::floor_runner::SnapshotId,
    candidate: &crate::rust::finality::floor::Floor,
    ftt: crate::rust::safety::clique_oracle::FtThreshold,
    alin: ALinPolicy,
) -> Result<(), block_storage::rust::dag::finalization_commit::CommitRefusal> {
    use block_storage::rust::dag::finalization_commit::CommitRefusal;
    let lfb_now = dag_now.last_finalized_block();
    let lfb_height = dag_now
        .block_number(&lfb_now)
        .map_err(|error| {
            CommitRefusal::StateChanged(format!("cannot read the current LFB height: {error}"))
        })?
        .ok_or_else(|| {
            CommitRefusal::StateChanged("the current LFB is not in the DAG".to_string())
        })?;
    if lfb_now == candidate.hash || lfb_height >= candidate.block_number {
        return Err(CommitRefusal::NotHigher { lfb_height });
    }
    if lfb_now != derived_against.hash {
        let floor_now = crate::rust::finality::floor::Floor {
            hash: lfb_now.clone(),
            block_number: lfb_height,
        };
        let mut memo = crate::rust::finality::floor::IntroducedSigsMemo::new();
        match crate::rust::finality::floor::state_contains_metered(
            &shared::rust::dag::observation_work::NoopWork,
            dag_now,
            block_store,
            candidate,
            &floor_now,
            &mut memo,
        ) {
            Ok(true) => {}
            Ok(false) => {
                return Err(CommitRefusal::StateChanged(format!(
                    "candidate {} does not contain the settled state of the current LFB {}",
                    PrettyPrinter::build_string_bytes(&candidate.hash),
                    PrettyPrinter::build_string_bytes(&lfb_now)
                )))
            }
            Err(error) => {
                return Err(CommitRefusal::StateChanged(format!(
                    "containment against the current LFB is undecidable: {error}"
                )))
            }
        }
    }
    if ftt.num <= 0 {
        match crate::rust::finality::floor_runner::snapshot_id(dag_now, ftt) {
            Ok(now) if now == sigma => {}
            _ => {
                return Err(CommitRefusal::StateChanged(
                    "the snapshot changed under a non-positive fault-tolerance threshold"
                        .to_string(),
                ))
            }
        }
    }
    match dag_now.is_in_main_chain(&lfb_now, &candidate.hash) {
        Ok(true) => Ok(()),
        Ok(false) => {
            let detail = format!(
                "candidate {} at {} is not on the main-parent chain of the current LFB {} at {}",
                PrettyPrinter::build_string_bytes(&candidate.hash),
                candidate.block_number,
                PrettyPrinter::build_string_bytes(&lfb_now),
                lfb_height
            );
            metrics::counter!(
                crate::rust::metrics_constants::COMMIT_LFB_ALIN_VIOLATIONS_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
            )
            .increment(1);
            match alin {
                ALinPolicy::Halt => Err(CommitRefusal::ALinViolation(detail)),
                ALinPolicy::Alarm => {
                    tracing::error!(target: "f1r3fly.finalizer", detail, "A-LIN violation at commit");
                    Ok(())
                }
            }
        }
        Err(error) => Err(CommitRefusal::StateChanged(format!(
            "the main-chain walk failed: {error}"
        ))),
    }
}

fn publish_finalization(
    ctx: &FinalizationContext,
    marker: &block_storage::rust::dag::finalization_commit::FinalizationCommitMarker,
) -> Result<(), KvStoreError> {
    process_finalized(
        ctx,
        &marker.finalized_in_order(),
        &marker.directly.0,
        marker.commit_epoch,
    )?;
    ctx.block_dag_storage
        .mark_events_published(marker.commit_epoch)
}

fn publish_pending_finalizations(ctx: &FinalizationContext) -> Result<(), CasperError> {
    for marker in ctx.block_dag_storage.pending_finalization_events()? {
        metrics::counter!(
            crate::rust::metrics_constants::FINALIZATION_EVENTS_REPLAYED_METRIC,
            "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
        )
        .increment(1);
        tracing::info!(
            target: "f1r3fly.finalizer",
            commit_epoch = marker.commit_epoch,
            lfb = %PrettyPrinter::build_string_bytes(&marker.directly.0),
            "publishing the events of a committed finalization again"
        );
        publish_finalization(ctx, &marker)?;
    }
    Ok(())
}

/// The effects of newly finalized blocks: the runtime's block-index cache
/// entry is dropped for each, and `BlockFinalised` is published for each
/// block above the effective anchor. Blocks at or below the anchor are
/// settled history whose bodies may already be pruned, so no effect reads
/// them.
fn process_finalized(
    ctx: &FinalizationContext,
    finalized: &[BlockHash],
    directly_finalized: &BlockHash,
    commit_epoch: u64,
) -> Result<(), KvStoreError> {
    let started = std::time::Instant::now();
    let effective_anchor = ctx.effective_anchor.load(Ordering::Acquire);
    let dag = ctx.block_dag_storage.get_representation()?;
    for block_hash in finalized {
        ctx.runtime_manager.remove_block_index_cache(block_hash);
        if dag.block_number_unsafe(block_hash)? <= effective_anchor {
            continue;
        }
        let block = ctx.block_store.get(block_hash)?.ok_or_else(|| {
            KvStoreError::KeyNotFound(format!(
                "finalized block {} not present in store",
                PrettyPrinter::build_string_bytes(block_hash)
            ))
        })?;
        log_finalized_deploys(&block, block_hash == directly_finalized);
        ctx.event_publisher
            .publish(finalised_event(&block).with_commit_epoch(commit_epoch))
            .map_err(|e| KvStoreError::IoError(e.to_string()))?;
    }
    tracing::debug!(
        target: "f1r3fly.casper.finalizer.effect.timing",
        "Finalization effect timing: finalized_blocks={}, process_finalized_ms={}",
        finalized.len(),
        started.elapsed().as_millis()
    );
    Ok(())
}

fn log_finalized_deploys(block: &BlockMessage, directly_finalized: bool) {
    for processed in &block.body.deploys {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "finalized_inclusion",
            deploy_sig = %hex::encode(&processed.deploy.sig),
            block_hash = %hex::encode(&block.block_hash),
            block_number = block.body.state.block_number,
            sender = %hex::encode(&block.sender),
            failed = processed.is_failed,
            directly_finalized,
            "deploy lifecycle"
        );
    }
    for rejected in &block.body.rejected_deploys {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "finalized_rejection",
            deploy_sig = %hex::encode(&rejected.sig),
            block_hash = %hex::encode(&block.block_hash),
            block_number = block.body.state.block_number,
            carrier = %hex::encode(&rejected.carrier),
            duplicate = rejected.duplicate,
            directly_finalized,
            "deploy lifecycle"
        );
    }
}

/// The persisted LFB's block.
pub(crate) fn read_last_finalized_block(
    block_dag_storage: &BlockDagKeyValueStorage,
    block_store: &KeyValueBlockStore,
) -> Result<BlockMessage, CasperError> {
    let lfb_hash = block_dag_storage
        .get_representation()?
        .last_finalized_block();
    block_store.get(&lfb_hash)?.ok_or_else(|| {
        CasperError::RuntimeError(format!(
            "last finalized block {} not present in store",
            PrettyPrinter::build_string_bytes(&lfb_hash)
        ))
    })
}

impl MultiParentCasperImpl {
    /// Waits for a finalizer cycle that started after this call to complete,
    /// and returns the LFB it leaves.
    pub async fn finalize(&self) -> Result<BlockMessage, CasperError> {
        self.finalizer.run().await?;
        read_last_finalized_block(&self.block_dag_storage, &self.block_store)
    }
}

/// Trigger a finalization run if the new block crosses the finalization
/// rate boundary. Free function (matches the rest of `engine/multi_parent_casper/*`
/// module idiom — every other operation in this sub-module is a free
/// function taking `this: &MultiParentCasperImpl`).
///
/// Promoted from inherent `impl` block during the engine::multi_parent_casper
/// refactor (Phase-3+ cleanup). Caller:
/// `block_admission::admit_handle_valid_block`.
pub(crate) async fn update_last_finalized_block(
    this: &MultiParentCasperImpl,
    new_block: &BlockMessage,
) -> Result<(), CasperError> {
    if this.casper_shard_conf.finalization_rate <= 0 {
        return Ok(());
    }

    if new_block.body.state.block_number % this.casper_shard_conf.finalization_rate as i64 == 0 {
        this.finalizer.trigger();
    }
    Ok(())
}

#[cfg(test)]
mod divergence_monitor_tests {
    use super::*;

    fn lfb(byte: u8) -> BlockHash { BlockHash::from(vec![byte; 32]) }

    /// The ucc-i6 shape in miniature: one pinned LFB, refusals with rising
    /// derived floors — divergence at the threshold, not one tick sooner.
    #[test]
    fn rising_refusals_on_one_pin_escalate_at_the_threshold() {
        let monitor = DivergenceMonitor::default();
        let pin = lfb(1);
        for round in 0..DIVERGENCE_ESCALATION_REFUSALS - 1 {
            monitor.on_containment_hold(&pin, 294 + round as i64);
            assert!(
                !monitor.diverged(),
                "must not escalate before the threshold"
            );
        }
        monitor.on_containment_hold(&pin, 294 + DIVERGENCE_ESCALATION_REFUSALS as i64);
        assert!(
            monitor.diverged(),
            "rising refusals past the threshold are a divergence"
        );
    }

    /// A transient hold — a rejected-then-recovered deploy whose re-homed
    /// carrier finalizes — advances before the threshold and never escalates.
    #[test]
    fn a_hold_that_advances_never_escalates() {
        let monitor = DivergenceMonitor::default();
        let pin = lfb(2);
        for round in 0..DIVERGENCE_ESCALATION_REFUSALS - 1 {
            monitor.on_containment_hold(&pin, 300 + round as i64);
        }
        monitor.on_advance();
        assert!(!monitor.diverged());
        monitor.on_containment_hold(&pin, 400);
        assert!(
            !monitor.diverged(),
            "the advance must have reset the streak"
        );
    }

    /// Refusals whose derived floor does NOT rise are not a divergence —
    /// the shard is not finalizing without us, the derivation is just stuck
    /// (a class-A stall surfaces through the heartbeat, not here).
    #[test]
    fn a_pinned_derivation_never_escalates() {
        let monitor = DivergenceMonitor::default();
        let pin = lfb(3);
        for _ in 0..DIVERGENCE_ESCALATION_REFUSALS * 3 {
            monitor.on_containment_hold(&pin, 294);
        }
        assert!(
            !monitor.diverged(),
            "a non-rising derivation is not a divergence"
        );
    }

    /// The streak is keyed to the pinned LFB: an adoption through another
    /// path re-pins and restarts the count.
    #[test]
    fn a_new_pin_restarts_the_streak() {
        let monitor = DivergenceMonitor::default();
        for round in 0..DIVERGENCE_ESCALATION_REFUSALS - 1 {
            monitor.on_containment_hold(&lfb(4), 294 + round as i64);
        }
        for round in 0..DIVERGENCE_ESCALATION_REFUSALS - 1 {
            monitor.on_containment_hold(&lfb(5), 294 + round as i64);
            assert!(
                !monitor.diverged(),
                "the new pin must not inherit the old streak"
            );
        }
    }

    /// An escalated divergence that later heals (a containing floor is
    /// adopted) clears the bit and can escalate again on a fresh streak.
    #[test]
    fn recovery_clears_the_divergence_and_rearms() {
        let monitor = DivergenceMonitor::default();
        let pin = lfb(6);
        for round in 0..=DIVERGENCE_ESCALATION_REFUSALS {
            monitor.on_containment_hold(&pin, 294 + round as i64);
        }
        assert!(monitor.diverged());
        monitor.on_advance();
        assert!(
            !monitor.diverged(),
            "adoption of a containing floor resolves it"
        );
        for round in 0..=DIVERGENCE_ESCALATION_REFUSALS {
            monitor.on_containment_hold(&lfb(7), 500 + round as i64);
        }
        assert!(monitor.diverged(), "a fresh streak must escalate again");
    }
}

#[cfg(test)]
mod finalizer_run_metric_tests {
    use std::sync::atomic::AtomicU32;
    use std::time::Duration;

    use metrics_util::debugging::{DebugValue, DebuggingRecorder, Snapshotter};

    use super::*;
    use crate::rust::metrics_constants::{
        FINALIZER_RUN_FAILURES_METRIC, FINALIZER_RUN_QUEUED_METRIC, FINALIZER_RUN_RERUNS_METRIC,
        FINALIZER_RUN_TIMEOUTS_METRIC, FINALIZER_RUN_TIME_METRIC,
    };

    /// One snapshot per test: the debugging recorder drains histogram
    /// samples on every snapshot, so a second snapshot would see none.
    struct Recorded(std::collections::HashMap<String, (u64, usize)>);

    impl Recorded {
        fn take(snapshotter: &Snapshotter) -> Self {
            let mut values = std::collections::HashMap::new();
            for (key, (_, _, value)) in snapshotter.snapshot().into_hashmap() {
                let entry = values.entry(key.key().name().to_owned()).or_insert((0, 0));
                match value {
                    DebugValue::Counter(c) => entry.0 += c,
                    DebugValue::Histogram(s) => entry.1 += s.len(),
                    _ => {}
                }
            }
            Recorded(values)
        }

        fn counter(&self, name: &str) -> u64 { self.0.get(name).map_or(0, |v| v.0) }

        fn samples(&self, name: &str) -> usize { self.0.get(name).map_or(0, |v| v.1) }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn each_cycle_records_its_duration_and_outcome() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        let mut advances = Vec::new();
        for outcome in 0..3 {
            run_cycle(
                Duration::from_millis(50),
                || async move {
                    match outcome {
                        0 => Err::<bool, &str>("floor unavailable"),
                        1 => {
                            tokio::time::sleep(Duration::from_millis(500)).await;
                            Ok(true)
                        }
                        _ => Ok(true),
                    }
                },
                |derived| async move { Ok::<bool, &str>(derived) },
                |advanced| {
                    advances.push(advanced);
                    async {}
                },
            )
            .await;
        }

        let recorded = Recorded::take(&snapshotter);
        assert_eq!(
            advances,
            vec![false, false, true],
            "every cycle runs the after-step once; a failed or timed-out \
             cycle reports no advance"
        );
        assert_eq!(recorded.samples(FINALIZER_RUN_TIME_METRIC), 3);
        assert_eq!(recorded.counter(FINALIZER_RUN_FAILURES_METRIC), 1);
        assert_eq!(recorded.counter(FINALIZER_RUN_TIMEOUTS_METRIC), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_timed_out_derivation_never_commits() {
        let mut committed = false;
        let mut advances = Vec::new();
        let timed_out = run_cycle(
            Duration::from_millis(50),
            || async {
                tokio::time::sleep(Duration::from_millis(500)).await;
                Ok::<bool, &str>(true)
            },
            |derived| {
                committed = true;
                async move { Ok::<bool, &str>(derived) }
            },
            |advanced| {
                advances.push(advanced);
                async {}
            },
        )
        .await;
        assert!(timed_out);
        assert!(
            !committed,
            "a derivation that timed out must not reach the commit"
        );
        assert_eq!(advances, vec![false]);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_commit_slower_than_the_timeout_is_never_cancelled() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let finished = Arc::new(AtomicBool::new(false));
        let mut advances = Vec::new();
        let timed_out = run_cycle(
            Duration::from_millis(50),
            || async { Ok::<bool, &str>(true) },
            |derived| {
                let finished = finished.clone();
                async move {
                    tokio::time::sleep(Duration::from_millis(300)).await;
                    finished.store(true, Ordering::SeqCst);
                    Ok::<bool, &str>(derived)
                }
            },
            |advanced| {
                advances.push(advanced);
                async {}
            },
        )
        .await;
        assert!(!timed_out);
        assert!(
            finished.load(Ordering::SeqCst),
            "the commit ran to completion"
        );
        assert_eq!(advances, vec![true]);
        assert_eq!(
            Recorded::take(&snapshotter).counter(FINALIZER_RUN_TIMEOUTS_METRIC),
            0
        );
    }

    /// A mock cycle: counts its runs, holds each run until `gate` gets a
    /// permit, and then panics on the runs listed in `panic_on`.
    struct Probe {
        runs: Arc<AtomicU32>,
        started: Arc<tokio::sync::Notify>,
        gate: Arc<tokio::sync::Semaphore>,
        panic_on: &'static [u32],
    }

    impl Probe {
        fn new(panic_on: &'static [u32]) -> Self {
            Self {
                runs: Arc::new(AtomicU32::new(0)),
                started: Arc::new(tokio::sync::Notify::new()),
                gate: Arc::new(tokio::sync::Semaphore::new(0)),
                panic_on,
            }
        }

        fn cycle(&self) -> Cycle {
            let (runs, started, gate, panic_on) = (
                self.runs.clone(),
                self.started.clone(),
                self.gate.clone(),
                self.panic_on,
            );
            Box::new(move || {
                let (runs, started, gate) = (runs.clone(), started.clone(), gate.clone());
                Box::pin(async move {
                    let run = runs.fetch_add(1, Ordering::SeqCst) + 1;
                    started.notify_one();
                    gate.acquire().await.expect("gate open").forget();
                    assert!(!panic_on.contains(&run), "cycle {run} panics");
                    false
                })
            })
        }

        fn runs(&self) -> u32 { self.runs.load(Ordering::SeqCst) }
    }

    async fn settle_task() {
        for _ in 0..50 {
            tokio::task::yield_now().await;
        }
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_burst_of_triggers_during_a_cycle_gives_exactly_one_more_cycle() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let probe = Probe::new(&[]);
        let finalizer = Finalizer::spawn(probe.cycle(), 3);

        finalizer.trigger();
        probe.started.notified().await;
        for _ in 0..3 {
            finalizer.trigger();
        }
        probe.gate.add_permits(2);
        settle_task().await;

        let recorded = Recorded::take(&snapshotter);
        assert_eq!(
            probe.runs(),
            2,
            "three triggers during a cycle coalesce into one more cycle"
        );
        assert_eq!(recorded.counter(FINALIZER_RUN_QUEUED_METRIC), 3);
        assert_eq!(recorded.counter(FINALIZER_RUN_RERUNS_METRIC), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn finalize_waits_for_a_cycle_that_started_after_the_call() {
        let probe = Probe::new(&[]);
        let finalizer = Finalizer::spawn(probe.cycle(), 3);

        finalizer.trigger();
        probe.started.notified().await;
        let run = finalizer.run();
        tokio::pin!(run);
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut run)
                .await
                .is_err(),
            "the call must not return while the cycle that started before it runs"
        );
        probe.gate.add_permits(1);
        probe.started.notified().await;
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut run)
                .await
                .is_err(),
            "the call must not return when the cycle that started before it completes"
        );
        probe.gate.add_permits(1);
        run.await.expect("the finalizer task is running");
        assert_eq!(probe.runs(), 2);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_panicking_cycle_does_not_stop_the_loop() {
        let probe = Probe::new(&[1]);
        let finalizer = Finalizer::spawn(probe.cycle(), 3);
        probe.gate.add_permits(2);

        finalizer.trigger();
        probe.started.notified().await;
        finalizer
            .run()
            .await
            .expect("the task survives a panicking cycle");
        assert_eq!(probe.runs(), 2);
    }

    fn scripted_cycle(timeouts: &'static [bool], runs: Arc<AtomicU32>) -> Cycle {
        Box::new(move || {
            let runs = runs.clone();
            Box::pin(async move {
                let run = runs.fetch_add(1, Ordering::SeqCst) as usize;
                timeouts.get(run).copied().unwrap_or(false)
            })
        })
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_timed_out_cycle_reruns_without_a_trigger_up_to_the_cap() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);
        let runs = Arc::new(AtomicU32::new(0));
        let finalizer = Finalizer::spawn(scripted_cycle(&[true; 8], runs.clone()), 3);

        finalizer.trigger();
        settle_task().await;
        assert_eq!(runs.load(Ordering::SeqCst), 4, "one cycle and three reruns");
        assert_eq!(
            Recorded::take(&snapshotter).counter(FINALIZER_RUN_RERUNS_METRIC),
            3
        );

        finalizer.trigger();
        settle_task().await;
        assert_eq!(
            runs.load(Ordering::SeqCst),
            5,
            "the cap holds until a cycle finishes"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_cycle_that_finishes_resets_the_rerun_count() {
        let runs = Arc::new(AtomicU32::new(0));
        let finalizer = Finalizer::spawn(
            scripted_cycle(&[true, false, true, true, true, true, true], runs.clone()),
            3,
        );

        finalizer.trigger();
        settle_task().await;
        assert_eq!(
            runs.load(Ordering::SeqCst),
            2,
            "the rerun finishes and no cycle follows"
        );

        finalizer.trigger();
        settle_task().await;
        assert_eq!(
            runs.load(Ordering::SeqCst),
            6,
            "a new timeout gets the full cap again"
        );
    }

    #[tokio::test(flavor = "current_thread")]
    async fn a_zero_cap_never_reruns() {
        let runs = Arc::new(AtomicU32::new(0));
        let finalizer = Finalizer::spawn(scripted_cycle(&[true; 4], runs.clone()), 0);
        finalizer.trigger();
        settle_task().await;
        assert_eq!(runs.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn the_task_ends_when_the_finalizer_is_dropped() {
        let probe = Probe::new(&[]);
        probe.gate.add_permits(1);
        let finalizer = Finalizer::spawn(probe.cycle(), 3);
        finalizer.run().await.expect("first cycle");
        assert!(
            Arc::strong_count(&probe.runs) > 1,
            "the running task holds the cycle"
        );

        drop(finalizer);
        settle_task().await;
        assert_eq!(
            Arc::strong_count(&probe.runs),
            1,
            "the task must drop its cycle once the finalizer is dropped"
        );
    }
}
