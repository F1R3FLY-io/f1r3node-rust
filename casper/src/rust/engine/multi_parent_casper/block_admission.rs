//! Block admission, deploy intake, valid-block handling.
//!
//! Phase 3 Step 5 — extracted from `engine::multi_parent_casper`. Each
//! function takes the casper instance as a `&MultiParentCasperImpl`
//! reference; the trait method is a one-line delegate in `traits.rs`.

use std::collections::HashSet;

use block_storage::rust::dag::block_dag_key_value_storage::{
    DeployId, InsertMode, KeyValueDagRepresentation,
};
// Added by DR-134 (DR-66): a pending deploy is a legacy deploy or an offered
// envelope.
// Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): the envelope pool
// refuses a submission as dev's pool does.
use block_storage::rust::deploy::key_value_deploy_storage::{
    EnvelopeInsertResult, PendingDeployCandidate, PoolRefusal,
};
use crypto::rust::signatures::signed::Signed;
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeFormat, DeployEnvelopeRef};
use models::rust::normalizer_env::normalizer_env_from_envelope;
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::history::Either;

use super::snapshot::record_dag_cardinality_metrics;
use super::types::MultiParentCasperImpl;
use crate::rust::casper::{Casper, CasperSnapshot, DeployError};
use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{CASPER_METRICS_SOURCE, DEPLOY_ADMISSION_REFUSED_METRIC};
use crate::rust::util::rholang::costacc::genesis_resource_policy::OFFERED_PRODUCTION_READY;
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

// Changed by DR-134 (DR-66 items 2 and 5): only offered-funded deploys are
// accepted, on every shard. A body-only deploy is refused before any check;
// the body-only admission of the legacy meter is deleted.
pub(crate) fn admit_deploy(
    _this: &MultiParentCasperImpl,
    _deploy: Signed<DeployData>,
) -> Result<Either<DeployError, DeployId>, CasperError> {
    Err(CasperError::RuntimeError(
        "new deploys require offered-funded cost accounting".to_string(),
    ))
}

pub(crate) fn admit_deploy_envelope(
    this: &MultiParentCasperImpl,
    envelope: DeployEnvelope,
    adopted_policy: &crate::rust::util::rholang::costacc::genesis_resource_policy::AdoptedResourcePolicy,
) -> Result<Either<DeployError, DeployId>, CasperError> {
    // Changed by DR-99 (joined-node policy adoption): the policy identity is
    // the genesis post-state, which differs from an LFS-joined node's anchor.
    // The submitted policy must be the one this node adopted at start.
    // if !OFFERED_PRODUCTION_READY
    //     || !adopted_policy.offered_funded_v6_active()
    //     || adopted_policy.genesis().genesis_root()
    //         != &this.approved_block.body.state.post_state_hash
    // {
    if !OFFERED_PRODUCTION_READY
        || !adopted_policy.offered_funded_v6_active()
        || this.adopted_resource_policy.as_ref().is_none_or(|own| {
            own.genesis().genesis_root() != adopted_policy.genesis().genesis_root()
        })
    {
        return Err(CasperError::RuntimeError(
            "offered-funded deploy admission is not active under the current genesis policy"
                .to_string(),
        ));
    }
    if envelope.format() != DeployEnvelopeFormat::OfferedFunded {
        return Err(CasperError::RuntimeError(
            "only offered-funded envelopes use funded admission".to_string(),
        ));
    }
    // Added by the ca-canary merge of 2026-11-25: ca-canary's per-deploy phlo
    // cap (max-phlo-limit) applies to the signed offered limit.
    let DeployEnvelopeRef::OfferedFunded(signed) = envelope.view() else {
        return Err(CasperError::RuntimeError(
            "only offered-funded envelopes use funded admission".to_string(),
        ));
    };
    let phlo_limit = signed.data.phlo_limit();
    let max_phlo_limit = this.casper_shard_conf.max_phlo_limit;
    if phlo_limit > max_phlo_limit {
        return Ok(Either::Left(DeployError::PhloLimitAboveCap {
            phlo_limit,
            max_phlo_limit,
        }));
    }
    let deploy_id = envelope.identity().as_bytes().to_vec();
    if deploy_is_known(this, &deploy_id)? {
        return Ok(Either::Left(DeployError::duplicate_deploy(deploy_id)));
    }
    // Added by the ca-canary merge of 2026-11-25: ca-canary's pool cap refuses
    // a submission while the pool holds a full backlog, before the parse.
    let cap = deploy_pool_cap(
        this.casper_shard_conf.max_user_deploys_per_block,
        this.casper_shard_conf.deploy_pool_blocks_of_backlog,
    );
    if let Some(error) = pool_admission(this.deploy_storage.pending_count()?, cap) {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "pool_full",
            cap,
            "deploy lifecycle"
        );
        return Ok(Either::Left(error));
    }
    let normalizer_env = normalizer_env_from_envelope(&envelope)
        .map_err(|error| CasperError::RuntimeError(error.to_string()))?;
    if let Err(interpreter_error) = interpreter_util::mk_term(&envelope.body().term, normalizer_env)
    {
        return Ok(Either::Left(DeployError::parsing_error(format!(
            "Error in parsing term: \n{}",
            interpreter_error
        ))));
    }
    // Added by the dev merge of 2026-11-18 (DR-138, P-POOL): dev refuses a
    // deploy that the pool limits do not admit before it opens the lifecycle
    // row, and checks the limits again in the insert.
    let limits = this.casper_shard_conf.deploy_admission;
    let prepared = this.deploy_storage.prepare_envelope(&envelope)?;
    if let Some(refusal) = this.deploy_storage.envelope_refusal(&prepared, limits)? {
        return Ok(Either::Left(pool_refusal(refusal)));
    }
    // Added by the ca-canary merge of 2026-11-25: ca-canary checks the pool
    // cap again before it opens the lifecycle row.
    if let Some(error) = pool_admission(this.deploy_storage.pending_count()?, cap) {
        tracing::info!(
            target: "f1r3fly.casper.deploy_lifecycle",
            event = "pool_full",
            "deploy lifecycle"
        );
        return Ok(Either::Left(error));
    }
    // Added by the dev merge of 2026-11-18 (DR-138, P-POOL): dev opens the
    // deploy's lifecycle row before the pool insert (4241bab3c, 241683829), so an
    // offered deploy that no block carries settles Expired.
    this.block_dag_storage
        .record_deploy_admitted(&deploy_id, envelope.body().valid_after_block_number)?;
    // Changed by the dev merge of 2026-11-18 (DR-138, P-POOL): the insert
    // applies dev's pool limits.
    // if !this.deploy_storage.add_envelope_if_absent(&envelope)? {
    //     return Ok(Either::Left(DeployError::duplicate_deploy(deploy_id)));
    // }
    match this.deploy_storage.add_envelope_within(&prepared, limits)? {
        EnvelopeInsertResult::Inserted => {}
        EnvelopeInsertResult::AlreadyPresent => {
            return Ok(Either::Left(DeployError::duplicate_deploy(deploy_id)));
        }
        EnvelopeInsertResult::Refused(refusal) => {
            return Ok(Either::Left(pool_refusal(refusal)));
        }
    }
    if this.casper_shard_conf.deploy_heartbeat_wake_enabled {
        if let Some(signal) = this.heartbeat_signal_ref.get() {
            signal.trigger_wake();
        }
    }
    Ok(Either::Right(deploy_id))
}

