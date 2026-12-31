//! Validation dispatch — `validate`, `validate_self_created`,
//! `handle_invalid_block`.
//!
//! Phase 3 Step 4 — extracted from `engine::multi_parent_casper`. Each
//! function takes the casper instance as a `&MultiParentCasperImpl`
//! reference (rather than `&self`) so the implementation can live in
//! this module while the trait method is a one-line delegate in
//! `traits.rs`.

use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::{
    BlockDagKeyValueStorage, InsertMode, KeyValueDagRepresentation,
};
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, ProcessedSystemDeploy, SystemDeployData,
};
use prost::bytes::Bytes;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;

use super::snapshot::record_dag_cardinality_metrics;
use super::types::MultiParentCasperImpl;
use crate::rust::block_status::{BlockError, InvalidBlock, ValidBlock};
use crate::rust::casper::{BlockValidationContext, CasperShardConf};
use crate::rust::equivocation_detector::EquivocationDetector;
use crate::rust::errors::CasperError;
use crate::rust::metrics_constants::{
    BLOCK_ARRIVAL_DEPTH_METRIC, BLOCK_ARRIVED_UNCITABLE_METRIC,
    BLOCK_VALIDATION_STEP_BLOCK_SUMMARY_TIME_METRIC, BLOCK_VALIDATION_STEP_BONDS_CACHE_TIME_METRIC,
    BLOCK_VALIDATION_STEP_CHECKPOINT_TIME_METRIC,
    BLOCK_VALIDATION_STEP_NEGLECTED_EQUIVOCATION_TIME_METRIC,
    BLOCK_VALIDATION_STEP_PHLO_PRICE_TIME_METRIC,
    BLOCK_VALIDATION_STEP_SIMPLE_EQUIVOCATION_TIME_METRIC, CASPER_METRICS_SOURCE,
};
use crate::rust::util::proto_util;
use crate::rust::util::rholang::interpreter_util::validate_block_checkpoint;
use crate::rust::validate::Validate;

pub(crate) struct IncomingBlockValidationContext<'a> {
    pub(super) dag: KeyValueDagRepresentation,
    chain_id: BlockHash,
    last_finalized_block: BlockHash,
    shard_conf: &'a CasperShardConf,
    chain: &'a crate::rust::chain_parameters::ChainParameters,
}

impl BlockValidationContext for IncomingBlockValidationContext<'_> {
    fn dag(&self) -> &KeyValueDagRepresentation { &self.dag }

    fn chain_id(&self) -> &BlockHash { &self.chain_id }

    fn last_finalized_block(&self) -> &BlockHash { &self.last_finalized_block }

    fn shard_conf(&self) -> &CasperShardConf { self.shard_conf }

    fn chain(&self) -> &crate::rust::chain_parameters::ChainParameters { self.chain }
}

pub(crate) fn incoming_context(
    this: &MultiParentCasperImpl,
) -> Result<IncomingBlockValidationContext<'_>, CasperError> {
    let dag = this.block_dag_storage.get_representation()?;
    let last_finalized_block = dag.last_finalized_block();
    record_dag_cardinality_metrics(&dag);
    Ok(IncomingBlockValidationContext {
        dag,
        chain_id: super::snapshot::chain_id(this)?,
        last_finalized_block,
        shard_conf: &this.casper_shard_conf,
        chain: &this.chain_parameters,
    })
}

async fn timed_step<A, Fut>(
    step_name: &'static str,
    metric_name: &'static str,
    future: Fut,
) -> Result<(Either<BlockError, A>, String), CasperError>
where
    Fut: std::future::Future<Output = Result<Either<BlockError, A>, CasperError>>,
{
    tracing::debug!(target: "f1r3fly.casper", "before-{}", step_name);
    let start = std::time::Instant::now();
    let result = future.await?;
    let elapsed = start.elapsed();
    let elapsed_str = format!("{:?}", elapsed);
    let step_time_seconds = elapsed.as_secs_f64();
    metrics::histogram!(metric_name, "source" => CASPER_METRICS_SOURCE).record(step_time_seconds);
    tracing::debug!(target: "f1r3fly.casper", "after-{}", step_name);
    Ok((result, elapsed_str))
}

/// The finalized floor of `block`'s parents, judged from its own
/// justifications.
async fn derive_floor_context(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &dyn BlockValidationContext,
) -> Result<crate::rust::finality::floor_context::FloorContext, CasperError> {
    let latest_messages: std::collections::BTreeMap<
        models::rust::validator::Validator,
        models::rust::block_hash::BlockHash,
    > = block
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    crate::rust::finality::floor_context::FloorContext::derive(
        snapshot.dag(),
        &this.block_store,
        &block.header.parents_hash_list,
        &latest_messages,
        crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
            this.chain_parameters.fault_tolerance_threshold_ppm,
        ),
    )
    .await
}

