// See casper/src/main/scala/coop/rchain/casper/blocks/proposer/Proposer.scala

use std::collections::HashSet;
use std::sync::{Arc, Mutex};

use block_storage::rust::dag::recovery_lines::{ChainEnd, Side};
use block_storage::rust::deploy::key_value_deploy_storage::{
    KeyValueDeployStorage, KeyValueRejectedDeployBuffer,
};
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::rp::rp_conf::RPConf;
use comm::rust::transport::transport_layer::TransportLayer;
use crypto::rust::private_key::PrivateKey;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, RecoveryState};
use models::rust::validator::Validator;
use num_bigint::BigInt;
use num_traits::{Signed, Zero};
use shared::rust::shared::f1r3fly_event::DeployAdmission;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
use tracing;

use super::propose_result::ProposeStatus;
use crate::rust::block_status::{BlockError, InvalidBlock};
use crate::rust::blocks::proposer::block_creator;
use crate::rust::blocks::proposer::propose_result::{
    BlockCreatorResult, CheckProposeConstraintsFailure, CheckProposeConstraintsResult,
    NotReadyReason, ProposeFailure, ProposeResult,
};
use crate::rust::casper::{Casper, CasperSnapshot};
use crate::rust::economics::bucket_view::LeakyBucketDecision;
use crate::rust::engine::multi_parent_casper::created_event;
use crate::rust::errors::CasperError;
use crate::rust::safety::clique_oracle::{ft_decides_exact, FtThreshold};
use crate::rust::signing_record::SigningRecord;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::validator_identity::ValidatorIdentity;
use crate::rust::{
    last_finalized_height_constraint_checker, synchrony_constraint_checker, ValidBlockProcessing,
};

/// The highest height that a finality quorum of the bonded stake, more than
/// `(1 + FTT) / 2`, has each signed at or above, when it is more than
/// `max_parent_depth` above this node's tip. A declared height is recorded
/// before its block is validated, so only a quorum a Byzantine minority cannot
/// reach makes it evidence that the network is there and that a block built
/// from this tip could not be cited from it.
fn behind_network(
    snapshot: &CasperSnapshot,
    signed_heights: &[(Validator, i64)],
    own: &Validator,
) -> Option<NotReadyReason> {
    let max_parent_depth = snapshot.on_chain_state.chain.max_parent_depth;
    let tolerated =
        FtThreshold::from_ppm(snapshot.on_chain_state.chain.fault_tolerance_threshold_ppm);
    let bonds = &snapshot.on_chain_state.bonds_map;
    let total_stake: BigInt = bonds.values().sum();
    let mut signers: Vec<(i64, &BigInt)> = signed_heights
        .iter()
        .filter(|(validator, _)| validator != own)
        .filter_map(|(validator, height)| {
            bonds
                .get(validator)
                .filter(|stake| stake.is_positive())
                .map(|stake| (*height, stake))
        })
        .collect();
    signers.sort_unstable_by(|a, b| b.0.cmp(&a.0));
    let local_tip = snapshot.dag.get_max_height();
    let mut stake = BigInt::zero();
    for (height, weight) in signers {
        stake += weight;
        if ft_decides_exact(
            stake.clone(),
            stake.clone(),
            total_stake.clone(),
            tolerated.num,
            tolerated.den,
            true,
        ) {
            return (height > local_tip + i64::from(max_parent_depth)).then_some(
                NotReadyReason::BehindNetwork {
                    local_tip,
                    network_height: height,
                },
            );
        }
    }
    None
}

pub struct ProposeReturnType {
    pub propose_result: ProposeResult,
    pub propose_result_to_send: ProposerResult,
    pub block_message_opt: Option<BlockMessage>,
}

// Traits for dependency injection and testing
#[allow(async_fn_in_trait)]
pub trait CasperSnapshotProvider {
    async fn get_casper_snapshot(
        &self,
        casper: Arc<dyn Casper + Send + Sync + 'static>,
    ) -> Result<CasperSnapshot, CasperError>;
}

pub trait ActiveValidatorChecker {
    fn check_active_validator(
        &self,
        casper_snapshot: &CasperSnapshot,
        validator_identity: &ValidatorIdentity,
    ) -> Result<CheckProposeConstraintsResult, CasperError>;
}

#[allow(async_fn_in_trait)]
pub trait StakeChecker {
    async fn check_enough_base_stake(
        &self,
        casper_snapshot: &CasperSnapshot,
        ejected: &HashSet<Validator>,
    ) -> Result<CheckProposeConstraintsResult, CasperError>;
}

#[allow(async_fn_in_trait)]
pub trait HeightChecker {
    async fn check_finalized_height(
        &self,
        casper_snapshot: &CasperSnapshot,
    ) -> Result<CheckProposeConstraintsResult, CasperError>;
}

/// What the created block may carry. `RecoveryEmpty` mints a justification
/// with no user deploys — the recovery lane's block when finality is stalled
/// past the height constraint, where a deploy-carrying block would bury its
/// deploys at a never-finalizing height.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeploySelection {
    Standard,
    StandardAllowEmpty,
    RecoveryEmpty,
}

impl DeploySelection {
    pub fn allows_empty(&self) -> bool { !matches!(self, DeploySelection::Standard) }
}

/// Whether a propose request may mint a block without user deploys. Only the
/// heartbeat lane may also mint past the height constraint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EmptyBlocks {
    Forbidden,
    Allowed,
    HeartbeatLane,
}

