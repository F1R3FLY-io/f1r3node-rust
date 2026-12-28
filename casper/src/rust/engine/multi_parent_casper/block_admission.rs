//! Block admission, deploy intake, valid-block handling.
//!
//! Phase 3 Step 5 — extracted from `engine::multi_parent_casper`. Each
//! function takes the casper instance as a `&MultiParentCasperImpl`
//! reference; the trait method is a one-line delegate in `traits.rs`.

use std::cmp::Ordering;
use std::collections::HashSet;
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::{
    DeployId, InsertMode, KeyValueDagRepresentation,
};
use block_storage::rust::deploy::key_value_deploy_storage::{
    DeployPreparationError, MempoolEviction, PoolRefusal, PreparedInsertResult,
};
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::normalizer_env::normalizer_env_from_deploy;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::costs::parsing_cost;
use rspace_plus_plus::rspace::history::Either;
use shared::rust::store::key_value_store::KvStoreError;

use super::snapshot::record_dag_cardinality_metrics;
use super::types::{MultiParentCasperImpl, PendingDeploysView};
use crate::rust::casper::{CasperSnapshot, DeployError};
use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{CASPER_METRICS_SOURCE, DEPLOY_ADMISSION_REFUSED_METRIC};
use crate::rust::util::rholang::interpreter_util;

pub(crate) fn admit_dag_contains(
    this: &MultiParentCasperImpl,
    hash: &BlockHash,
) -> Result<bool, CasperError> {
    Ok(this.block_dag_storage.contains(hash)?)
}

pub(crate) fn admit_get_approved_block(
    this: &MultiParentCasperImpl,
) -> Result<&BlockMessage, CasperError> {
    Ok(&this.approved_block)
}

pub(crate) fn admit_deploy(
    this: &MultiParentCasperImpl,
    deploy: Signed<DeployData>,
    owner: Option<[u8; 32]>,
) -> Result<Either<DeployError, DeployId>, CasperError> {
    let max_phlo_limit = this.casper_shard_conf.max_phlo_limit;
    if deploy.data.phlo_limit > max_phlo_limit {
        return Ok(Either::Left(DeployError::PhloLimitAboveCap {
            phlo_limit: deploy.data.phlo_limit,
            max_phlo_limit,
        }));
    }
    let deploy_id = deploy.sig.to_vec();
    // A peer can include a locally evicted deploy while its marker still exists.
    if this
        .block_dag_storage
        .deploy_canonical_appearance(&deploy_id)?
        .is_some()
    {
        return Ok(Either::Left(DeployError::duplicate_deploy(deploy_id)));
    }
    if this.deploy_storage.is_locally_evicted(&deploy_id)? {
        return Ok(Either::Left(DeployError::Evicted));
    }
    let rejected_deploys = this.rejected_deploy_buffer.lock()?.clone();
    if this.deploy_storage.contains_sig(&deploy_id)? || rejected_deploys.contains_sig(&deploy_id)? {
        return Ok(Either::Left(DeployError::duplicate_deploy(deploy_id)));
    }
    if let Some(error) =
        parsing_cost_refusal(&deploy.data.term, deploy.data.phlo_limit, max_phlo_limit)
    {
        return Ok(Either::Left(error));
    }

    let cap = deploy_pool_cap(
        this.casper_shard_conf.max_user_deploys_per_block,
        this.casper_shard_conf.deploy_pool_blocks_of_backlog,
    );
    let pending = this.deploy_storage.pending_count()?;
    if let Some(error) = pool_admission(pending, cap) {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "pool_full",
            cap,
            "deploy lifecycle"
        );
        return Ok(Either::Left(error));
    }

    // Create normalizer environment from deploy
    let normalizer_env = match normalizer_env_from_deploy(&deploy) {
        Ok(env) => env,
        Err(error) => return Ok(Either::Left(DeployError::parsing_error(error.to_string()))),
    };
    let parse_started_at = std::time::Instant::now();

    let parsed = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        interpreter_util::mk_term(&deploy.data.term, normalizer_env)
    }));
    // A typed channel or a term can only be checked against the theories
    // installed in the state the deploy runs on, which admission does not
    // have. The compiler alone refuses them, after its sort check has
    // passed. Admit such a deploy: the theory check runs when it executes.
    #[cfg(feature = "f1r3lang-ddl")]
    let parsed = parsed.map(|compiled| match compiled {
        Err(
            rholang::rust::interpreter::errors::InterpreterError::TypedChannelNotYetChecked {
                ..
            }
            | rholang::rust::interpreter::errors::InterpreterError::ForeignTermNotYetChecked {
                ..
            },
        ) => Ok(models::rhoapi::Par::default()),
        other => other,
    });
    match parsed {
        Err(panic) => {
            let reason = panic
                .downcast_ref::<&str>()
                .map(|reason| reason.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "no reason given".to_string());
            tracing::warn!(
                target: "f1r3fly.casper.deploy",
                reason = %reason,
                "Deploy term panicked the parser; refused as a parsing error"
            );
            Ok(Either::Left(DeployError::parsing_error(format!(
                "Error in parsing term: \nthe parser failed on this term: {}",
                reason
            ))))
        }
        Ok(Err(interpreter_error)) => {
            tracing::debug!(
                target: "f1r3fly.casper.deploy.timing",
                parse_ms = parse_started_at.elapsed().as_millis(),
                "Deploy parse failed"
            );
            Ok(Either::Left(DeployError::parsing_error(format!(
                "Error in parsing term: \n{}",
                interpreter_error
            ))))
        }
        Ok(Ok(_parsed_term)) => {
            let parse_elapsed_ms = parse_started_at.elapsed().as_millis();
            let add_started_at = std::time::Instant::now();
            let deploy_result = add_deploy(this, deploy, owner)?;
            tracing::debug!(
                target: "f1r3fly.casper.deploy.timing",
                parse_ms = parse_elapsed_ms,
                add_deploy_ms = add_started_at.elapsed().as_millis(),
                "Deploy parse/add completed"
            );
            Ok(deploy_result)
        }
    }
}