/// The judgement of a twin's contents.
enum TwinJudgement {
    Valid,
    Invalid(InvalidBlock),
    /// The contents cannot be judged yet, for this reason.
    Deferred(BlockError),
}

/// Judges the contents of `twin_hash`, a block stored as an equivocation
/// without its contents judged. A valid twin's judgement replays it, so its
/// post-state is held for the replay of a block built on it, and records its
/// deploys in the deploy history. A final verdict is remembered, so a twin is
/// judged once however many blocks depend on it.
async fn judge_twin(
    this: &MultiParentCasperImpl,
    twin_hash: &BlockHash,
    snapshot: &mut dyn BlockValidationContext,
    local_validator: Option<&models::rust::validator::Validator>,
) -> Result<TwinJudgement, CasperError> {
    let verdict = match this.judged_twins.get(twin_hash) {
        Some(verdict) => verdict.as_ref().clone(),
        None => {
            let twin = this.block_store.get(twin_hash)?.ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "equivocation {} is held without its body",
                    PrettyPrinter::build_string_bytes(twin_hash)
                ))
            })?;
            let verdict = match Box::pin(validate_contents(
                this,
                &twin,
                snapshot,
                false,
                local_validator,
                "stored equivocation",
            ))
            .await?
            {
                Either::Right(_) => {
                    this.block_dag_storage.record_deploy_events(&twin)?;
                    update_mergeable_cache_after_validation(this, &twin, "stored equivocation")
                        .await;
                    Ok(())
                }
                Either::Left(BlockError::Invalid(reason)) => Err(reason),
                Either::Left(deferred) => return Ok(TwinJudgement::Deferred(deferred)),
            };
            this.judged_twins
                .insert(twin_hash.clone(), Arc::new(verdict.clone()));
            verdict
        }
    };
    Ok(match verdict {
        Ok(()) => TwinJudgement::Valid,
        Err(reason) => TwinJudgement::Invalid(reason),
    })
}

/// What the equivocations `block` builds on or cites say about `block`. A
/// node that received an invalid twin first refused it and can never hold it,
/// so a block that depends on one is invalid wherever the twin is held, and a
/// twin that cannot be judged yet defers the block.
async fn equivocating_dependencies_verdict(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &mut dyn BlockValidationContext,
    local_validator: Option<&models::rust::validator::Validator>,
) -> Result<Option<BlockError>, CasperError> {
    let parents = block
        .header
        .parents_hash_list
        .iter()
        .map(|hash| (hash, InvalidBlock::InvalidParents));
    let justifications = block.justifications.iter().map(|justification| {
        (
            &justification.latest_block_hash,
            InvalidBlock::InvalidJustifications,
        )
    });
    for (dependency, invalid_as) in parents.chain(justifications) {
        let held_as_equivocation = snapshot
            .dag()
            .lookup(dependency)?
            .is_some_and(|metadata| metadata.is_invalid());
        if !held_as_equivocation {
            continue;
        }
        match judge_twin(this, dependency, snapshot, local_validator).await? {
            TwinJudgement::Valid => {}
            TwinJudgement::Invalid(reason) => {
                tracing::warn!(
                    block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                    equivocation = %PrettyPrinter::build_string_bytes(dependency),
                    ?reason,
                    ?invalid_as,
                    "block depends on an equivocation whose contents are invalid"
                );
                return Ok(Some(BlockError::Invalid(invalid_as)));
            }
            TwinJudgement::Deferred(deferred) => return Ok(Some(deferred)),
        }
    }
    Ok(None)
}