#[allow(async_fn_in_trait)]
pub trait BlockCreator {
    async fn create_block(
        &mut self,
        casper_snapshot: &CasperSnapshot,
        validator_identity: &ValidatorIdentity,
        dummy_deploy_opt: Option<(PrivateKey, String)>,
        selection: DeploySelection,
        decision: LeakyBucketDecision,
    ) -> Result<BlockCreatorResult, CasperError>;
}

#[allow(async_fn_in_trait)]
pub trait ProposeEffectHandler {
    async fn handle_propose_effect(
        &mut self,
        casper: Arc<dyn Casper + Send + Sync + 'static>,
        block: &BlockMessage,
    ) -> Result<(), CasperError>;

    /// Publish BlockCreated event immediately after block creation (before validation).
    fn publish_block_created(
        &self,
        block: &BlockMessage,
        deploy_admission: Option<DeployAdmission>,
    ) -> Result<(), CasperError>;

    /// Stores a block this key signed where block ingest finds it locally.
    fn keep_own_block(&self, block: &BlockMessage) -> Result<(), CasperError>;

    /// The recovery the last restore of this node started, if any.
    fn recovery_state(&self) -> Result<Option<RecoveryState>, CasperError>;

    /// Ends the pending recovery: this key signed it.
    fn clear_recovery_state(&self) -> Result<(), CasperError>;

    /// Whether `own` can sign its recovery from `casper_snapshot`: a quorum
    /// of the committee of the floor its block would have has committed to it.
    async fn recovery_formable(
        &self,
        casper_snapshot: &CasperSnapshot,
        own: &[u8],
        state: &RecoveryState,
    ) -> Result<bool, CasperError>;
}

pub enum ProposerResult {
    Empty,
    Success(ProposeStatus, BlockMessage),
    Failure(ProposeStatus, i32),
    Started(i32),
}

impl ProposerResult {
    pub fn empty() -> Self { Self::Empty }

    pub fn success(status: ProposeStatus, block: BlockMessage) -> Self {
        Self::Success(status, block)
    }

    pub fn failure(status: ProposeStatus, seq_number: i32) -> Self {
        Self::Failure(status, seq_number)
    }

    pub fn started(seq_number: i32) -> Self { Self::Started(seq_number) }
}

pub struct Proposer<C, A, S, H, BC, E>
where
    C: CasperSnapshotProvider,
    A: ActiveValidatorChecker,
    S: StakeChecker,
    H: HeightChecker,
    BC: BlockCreator,
    E: ProposeEffectHandler,
{
    pub validator: Arc<ValidatorIdentity>,
    pub dummy_deploy_opt: Option<(PrivateKey, String)>,
    pub casper_snapshot_provider: C,
    pub active_validator_checker: A,
    pub stake_checker: S,
    pub height_checker: H,
    pub block_creator: BC,
    pub propose_effect_handler: E,
    /// When true, allows creating blocks with only system deploys (no user deploys).
    /// This is required for heartbeat to create empty blocks for liveness.
    pub allow_empty_blocks: bool,
    pub signing_record: Arc<SigningRecord>,
}