pub(crate) fn deploy_pool_cap(max_user_deploys_per_block: u32, blocks_of_backlog: usize) -> usize {
    (max_user_deploys_per_block.max(1) as usize).saturating_mul(blocks_of_backlog)
}

pub(crate) fn parsing_cost_refusal(
    term: &str,
    phlo_limit: i64,
    max_phlo_limit: i64,
) -> Option<DeployError> {
    let cost = parsing_cost(term).value;
    if cost <= phlo_limit {
        return None;
    }
    let advice = match cost.cmp(&max_phlo_limit) {
        Ordering::Greater => {
            format!("The term is longer than the maximum phlo limit {max_phlo_limit}: split it.")
        }
        Ordering::Equal => format!(
            "A phlo limit of {max_phlo_limit}, the maximum, covers parsing and leaves no phlo \
             for execution: shorten or split the term if it needs more."
        ),
        Ordering::Less => format!("Set a phlo limit above {cost}."),
    };
    Some(DeployError::parsing_error(format!(
        "phlo_limit_below_parsing_cost: parsing this term costs {cost} phlo, 1 for each byte, \
         above the phlo limit {phlo_limit}. {advice}"
    )))
}

pub(crate) fn pool_admission(pending: Option<usize>, cap: usize) -> Option<DeployError> {
    match pending {
        Some(pending) if pending >= cap => Some(DeployError::pool_full(pending, cap)),
        _ => None,
    }
}

pub(crate) fn evict_pending_deploy(
    this: &MultiParentCasperImpl,
    sig: &[u8],
    owner: Option<[u8; 32]>,
) -> Result<MempoolEviction, CasperError> {
    if this.validator_id.is_none() {
        return Ok(MempoolEviction::NotFound);
    }
    let dag = this.block_dag_storage.get_representation()?;
    if dag.deploy_canonical_appearance(sig)?.is_some() {
        return Ok(MempoolEviction::AlreadyIncluded);
    }
    if dag.deploy_terminal(sig)?.is_some() {
        return Ok(MempoolEviction::NotFound);
    }
    this.deploy_storage.evict(sig, owner).map_err(Into::into)
}

enum Reservation {
    Added,
    Refused(DeployError),
    PoolFull(DeployError),
}