/// Runs the validator chain that's shared between `dispatch_validate` and
/// `dispatch_validate_self_created`. The two callers differ only in
/// whether they run `validate_block_checkpoint` + `bonds_cache` (the
/// proposer just computed these for self-created blocks; re-running on
/// the same snapshot is a deterministic NOOP and would only be needed
/// if we suspected the proposer of being Byzantine against itself —
/// which is precluded by the validator-identity check upstream).
///
/// A `Left` from any validator short-circuits and is returned directly.
async fn run_validation_steps(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &mut dyn BlockValidationContext,
    skip_checkpoint_and_bonds: bool,
) -> Result<Either<BlockError, ValidBlock>, CasperError> {
    // A block of another shard or chain is foreign: nothing else is judged of
    // it, so it is never taken for an equivocation of a key it shares.
    for verdict in [
        Validate::shard_identifier(block, &this.casper_shard_conf.shard_name),
        Validate::chain_identifier(block, snapshot.chain_id()),
    ] {
        if let Either::Left(error) = verdict {
            return Ok(Either::Left(error));
        }
    }

    // Judged from DAG metadata before anything reads the main parent's body: a
    // node that pruned an uncited one must refuse it exactly as one that kept it.
    if let Either::Left(error) = Validate::main_parent_cited_by_justifications(
        block,
        &this.approved_block.block_hash,
        snapshot.chain_id(),
        snapshot.dag(),
        snapshot.chain().max_parent_depth,
    ) {
        return Ok(Either::Left(error));
    }

    // Authorization comes before every check that reads a block body: a sender
    // without stake in the block's main parent is rejected before the summary
    // walk and replay.
    match Validate::block_sender_has_weight(block, &this.approved_block, &this.block_store) {
        Ok(true) => {}
        Ok(false) => {
            return Ok(Either::Left(BlockError::Invalid(
                InvalidBlock::InvalidSender,
            )))
        }
        Err(err) => {
            return Ok(Either::Left(BlockError::from_validation_error(
                CasperError::from(err),
            )));
        }
    }

    // This node's identity for the owner-scoped buffer populate inside the
    // checkpoint recompute; observers pass None and buffer nothing.
    let local_validator: Option<models::rust::validator::Validator> = this
        .validator_id
        .as_ref()
        .map(|id| prost::bytes::Bytes::copy_from_slice(&id.public_key.bytes));

    // A second signed block at a held sequence number is an equivocation
    // whatever else is wrong with it, so it is judged before every check
    // that could discard it.
    let requested_as_dependency = this.ingest.view().is_cited(&block.block_hash);
    let (equivocation_result, t0) = timed_step(
        "equivocation",
        BLOCK_VALIDATION_STEP_SIMPLE_EQUIVOCATION_TIME_METRIC,
        async {
            EquivocationDetector::equivocation_verdict(
                snapshot.dag(),
                block,
                requested_as_dependency,
            )
            .map_err(CasperError::from)
        },
    )
    .await?;
    if let Either::Left(block_error) = equivocation_result {
        return Ok(Either::Left(block_error));
    }
    // Inserting the block decides whether it takes its sender's latest
    // message, which walks the sender's chains down to where they meet.
    if let Err(error) = snapshot.dag().takes_latest_slot(block) {
        return Ok(Either::Left(BlockError::from_validation_error(
            CasperError::from(error),
        )));
    }

    validate_contents(
        this,
        block,
        snapshot,
        skip_checkpoint_and_bonds,
        local_validator.as_ref(),
        &t0,
    )
    .await
}

/// Why `block`'s statements or handoff record are invalid, if they are: a
/// block carrying either needs a finalized floor; a handoff or record must be
/// one that floor calls for; every block keeps its sender's live recovery
/// commitments and makes only true ones; every block with a floor casts
/// exactly the votes it owes there and records exactly the votes it casts; a
/// recovery must hold.
async fn statement_fault(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &dyn BlockValidationContext,
    floor: Option<&crate::rust::finality::floor_context::FloorContext>,
) -> Result<Option<String>, CasperError> {
    use models::rust::casper::protocol::casper_message::Statement;

    use crate::rust::{committee_handoff, recovery};

    let chain = snapshot.chain();
    let record = proto_util::handoff_record(block);
    if !block.body.statements.is_empty() || record.is_some() {
        let Some(floor) = floor else {
            return Ok(Some(
                "it carries statements without a finalized floor".to_string(),
            ));
        };
        let hands_off = record.is_some()
            || block
                .body
                .statements
                .iter()
                .any(|statement| matches!(statement, Statement::CommitteeHandoff { .. }));
        if hands_off {
            if let Some(fault) = committee_handoff::handoff_fault(
                block,
                record,
                floor,
                snapshot.chain_id(),
                &this.block_store,
                chain,
                &this.runtime_manager,
            )
            .await?
            {
                return Ok(Some(fault.to_string()));
            }
        }
    }
    if let Some(fault) = recovery::commitments_fault(
        block,
        snapshot.chain_id(),
        snapshot.dag(),
        chain.epoch_length,
    )? {
        return Ok(Some(fault.to_string()));
    }
    if let Some(floor) = floor {
        let state = this.runtime_manager.floor_state(&floor.floor_state).await?;
        let recorded = this
            .runtime_manager
            .recorded_at(
                &floor.floor.hash,
                floor.floor.block_number,
                &floor.floor_state,
                &state.claims,
            )
            .await?;
        if let Some(fault) = crate::rust::economics::claims::vote_fault(
            block,
            &state,
            floor.floor.block_number,
            &recorded,
            &chain.leaky_bucket,
        ) {
            return Ok(Some(fault.to_string()));
        }
    }
    let votes = crate::rust::economics::claims::recorded_votes(&block.body.statements);
    let records: Vec<&Vec<_>> = block
        .body
        .system_deploys
        .iter()
        .filter_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: SystemDeployData::RecordVotes { votes },
                ..
            } => Some(votes),
            _ => None,
        })
        .collect();
    let records_its_votes = match records.as_slice() {
        [] => votes.is_empty(),
        [recorded] => !votes.is_empty() && **recorded == votes,
        _ => false,
    };
    if !records_its_votes {
        return Ok(Some(
            "it does not record exactly the votes it carries".to_string(),
        ));
    }
    if !block
        .body
        .statements
        .iter()
        .any(|statement| matches!(statement, Statement::Recovery { .. }))
    {
        return Ok(None);
    }
    let genesis = committee_handoff::Genesis::of(&committee_handoff::held_genesis(
        &this.block_store,
        snapshot.chain_id(),
    )?);
    Ok(recovery::recovery_fault(
        block,
        snapshot.dag(),
        &this.block_store,
        &genesis,
        crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
            chain.fault_tolerance_threshold_ppm,
        ),
        chain.epoch_length,
    )?
    .map(|fault| fault.to_string()))
}