impl<C, A, S, H, BC, E> Proposer<C, A, S, H, BC, E>
where
    C: CasperSnapshotProvider,
    A: ActiveValidatorChecker,
    S: StakeChecker,
    H: HeightChecker,
    BC: BlockCreator,
    E: ProposeEffectHandler,
{
    pub fn new(
        validator: Arc<ValidatorIdentity>,
        dummy_deploy_opt: Option<(PrivateKey, String)>,
        casper_snapshot_provider: C,
        active_validator_checker: A,
        stake_checker: S,
        height_checker: H,
        block_creator: BC,
        propose_effect_handler: E,
        allow_empty_blocks: bool,
        signing_record: Arc<SigningRecord>,
    ) -> Self {
        Self {
            validator,
            dummy_deploy_opt,
            casper_snapshot_provider,
            active_validator_checker,
            stake_checker,
            height_checker,
            block_creator,
            propose_effect_handler,
            allow_empty_blocks,
            signing_record,
        }
    }

    /// Whether the signing record forbids signing from this snapshot. A
    /// sequence number this key signed is never signed again, so the snapshot
    /// must hold the recorded block before the next one is built on it; a
    /// block of this key the record does not hold means another signer.
    async fn signing_record_hold(
        &self,
        casper_snapshot: &CasperSnapshot,
        casper: &Arc<dyn Casper + Send + Sync + 'static>,
    ) -> Result<Option<NotReadyReason>, CasperError> {
        if casper.awaits_start_check(casper_snapshot).await? {
            return Ok(Some(NotReadyReason::HistoryIncomplete));
        }
        let Some(recorded) = self
            .signing_record
            .last_signed_on(&casper_snapshot.chain_id)
        else {
            // A restore dropped this key's blocks above its anchor, and no
            // record says which sequence numbers the key used: only its
            // peers can tell, so it waits until a quorum of them has
            // committed, and then signs its recovery.
            let Some(state) = self.propose_effect_handler.recovery_state()? else {
                crate::rust::recovery::report_progress(None);
                return Ok(None);
            };
            let formable = self
                .propose_effect_handler
                .recovery_formable(casper_snapshot, &self.validator.public_key.bytes, &state)
                .await?;
            return Ok((!formable).then_some(NotReadyReason::Recovering));
        };
        crate::rust::recovery::report_progress(None);
        // The record holds the recovery this node signed; a crash before the
        // recovery was cleared leaves it pending, and it is cleared here.
        if let Some(state) = self.propose_effect_handler.recovery_state()? {
            let signed_it = recorded.body.statements.iter().any(|statement| {
                matches!(
                    statement,
                    models::rust::casper::protocol::casper_message::Statement::Recovery {
                        recovery_id,
                        ..
                    } if *recovery_id == state.recovery_id
                )
            });
            if signed_it {
                tracing::info!(
                    target: crate::rust::recovery::LOG_TARGET,
                    recovery_id = %PrettyPrinter::build_string_bytes(&state.recovery_id),
                    block = %PrettyPrinter::build_string_bytes(&recorded.block_hash),
                    "The signing record holds this validator's recovery; it is no longer pending"
                );
                self.propose_effect_handler.clear_recovery_state()?;
            }
        }
        let own: prost::bytes::Bytes = self.validator.public_key.bytes.clone().into();
        // A block of this key on the line its recovery left behind is its own
        // stale history, not another signer's.
        let foreign_at = |seq_num: i32| -> Result<bool, CasperError> {
            for hash in casper_snapshot.dag.blocks_at(&own, seq_num)? {
                if hash == recorded.block_hash {
                    continue;
                }
                let held = casper_snapshot.dag.lookup_unsafe(&hash)?;
                if casper_snapshot
                    .dag
                    .recovered_side(ChainEnd::arriving(&recorded), ChainEnd::held(&held))?
                    != Some(Side::First)
                {
                    return Ok(true);
                }
            }
            Ok(false)
        };
        // No entry means the view holds no block this key signed.
        let own_latest = casper_snapshot
            .max_seq_nums
            .get(&own)
            .map(|seq| *seq as i64)
            .unwrap_or(0);
        let foreign = || -> Result<bool, CasperError> {
            let foreign_above = match recorded.seq_num.checked_add(1) {
                Some(next) => foreign_at(next)?,
                // No block can carry a sequence number above i32::MAX.
                None => false,
            };
            Ok(own_latest > i64::from(recorded.seq_num)
                || foreign_at(recorded.seq_num)?
                || foreign_above)
        };
        match foreign() {
            Ok(true) => return Ok(Some(NotReadyReason::ForeignSigner)),
            Ok(false) => {}
            // Which line a block of this key stands on shows only below a
            // block this node does not hold; it does not sign until it does.
            Err(CasperError::BlockNotHeld(missing, _)) => {
                tracing::info!(
                    target: "f1r3fly.casper.proposer",
                    "Not proposing: telling this key's lines apart needs {}, which this node does \
                     not hold; asking peers for it.",
                    PrettyPrinter::build_string_bytes(&missing)
                );
                casper.request_block_from_peers(missing).await?;
                return Ok(Some(NotReadyReason::HistoryIncomplete));
            }
            Err(error) => return Err(error),
        }
        // The block creator signs at `own_latest + 1`; passing only when that
        // is exactly the next sequence number keeps the record's own refusal,
        // which comes after deploy selection, unreachable.
        if own_latest < i64::from(recorded.seq_num) {
            tracing::info!(
                target: "f1r3fly.casper.proposer",
                block = %PrettyPrinter::build_string_bytes(&recorded.block_hash),
                recorded_seq = recorded.seq_num,
                own_latest_seq = own_latest,
                "Not proposing: the signing record's block is not this node's latest yet; \
                 bringing it in"
            );
            if !casper_snapshot.dag.contains(&recorded.block_hash)? {
                // A node that lost its DAG holds the recorded block nowhere
                // else; block ingest admits it from the block store.
                self.propose_effect_handler.keep_own_block(&recorded)?;
                casper
                    .request_block_from_peers(recorded.block_hash.clone())
                    .await?;
            }
            return Ok(Some(NotReadyReason::OwnBlockPending));
        }
        Ok(None)
    }

    /// Why this node may not sign from `casper_snapshot`, or `None` when it
    /// may. A snapshot that cannot be built is the remaining reason,
    /// `HistoryIncomplete`, decided where the snapshot is taken.
    async fn readiness(
        &self,
        casper_snapshot: &CasperSnapshot,
        casper: &Arc<dyn Casper + Send + Sync + 'static>,
    ) -> Result<Option<NotReadyReason>, CasperError> {
        if let Some(reason) = self.signing_record_hold(casper_snapshot, casper).await? {
            return Ok(Some(reason));
        }
        Ok(behind_network(
            casper_snapshot,
            &casper.signed_heights(),
            &self.validator.public_key.bytes,
        ))
    }

    // This is the whole logic of propose
    async fn do_propose(
        &mut self,
        casper_snapshot: &mut CasperSnapshot,
        casper: Arc<dyn Casper + Send + Sync + 'static>,
        empty_blocks: EmptyBlocks,
    ) -> Result<(ProposeResult, Option<BlockMessage>), CasperError> {
        // check if node is allowed to propose a block
        let step_start = std::time::Instant::now();
        let constraint_check = self
            .check_propose_constraints(casper_snapshot, &casper)
            .await?;
        let constraints_ms = step_start.elapsed().as_millis();

        // The height constraint must not gate the recovery lane it exists to
        // be rescued by: past the threshold, no proposal can land, so no new
        // justifications, so the clique never re-forms. An empty recovery
        // mint carries the justifications without burying deploys at a
        // never-finalizing height; manual proposals keep the gate.
        let selection = match constraint_check {
            CheckProposeConstraintsResult::Failure(
                CheckProposeConstraintsFailure::TooFarAheadOfLastFinalized,
            ) if empty_blocks == EmptyBlocks::HeartbeatLane => {
                tracing::info!(
                    "Height constraint exceeded with recovery eligible: minting an \
                     empty recovery block instead of failing the recovery lane"
                );
                DeploySelection::RecoveryEmpty
            }
            CheckProposeConstraintsResult::Failure(failure) => {
                return Ok((
                    ProposeResult::failure(ProposeFailure::CheckConstraintsFailure(failure)),
                    None,
                ))
            }
            CheckProposeConstraintsResult::Success if empty_blocks == EmptyBlocks::Forbidden => {
                DeploySelection::Standard
            }
            CheckProposeConstraintsResult::Success => DeploySelection::StandardAllowEmpty,
        };

        if let Err(error) = casper.request_ejections(casper_snapshot).await {
            tracing::warn!(
                target: "f1r3fly.casper.economics",
                %error,
                "ejections not requested this proposal"
            );
        }
        let step_start = std::time::Instant::now();
        let decision = casper
            .bucket_view()
            .decision(prost::bytes::Bytes::copy_from_slice(
                &self.validator.public_key.bytes,
            ));
        let block_result = self
            .block_creator
            .create_block(
                casper_snapshot,
                &self.validator,
                self.dummy_deploy_opt.clone(),
                selection,
                decision,
            )
            .await?;
        let create_ms = step_start.elapsed().as_millis();

        match block_result {
            BlockCreatorResult::NoNewDeploys => {
                record_propose_steps(constraints_ms, create_ms, 0, 0);
                Ok((ProposeResult::failure(ProposeFailure::NoNewDeploys), None))
            }
            BlockCreatorResult::NotReady(reason) => {
                record_propose_steps(constraints_ms, create_ms, 0, 0);
                Ok((
                    ProposeResult::failure(ProposeFailure::CheckConstraintsFailure(
                        CheckProposeConstraintsFailure::NotReady(reason),
                    )),
                    None,
                ))
            }
            BlockCreatorResult::Created(
                block,
                pre_state_hash,
                post_state_hash,
                deploy_admission,
            ) => {
                // Publish BlockCreated event immediately after block is created (before validation)
                self.propose_effect_handler
                    .publish_block_created(&block, deploy_admission)?;

                let step_start = std::time::Instant::now();
                let validation_result = casper
                    .validate_self_created(&block, casper_snapshot, pre_state_hash, post_state_hash)
                    .await?;
                let validate_ms = step_start.elapsed().as_millis();

                match validation_result {
                    ValidBlockProcessing::Right(valid_status) => {
                        let step_start = std::time::Instant::now();
                        self.propose_effect_handler
                            .handle_propose_effect(casper, &block)
                            .await?;
                        let effect_ms = step_start.elapsed().as_millis();
                        record_propose_steps(constraints_ms, create_ms, validate_ms, effect_ms);
                        Ok((ProposeResult::success(valid_status), Some(block)))
                    }
                    ValidBlockProcessing::Left(invalid_reason) => {
                        record_propose_steps(constraints_ms, create_ms, validate_ms, 0);
                        // Some self-validation failures are recoverable races in fast, multi-parent
                        // proposing: parent selection can become stale, and safety checks can reject
                        // the candidate by the time validation runs. ContainsExpiredDeploy is in this
                        // set as a wedge-breaker, not a race: deploy selection excludes block-expired
                        // deploys, but any residual expiry disagreement with validation must cost one
                        // skipped propose rather than the permanent BugError retry loop of issue #197
                        // (the pool is unchanged on this path, so erroring here re-proposes the same
                        // block forever).
                        if matches!(
                            invalid_reason,
                            BlockError::Invalid(InvalidBlock::InvalidParents)
                                | BlockError::Invalid(InvalidBlock::InvalidFollows)
                                | BlockError::Invalid(InvalidBlock::JustificationRegression)
                                | BlockError::Invalid(InvalidBlock::InvalidBondsCache)
                                | BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy)
                                | BlockError::Invalid(InvalidBlock::ContainsExpiredDeploy)
                        ) {
                            let recoverable_reason = match &invalid_reason {
                                BlockError::Invalid(InvalidBlock::InvalidParents) => {
                                    "invalid_parents"
                                }
                                BlockError::Invalid(InvalidBlock::InvalidFollows) => {
                                    "invalid_follows"
                                }
                                BlockError::Invalid(InvalidBlock::InvalidBondsCache) => {
                                    "invalid_bonds_cache"
                                }
                                BlockError::Invalid(InvalidBlock::InvalidRepeatDeploy) => {
                                    "invalid_repeat_deploy"
                                }
                                BlockError::Invalid(InvalidBlock::JustificationRegression) => {
                                    "justification_regression"
                                }
                                BlockError::Invalid(InvalidBlock::ContainsExpiredDeploy) => {
                                    "contains_expired_deploy"
                                }
                                _ => "other",
                            };
                            metrics::counter!(
                                "propose_recoverable_self_validation_failures_total",
                                "source" => "casper_proposer",
                                "reason" => recoverable_reason
                            )
                            .increment(1);
                            tracing::info!(
                                "Block validation failed with {:?} - \
                                         proposal conditions no longer met, skipping propose",
                                invalid_reason
                            );
                            return Ok((
                                ProposeResult::failure(ProposeFailure::InternalDeployError),
                                None,
                            ));
                        }

                        // Other validation failures are unexpected and should error
                        Err(CasperError::RuntimeError(format!(
                                    "Validation of self created block failed with reason: {:?}, cancelling propose.",
                                    invalid_reason
                                )))
                    }
                }
            }
        }
    }

    // Check if proposer can issue a block
    /// Why this node may not propose from `casper_snapshot`: not bonded, the
    /// lasting reason, before any readiness hold, which only says when a
    /// bonded node may sign; then the stake and height constraints.
    pub async fn check_propose_constraints(
        &mut self,
        casper_snapshot: &CasperSnapshot,
        casper: &Arc<dyn Casper + Send + Sync + 'static>,
    ) -> Result<CheckProposeConstraintsResult, CasperError> {
        match self
            .active_validator_checker
            .check_active_validator(casper_snapshot, &self.validator)?
        {
            CheckProposeConstraintsResult::Failure(CheckProposeConstraintsFailure::NotBonded) => {
                Ok(CheckProposeConstraintsResult::not_bonded())
            }
            _ => {
                if let Some(reason) = self.readiness(casper_snapshot, casper).await? {
                    return Ok(CheckProposeConstraintsResult::Failure(
                        CheckProposeConstraintsFailure::NotReady(reason),
                    ));
                }
                let ejected = casper.bucket_view().ejected();
                // Run both async checks in parallel
                let (stake_result, height_result) = tokio::join!(
                    self.stake_checker
                        .check_enough_base_stake(casper_snapshot, &ejected),
                    self.height_checker.check_finalized_height(casper_snapshot)
                );

                // Handle any errors from the async calls
                let stake_check = stake_result?;
                let height_check = height_result?;

                // Pick some result that is not Success, or return Success
                let results = vec![stake_check, height_check];
                for result in results {
                    match result {
                        CheckProposeConstraintsResult::Success => continue,
                        failure => return Ok(failure),
                    }
                }

                Ok(CheckProposeConstraintsResult::success())
            }
        }
    }

    pub async fn propose(
        &mut self,
        casper: Arc<dyn Casper + Send + Sync + 'static>,
        is_async: bool,
    ) -> Result<ProposeReturnType, CasperError> {
        // Using tracing events instead of spans for async context
        // Span[F].traceI("do-propose") equivalent from Scala
        tracing::info!(target: "f1r3fly.casper.proposer", "do-propose-started");
        tracing::debug!(target: "f1r3fly.casper.proposer", "started-do-propose");

        fn get_validator_next_seq_number(
            casper_snapshot: &CasperSnapshot,
            validator_public_key: &[u8],
        ) -> i32 {
            casper_snapshot
                .max_seq_nums
                .get(validator_public_key)
                .map(|seq| *seq + 1)
                .unwrap_or(1) as i32
        }

        let start_time = std::time::Instant::now();

        // get snapshot to serve as a base for propose
        let snapshot_start = std::time::Instant::now();
        let mut casper_snapshot = match self
            .casper_snapshot_provider
            .get_casper_snapshot(casper.clone())
            .await
        {
            Ok(snapshot) => snapshot,
            // Not having the history to build a snapshot is a reason not to
            // propose, not an error to retry. The constraint that would have
            // stopped this node lives inside the snapshot it cannot build, so
            // as an error every attempt re-runs the whole failing walk.
            Err(CasperError::BlockNotHeld(missing, _)) => {
                tracing::info!(
                    target: "f1r3fly.casper.proposer",
                    "Not proposing: snapshot needs {}, which this node does not hold.",
                    PrettyPrinter::build_string_bytes(&missing)
                );
                let result = ProposeResult::failure(ProposeFailure::CheckConstraintsFailure(
                    CheckProposeConstraintsFailure::NotReady(NotReadyReason::HistoryIncomplete),
                ));
                return Ok(ProposeReturnType {
                    propose_result_to_send: ProposerResult::failure(
                        result.propose_status.clone(),
                        0,
                    ),
                    propose_result: result,
                    block_message_opt: None,
                });
            }
            Err(err) => return Err(err),
        };
        let snapshot_ms = snapshot_start.elapsed().as_millis();

        let elapsed = start_time.elapsed();
        tracing::info!("getCasperSnapshot [{}ms]", elapsed.as_millis());

        let self_seq = casper_snapshot
            .max_seq_nums
            .get(&self.validator.public_key.bytes)
            .map(|seq| *seq as i64)
            .unwrap_or(0);
        // C13 / Perf-4: HashMap iteration yields `(&K, &V)` tuples
        // (vs DashMap's `Ref<T>`-wrapped entries); use `.values()`
        // since the key is unused (clippy::iter_kv_map).
        let observed_max_seq = casper_snapshot
            .max_seq_nums
            .values()
            .copied()
            .max()
            .unwrap_or(0) as i64;
        let (block_lag, seq_lag) = match casper_snapshot
            .dag
            .lookup_unsafe(&casper_snapshot.last_finalized_block)
        {
            Ok(lfb_meta) => (
                casper_snapshot
                    .max_block_num
                    .saturating_sub(lfb_meta.block_number),
                observed_max_seq.saturating_sub(lfb_meta.sequence_number as i64),
            ),
            Err(_) => (0, 0),
        };
        let finality_lag = std::cmp::max(block_lag, seq_lag);
        let allow_empty_for_recovery = finality_lag > 20;
        if allow_empty_for_recovery && !is_async {
            tracing::info!(
                "Enabling empty-block propose in sync recovery mode due to finality lag (lag={}, block_lag={}, seq_lag={}, self_seq={}, observed_max_seq={})",
                finality_lag,
                block_lag,
                seq_lag,
                self_seq,
                observed_max_seq
            );
        }

        let empty_blocks = if self.allow_empty_blocks && is_async {
            EmptyBlocks::HeartbeatLane
        } else if allow_empty_for_recovery {
            EmptyBlocks::Allowed
        } else {
            EmptyBlocks::Forbidden
        };

        let (result, propose_core_ms) = if is_async {
            // Empty blocks are reserved for heartbeat/liveness-driven proposes.
            // Synchronous/manual propose calls should fail fast when no new deploys exist.
            // propose
            let propose_start = std::time::Instant::now();
            let (propose_result, block_opt) = self
                .do_propose(&mut casper_snapshot, casper.clone(), empty_blocks)
                .await?;
            let propose_core_ms = propose_start.elapsed().as_millis();

            let propose_result_to_send = match &block_opt {
                Some(block) => {
                    ProposerResult::success(propose_result.propose_status.clone(), block.clone())
                }
                None => {
                    let next_seq = get_validator_next_seq_number(
                        &casper_snapshot,
                        &self.validator.public_key.bytes,
                    );
                    ProposerResult::failure(propose_result.propose_status.clone(), next_seq)
                }
            };

            (
                ProposeReturnType {
                    propose_result,
                    propose_result_to_send,
                    block_message_opt: block_opt,
                },
                propose_core_ms,
            )
        } else {
            // Empty blocks are reserved for heartbeat/liveness-driven proposes.
            // Synchronous/manual propose calls should fail fast when no new deploys exist.
            // propose
            let propose_start = std::time::Instant::now();
            let (propose_result, block_opt) = self
                .do_propose(&mut casper_snapshot, casper, empty_blocks)
                .await?;
            let propose_core_ms = propose_start.elapsed().as_millis();

            let propose_result_to_send = match &block_opt {
                None => {
                    let seq_number = get_validator_next_seq_number(
                        &casper_snapshot,
                        &self.validator.public_key.bytes,
                    );
                    ProposerResult::failure(propose_result.propose_status.clone(), seq_number)
                }
                Some(block) => {
                    ProposerResult::success(propose_result.propose_status.clone(), block.clone())
                }
            };

            (
                ProposeReturnType {
                    propose_result,
                    propose_result_to_send,
                    block_message_opt: block_opt,
                },
                propose_core_ms,
            )
        };

        let total_ms = start_time.elapsed().as_millis();
        tracing::info!(
            target: "f1r3fly.propose.timing",
            "Propose timing: mode={}, snapshot_ms={}, propose_core_ms={}, total_ms={}",
            if is_async { "async" } else { "sync" },
            snapshot_ms,
            propose_core_ms,
            total_ms
        );

        tracing::debug!(target: "f1r3fly.casper.proposer", "finished-do-propose");
        tracing::info!(target: "f1r3fly.casper.proposer", "do-propose-finished");
        Ok(result)
    }
}