fn reserve_deploy(
    this: &MultiParentCasperImpl,
    deploy: &Signed<DeployData>,
    owner: Option<[u8; 32]>,
) -> Result<Reservation, CasperError> {
    const MAX_ATTEMPTS: usize = 3;
    let deploy_id = deploy.sig.to_vec();
    let seed = models::rust::deploy_seed::deploy_name_seed(deploy);
    let preparation = this.deploy_storage.prepare_checked(deploy);
    let limits = this.casper_shard_conf.deploy_admission;
    for _ in 0..MAX_ATTEMPTS {
        let rejected_store = this.rejected_deploy_buffer.lock()?.clone();
        if this
            .block_dag_storage
            .deploy_canonical_appearance(&deploy_id)?
            .is_some()
        {
            return Ok(Reservation::Refused(DeployError::duplicate_deploy(
                deploy_id,
            )));
        }
        let pool = this.deploy_storage.inspect_sig(&deploy_id)?;
        let rejected = rejected_store.inspect_sig(&deploy_id)?;
        if pool.is_present() || rejected.is_present() {
            return Ok(Reservation::Refused(DeployError::duplicate_deploy(
                deploy_id,
            )));
        }
        let prepared = match preparation {
            Ok(ref prepared) => prepared,
            Err(DeployPreparationError::InvalidSignature) => {
                return Ok(Reservation::Refused(
                    DeployError::signature_verification_failed(),
                ));
            }
            Err(DeployPreparationError::UnsupportedAlgorithm(algorithm)) => {
                return Ok(Reservation::Refused(
                    DeployError::unknown_signature_algorithm(algorithm),
                ));
            }
            Err(DeployPreparationError::Serialization(error)) => return Err(error.into()),
        };
        if let Some(holder) = this
            .block_dag_storage
            .carrier_index_other_seed_carrier(&seed, &deploy_id)?
        {
            return Ok(Reservation::Refused(DeployError::seed_reuse(holder)));
        }
        let held_elsewhere = match rejected_store.seed_holder(&seed)? {
            Some(holder) => Some(holder),
            None => this.deploy_storage.seed_holder(&seed)?,
        };
        if let Some(holder) = held_elsewhere.filter(|holder| *holder != deploy_id) {
            return Ok(Reservation::Refused(DeployError::seed_reuse(holder)));
        }
        if let Some(refusal) = this.deploy_storage.refusal(prepared, limits)? {
            return Ok(Reservation::Refused(pool_refusal(refusal)));
        }
        let rejected_guard = this.rejected_deploy_buffer.lock()?;
        if !rejected_guard.matches_snapshot(&rejected)? {
            continue;
        }
        let cap = deploy_pool_cap(
            this.casper_shard_conf.max_user_deploys_per_block,
            this.casper_shard_conf.deploy_pool_blocks_of_backlog,
        );
        if let Some(error) = pool_admission(this.deploy_storage.pending_count()?, cap) {
            return Ok(Reservation::PoolFull(error));
        }
        this.block_dag_storage
            .record_deploy_admitted(&deploy_id, deploy.data.valid_after_block_number)?;
        let insert = this
            .deploy_storage
            .add_prepared_if_unchanged(prepared, &pool, limits, owner);
        let insert = match insert {
            Ok(result) => result,
            Err(KvStoreError::MapFull) => {
                // The admission byte limit had headroom but the underlying
                // LMDB env reached its map size. Surface as a retryable 503
                // instead of a 500 unknown_error (#1256).
                metrics::counter!(DEPLOY_ADMISSION_REFUSED_METRIC, "source" => CASPER_METRICS_SOURCE)
                    .increment(1);
                return Ok(Reservation::Refused(DeployError::PoolStorageFull));
            }
            Err(err) => return Err(err.into()),
        };
        match insert {
            PreparedInsertResult::Inserted => return Ok(Reservation::Added),
            PreparedInsertResult::Evicted => return Ok(Reservation::Refused(DeployError::Evicted)),
            PreparedInsertResult::AlreadyPresent => {
                return Ok(Reservation::Refused(DeployError::duplicate_deploy(
                    deploy_id,
                )));
            }
            PreparedInsertResult::Refused(refusal) => {
                return Ok(Reservation::Refused(pool_refusal(refusal)))
            }
            PreparedInsertResult::Changed => continue,
            PreparedInsertResult::SeedHeld(holder) => {
                return Ok(Reservation::Refused(DeployError::seed_reuse(holder)));
            }
        }
    }
    Ok(Reservation::Refused(DeployError::AdmissionBusy))
}