pub(crate) fn deploy_pool_cap(max_user_deploys_per_block: u32, blocks_of_backlog: usize) -> usize {
    (max_user_deploys_per_block.max(1) as usize).saturating_mul(blocks_of_backlog)
}

pub(crate) fn pool_admission(pending: Option<usize>, cap: usize) -> Option<DeployError> {
    match pending {
        Some(pending) if pending >= cap => Some(DeployError::pool_full(pending, cap)),
        _ => None,
    }
}

fn deploy_is_known(
    this: &MultiParentCasperImpl,
    deploy_id: &DeployId,
) -> Result<bool, CasperError> {
    if this.deploy_storage.contains_sig(deploy_id)? {
        return Ok(true);
    }
    if let Ok(id) = models::rust::deploy_id::DeployIdV6::try_from(deploy_id.as_slice()) {
        if this.deploy_storage.contains_envelope_id(&id)? {
            return Ok(true);
        }
    }
    if this
        .block_dag_storage
        .deploy_canonical_appearance(deploy_id)?
        .is_some()
    {
        return Ok(true);
    }
    let rejected_deploys = this.rejected_deploy_buffer.lock()?.clone();
    rejected_deploys.contains_sig(deploy_id).map_err(Into::into)
}

// Changed by the dev merge of 2026-11-18 (DR-138): dev's `reserve_deploy` and
// `add_deploy` admit a body-only deploy, which DR-134 refuses, so both stay
// deleted (class d). Their checks that are not legacy apply to an offered
// envelope in `admit_deploy_envelope`: the identity check covers the seed
// check (P-SEED), the envelope opens its lifecycle row, and dev's pool bound
// covers the envelope pool (P-POOL).
// Changed by the ca-canary merge of 2026-11-25 (ruling 3): ca-canary's
// `Reservation`, `reserve_deploy` and `add_deploy` stay deleted for the same
// reason; its phlo cap and pool cap apply in `admit_deploy_envelope`. Restore:
// git show 3c5d4fe4c:casper/src/rust/engine/multi_parent_casper/block_admission.rs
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
    snapshot: &CasperSnapshot,
    earliest_block_number: i64,
    current_time_millis: i64,
    deploy: &Signed<DeployData>,
) -> bool {
    let block_expired = deploy.data.valid_after_block_number <= earliest_block_number;
    let time_expired = deploy.data.is_expired_at(current_time_millis);
    if block_expired || time_expired {
        return false;
    }

    let already_in_scope = snapshot.deploys_in_scope.contains(&deploy.sig)
        && !snapshot.rejected_in_scope.contains(&deploy.sig);
    !already_in_scope
}