const PROPOSE_STALL_WARN_MS: u128 = 5_000;

fn record_propose_steps(constraints_ms: u128, create_ms: u128, validate_ms: u128, effect_ms: u128) {
    use crate::rust::metrics_constants::{
        CASPER_METRICS_SOURCE, PROPOSER_CONSTRAINTS_TIME_METRIC, PROPOSER_CREATE_TIME_METRIC,
        PROPOSER_EFFECT_TIME_METRIC, PROPOSER_VALIDATE_TIME_METRIC,
    };
    for (name, ms) in [
        (PROPOSER_CONSTRAINTS_TIME_METRIC, constraints_ms),
        (PROPOSER_CREATE_TIME_METRIC, create_ms),
        (PROPOSER_VALIDATE_TIME_METRIC, validate_ms),
        (PROPOSER_EFFECT_TIME_METRIC, effect_ms),
    ] {
        metrics::histogram!(name, "source" => CASPER_METRICS_SOURCE).record(ms as f64 / 1000.0);
    }
    tracing::info!(
        target: "f1r3fly.propose.timing",
        "Propose step timing: constraints_ms={}, create_ms={}, validate_ms={}, effect_ms={}",
        constraints_ms,
        create_ms,
        validate_ms,
        effect_ms
    );
    let total_ms = constraints_ms + create_ms + validate_ms + effect_ms;
    if total_ms >= PROPOSE_STALL_WARN_MS {
        let (slowest, slowest_ms) = [
            ("constraints", constraints_ms),
            ("create", create_ms),
            ("validate", validate_ms),
            ("effect", effect_ms),
        ]
        .into_iter()
        .max_by_key(|(_, ms)| *ms)
        .unwrap_or(("none", 0));
        tracing::warn!(
            target: "f1r3fly.propose.timing",
            "Propose stall: total_ms={}, slowest_step={}, slowest_ms={}",
            total_ms,
            slowest,
            slowest_ms
        );
    }
}