/// Why `block`'s claim resolution is wrong, if it is: it must resolve exactly
/// what its floor decides of the claims its own pre-state still holds open,
/// in one deploy that succeeded, or resolve nothing. Judged once replay has
/// shown the pre-state the block names is its parents' merge.
async fn resolution_fault(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &dyn BlockValidationContext,
    floor: Option<&crate::rust::finality::floor_context::FloorContext>,
) -> Result<Option<&'static str>, CasperError> {
    let chain = snapshot.chain();
    let required = match floor {
        Some(floor) => {
            let state = this.runtime_manager.floor_state(&floor.floor_state).await?;
            let recorded = this
                .runtime_manager
                .recorded_at(
                    &floor.floor.hash,
                    floor.floor.block_number,
                    &floor.floor_state,
                    &state.claims,
                )
                .await?;
            let pre_state = this
                .runtime_manager
                .floor_state(&block.body.state.pre_state_hash)
                .await?;
            crate::rust::economics::claims::required_resolution(
                snapshot.dag(),
                &crate::rust::economics::claims::FloorView::new(
                    &snapshot.dag().lookup_unsafe(&floor.floor.hash)?,
                    &state,
                ),
                &state,
                &recorded,
                &pre_state,
                &proto_util::slash_evidence_senders(proto_util::slash_evidence(block))
                    .into_values()
                    .collect(),
                chain.leaky_bucket.claim_deadline_blocks,
                crate::rust::safety::clique_oracle::FtThreshold::from_ppm(
                    chain.fault_tolerance_threshold_ppm,
                ),
            )?
        }
        None => None,
    };
    let carried: Vec<&SystemDeployData> = block
        .body
        .system_deploys
        .iter()
        .filter_map(|deploy| match deploy {
            ProcessedSystemDeploy::Succeeded {
                system_deploy: data @ SystemDeployData::ResolveClaims { .. },
                ..
            } => Some(data),
            _ => None,
        })
        .collect();
    let resolves_as_required = match (&required, carried.as_slice()) {
        (None, []) => true,
        (Some(required), [carried]) => required == *carried,
        _ => false,
    };
    Ok((!resolves_as_required)
        .then_some("its claim resolutions are not those its floor calls for of its open claims"))
}