fn pool_refusal(refusal: PoolRefusal) -> DeployError {
    metrics::counter!(DEPLOY_ADMISSION_REFUSED_METRIC, "source" => CASPER_METRICS_SOURCE)
        .increment(1);
    match refusal {
        PoolRefusal::TooLarge {
            record_bytes,
            limit,
        } => DeployError::RecordTooLarge {
            record_bytes,
            limit,
        },
        PoolRefusal::Full {
            resource,
            required,
            limit,
        } => DeployError::PoolBusy {
            resource,
            required,
            limit,
        },
    }
}

pub(crate) async fn admit_handle_valid_block(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
) -> Result<KeyValueDagRepresentation, CasperError> {
    // User deploys are intentionally NOT purged from pending storage on mere
    // DAG acceptance. They are retained until the finalizer writes their
    // terminal verdict, so an accepted-but-orphaned deploy can be re-proposed
    // via the canonical-won record before it is lost.
    this.block_store.persist_block(block)?;
    let insert_start = std::time::Instant::now();
    let updated_dag = this.block_dag_storage.insert(block, InsertMode::Normal)?;
    let insert_ms = insert_start.elapsed().as_millis();
    if insert_ms >= 1_000 {
        tracing::warn!(
            target: "f1r3fly.casper.lifecycle.timing",
            "DAG insert slow: block_number={}, insert_ms={}",
            block.body.state.block_number,
            insert_ms
        );
    }
    record_dag_cardinality_metrics(&updated_dag);

    // Publish BlockAdded event
    this.event_publisher
        .publish(super::events::added_event(block))?;

    // Update last finalized block if needed
    super::finalization_runner::update_last_finalized_block(this, block).await?;

    // Wake heartbeat immediately when a new peer block is accepted.
    if let Some(validator_id) = &this.validator_id {
        if block.sender != validator_id.public_key.bytes {
            if let Some(signal) = this.heartbeat_signal_ref.get() {
                tracing::debug!(
                    "Triggering heartbeat wake for accepted peer block {}",
                    PrettyPrinter::build_string_bytes(&block.block_hash)
                );
                signal.trigger_wake();
            }
        }
    }

    Ok(updated_dag)
}

pub(crate) fn add_deploy(
    this: &MultiParentCasperImpl,
    deploy: Signed<DeployData>,
    owner: Option<[u8; 32]>,
) -> Result<Either<DeployError, DeployId>, CasperError> {
    let deploy_id = deploy.sig.to_vec();
    match reserve_deploy(this, &deploy, owner)? {
        Reservation::Added => {}
        Reservation::Refused(error) => return Ok(Either::Left(error)),
        Reservation::PoolFull(error) => {
            tracing::info!(
                target: "f1r3fly.casper.deploy_lifecycle",
                event = "pool_full",
                "deploy lifecycle"
            );
            return Ok(Either::Left(error));
        }
    }

    // Log the received deploy
    let deploy_info = PrettyPrinter::build_string_signed_deploy_data(&deploy);
    tracing::info!("Received {}", deploy_info);

    // Wake the heartbeat immediately so it picks up the new deploy without
    // waiting for the next timer tick (up to check_interval seconds).
    // Phase 8 (C-4): operator-controlled via CasperShardConf rather than a
    // hardcoded predicate.
    if this.casper_shard_conf.deploy_heartbeat_wake_enabled {
        if let Some(signal) = this.heartbeat_signal_ref.get() {
            tracing::debug!("Triggering heartbeat wake for immediate block proposal");
            signal.trigger_wake();
            metrics::counter!(
                crate::rust::metrics_constants::HEARTBEAT_DEPLOY_WAKE_METRIC,
                "source" => crate::rust::metrics_constants::VALIDATOR_METRICS_SOURCE
            )
            .increment(1);
        } else {
            tracing::debug!("No heartbeat signal available (heartbeat may be disabled)");
        }
    }

    Ok(Either::Right(deploy_id))
}

fn stored_deploy_is_pending_for_snapshot(
    snapshot: &CasperSnapshot,
    latest_block_number: i64,
    earliest_block_number: i64,
    current_time_millis: i64,
    deploy: &Signed<DeployData>,
) -> bool {
    let block_expired = deploy.data.valid_after_block_number <= earliest_block_number;
    let time_expired = deploy.data.is_expired_at(current_time_millis);
    if block_expired || time_expired {
        return false;
    }

    let is_future = super::events::pending_deploy_is_future_for_next_block(
        latest_block_number,
        deploy.data.valid_after_block_number,
    );
    let already_in_scope = snapshot.deploys_in_scope.contains(&deploy.sig)
        && !snapshot.rejected_in_scope.contains(&deploy.sig);
    !is_future && !already_in_scope
}