pub type ProductionProposer<T> = Proposer<
    ProductionCasperSnapshotProvider,
    ProductionActiveValidatorChecker,
    ProductionStakeChecker,
    ProductionHeightChecker,
    ProductionBlockCreator,
    ProductionProposeEffectHandler<T>,
>;

pub fn new_proposer<T: TransportLayer + Send + Sync + 'static>(
    validator: ValidatorIdentity,
    dummy_deploy_opt: Option<(PrivateKey, String)>,
    runtime_manager: RuntimeManager,
    block_store: KeyValueBlockStore,
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    transport: Arc<T>,
    connections_cell: ConnectionsCell,
    conf: RPConf,
    event_publisher: F1r3flyEvents,
    allow_empty_blocks: bool,
    signing_record: Arc<SigningRecord>,
) -> ProductionProposer<T> {
    let validator_arc = Arc::new(validator);

    Proposer::new(
        validator_arc.clone(),
        dummy_deploy_opt,
        ProductionCasperSnapshotProvider,
        ProductionActiveValidatorChecker,
        ProductionStakeChecker::new(validator_arc.clone()),
        ProductionHeightChecker::new(validator_arc),
        ProductionBlockCreator::new(
            deploy_storage,
            rejected_deploy_buffer,
            runtime_manager.clone(),
            block_store.clone(),
        ),
        ProductionProposeEffectHandler::new(
            block_store,
            transport,
            connections_cell,
            conf,
            event_publisher,
            signing_record.clone(),
            runtime_manager,
        ),
        allow_empty_blocks,
        signing_record,
    )
}