/// Judges everything about `block` but whether it equivocates: its deploys'
/// phlo limits, the equivocations it builds on or cites, its summary, its
/// statements, its bonds, its replay, the equivocations it neglects and its
/// phlo price. `equivocation_time` is the timing of the equivocation step, for
/// the breakdown log.
async fn validate_contents(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &mut dyn BlockValidationContext,
    skip_checkpoint_and_bonds: bool,
    local_validator: Option<&models::rust::validator::Validator>,
    equivocation_time: &str,
) -> Result<Either<BlockError, ValidBlock>, CasperError> {
    // The cap bounds how long replay can run, so it is judged before every
    // step that replays this block or a twin it depends on.
    if let Either::Left(block_error) =
        Validate::phlo_limit(block, this.chain_parameters.max_phlo_limit)
    {
        tracing::warn!(
            "Block {} carries a deploy with a phlo limit above {}",
            PrettyPrinter::build_string_bytes(&block.block_hash),
            this.chain_parameters.max_phlo_limit
        );
        return Ok(Either::Left(block_error));
    }

    if let Some(block_error) =
        equivocating_dependencies_verdict(this, block, snapshot, local_validator).await?
    {
        return Ok(Either::Left(block_error));
    }

    // The per-validate derivation slot: block_summary fills it at the first
    // floor-consuming step; the checkpoint and bonds steps below reuse it.
    let mut floor_ctx: Option<crate::rust::finality::floor_context::FloorContext> = None;
    let (block_summary_result, t1) = timed_step(
        "block-summary",
        BLOCK_VALIDATION_STEP_BLOCK_SUMMARY_TIME_METRIC,
        async {
            Ok(Validate::block_summary(
                block,
                &this.approved_block,
                snapshot,
                &this.casper_shard_conf.shard_name,
                this.chain_parameters.deploy_lifespan as i32,
                this.casper_shard_conf.max_number_of_parents,
                this.chain_parameters.max_parent_depth,
                &this.block_store,
                &this.runtime_manager,
                this.casper_shard_conf.disable_validator_progress_check,
                &mut floor_ctx,
            )
            .await)
        },
    )
    .await?;
    tracing::debug!(target: "f1r3fly.casper", "post-validation-block-summary");
    if let Either::Left(block_error) = block_summary_result {
        return Ok(Either::Left(block_error));
    }

    // Reuse the floor derived by block_summary's fill; a deploy-less block
    // never filled it, so derive here — same frozen inputs, same result, same
    // BlockException class on failure.
    if floor_ctx.is_none() && !block.header.parents_hash_list.is_empty() {
        match derive_floor_context(this, block, snapshot).await {
            Ok(ctx) => floor_ctx = Some(ctx),
            Err(ex) => return Ok(Either::Left(BlockError::from_validation_error(ex))),
        }
    }
    // Judged from the floor alone, so before the replay: a forged handoff
    // record would otherwise surface as a post-state mismatch. A self-created
    // block is judged too: its creator decides its statements apart from
    // these rules, and its peers apply them.
    match statement_fault(this, block, &*snapshot, floor_ctx.as_ref()).await {
        Ok(None) => {}
        Ok(Some(fault)) => {
            tracing::warn!(
                "Block {} is invalid: {fault}.",
                PrettyPrinter::build_string_bytes(&block.block_hash)
            );
            return Ok(Either::Left(BlockError::Invalid(
                InvalidBlock::InvalidStatement,
            )));
        }
        Err(ex) => return Ok(Either::Left(BlockError::from_validation_error(ex))),
    }

    let (t2_opt, t3_opt) = if !skip_checkpoint_and_bonds {
        // The block's bonds are the committee its deploys read, so they are
        // judged from the floor before the replay that reads them.
        let (bonds_cache_result, t3) = timed_step(
            "bonds-cache",
            BLOCK_VALIDATION_STEP_BONDS_CACHE_TIME_METRIC,
            async {
                Ok(
                    Validate::floor_packaging(block, &this.runtime_manager, floor_ctx.as_ref())
                        .await,
                )
            },
        )
        .await?;
        tracing::debug!(target: "f1r3fly.casper", "bonds-cache-validated");
        if let Either::Left(block_error) = bonds_cache_result {
            return Ok(Either::Left(block_error));
        }
        let (validate_block_checkpoint_result, t2) = timed_step(
            "checkpoint",
            BLOCK_VALIDATION_STEP_CHECKPOINT_TIME_METRIC,
            validate_block_checkpoint(
                block,
                &this.block_store,
                snapshot,
                &this.runtime_manager,
                Some(&this.rejected_deploy_buffer),
                floor_ctx.as_ref(),
                local_validator,
            ),
        )
        .await?;
        tracing::debug!(target: "f1r3fly.casper", "transactions-validated");
        if let Either::Left(block_error) = validate_block_checkpoint_result {
            return Ok(Either::Left(block_error));
        }
        if let Either::Right(None) = validate_block_checkpoint_result {
            return Ok(Either::Left(BlockError::Invalid(
                InvalidBlock::InvalidTransaction,
            )));
        }
        match resolution_fault(this, block, &*snapshot, floor_ctx.as_ref()).await {
            Ok(None) => {}
            Ok(Some(fault)) => {
                tracing::warn!(
                    "Block {} is invalid: {fault}.",
                    PrettyPrinter::build_string_bytes(&block.block_hash)
                );
                return Ok(Either::Left(BlockError::Invalid(
                    InvalidBlock::InvalidStatement,
                )));
            }
            Err(ex) => return Ok(Either::Left(BlockError::from_validation_error(ex))),
        }
        (Some(t2), Some(t3))
    } else {
        (None, None)
    };

    let post_state_bonds = this
        .runtime_manager
        .compute_bonds(&block.body.state.post_state_hash)
        .await?;

    let (equivocation_detector_result, t5) = timed_step(
        "neglected-equivocation",
        BLOCK_VALIDATION_STEP_NEGLECTED_EQUIVOCATION_TIME_METRIC,
        async {
            EquivocationDetector::check_neglected_equivocations(
                block,
                snapshot.dag(),
                &this.block_store,
                &this.approved_block,
                &post_state_bonds,
            )
            .map_err(CasperError::from)
        },
    )
    .await?;
    tracing::debug!(target: "f1r3fly.casper", "neglected-equivocation-validated");
    if let Either::Left(block_error) = equivocation_detector_result {
        return Ok(Either::Left(block_error));
    }

    let (phlo_price_result, t6) = timed_step(
        "phlo-price",
        BLOCK_VALIDATION_STEP_PHLO_PRICE_TIME_METRIC,
        async {
            Ok(Validate::phlo_price(
                block,
                &this.chain_parameters.min_phlo_price,
            ))
        },
    )
    .await?;
    tracing::debug!(target: "f1r3fly.casper", "phlogiston-price-validated");
    // Enforced, not warned: the floor is a chain-adopted consensus value, so
    // every validator reaches this verdict identically (LowDeployCost is
    // deliberately non-slashable — admission-only).
    if let Either::Left(block_error) = phlo_price_result {
        tracing::warn!(
            "One or more deploys has phloPrice lower than {}",
            this.chain_parameters.min_phlo_price
        );
        return Ok(Either::Left(block_error));
    }

    let timing_breakdown = match (t2_opt, t3_opt) {
        (Some(t2), Some(t3)) => format!(
            "equiv={}, summary={}, bonds={}, checkpoint={}, neglected-equiv={}, phlo={}",
            equivocation_time, t1, t3, t2, t5, t6
        ),
        _ => format!(
            "equiv={}, summary={}, neglected-equiv={}, phlo={} \
             (checkpoint and bonds-cache skipped — self-created)",
            equivocation_time, t1, t5, t6
        ),
    };
    tracing::debug!(target: "f1r3fly.casper", "Validation timing breakdown: {}", timing_breakdown);

    if let Some(ctx) = &floor_ctx {
        if let Err(error) = ctx.cache_for_block(snapshot.dag(), &block.block_hash) {
            tracing::warn!(
                target: "f1r3fly.casper",
                block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                %error,
                "validated floor not cached; floor_of_block derives it on demand"
            );
        }
    }

    Ok(Either::Right(ValidBlock::Valid))
}