/// Added by DR-134 (DR-66): `stored_deploy_is_queued` for an offered
/// envelope. An envelope keys the scope by its deploy id, as the block creator
/// does.
fn stored_envelope_is_queued(
    snapshot: &CasperSnapshot,
    earliest_block_number: i64,
    current_time_millis: i64,
    envelope: &DeployEnvelope,
) -> bool {
    let body = envelope.body();
    let block_expired = body.valid_after_block_number <= earliest_block_number;
    let time_expired = body.is_expired_at(current_time_millis);
    if block_expired || time_expired {
        return false;
    }

    let identity = Bytes::copy_from_slice(envelope.identity().as_bytes());
    let already_in_scope = snapshot.deploys_in_scope.contains(&identity)
        && !snapshot.rejected_in_scope.contains(&identity);
    !already_in_scope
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
// Changed by DR-134 (DR-66): the listing returns legacy deploys and offered
// envelopes; on protocol 6 the pool holds only offered envelopes.
// pub(crate) async fn admit_list_pending_deploys<T: TransportLayer + Send + Sync>(
//     this: &MultiParentCasperImpl<T>,
// ) -> Result<Vec<(Signed<DeployData>, bool)>, CasperError> {
pub(crate) async fn admit_list_pending_deploys(
    this: &MultiParentCasperImpl,
) -> Result<Vec<(PendingDeployCandidate, bool)>, CasperError> {
    let snapshot = this.get_snapshot().await?;
    let latest_block_number = snapshot.dag.latest_block_number();
    let earliest_block_number = models::rust::deploy_window::earliest_valid_after(
        latest_block_number,
        snapshot.on_chain_state.shard_conf.deploy_lifespan,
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

    // Changed by DR-134 (DR-66): the entries carry both formats.
    // let mut out: Vec<(Signed<DeployData>, bool)> = Vec::with_capacity(rejected.len());
    let mut out: Vec<(PendingDeployCandidate, bool)> = Vec::with_capacity(rejected.len());

    let fresh = this.deploy_storage.read_all().map_err(|e| {
        CasperError::RuntimeError(format!("Failed to read deploy storage: {:?}", e))
    })?;
    for deploy in fresh {
        if buffered_sigs.contains(&deploy.sig) {
            continue;
        }
        if stored_deploy_is_queued(
            &snapshot,
            earliest_block_number,
            current_time_millis,
            &deploy,
        ) {
            // Changed by DR-134 (DR-66).
            // out.push((deploy, false));
            out.push((PendingDeployCandidate::Legacy(deploy), false));
        }
    }

    // The recovery backlog gets the same test as the fresh pool. A deploy
    // whose window has closed while it sat here can never land, so reporting
    // it as pending is the same wrong answer in the other pool — the buffer
    // is only purged when a proposal runs, so a node that is not proposing
    // would report it indefinitely.
    for deploy in rejected {
        if stored_deploy_is_queued(
            &snapshot,
            earliest_block_number,
            current_time_millis,
            &deploy,
        ) {
            // Changed by DR-134 (DR-66).
            // out.push((deploy, true));
            out.push((PendingDeployCandidate::Legacy(deploy), true));
        }
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; D1-F4):
    // the pending listing reads the offered envelopes of the deploy pool only; the
    // rejected-envelope buffer of the retired offered recovery is not read. It was:
    // git show 14b867d52:casper/src/rust/engine/multi_parent_casper/block_admission.rs | sed -n '450,468p'
    let envelope_limits = models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope;
    let fresh_envelopes = this
        .deploy_storage
        .read_all_envelopes(envelope_limits)
        .map_err(|e| {
            CasperError::RuntimeError(format!("Failed to read deploy storage envelopes: {:?}", e))
        })?;
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; D1-F4):
    // the reservation counts the pool envelopes, and no envelope is skipped for the retired buffer.
    // It was:
    // git show 14b867d52:casper/src/rust/engine/multi_parent_casper/block_admission.rs | sed -n '475,482p'
    out.reserve(fresh_envelopes.len());
    for candidate in fresh_envelopes {
        let PendingDeployCandidate::Envelope(envelope) = candidate else {
            continue;
        };
        if stored_envelope_is_queued(
            &snapshot,
            earliest_block_number,
            current_time_millis,
            &envelope,
        ) {
            out.push((PendingDeployCandidate::Envelope(envelope), false));
        }
    }
    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; D1-F4):
    // the listing of the envelopes of the rejected-envelope buffer, as recovered, which offered
    // recovery wrote. Restore:
    // git show 14b867d52:casper/src/rust/engine/multi_parent_casper/block_admission.rs | sed -n '492,501p'

    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::{deploy_pool_cap, pool_admission, stored_deploy_is_pending_for_snapshot};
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