pub struct ProductionCasperSnapshotProvider;
impl CasperSnapshotProvider for ProductionCasperSnapshotProvider {
    async fn get_casper_snapshot(
        &self,
        casper: Arc<dyn Casper + Send + Sync + 'static>,
    ) -> Result<CasperSnapshot, CasperError> {
        casper.get_snapshot().await
    }
}

pub struct ProductionActiveValidatorChecker;
impl ActiveValidatorChecker for ProductionActiveValidatorChecker {
    fn check_active_validator(
        &self,
        casper_snapshot: &CasperSnapshot,
        validator_identity: &ValidatorIdentity,
    ) -> Result<CheckProposeConstraintsResult, CasperError> {
        if casper_snapshot.is_validator_bonded(&validator_identity.public_key.bytes)? {
            Ok(CheckProposeConstraintsResult::success())
        } else {
            Ok(CheckProposeConstraintsResult::not_bonded())
        }
    }
}

pub struct ProductionStakeChecker {
    validator: Arc<ValidatorIdentity>,
}

impl ProductionStakeChecker {
    pub fn new(validator: Arc<ValidatorIdentity>) -> Self { Self { validator } }
}

impl StakeChecker for ProductionStakeChecker {
    async fn check_enough_base_stake(
        &self,
        casper_snapshot: &CasperSnapshot,
        ejected: &HashSet<Validator>,
    ) -> Result<CheckProposeConstraintsResult, CasperError> {
        synchrony_constraint_checker::check(casper_snapshot, &self.validator, ejected).await
    }
}