/// Post-validation mergeable-channel-cache update. Shared between
/// `dispatch_validate` and `dispatch_validate_self_created`. The
/// `log_label` distinguishes "block" vs "self-created block" in the
/// warn-on-error messages for operator clarity.
async fn update_mergeable_cache_after_validation(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    log_label: &str,
) {
    if this.casper_shard_conf.max_number_of_parents <= 1 {
        return;
    }

    let maybe_mergeable = this.runtime_manager.load_mergeable_channels(
        &block.body.state.post_state_hash,
        block.sender.clone(),
        block.seq_num,
    );

    match maybe_mergeable {
        Ok(mergeable_chs) => {
            if let Err(err) = this.runtime_manager.get_or_compute_block_index(
                &block.block_hash,
                proto_util::block_number(block),
                &block.body.deploys,
                &block.body.system_deploys,
                &Blake2b256Hash::from_bytes_prost(&block.body.state.pre_state_hash),
                &Blake2b256Hash::from_bytes_prost(&block.body.state.post_state_hash),
                &mergeable_chs,
            ) {
                tracing::warn!(
                    "Skipping block index cache update for {} {}: {}",
                    log_label,
                    PrettyPrinter::build_string_bytes(&block.block_hash),
                    err
                );
            }
        }
        Err(err) => {
            tracing::warn!(
                "Skipping mergeable/index cache update for {} {}: {}",
                log_label,
                PrettyPrinter::build_string_bytes(&block.block_hash),
                err
            );
        }
    }
}