/// Whether a stored deploy is still WAITING to land, for the reporting API.
///
/// Deliberately weaker than `stored_deploy_is_pending_for_snapshot`, which
/// answers "may the proposer put this in the NEXT block". The two differ on
/// one clause: a deploy whose `valid_after_block_number` is ahead of the tip
/// is not proposable yet, but it is submitted, queued, and will land once the
/// chain reaches its window — so it is pending to a caller asking "where is my
/// deploy". Using the proposer predicate here would report it as absent.
///
/// The three exclusions are the ones that mean "will never land, or already
/// did": the validity window closed on block height, the expiration timestamp
/// passed, or the deploy is already in the merge scope.
fn stored_deploy_is_queued(
    view: &PendingDeploysView,
    earliest_block_number: i64,
    current_time_millis: i64,
    deploy: &Signed<DeployData>,
) -> bool {
    let block_expired = deploy.data.valid_after_block_number <= earliest_block_number;
    let time_expired = deploy.data.is_expired_at(current_time_millis);
    if block_expired || time_expired {
        return false;
    }

    let already_in_scope = view.deploys_in_scope.contains(&deploy.sig)
        && !view.rejected_in_scope.contains(&deploy.sig);
    !already_in_scope
}

fn pending_deploys_view_of(snapshot: &CasperSnapshot) -> PendingDeploysView {
    PendingDeploysView {
        last_finalized_block: snapshot.last_finalized_block.clone(),
        latest_messages: snapshot.dag.latest_message_hashes(),
        latest_block_number: snapshot.dag.latest_block_number(),
        deploy_lifespan: snapshot.on_chain_state.shard_conf.deploy_lifespan,
        deploys_in_scope: snapshot.deploys_in_scope.clone(),
        rejected_in_scope: snapshot.rejected_in_scope.clone(),
    }
}

pub(crate) fn record_pending_deploys_view(
    this: &MultiParentCasperImpl,
    snapshot: &CasperSnapshot,
) -> Arc<PendingDeploysView> {
    let view = Arc::new(pending_deploys_view_of(snapshot));
    *this.pending_deploys_view.lock() = Some(view.clone());
    view
}

fn view_matches_dag(view: &PendingDeploysView, dag: &KeyValueDagRepresentation) -> bool {
    view.last_finalized_block == dag.last_finalized_block()
        && view.latest_block_number == dag.latest_block_number()
        && view.latest_messages == dag.latest_message_hashes()
}

fn current_pending_deploys_view(
    this: &MultiParentCasperImpl,
) -> Result<Option<Arc<PendingDeploysView>>, CasperError> {
    let Some(view) = this.pending_deploys_view.lock().clone() else {
        return Ok(None);
    };
    let dag = this.block_dag_storage.get_representation()?;
    Ok(view_matches_dag(&view, &dag).then_some(view))
}

async fn pending_deploys_view(
    this: &MultiParentCasperImpl,
) -> Result<Arc<PendingDeploysView>, CasperError> {
    if let Some(view) = current_pending_deploys_view(this)? {
        return Ok(view);
    }
    let _refresh = this.pending_deploys_refresh.lock().await;
    if let Some(view) = current_pending_deploys_view(this)? {
        return Ok(view);
    }
    let snapshot = super::snapshot::compute_snapshot(this).await?;
    Ok(record_pending_deploys_view(this, &snapshot))
}