pub struct ProductionHeightChecker {
    validator: Arc<ValidatorIdentity>,
}

impl ProductionHeightChecker {
    pub fn new(validator: Arc<ValidatorIdentity>) -> Self { Self { validator } }
}

impl HeightChecker for ProductionHeightChecker {
    async fn check_finalized_height(
        &self,
        casper_snapshot: &CasperSnapshot,
    ) -> Result<CheckProposeConstraintsResult, CasperError> {
        last_finalized_height_constraint_checker::check(casper_snapshot, &self.validator)
    }
}

pub struct ProductionBlockCreator {
    deploy_storage: Arc<KeyValueDeployStorage>,
    rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
    runtime_manager: RuntimeManager,
    block_store: KeyValueBlockStore,
    finality_progress: block_creator::FinalityProgress,
    handoff_memory: block_creator::HandoffMemory,
}

impl ProductionBlockCreator {
    pub fn new(
        deploy_storage: Arc<KeyValueDeployStorage>,
        rejected_deploy_buffer: Arc<Mutex<KeyValueRejectedDeployBuffer>>,
        runtime_manager: RuntimeManager,
        block_store: KeyValueBlockStore,
    ) -> Self {
        Self {
            deploy_storage,
            rejected_deploy_buffer,
            runtime_manager,
            block_store,
            finality_progress: block_creator::FinalityProgress::default(),
            handoff_memory: block_creator::HandoffMemory::default(),
        }
    }
}

impl BlockCreator for ProductionBlockCreator {
    #[tracing::instrument(
        level = "info",
        skip(self, casper_snapshot, validator_identity, dummy_deploy_opt, decision)
    )]
    async fn create_block(
        &mut self,
        casper_snapshot: &CasperSnapshot,
        validator_identity: &ValidatorIdentity,
        dummy_deploy_opt: Option<(PrivateKey, String)>,
        selection: DeploySelection,
        decision: LeakyBucketDecision,
    ) -> Result<BlockCreatorResult, CasperError> {
        block_creator::create_with_progress(
            casper_snapshot,
            validator_identity,
            dummy_deploy_opt,
            self.deploy_storage.clone(),
            self.rejected_deploy_buffer.clone(),
            &self.runtime_manager,
            &mut self.block_store,
            selection,
            decision,
            &mut self.finality_progress,
            &mut self.handoff_memory,
        )
        .await
    }
}

pub struct ProductionProposeEffectHandler<T: TransportLayer + Send + Sync> {
    block_store: KeyValueBlockStore,
    transport: Arc<T>,
    connections_cell: ConnectionsCell,
    conf: RPConf,
    event_publisher: F1r3flyEvents,
    signing_record: Arc<SigningRecord>,
    runtime_manager: RuntimeManager,
}

impl<T: TransportLayer + Send + Sync> ProductionProposeEffectHandler<T> {
    pub fn new(
        block_store: KeyValueBlockStore,
        transport: Arc<T>,
        connections_cell: ConnectionsCell,
        conf: RPConf,
        event_publisher: F1r3flyEvents,
        signing_record: Arc<SigningRecord>,
        runtime_manager: RuntimeManager,
    ) -> Self {
        Self {
            block_store,
            transport,
            connections_cell,
            conf,
            event_publisher,
            signing_record,
            runtime_manager,
        }
    }
}