pub(crate) async fn dispatch_validate(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &mut dyn BlockValidationContext,
) -> Result<Either<BlockError, ValidBlock>, CasperError> {
    tracing::info!(
        "Validating block {}",
        PrettyPrinter::build_string_block_message(block, true)
    );

    let start = std::time::Instant::now();
    let val_result = run_validation_steps(
        this, block, snapshot, /* skip_checkpoint_and_bonds */ false,
    )
    .await?;
    let elapsed = start.elapsed();

    if let Either::Right(ref status) = val_result {
        let block_info = PrettyPrinter::build_string_block_message(block, true);
        let deploy_count = block.body.deploys.len();
        tracing::info!(
            "Block replayed: {} ({}d) ({:?}) [{:?}]",
            block_info,
            deploy_count,
            status,
            elapsed
        );
        record_arrival_depth(this, block);
        update_mergeable_cache_after_validation(this, block, "block").await;
    }

    Ok(val_result)
}

/// Measured against the live frontier after replay, not the pre-replay
/// snapshot: a slow replay is what carries a block past the parent-depth limit.
fn record_arrival_depth(this: &MultiParentCasperImpl, block: &BlockMessage) {
    let frontier = match this.block_dag_storage.get_representation() {
        Ok(dag) => dag.latest_block_number(),
        Err(error) => {
            tracing::warn!(
                target: "f1r3fly.casper.recovery",
                %error,
                "arrival depth not recorded: DAG representation unavailable"
            );
            return;
        }
    };
    let depth = frontier - block.body.state.block_number;
    metrics::histogram!(BLOCK_ARRIVAL_DEPTH_METRIC, "source" => CASPER_METRICS_SOURCE)
        .record(depth as f64);
    let max_parent_depth = this.chain_parameters.max_parent_depth;
    if depth > i64::from(max_parent_depth) {
        metrics::counter!(BLOCK_ARRIVED_UNCITABLE_METRIC, "source" => CASPER_METRICS_SOURCE)
            .increment(1);
        tracing::warn!(
            target: "f1r3fly.casper.recovery",
            block = %PrettyPrinter::build_string_bytes(&block.block_hash),
            block_number = block.body.state.block_number,
            depth,
            max_parent_depth,
            "block validated beyond the parent-depth horizon: this node can no longer cite it"
        );
    }
}

pub(crate) async fn dispatch_validate_self_created(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    snapshot: &mut dyn BlockValidationContext,
    pre_state_hash: Bytes,
    post_state_hash: Bytes,
) -> Result<Either<BlockError, ValidBlock>, CasperError> {
    tracing::info!(
        "Validating self-created block {}",
        PrettyPrinter::build_string_block_message(block, true)
    );

    // Safety: verify the block carries the hashes we computed.
    if block.body.state.pre_state_hash != pre_state_hash {
        let msg = format!(
            "Self-created block pre_state_hash mismatch: expected={}, actual={}, block={}",
            PrettyPrinter::build_string_no_limit(&pre_state_hash),
            PrettyPrinter::build_string_no_limit(&block.body.state.pre_state_hash),
            PrettyPrinter::build_string_bytes(&block.block_hash),
        );
        tracing::error!(
            block_hash = %PrettyPrinter::build_string_bytes(&block.block_hash),
            expected = %PrettyPrinter::build_string_no_limit(&pre_state_hash),
            actual = %PrettyPrinter::build_string_no_limit(&block.body.state.pre_state_hash),
            "self-created block pre_state_hash mismatch"
        );
        return Ok(Either::Left(BlockError::from_validation_error(
            CasperError::RuntimeError(msg),
        )));
    }
    if block.body.state.post_state_hash != post_state_hash {
        let msg = format!(
            "Self-created block post_state_hash mismatch: expected={}, actual={}, block={}",
            PrettyPrinter::build_string_no_limit(&post_state_hash),
            PrettyPrinter::build_string_no_limit(&block.body.state.post_state_hash),
            PrettyPrinter::build_string_bytes(&block.block_hash),
        );
        tracing::error!(
            block_hash = %PrettyPrinter::build_string_bytes(&block.block_hash),
            expected = %PrettyPrinter::build_string_no_limit(&post_state_hash),
            actual = %PrettyPrinter::build_string_no_limit(&block.body.state.post_state_hash),
            "self-created block post_state_hash mismatch"
        );
        return Ok(Either::Left(BlockError::from_validation_error(
            CasperError::RuntimeError(msg),
        )));
    }

    // SKIP validate_block_checkpoint and bonds_cache for self-created blocks.
    // Rationale: the proposer's own block_creator just computed both
    // (pre/post state hash and bond set) against the same snapshot we're
    // validating against. Re-running these two validators would be a
    // deterministic NOOP — the proposer cannot disagree with itself on the
    // post-state of its own block. This dispatch is reached only from the
    // local proposer, never from the receiving path, so skipping
    // checkpoint+bonds here closes no security hole. Remaining validators
    // (sender weight, equivocation, block_summary, neglected-equivocation,
    // phlo-price) all run.
    let start = std::time::Instant::now();
    let val_result = run_validation_steps(
        this, block, snapshot, /* skip_checkpoint_and_bonds */ true,
    )
    .await?;
    let elapsed = start.elapsed();

    if let Either::Right(ref status) = val_result {
        let block_info = PrettyPrinter::build_string_block_message(block, true);
        let deploy_count = block.body.deploys.len();
        tracing::info!(
            "Self-created block validated: {} ({}d) ({:?}) [{:?}]",
            block_info,
            deploy_count,
            status,
            elapsed
        );
        update_mergeable_cache_after_validation(this, block, "self-created block").await;
    }

    Ok(val_result)
}