/// C15 / Arch-3: extracted from `Casper::has_pending_deploys_in_storage_for_snapshot`
/// in `dispatch.rs`. The dispatch module is intended to host thin
/// trait delegates (one-line `super::<module>::<fn>` calls); the
/// 60-line body of this method belongs with the other admission /
/// deploy-pool helpers in this module.
pub(crate) async fn admit_has_pending_deploys_in_storage_for_snapshot(
    this: &MultiParentCasperImpl,
    snapshot: &CasperSnapshot,
) -> Result<bool, CasperError> {
    let latest_block_number = snapshot.dag.latest_block_number();
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        latest_block_number,
        snapshot.on_chain_state.shard_conf.deploy_lifespan,
    )?;
    // Pre-epoch system clock (operationally impossible on modern
    // systems, but per-correctness directive: handle the corner). A
    // silent zero would make every deploy's `is_expired_at(0)` return
    // false (treating all timestamps as future), masking a corrupt
    // clock. Propagate as a typed `CasperError::RuntimeError` so the
    // call site fails loudly instead of silently corrupting deploy
    // expiration evaluation.
    let current_time_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .map_err(|e| {
            CasperError::RuntimeError(format!(
                "system clock is before UNIX_EPOCH ({}); cannot evaluate \
                 deploy expiration",
                e
            ))
        })?;

    let storage = &this.deploy_storage;
    if !storage.non_empty().map_err(|e| {
        CasperError::RuntimeError(format!("Failed to query deploy storage: {:?}", e))
    })? {
        return Ok(false);
    }

    storage
        .any(|deploy| {
            Ok(stored_deploy_is_pending_for_snapshot(
                snapshot,
                latest_block_number,
                earliest_block_number,
                current_time_millis,
                deploy,
            ))
        })
        .map_err(|e| CasperError::RuntimeError(format!("Failed to scan deploy storage: {:?}", e)))
}