impl<T: TransportLayer + Send + Sync + 'static> ProposeEffectHandler
    for ProductionProposeEffectHandler<T>
{
    async fn handle_propose_effect(
        &mut self,
        casper: Arc<dyn Casper + Send + Sync + 'static>,
        block: &BlockMessage,
    ) -> Result<(), CasperError> {
        // Before anything can serve the block: once stored and in the DAG,
        // tip requests and block requests hand it out.
        self.signing_record.record(block)?;
        let recovers = block.body.statements.iter().any(|statement| {
            matches!(
                statement,
                models::rust::casper::protocol::casper_message::Statement::Recovery { .. }
            )
        });
        for statement in &block.body.statements {
            if let models::rust::casper::protocol::casper_message::Statement::Recovery {
                recovery_id,
                recovered_to,
                unheard,
            } = statement
            {
                tracing::info!(
                    target: crate::rust::recovery::LOG_TARGET,
                    block = %PrettyPrinter::build_string_bytes(&block.block_hash),
                    seq = block.seq_num,
                    recovery_id = %PrettyPrinter::build_string_bytes(recovery_id),
                    recovered_to = %if recovered_to.is_empty() {
                        "none".to_string()
                    } else {
                        PrettyPrinter::build_string_bytes(recovered_to)
                    },
                    unheard = unheard.len(),
                    "Signed this validator's recovery; it proposes on its recovered line from here"
                );
            }
        }
        if recovers {
            self.block_store.clear_recovery_state()?;
            metrics::counter!(
                crate::rust::metrics_constants::RECOVERY_COMPLETED_METRIC,
                "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
            )
            .increment(1);
        }
        let previous = block
            .justifications
            .iter()
            .find(|justification| justification.validator == block.sender)
            .map(|justification| {
                self.block_store
                    .get(&justification.latest_block_hash)?
                    .ok_or_else(|| {
                        CasperError::BlockNotHeld(
                            justification.latest_block_hash.clone(),
                            shared::rust::store::key_value_store::MissingBlockContext::new(
                                "the signed block's previous block",
                            ),
                        )
                    })
            })
            .transpose()?;
        metrics::counter!(
            crate::rust::metrics_constants::RECOVERY_COMMITMENTS_MADE_METRIC,
            "source" => crate::rust::metrics_constants::CASPER_METRICS_SOURCE
        )
        .increment(
            crate::rust::recovery::made_commitments(block, previous.as_ref()).count() as u64,
        );

        // store block
        self.block_store.put_block_message(block)?;

        // save changes to Casper (publishes BlockAdded and BlockFinalised events)
        casper.handle_valid_block(block).await?;

        // Broadcast hash to peers on a best-effort basis, but do not let network fan-out tail
        // block local propose completion latency.
        let transport = Arc::clone(&self.transport);
        let connections_cell = self.connections_cell.clone();
        let conf = self.conf.clone();
        let block_hash = block.block_hash.clone();
        let sender = block.sender.clone();
        tokio::spawn(async move {
            if let Err(err) = transport
                .send_block_hash(&connections_cell, &conf, &block_hash, &sender)
                .await
            {
                tracing::warn!(
                    "Failed to broadcast block hash {} to some peers: {}",
                    PrettyPrinter::build_string_bytes(&block_hash),
                    err
                );
            }
        });

        Ok(())
    }

    fn publish_block_created(
        &self,
        block: &BlockMessage,
        deploy_admission: Option<DeployAdmission>,
    ) -> Result<(), CasperError> {
        self.event_publisher
            .publish(created_event(block, deploy_admission))
            .map_err(Into::into)
    }

    fn keep_own_block(&self, block: &BlockMessage) -> Result<(), CasperError> {
        Ok(self.block_store.persist_block(block)?)
    }

    fn recovery_state(&self) -> Result<Option<RecoveryState>, CasperError> {
        Ok(self.block_store.get_recovery_state()?)
    }

    fn clear_recovery_state(&self) -> Result<(), CasperError> {
        Ok(self.block_store.clear_recovery_state()?)
    }

    async fn recovery_formable(
        &self,
        casper_snapshot: &CasperSnapshot,
        own: &[u8],
        state: &RecoveryState,
    ) -> Result<bool, CasperError> {
        let progress = crate::rust::recovery::snapshot_progress(
            casper_snapshot,
            own,
            &state.recovery_id,
            &self.block_store,
            &self.runtime_manager,
        )
        .await?;
        crate::rust::recovery::report_progress(Some(&progress));
        Ok(progress.quorum)
    }
}

#[cfg(test)]
mod stage_metric_tests {
    use metrics_util::debugging::{DebugValue, DebuggingRecorder};

    use super::*;
    use crate::rust::metrics_constants::{
        PROPOSER_CONSTRAINTS_TIME_METRIC, PROPOSER_CREATE_TIME_METRIC, PROPOSER_EFFECT_TIME_METRIC,
        PROPOSER_VALIDATE_TIME_METRIC,
    };

    #[test]
    fn each_propose_step_records_one_sample_in_seconds() {
        let recorder = DebuggingRecorder::new();
        let snapshotter = recorder.snapshotter();
        let _guard = metrics::set_default_local_recorder(&recorder);

        record_propose_steps(5, 1_500, 250, 11_000);

        let mut samples: std::collections::HashMap<String, Vec<f64>> =
            std::collections::HashMap::new();
        for (key, (_, _, value)) in snapshotter.snapshot().into_hashmap() {
            if let DebugValue::Histogram(s) = value {
                samples
                    .entry(key.key().name().to_owned())
                    .or_default()
                    .extend(s.iter().map(|v| v.into_inner()));
            }
        }
        assert_eq!(
            samples.get(PROPOSER_CONSTRAINTS_TIME_METRIC),
            Some(&vec![0.005])
        );
        assert_eq!(samples.get(PROPOSER_CREATE_TIME_METRIC), Some(&vec![1.5]));
        assert_eq!(
            samples.get(PROPOSER_VALIDATE_TIME_METRIC),
            Some(&vec![0.25])
        );
        assert_eq!(samples.get(PROPOSER_EFFECT_TIME_METRIC), Some(&vec![11.0]));
    }
}