pub(crate) fn dispatch_handle_invalid_block(
    this: &MultiParentCasperImpl,
    block: &BlockMessage,
    status: &InvalidBlock,
    dag: &KeyValueDagRepresentation,
) -> Result<KeyValueDagRepresentation, CasperError> {
    let handle_invalid_block_effect = |block_dag_storage: &BlockDagKeyValueStorage,
                                       status: &InvalidBlock,
                                       block: &BlockMessage,
                                       sibling: BlockHash|
     -> Result<KeyValueDagRepresentation, CasperError> {
        tracing::warn!(
            "Recording invalid block {} for {:?}, equivocating with {}.",
            PrettyPrinter::build_string_bytes(&block.block_hash),
            status,
            PrettyPrinter::build_string_bytes(&sibling)
        );
        this.block_store.persist_block(block)?;
        let updated_dag = block_dag_storage.insert(block, InsertMode::Equivocation { sibling })?;
        record_dag_cardinality_metrics(&updated_dag);
        Ok(updated_dag)
    };

    match status {
        InvalidBlock::AdmissibleEquivocation | InvalidBlock::IgnorableEquivocation => {
            let sibling = dag.twin_of(block)?.ok_or_else(|| {
                CasperError::RuntimeError(format!(
                    "equivocation verdict on {} but no sibling is held in the view it was \
                     judged against",
                    PrettyPrinter::build_string_bytes(&block.block_hash)
                ))
            })?;
            handle_invalid_block_effect(&this.block_dag_storage, status, block, sibling)
        }

        // Not inserted: block ingest drops the block and discards a pending body.
        _ => {
            tracing::warn!(
                "Recording invalid block {} for {:?}.",
                PrettyPrinter::build_string_bytes(&block.block_hash),
                status
            );
            let commits = block.body.statements.iter().any(|statement| {
                matches!(
                    statement,
                    models::rust::casper::protocol::casper_message::Statement::RecoveryCommitment { .. }
                )
            });
            if commits {
                let genesis = super::snapshot::chain_id(this)?;
                // One lie is kept per offender, so evidence no slash accepts,
                // as from a block of another chain, must not replace one.
                let proven = |evidence: &_| {
                    crate::rust::slashing_authorization::liar_proven_by(
                        evidence,
                        &this.casper_shard_conf.shard_name,
                        &genesis,
                    )
                    .is_ok()
                };
                match crate::rust::recovery::lie_evidence(block, &genesis, dag, &this.block_store) {
                    Ok(Some(evidence)) if proven(&evidence) => {
                        tracing::warn!(
                            target: "f1r3fly.slashing",
                            offender = %PrettyPrinter::build_string_bytes(&block.sender),
                            block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                            "Keeping evidence of a false recovery commitment"
                        );
                        dag.recovery_records.put_lie(&block.sender, &evidence)?;
                        metrics::counter!(
                            crate::rust::metrics_constants::RECOVERY_LIES_KEPT_METRIC,
                            "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
                        )
                        .increment(1);
                    }
                    Ok(_) => {}
                    Err(error) => tracing::warn!(
                        block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                        "Could not judge the recovery commitments of a refused block: {error}"
                    ),
                }
            }
            Ok(dag.clone())
        }
    }
}