/// C15 / Arch-3: extracted from `Casper::list_pending_deploys` in
/// `dispatch.rs`. The dispatch module hosts only thin trait delegates; the
/// read-and-pair body lives with the other deploy-pool helpers here.
///
/// Returns a bulk snapshot of pending deploys from both `deploy_storage`
/// (fresh, not yet proposed) and `rejected_deploy_buffer` (recovering
/// after a merge conflict). Each entry is paired with an `is_rejected`
/// flag: `false` for fresh, `true` for the recovery backlog.
///
/// Fresh deploys are filtered by the same predicate as
/// `fresh_local_deploy_stats` and `has_pending_deploys_in_storage_for_snapshot`:
/// a deploy already in a block, one whose `valid_after_block_number` is
/// ahead of the tip, a block-expired one, and a time-expired one are each
/// excluded. A signature that sits in both pools is emitted once, with
/// `is_rejected = true` (the buffer dedups storage in its first clause).
pub(crate) async fn admit_list_pending_deploys(
    this: &MultiParentCasperImpl,
) -> Result<Vec<(Signed<DeployData>, bool)>, CasperError> {
    let view = pending_deploys_view(this).await?;
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        view.latest_block_number,
        view.deploy_lifespan,
    )?;
    let current_time_millis = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .map_err(|e| {
            CasperError::RuntimeError(format!(
                "system clock is before UNIX_EPOCH ({}); cannot evaluate \
                 deploy expiration",
                e
            ))
        })?;

    let rejected = this
        .rejected_deploy_buffer
        .lock()?
        .read_all()
        .map_err(|e| {
            CasperError::RuntimeError(format!("Failed to read rejected deploy buffer: {:?}", e))
        })?;
    let buffered_sigs: HashSet<Bytes> = rejected.iter().map(|d| d.sig.clone()).collect();

    let mut out: Vec<(Signed<DeployData>, bool)> = Vec::with_capacity(rejected.len());

    let fresh = this.deploy_storage.read_all().map_err(|e| {
        CasperError::RuntimeError(format!("Failed to read deploy storage: {:?}", e))
    })?;
    for deploy in fresh {
        if buffered_sigs.contains(&deploy.sig) {
            continue;
        }
        if stored_deploy_is_queued(&view, earliest_block_number, current_time_millis, &deploy) {
            out.push((deploy, false));
        }
    }

    // The recovery backlog gets the same test as the fresh pool. A deploy
    // whose window has closed while it sat here can never land, so reporting
    // it as pending is the same wrong answer in the other pool — the buffer
    // is only purged when a proposal runs, so a node that is not proposing
    // would report it indefinitely.
    for deploy in rejected {
        if stored_deploy_is_queued(&view, earliest_block_number, current_time_millis, &deploy) {
            out.push((deploy, true));
        }
    }

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{
        deploy_pool_cap, parsing_cost_refusal, pool_admission,
        stored_deploy_is_pending_for_snapshot,
    };
    use crate::rust::casper::test_helpers::TestCasperWithSnapshot;
    use crate::rust::casper::{
        DeployError, DEPLOY_POOL_BLOCKS_OF_BACKLOG_DEFAULT as DEPLOY_POOL_BLOCKS_OF_BACKLOG,
    };

    #[test]
    fn the_pool_cap_scales_with_the_per_block_limit() {
        assert_eq!(
            deploy_pool_cap(128, DEPLOY_POOL_BLOCKS_OF_BACKLOG),
            128 * DEPLOY_POOL_BLOCKS_OF_BACKLOG
        );
        assert_eq!(
            deploy_pool_cap(0, DEPLOY_POOL_BLOCKS_OF_BACKLOG),
            DEPLOY_POOL_BLOCKS_OF_BACKLOG
        );
    }

    #[test]
    fn admission_refuses_only_at_or_over_the_cap() {
        assert_eq!(pool_admission(Some(0), 10), None);
        assert_eq!(pool_admission(Some(9), 10), None);
        assert_eq!(
            pool_admission(Some(10), 10),
            Some(DeployError::PoolFull {
                pending: 10,
                cap: 10
            })
        );
        assert!(pool_admission(Some(11), 10).is_some());
        assert_eq!(pool_admission(None, 0), None);
    }

    #[test]
    fn admission_refuses_a_term_that_its_phlo_limit_cannot_parse() {
        let term = format!("Nil // {}", "x".repeat(993));
        assert_eq!(term.len(), 1000);
        assert_eq!(parsing_cost_refusal(&term, 1000, 5_845_811), None);
        assert_eq!(parsing_cost_refusal(&term, 1_000_000, 5_845_811), None);
        match parsing_cost_refusal(&term, 999, 5_845_811) {
            Some(DeployError::ParsingError(reason)) => {
                assert!(
                    reason.starts_with("phlo_limit_below_parsing_cost:"),
                    "{reason}"
                );
                assert!(reason.contains("costs 1000 phlo"), "{reason}");
                assert!(reason.contains("phlo limit 999"), "{reason}");
                assert!(reason.contains("above 1000"), "{reason}");
            }
            other => panic!("expected a parsing-cost refusal, got {other:?}"),
        }
        match parsing_cost_refusal(&term, 999, 999) {
            Some(DeployError::ParsingError(reason)) => {
                assert!(
                    reason.contains("maximum phlo limit 999: split it"),
                    "{reason}"
                );
            }
            other => panic!("expected a parsing-cost refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_parsing_cost_equal_to_the_cap_gets_advice_that_the_cap_allows() {
        let term = "x".repeat(1000);
        assert_eq!(parsing_cost_refusal(&term, 1000, 1000), None);
        match parsing_cost_refusal(&term, 999, 1000) {
            Some(DeployError::ParsingError(reason)) => {
                assert!(
                    reason.contains("phlo limit of 1000, the maximum"),
                    "{reason}"
                );
                assert!(reason.contains("leaves no phlo for execution"), "{reason}");
                assert!(reason.contains("shorten or split the term"), "{reason}");
                assert!(!reason.contains("above 1000"), "{reason}");
            }
            other => panic!("expected a parsing-cost refusal, got {other:?}"),
        }
    }

    #[test]
    fn parsing_cost_refusal_counts_bytes_not_characters() {
        let term = "\u{4e16}".repeat(10);
        assert_eq!(term.len(), 30);
        assert_eq!(parsing_cost_refusal(&term, 30, 5_845_811), None);
        assert!(parsing_cost_refusal(&term, 29, 5_845_811).is_some());
    }
    use crate::rust::util::construct_deploy;

    #[test]
    fn rejected_in_scope_storage_deploy_remains_pending() {
        let snapshot = TestCasperWithSnapshot::create_empty_snapshot();
        let deploy = construct_deploy::basic_deploy_data(91, None, Some("test".to_string()))
            .expect("deploy");

        assert!(stored_deploy_is_pending_for_snapshot(
            &snapshot,
            20,
            -1,
            deploy.data.time_stamp,
            &deploy,
        ));

        snapshot.deploys_in_scope.insert(deploy.sig.clone());
        assert!(!stored_deploy_is_pending_for_snapshot(
            &snapshot,
            20,
            -1,
            deploy.data.time_stamp,
            &deploy,
        ));

        snapshot.rejected_in_scope.insert(deploy.sig.clone());
        assert!(stored_deploy_is_pending_for_snapshot(
            &snapshot,
            20,
            -1,
            deploy.data.time_stamp,
            &deploy,
        ));
    }
}
