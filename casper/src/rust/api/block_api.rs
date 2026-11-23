// See casper/src/main/scala/coop/rchain/casper/api/BlockAPI.scala

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use block_storage::rust::dag::block_dag_key_value_storage::{DeployId, KeyValueDagRepresentation};
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signed::Signed;
use futures::future;
use models::casper::{
    BlockInfo, ContinuationsWithBlockInfo, DataWithBlockInfo, DeployDataProto, LightBlockInfo,
    RejectedDeployInfo, WaitingContinuationInfo,
};
use models::rhoapi::Par;
use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData, Event};
use models::rust::cost_protocol_limits::offered_funded_v6_limits;
use models::rust::deploy_envelope::{DeployEnvelope, DeployEnvelopeFormat, DeployEnvelopeRef};
use models::rust::native_wallet_receipt::{NativeWalletReceiptLimits, NativeWalletReceiptV1};
use models::rust::phlo_intent::{
    PhloConversionCompositionV2, PhloFundingIntentV2Limits, PhloFundingIntentVersioned,
};
use models::rust::phlo_schedule::PhloGenesisPolicy;
use models::rust::phlo_wire::PhloWireLimits;
use models::rust::rholang::sorter::par_sort_matcher::ParSortMatcher;
use models::rust::rholang::sorter::sortable::Sortable;
use prost::bytes::Bytes;
use prost::Message;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::{self, EventCodecEpoch};
use rspace_plus_plus::rspace::history::Either;
use shared::rust::store::key_value_store::KvStoreError;
use shared::rust::ByteString;

use crate::rust::blocks::proposer::propose_result::{
    CheckProposeConstraintsFailure, ProposeFailure, ProposeResult, ProposeStatus,
};
use crate::rust::blocks::proposer::proposer::ProposerResult;
use crate::rust::casper::MultiParentCasper;
use crate::rust::engine::engine_cell::EngineCell;
use crate::rust::errors::CasperError;
use crate::rust::genesis::contracts::standard_deploys;
use crate::rust::reporting_proto_transformer::ReportingProtoTransformer;
use crate::rust::safety_oracle::{CliqueOracleImpl, SafetyOracle, MIN_FAULT_TOLERANCE};
use crate::rust::state::instances::proposer_state::ProposerState;
use crate::rust::util::rholang::costacc::genesis_resource_policy::{
    AdoptedResourcePolicy, OFFERED_PRODUCTION_READY,
};
use crate::rust::util::rholang::runtime_manager::RuntimeManager;
use crate::rust::util::rholang::tools::Tools;
use crate::rust::util::proto_util;
use crate::rust::ProposeFunction;
pub struct BlockAPI;

fn offered_validation_error(message: impl Into<String>) -> eyre::Report {
    eyre::Report::new(DeployValidationError {
        message: message.into(),
    })
}

fn decode_offered_submission(proto: DeployDataProto, shard_id: &str) -> ApiErr<DeployEnvelope> {
    let limits = offered_funded_v6_limits().envelope;
    if proto.encoded_len() > limits.payload.deploy_bytes {
        return Err(offered_validation_error(
            "offered-funded deploy exceeds the fixed v6 syntax limit",
        ));
    }
    if DeployEnvelopeFormat::from_authorization_version(
        proto
            .authorization_v61
            .as_ref()
            .map(|auth| auth.format_version),
    )
    .map_err(offered_validation_error)?
        != DeployEnvelopeFormat::OfferedFunded
    {
        return Err(offered_validation_error(
            "offered-funded submission requires the offered-funded authorization format",
        ));
    }
    let envelope =
        DeployEnvelope::from_proto(proto.clone(), limits).map_err(offered_validation_error)?;
    if envelope.to_proto().map_err(offered_validation_error)? != proto {
        return Err(offered_validation_error(
            "offered-funded submission is not canonical",
        ));
    }
    if envelope.body().shard_id != shard_id {
        return Err(offered_validation_error(format!(
            "Deploy shardId '{}' is not as expected network shard '{}'.",
            envelope.body().shard_id,
            shard_id
        )));
    }
    if envelope.signers().iter().any(|signer| {
        standard_deploys::system_public_keys()
            .iter()
            .any(|key| **key == signer.pk)
    }) {
        return Err(offered_validation_error(
            "Deploy refused because it is signed with a forbidden private key.",
        ));
    }
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as i64)
        .unwrap_or(0);
    if envelope.body().is_expired_at(now) {
        return Err(offered_validation_error(
            "Offered-funded deploy has expired.",
        ));
    }
    Ok(envelope)
}

fn check_offered_submission_policy(
    envelope: &DeployEnvelope,
    policy: &AdoptedResourcePolicy,
) -> ApiErr<()> {
    if !policy.offered_funded_active() {
        return Err(offered_validation_error(
            "offered-funded deploy format is not active under the approved genesis policy",
        ));
    }
    let DeployEnvelopeRef::OfferedFunded(offer) = envelope.view() else {
        return Err(offered_validation_error("expected offered-funded envelope"));
    };
    let syntax = offered_funded_v6_limits().envelope.payload.funding;
    let v2_limits = PhloFundingIntentV2Limits {
        wire: syntax.wire,
        base: syntax,
        grant_uses: syntax.wire.total_bytes / 8,
        grant_id_bytes: syntax.wire.field_bytes,
        quote_evidence_bytes: syntax.wire.field_bytes,
    };
    let intent = PhloFundingIntentVersioned::decode(offer.data.funding_intent(), v2_limits)
        .map_err(|error| offered_validation_error(error.to_string()))?;
    let base = match intent {
        PhloFundingIntentVersioned::V1(_) => {
            return Err(offered_validation_error(
                "production offered funding requires explicit V2 composition terms",
            ));
        }
        PhloFundingIntentVersioned::V2(v2) => {
            if !matches!(v2.conversion, PhloConversionCompositionV2::NoConversion) {
                return Err(offered_validation_error(
                    "offered conversion requires authenticated asset custody and atomic settlement",
                ));
            }
            v2.base
        }
    };
    let limit = u64::try_from(offer.data.phlo_limit())
        .map_err(|_| offered_validation_error("offered phloLimit is negative"))?;
    let price = u64::try_from(offer.data.phlo_price())
        .map_err(|_| offered_validation_error("offered phloPrice is negative"))?;
    if limit > base.controls.limit || price > base.controls.price_ceiling {
        return Err(offered_validation_error(
            "offered phloLimit or phloPrice exceeds signed funding controls",
        ));
    }
    let mut selected = false;
    for schedule in &base.controls.permitted_schedules {
        let encoded = schedule
            .encode(PhloGenesisPolicy::LIMITS)
            .map_err(|error| offered_validation_error(error.to_string()))?;
        if schedule
            .digest(syntax.controls.schedule(syntax.controls.total_classes))
            .map_err(|error| offered_validation_error(error.to_string()))?
            == base.schedule_commitment
        {
            if schedule.actual_price != price {
                return Err(offered_validation_error(
                    "offered phloPrice differs from selected signed schedule",
                ));
            }
            policy
                .check_acquisition_terms(&encoded)
                .map_err(|error| offered_validation_error(error.to_string()))?;
            selected = true;
            break;
        }
    }
    if !selected {
        return Err(offered_validation_error(
            "signed offered price schedule is absent",
        ));
    }
    Ok(())
}

pub type ApiErr<T> = eyre::Result<T>;

#[derive(Debug, thiserror::Error)]
#[error("Couldn't find block containing deploy with id: {deploy_id}")]
pub struct DeployNotFoundError {
    pub deploy_id: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferedPurseSettlement {
    pub address: Vec<u8>,
    pub resource_rev: u128,
    pub fee_rev: u128,
    pub post_balance: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OfferedSettlementReceipt {
    pub deploy_id: Vec<u8>,
    pub block_hash: BlockHash,
    pub phlo_used: u64,
    pub fresh_phlo: u64,
    pub retained_phlo: u64,
    pub phlo_limit: u64,
    pub phlo_price: u64,
    pub fee_rev: u128,
    pub rev_spent: u128,
    pub rev_ceiling: u128,
    pub purses: Vec<OfferedPurseSettlement>,
}

// Look at shared/src/main/scala/coop/rchain/shared/Base16.scala
// Scala Base16.decode pads odd-length hex strings with leading zero
fn pad_hex_string(hash: &str) -> String {
    if hash.len().is_multiple_of(2) {
        hash.to_string()
    } else {
        format!("0{}", hash)
    }
}

// Automatic error conversions for common error types used in this API
// We can only implement From for our own types, so we implement for CasperError -> String
impl From<CasperError> for String {
    fn from(err: CasperError) -> String { err.to_string() }
}

fn recoverable_propose_failure_message(status: &ProposeStatus) -> Option<String> {
    match status {
        ProposeStatus::Failure(ProposeFailure::NoNewDeploys) => {
            Some("No new deploys to propose.".to_string())
        }
        ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
            CheckProposeConstraintsFailure::NotEnoughNewBlocks,
        )) => Some("No new blocks from peers yet; synchronize with network first.".to_string()),
        ProposeStatus::Failure(ProposeFailure::InternalDeployError) => {
            Some("Propose skipped due to transient proposal race.".to_string())
        }
        _ => {
            let normalized = format!("{}", status);
            if normalized.contains("Must wait for more blocks from other validators") {
                Some("No new blocks from peers yet; synchronize with network first.".to_string())
            } else {
                None
            }
        }
    }
}

const DEPLOY_PROPOSE_MAX_ATTEMPTS: u32 = 4;
const DEPLOY_PROPOSE_RETRY_DELAY_MS: u64 = 250;

fn deploy_propose_max_attempts() -> u32 { DEPLOY_PROPOSE_MAX_ATTEMPTS }

fn deploy_propose_retry_delay() -> Duration { Duration::from_millis(DEPLOY_PROPOSE_RETRY_DELAY_MS) }

fn deploy_is_block_expired(
    valid_after_block_number: i64,
    latest_block_number: i64,
    deploy_lifespan: i64,
) -> Result<bool, CasperError> {
    Ok(!crate::rust::util::deploy_window::is_open(
        valid_after_block_number,
        latest_block_number,
        deploy_lifespan,
    )?)
}

fn should_retry_deploy_propose(status: &ProposeStatus) -> bool {
    match status {
        ProposeStatus::Failure(ProposeFailure::InternalDeployError)
        | ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
            CheckProposeConstraintsFailure::NotEnoughNewBlocks,
        ))
        | ProposeStatus::Failure(ProposeFailure::CheckConstraintsFailure(
            CheckProposeConstraintsFailure::TooFarAheadOfLastFinalized,
        )) => true,
        _ => {
            let normalized = format!("{}", status);
            normalized.contains("Must wait for more blocks from other validators")
        }
    }
}

fn clamp_depth(requested_depth: i32, max_depth_limit: i32, operation: &str) -> i32 {
    let normalized_limit = max_depth_limit.max(0);
    let effective_depth = requested_depth.max(0).min(normalized_limit);

    if effective_depth != requested_depth {
        tracing::warn!(
            operation,
            requested_depth,
            max_depth_limit,
            effective_depth,
            "Requested depth is out of bounds; clamping to configured maximum."
        );
    }

    effective_depth
}

fn clamp_end_block_number(
    start_block_number: i64,
    requested_end_block_number: i64,
    max_blocks_limit: i32,
) -> i64 {
    let normalized_limit = i64::from(max_blocks_limit.max(0));
    let max_allowed_end = start_block_number.saturating_add(normalized_limit);
    let effective_end_block_number = requested_end_block_number.min(max_allowed_end);

    if effective_end_block_number != requested_end_block_number {
        tracing::warn!(
            start_block_number,
            requested_end_block_number,
            max_blocks_limit,
            effective_end_block_number,
            "Requested block range exceeds configured maximum; clamping end block."
        );
    }

    effective_end_block_number
}

lazy_static::lazy_static! {
    static ref REPORT_TRANSFORMER: ReportingProtoTransformer = ReportingProtoTransformer::new();
}

// TODO: Scala we should refactor BlockApi with applicative errors for better classification of errors and to overcome nesting when validating data.
#[derive(Debug)]
pub struct BlockNotFoundError {
    pub hash: String,
}

impl std::fmt::Display for BlockNotFoundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Block not found: {}", self.hash)
    }
}

impl std::error::Error for BlockNotFoundError {}

#[derive(Debug)]
pub struct InvalidHashError(pub String);

impl std::fmt::Display for InvalidHashError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.0) }
}

impl std::error::Error for InvalidHashError {}

#[derive(Debug)]
pub struct ExploratoryDeployReadOnlyError;

impl std::fmt::Display for ExploratoryDeployReadOnlyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Exploratory deploy can only be executed on read-only node"
        )
    }
}

impl std::error::Error for ExploratoryDeployReadOnlyError {}

#[derive(Debug, thiserror::Error)]
#[error("Node exploratory query capacity is exhausted; retry in {retry_after_secs} s")]
pub struct ExploratoryDeployBusyError {
    /// Seconds to advertise in `Retry-After`. Derived from the configured
    /// execution budget: capacity is held until the occupying query terminates,
    /// so that budget is the earliest a caller can expect a slot to free.
    pub retry_after_secs: u64,
}

impl ExploratoryDeployBusyError {
    /// Rounds up to one second because `Retry-After` is expressed in whole
    /// seconds — a sub-second budget cannot be advertised as zero without
    /// telling the caller to retry immediately.
    fn with_budget(execution_budget: Duration) -> Self {
        Self {
            retry_after_secs: execution_budget.as_secs().max(1),
        }
    }
}

#[derive(Debug, thiserror::Error)]
#[error(
    "Exploratory query cancelled after exceeding its {timeout_ms} ms execution budget; \
     the budget bounds execution, not response time"
)]
pub struct ExploratoryDeployTimeoutError {
    pub timeout_ms: u64,
}

/// An exploratory-deploy rejection that every transport can express natively —
/// HTTP via a status code, gRPC via `tonic::Status`.
///
/// Classification matches the error variant and carries its data forward; it
/// never inspects the rendered message. That is what keeps the two transport
/// surfaces from drifting apart, and it is why the payload lives here rather
/// than being re-derived per transport.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExploratoryDeployRejection {
    Busy { retry_after_secs: u64 },
    Timeout { timeout_ms: u64 },
}

impl ExploratoryDeployRejection {
    /// Classify one cause in an error chain, so a caller walking the chain can
    /// keep using that cause's own message for the response body.
    pub fn from_cause(cause: &(dyn std::error::Error + 'static)) -> Option<Self> {
        if let Some(busy) = cause.downcast_ref::<ExploratoryDeployBusyError>() {
            return Some(Self::Busy {
                retry_after_secs: busy.retry_after_secs,
            });
        }
        cause
            .downcast_ref::<ExploratoryDeployTimeoutError>()
            .map(|timeout| Self::Timeout {
                timeout_ms: timeout.timeout_ms,
            })
    }

    pub fn classify(err: &eyre::Error) -> Option<Self> { err.chain().find_map(Self::from_cause) }
}

#[repr(u8)]
enum ExploratoryDeployOutcome {
    Failed,
    Completed,
    TimedOut,
}

struct ExploratoryDeployMetrics {
    started: Instant,
    outcome: Arc<AtomicU8>,
}

impl ExploratoryDeployMetrics {
    fn new(outcome: Arc<AtomicU8>) -> Self {
        metrics::gauge!("exploratory_deploy.active", "source" => "casper").increment(1.0);
        Self {
            started: Instant::now(),
            outcome,
        }
    }
}

impl Drop for ExploratoryDeployMetrics {
    fn drop(&mut self) {
        metrics::gauge!("exploratory_deploy.active", "source" => "casper").decrement(1.0);
        metrics::histogram!("exploratory_deploy.duration", "source" => "casper")
            .record(self.started.elapsed().as_secs_f64());
        match self.outcome.load(Ordering::Relaxed) {
            value if value == ExploratoryDeployOutcome::Completed as u8 => {
                metrics::counter!("exploratory_deploy.completed", "source" => "casper")
                    .increment(1);
            }
            value if value == ExploratoryDeployOutcome::TimedOut as u8 => {
                metrics::counter!("exploratory_deploy.timed_out", "source" => "casper")
                    .increment(1);
            }
            _ => {
                metrics::counter!("exploratory_deploy.failed", "source" => "casper").increment(1);
            }
        }
        RuntimeManager::trim_allocator();
    }
}

enum ExploratoryDeployTaskError {
    Join(tokio::task::JoinError),
    Timeout,
}

async fn await_exploratory_deploy_task<T>(
    mut task: tokio::task::JoinHandle<T>,
    timeout: Duration,
    outcome: Arc<AtomicU8>,
) -> Result<T, ExploratoryDeployTaskError> {
    match tokio::time::timeout(timeout, &mut task).await {
        Ok(Ok(result)) => Ok(result),
        Ok(Err(error)) => Err(ExploratoryDeployTaskError::Join(error)),
        Err(_) => {
            outcome.store(ExploratoryDeployOutcome::TimedOut as u8, Ordering::Relaxed);
            task.abort();
            let _ = task.await;
            Err(ExploratoryDeployTaskError::Timeout)
        }
    }
}

#[derive(Debug)]
pub enum LatestBlockMessageError {
    NodeReadOnlyError,
    NoBlockMessageError,
}

impl std::fmt::Display for LatestBlockMessageError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            LatestBlockMessageError::NodeReadOnlyError => {
                write!(
                    f,
                    "node is running in read-only mode; this endpoint requires a validator"
                )
            }
            LatestBlockMessageError::NoBlockMessageError => {
                write!(f, "no block is available yet")
            }
        }
    }
}

impl std::error::Error for LatestBlockMessageError {}

#[derive(Debug)]
pub struct InvalidPublicKeyError(pub String);

impl std::fmt::Display for InvalidPublicKeyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result { write!(f, "{}", self.0) }
}

impl std::error::Error for InvalidPublicKeyError {}

#[derive(Debug)]
pub struct DeployValidationError {
    pub message: String,
}

impl std::fmt::Display for DeployValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.message)
    }
}

impl std::error::Error for DeployValidationError {}

#[derive(Debug)]
pub struct ProposeReadOnlyError;

impl std::fmt::Display for ProposeReadOnlyError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "propose is not available: this node is running in read-only mode"
        )
    }
}

impl std::error::Error for ProposeReadOnlyError {}

#[derive(Debug)]
pub struct NoNewDeploysError;

impl std::fmt::Display for NoNewDeploysError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "No new deploys to propose.")
    }
}

impl std::error::Error for NoNewDeploysError {}

impl BlockAPI {
    fn find_deploy_scan_depth() -> usize { 128 }

    async fn find_deploy_by_recent_blocks(
        casper: &dyn MultiParentCasper,
        dag: &KeyValueDagRepresentation,
        deploy_id: &DeployId,
    ) -> ApiErr<Option<LightBlockInfo>> {
        let scan_depth = Self::find_deploy_scan_depth();
        if scan_depth == 0 {
            return Ok(None);
        }

        let max_block_number = dag.get_max_height();
        if max_block_number <= 0 {
            return Ok(None);
        }

        let end_height = max_block_number;
        let scan_depth_i64 = i64::try_from(scan_depth)
            .map_err(|_| eyre::eyre!("find-deploy scan depth is out of range"))?;
        let start_height = (end_height - (scan_depth_i64 - 1)).max(0);

        let mut candidate_blocks = match dag.topo_sort(start_height, Some(end_height)) {
            Ok(blocks_by_height) => blocks_by_height,
            Err(err) => {
                tracing::warn!(
                    "Could not run fallback deploy scan in height range {}..={}: {}",
                    start_height,
                    end_height,
                    err
                );
                return Ok(None);
            }
        };

        let mut deploy_sigs = HashSet::with_capacity(1);
        deploy_sigs.insert(deploy_id.to_vec());

        while let Some(blocks_on_height) = candidate_blocks.pop() {
            for hash in blocks_on_height {
                match casper
                    .block_store()
                    .has_any_deploy_sig(&hash, &deploy_sigs)
                    .map_err(|e| eyre::eyre!(e.to_string()))
                {
                    Ok(true) => {
                        let block = casper.block_store().get_unsafe(&hash);
                        let light_block_info =
                            BlockAPI::get_light_block_info(casper, &block).await?;
                        tracing::debug!(
                            "Deploy {:?} found via fallback scan in block {}",
                            PrettyPrinter::build_string_no_limit(deploy_id),
                            PrettyPrinter::build_string_bytes(&hash)
                        );
                        return Ok(Some(light_block_info));
                    }
                    Ok(false) => {}
                    // A block the scan window names but this node does not
                    // hold (an LFS restore horizon) is skipped, not an error.
                    Err(err) => {
                        tracing::debug!(
                            "fallback deploy scan skipping unreadable block {}: {}",
                            PrettyPrinter::build_string_bytes(&hash),
                            err
                        );
                    }
                }
            }
        }

        Ok(None)
    }

    #[tracing::instrument(name = "deploy", target = "f1r3fly.block-api.deploy", skip_all)]
    pub async fn deploy(
        engine_cell: &EngineCell,
        d: Signed<DeployData>,
        trigger_propose: &Option<Arc<ProposeFunction>>,
        is_node_read_only: bool,
        shard_id: &str,
    ) -> ApiErr<String> {
        async fn casper_deploy(
            casper: Arc<dyn MultiParentCasper + Send + Sync>,
            deploy_data: Signed<DeployData>,
            trigger_propose: &Option<Arc<ProposeFunction>>,
        ) -> ApiErr<String> {
            let deploy_id = match casper.deploy(deploy_data)? {
                Either::Left(err) => return Err(err.into()),
                Either::Right(deploy_id) => deploy_id,
            };

            // Trigger propose asynchronously for deploy path to keep do_deploy latency bounded.
            // Deploy success should not block on proposal completion; finalization is checked via
            // propose/finalization APIs separately in integration flows.
            if let Some(tp) = trigger_propose {
                let tp = Arc::clone(tp);
                let casper_for_propose = casper.clone();
                let max_attempts = deploy_propose_max_attempts();
                let retry_delay = deploy_propose_retry_delay();
                tokio::spawn(async move {
                    let mut attempt = 1u32;
                    loop {
                        match tp(casper_for_propose.clone(), true).await {
                            Ok(proposer_result) => match proposer_result {
                                ProposerResult::Failure(status, seq_number) => {
                                    if should_retry_deploy_propose(&status)
                                        && attempt < max_attempts
                                    {
                                        tracing::info!(
                                            "Deploy-triggered propose transient failure (attempt {}/{}, seqNum {}): {}; retrying in {:?}",
                                            attempt,
                                            max_attempts,
                                            seq_number,
                                            status,
                                            retry_delay
                                        );
                                        attempt += 1;
                                        tokio::time::sleep(retry_delay).await;
                                        continue;
                                    }

                                    if let Some(msg) = recoverable_propose_failure_message(&status)
                                    {
                                        tracing::info!("{} (seqNum {})", msg, seq_number);
                                    } else {
                                        tracing::error!(
                                            "Failure: {} (seqNum {})",
                                            status,
                                            seq_number
                                        );
                                    }
                                }
                                ProposerResult::Empty => {
                                    tracing::debug!("Propose already in progress");
                                }
                                ProposerResult::Started(seq_number) => {
                                    tracing::debug!("Propose started (seqNum {})", seq_number);
                                }
                                ProposerResult::Success(_, block) => {
                                    let block_hash_hex =
                                        PrettyPrinter::build_string_no_limit(&block.block_hash);
                                    tracing::info!(
                                        "Success! Block {} created and added.",
                                        block_hash_hex
                                    );
                                }
                            },
                            Err(err) => {
                                if attempt < max_attempts {
                                    tracing::warn!(
                                        "Deploy-triggered propose call failed (attempt {}/{}): {}; retrying in {:?}",
                                        attempt,
                                        max_attempts,
                                        err,
                                        retry_delay
                                    );
                                    attempt += 1;
                                    tokio::time::sleep(retry_delay).await;
                                    continue;
                                }
                                tracing::error!(error = %err, "deploy-triggered propose failed");
                            }
                        }
                        break;
                    }
                });
            }

            Ok(format!(
                "Success!\nDeployId is: {}",
                PrettyPrinter::build_string_no_limit(deploy_id.as_ref())
            ))
        }

        // Validation chain - mimics Scala's whenA pattern
        let validation_result: Result<(), DeployValidationError> = Ok(())
            .and_then(|_| {
                if is_node_read_only {
                    Err(DeployValidationError {
                        message: "Deploy was rejected because node is running in read-only mode."
                            .to_string(),
                    })
                } else {
                    Ok(())
                }
            })
            .and_then(|_| {
                if d.data.shard_id != shard_id {
                    Err(DeployValidationError {
                        message: format!(
                            "Deploy shardId '{}' is not as expected network shard '{}'.",
                            d.data.shard_id, shard_id
                        ),
                    })
                } else {
                    Ok(())
                }
            })
            .and_then(|_| {
                let is_forbidden_key = standard_deploys::system_public_keys()
                    .iter()
                    .any(|pk| **pk == d.pk);
                if is_forbidden_key {
                    Err(DeployValidationError {
                        message: "Deploy refused because it's signed with forbidden private key."
                            .to_string(),
                    })
                } else {
                    Ok(())
                }
            })
            .and_then(|_| {
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                if d.data.is_expired_at(now) {
                    Err(DeployValidationError {
                        message: format!(
                            "Deploy has expired: expirationTimestamp={:?} is in the past.",
                            d.data.expiration_timestamp
                        ),
                    })
                } else {
                    Ok(())
                }
            });

        // Return early if validation fails
        validation_result.map_err(|e| eyre::Report::new(e))?;

        let log_error_message =
            "Error: Could not deploy, casper instance was not available yet.".to_string();

        let eng = engine_cell.get().await;

        // Helper function for logging - mimic Scala logWarn
        let log_warn = |msg: &str| -> ApiErr<String> {
            tracing::warn!("{}", msg);
            Err(eyre::eyre!("{}", msg))
        };

        if let Some(casper) = eng.with_casper() {
            if casper.offered_funded_active() {
                return Err(offered_validation_error(
                    "new deploys require offered-funded cost accounting",
                ));
            }
            // The floor check reads the SAME value the validity rule reads
            // (the shard conf), never a second node-conf copy.
            let min_phlo_price = casper.casper_shard_conf().min_phlo_price;
            if d.data.phlo_price < min_phlo_price {
                return Err(eyre::Report::new(DeployValidationError {
                    message: format!(
                        "Phlo price {} is less than minimum price {}.",
                        d.data.phlo_price, min_phlo_price
                    ),
                }));
            }
            let dag = casper.block_dag().await?;
            // A deploy admitted now can only ever land in a block that doesn't
            // exist yet — the next one, at `latest_block_number + 1` — never
            // in the current tip, which is already built. block_creator.rs's
            // own expiry filter checks against exactly that next block's
            // number (`earliest_block_number = block_number - deploy_lifespan`
            // for the block being assembled). Checking admission against
            // `latest_block_number` instead of `latest_block_number + 1` is
            // off by one: a deploy admitted "just inside" the window at the
            // current tip is then found expired by the very next block's
            // filter, so it can never actually be included.
            let next_block_number = dag.latest_block_number() + 1;
            let deploy_lifespan = casper.casper_shard_conf().deploy_lifespan;
            if deploy_is_block_expired(
                d.data.valid_after_block_number,
                next_block_number,
                deploy_lifespan,
            )? {
                return Err(eyre::Report::new(DeployValidationError {
                    message: format!(
                        "Deploy validAfterBlockNumber {} has expired at block {} with deploy lifespan {}.",
                        d.data.valid_after_block_number, next_block_number, deploy_lifespan
                    ),
                }));
            }
            casper_deploy(casper, d, trigger_propose).await
        } else {
            log_warn(&log_error_message)
        }
    }

    pub async fn deploy_offered(
        engine_cell: &EngineCell,
        proto: DeployDataProto,
        trigger_propose: &Option<Arc<ProposeFunction>>,
        is_node_read_only: bool,
        shard_id: &str,
    ) -> ApiErr<String> {
        if is_node_read_only {
            return Err(offered_validation_error(
                "Deploy was rejected because node is running in read-only mode.",
            ));
        }
        if !OFFERED_PRODUCTION_READY {
            return Err(offered_validation_error(
                "offered-funded deploy admission awaits production proof and replay activation",
            ));
        }
        let envelope = decode_offered_submission(proto, shard_id)?;
        let eng = engine_cell.get().await;
        let casper = eng
            .with_casper()
            .ok_or_else(|| offered_validation_error("Casper instance was not available"))?;
        // Changed by DR-99 (joined-node policy adoption): admission uses the
        // policy adopted at start, because an LFS-joined node's approved block
        // is its restore anchor, not genesis.
        // let adopted = AdoptedResourcePolicy::load(
        //     &casper.runtime_manager(),
        //     casper.get_approved_block()?,
        //     casper.casper_shard_conf(),
        // )
        // .await?;
        let adopted = casper
            .adopted_resource_policy()
            .ok_or_else(|| offered_validation_error("this shard has no genesis resource policy"))?;
        check_offered_submission_policy(&envelope, adopted)?;
        let DeployEnvelopeRef::OfferedFunded(offer) = envelope.view() else {
            return Err(offered_validation_error("expected offered-funded envelope"));
        };
        if offer.data.phlo_price() < casper.casper_shard_conf().min_phlo_price {
            return Err(offered_validation_error(
                "offered phloPrice is below the adopted minimum",
            ));
        }
        let dag = casper.block_dag().await?;
        let next_block_number = dag.latest_block_number() + 1;
        if deploy_is_block_expired(
            envelope.body().valid_after_block_number,
            next_block_number,
            casper.casper_shard_conf().deploy_lifespan,
        )? {
            return Err(offered_validation_error(
                "offered-funded deploy is outside the block lifespan",
            ));
        }
        let deploy_id = match casper.deploy_envelope(envelope, adopted)? {
            Either::Left(error) => return Err(error.into()),
            Either::Right(deploy_id) => deploy_id,
        };
        if let Some(trigger) = trigger_propose {
            let trigger = Arc::clone(trigger);
            let casper = casper.clone();
            tokio::spawn(async move {
                if let Err(error) = trigger(casper, true).await {
                    tracing::error!(error = %error, "offered-funded deploy propose trigger failed");
                }
            });
        }
        Ok(format!(
            "Success!\nDeployId is: {}",
            PrettyPrinter::build_string_no_limit(deploy_id.as_ref())
        ))
    }

    #[tracing::instrument(level = "info", skip(engine_cell, trigger_propose_f))]
    pub async fn create_block(
        engine_cell: &EngineCell,
        trigger_propose_f: &Arc<ProposeFunction>,
        is_async: bool,
    ) -> ApiErr<String> {
        let log_debug = |err: &str| -> ApiErr<String> {
            tracing::debug!("{}", err);
            Err(eyre::eyre!("{}", err))
        };
        let log_success = |msg: &str| -> ApiErr<String> {
            tracing::info!("{}", msg);
            Ok(msg.to_string())
        };
        let log_warn = |msg: &str| -> ApiErr<String> {
            tracing::warn!("{}", msg);
            Err(eyre::eyre!("{}", msg))
        };

        let eng = engine_cell.get().await;

        if let Some(casper) = eng.with_casper() {
            // Trigger propose
            let proposer_result = match trigger_propose_f(casper, is_async).await {
                Ok(proposer_result) => proposer_result,
                Err(err) => {
                    let err_message = err.to_string();
                    return log_debug(&err_message);
                }
            };

            let r: ApiErr<String> = match proposer_result {
                ProposerResult::Empty => log_debug("Failure: another propose is in progress"),
                ProposerResult::Failure(ref status, seq_number) => match status {
                    ProposeStatus::Failure(ProposeFailure::NoNewDeploys) => {
                        tracing::debug!("Propose: no new deploys (seqNum {})", seq_number);
                        Err(eyre::Report::new(NoNewDeploysError))
                    }
                    _ => log_debug(&format!("Failure: {} (seqNum {})", status, seq_number)),
                },
                ProposerResult::Started(seq_number) => {
                    log_success(&format!("Propose started (seqNum {})", seq_number))
                }
                ProposerResult::Success(_, block) => {
                    // TODO: Scala [WARNING] Format of this message is hardcoded in pyrchain when checking response result
                    //  Fix to use structured result with transport errors/codes.
                    // https://github.com/rchain/pyrchain/blob/a2959c75bf/rchain/client.py#L42
                    let block_hash_hex = PrettyPrinter::build_string_no_limit(&block.block_hash);
                    log_success(&format!(
                        "Success! Block {} created and added.",
                        block_hash_hex
                    ))
                }
            };

            // yield r
            r
        } else {
            log_warn("Failure: casper instance is not available.")
        }
    }

    pub async fn get_propose_result(proposer_state: &mut ProposerState) -> ApiErr<String> {
        let r = match proposer_state.curr_propose_result.take() {
            // return latest propose result
            None => {
                let default_result = (ProposeResult::not_enough_blocks(), None);
                let result = proposer_state
                    .latest_propose_result
                    .as_ref()
                    .unwrap_or(&default_result);
                let msg = match &result.1 {
                    Some(block) => {
                        let block_hash_hex =
                            PrettyPrinter::build_string_no_limit(&block.block_hash);
                        Ok(format!(
                            "Success! Block {} created and added.",
                            block_hash_hex
                        ))
                    }
                    None => {
                        if let Some(msg) =
                            recoverable_propose_failure_message(&result.0.propose_status)
                        {
                            Ok(msg)
                        } else {
                            Err(eyre::eyre!("{}", result.0.propose_status))
                        }
                    }
                };
                msg
            }
            // wait for current propose to finish and return result
            Some(result_def) => {
                // this will hang API call until propose is complete, and then return result
                // TODO Scala: cancel this get when connection drops
                let result = result_def.await?;
                let msg = match &result.1 {
                    Some(block) => {
                        let block_hash_hex =
                            PrettyPrinter::build_string_no_limit(&block.block_hash);
                        Ok(format!(
                            "Success! Block {} created and added.",
                            block_hash_hex
                        ))
                    }
                    None => {
                        if let Some(msg) =
                            recoverable_propose_failure_message(&result.0.propose_status)
                        {
                            Ok(msg)
                        } else {
                            Err(eyre::eyre!("{}", result.0.propose_status))
                        }
                    }
                };
                msg
            }
        };
        r
    }

    pub async fn get_listening_name_data_response(
        engine_cell: &EngineCell,
        depth: i32,
        listening_name: Par,
        max_blocks_limit: i32,
    ) -> ApiErr<(Vec<DataWithBlockInfo>, i32)> {
        let error_message =
            "Could not get listening name data, casper instance was not available yet.";

        async fn casper_response(
            casper: &dyn MultiParentCasper,
            depth: i32,
            listening_name: Par,
        ) -> ApiErr<(Vec<DataWithBlockInfo>, i32)> {
            let main_chain = BlockAPI::get_main_chain_from_tip(casper, depth).await?;
            let runtime_manager = casper.runtime_manager();
            let sorted_listening_name = ParSortMatcher::sort_match(&listening_name).term;

            let maybe_blocks_with_active_name: Vec<Option<DataWithBlockInfo>> =
                future::try_join_all(main_chain.iter().map(|block| {
                    BlockAPI::get_data_with_block_info(
                        casper,
                        runtime_manager.clone(),
                        &sorted_listening_name,
                        block,
                        false,
                    )
                }))
                .await?;

            let blocks_with_active_name: Vec<DataWithBlockInfo> = maybe_blocks_with_active_name
                .into_iter()
                .flatten()
                .collect();

            Ok((
                blocks_with_active_name.clone(),
                blocks_with_active_name.len() as i32,
            ))
        }

        let effective_depth = clamp_depth(depth, max_blocks_limit, "get-listening-name-data");
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            casper_response(casper.as_ref(), effective_depth, listening_name).await
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn get_listening_name_continuation_response(
        engine_cell: &EngineCell,
        depth: i32,
        listening_names: &[Par],
        max_blocks_limit: i32,
    ) -> ApiErr<(Vec<ContinuationsWithBlockInfo>, i32)> {
        let error_message =
            "Could not get listening names continuation, casper instance was not available yet.";

        async fn casper_response(
            casper: &dyn MultiParentCasper,
            depth: i32,
            listening_names: &[Par],
        ) -> ApiErr<(Vec<ContinuationsWithBlockInfo>, i32)> {
            let main_chain = BlockAPI::get_main_chain_from_tip(casper, depth).await?;
            let runtime_manager = casper.runtime_manager();

            let sorted_listening_names: Vec<Par> = listening_names
                .iter()
                .map(|name| ParSortMatcher::sort_match(name).term)
                .collect();

            let maybe_blocks_with_active_name: Vec<Option<ContinuationsWithBlockInfo>> =
                future::try_join_all(main_chain.iter().map(|block| {
                    BlockAPI::get_continuations_with_block_info(
                        casper,
                        runtime_manager.clone(),
                        &sorted_listening_names,
                        block,
                    )
                }))
                .await?;

            let blocks_with_active_name: Vec<ContinuationsWithBlockInfo> =
                maybe_blocks_with_active_name
                    .into_iter()
                    .flatten()
                    .collect();

            Ok((
                blocks_with_active_name.clone(),
                blocks_with_active_name.len() as i32,
            ))
        }

        let effective_depth =
            clamp_depth(depth, max_blocks_limit, "get-listening-name-continuation");
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            casper_response(casper.as_ref(), effective_depth, listening_names).await
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    async fn get_main_chain_from_tip<M: MultiParentCasper + ?Sized>(
        casper: &M,
        depth: i32,
    ) -> ApiErr<Vec<BlockMessage>> {
        let mut dag = casper.block_dag().await?;
        let tip_hashes = casper.estimator(&mut dag).await?;

        // With multi-parent merging, estimator returns all validators' latest blocks.
        // Find the tip with the highest block number to use as the main chain head.
        let tips: Vec<BlockMessage> = tip_hashes
            .iter()
            .filter_map(|h| casper.block_store().get(h).ok().flatten())
            .collect();

        let tip = tips
            .into_iter()
            .max_by_key(|b| b.body.state.block_number)
            .ok_or_else(|| eyre::eyre!("No tip"))?;

        let main_chain =
            proto_util::get_main_chain_until_depth(casper.block_store(), tip, Vec::new(), depth)?;
        Ok(main_chain)
    }

    async fn get_data_with_block_info(
        casper: &dyn MultiParentCasper,
        runtime_manager: Arc<RuntimeManager>,
        sorted_listening_name: &Par,
        block: &BlockMessage,
        use_pre_state_hash: bool,
    ) -> ApiErr<Option<DataWithBlockInfo>> {
        // TODO: Scala For Produce it doesn't make sense to have multiple names
        let epoch = casper.adopted_resource_policy().map_or(
            EventCodecEpoch::Legacy,
            AdoptedResourcePolicy::event_codec_epoch,
        );
        if BlockAPI::is_listening_name_reduced(block, &[sorted_listening_name.clone()], epoch)? {
            let state_hash = if use_pre_state_hash {
                proto_util::pre_state_hash(block)
            } else {
                proto_util::post_state_hash(block)
            };
            let data = runtime_manager
                .get_data_for_epoch(state_hash, sorted_listening_name, epoch)
                .await?;
            let block_info = BlockAPI::get_light_block_info(casper, block).await?;
            Ok(Some(DataWithBlockInfo {
                post_block_data: data,
                block: Some(block_info).into(),
            }))
        } else {
            Ok(None)
        }
    }

    async fn get_continuations_with_block_info(
        casper: &dyn MultiParentCasper,
        runtime_manager: Arc<RuntimeManager>,
        sorted_listening_names: &[Par],
        block: &BlockMessage,
    ) -> ApiErr<Option<ContinuationsWithBlockInfo>> {
        let epoch = casper.adopted_resource_policy().map_or(
            EventCodecEpoch::Legacy,
            AdoptedResourcePolicy::event_codec_epoch,
        );
        if Self::is_listening_name_reduced(block, sorted_listening_names, epoch)? {
            let state_hash = proto_util::post_state_hash(block);

            let continuations = runtime_manager
                .get_continuation_for_epoch(state_hash, sorted_listening_names.to_vec(), epoch)
                .await?;

            let continuation_infos: Vec<_> = continuations
                .into_iter()
                .map(
                    |(post_block_patterns, post_block_continuation)| WaitingContinuationInfo {
                        post_block_patterns,
                        post_block_continuation: Some(post_block_continuation),
                    },
                )
                .collect();

            let block_info = BlockAPI::get_light_block_info(casper, block).await?;
            Ok(Some(ContinuationsWithBlockInfo {
                post_block_continuations: continuation_infos,
                block: Some(block_info).into(),
            }))
        } else {
            Ok(None)
        }
    }

    fn is_listening_name_reduced(
        block: &BlockMessage,
        sorted_listening_name: &[Par],
        epoch: EventCodecEpoch,
    ) -> ApiErr<bool> {
        for event in block
            .body
            .deploys
            .iter()
            .flat_map(|pd| pd.deploy_log().iter())
        {
            if Self::event_reduces_listening_name(event, sorted_listening_name, epoch)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    fn event_reduces_listening_name(
        event: &Event,
        sorted_listening_name: &[Par],
        epoch: EventCodecEpoch,
    ) -> ApiErr<bool> {
        if matches!(event, Event::RestingComm(_)) && epoch != EventCodecEpoch::CostV2 {
            return Err(eyre::eyre!(
                "resting COMM is not active in this event codec epoch"
            ));
        }
        if matches!(event, Event::Produce(_)) && sorted_listening_name.len() != 1 {
            return Ok(false);
        }
        let expected_hashes: Vec<_> =
            stable_hash_provider::channel_hashes_for_epoch(epoch, sorted_listening_name)
                .map_err(|error| eyre::eyre!(error.to_string()))?
                .into_iter()
                .map(|hash| hash.to_bytes_prost())
                .collect();
        Ok(match event {
            Event::Produce(produce) => produce.channels_hash == expected_hashes[0],
            Event::Consume(consume) => {
                let mut actual_hashes = consume.channels_hashes.clone();
                actual_hashes.sort();
                actual_hashes == expected_hashes
            }
            Event::Comm(comm) => {
                let mut consume_hashes = comm.consume.channels_hashes.clone();
                consume_hashes.sort();
                consume_hashes == expected_hashes
                    || (expected_hashes.len() == 1
                        && comm
                            .produces
                            .iter()
                            .any(|produce| produce.channels_hash == expected_hashes[0]))
            }
            Event::RestingComm(resting) => {
                let mut consume_hashes = resting.consume.channels_hashes.clone();
                consume_hashes.sort();
                consume_hashes == expected_hashes
                    || (expected_hashes.len() == 1
                        && resting
                            .ordered_produces
                            .iter()
                            .any(|produce| produce.channels_hash == expected_hashes[0]))
            }
        })
    }

    async fn toposort_dag<A: 'static + Send>(
        engine_cell: &EngineCell,
        depth: i32,
        max_depth_limit: i32,
        do_it: fn((&dyn MultiParentCasper, Vec<Vec<BlockHash>>)) -> ApiErr<A>,
    ) -> ApiErr<A> {
        let error_message =
            "Could not visualize graph, casper instance was not available yet.".to_string();

        async fn casper_response<A: 'static + Send>(
            casper: &dyn MultiParentCasper,
            depth: i32,
            do_it: fn((&dyn MultiParentCasper, Vec<Vec<BlockHash>>)) -> ApiErr<A>,
        ) -> ApiErr<A> {
            let dag = casper.block_dag().await?;

            let latest_block_number = dag.latest_block_number();

            let topo_sort = dag.topo_sort(latest_block_number - depth as i64, None)?;

            do_it((casper, topo_sort))
        }

        let effective_depth = clamp_depth(depth, max_depth_limit, "toposort-dag");

        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            casper_response(casper.as_ref(), effective_depth, do_it).await
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn get_blocks_by_heights(
        engine_cell: &EngineCell,
        start_block_number: i64,
        end_block_number: i64,
        max_blocks_limit: i32,
    ) -> ApiErr<Vec<LightBlockInfo>> {
        Self::get_blocks_by_heights_with_constructor(
            engine_cell,
            start_block_number,
            end_block_number,
            max_blocks_limit,
            Self::construct_light_block_info,
        )
        .await
    }

    pub async fn get_blocks_by_heights_full(
        engine_cell: &EngineCell,
        start_block_number: i64,
        end_block_number: i64,
        max_blocks_limit: i32,
    ) -> ApiErr<Vec<BlockInfo>> {
        Self::get_blocks_by_heights_with_constructor(
            engine_cell,
            start_block_number,
            end_block_number,
            max_blocks_limit,
            Self::construct_block_info,
        )
        .await
    }

    async fn get_blocks_by_heights_with_constructor<A: Sized + Send>(
        engine_cell: &EngineCell,
        start_block_number: i64,
        end_block_number: i64,
        max_blocks_limit: i32,
        constructor: fn(&BlockMessage, f32, bool) -> A,
    ) -> ApiErr<Vec<A>> {
        let error_message = format!(
            "Could not retrieve blocks from {} to {}",
            start_block_number, end_block_number
        );

        async fn casper_response<A: Sized + Send>(
            casper: &dyn MultiParentCasper,
            start_block_number: i64,
            end_block_number: i64,
            constructor: fn(&BlockMessage, f32, bool) -> A,
        ) -> ApiErr<Vec<A>> {
            let dag = casper.block_dag().await?;

            let topo_sort_dag = dag.topo_sort(start_block_number, Some(end_block_number))?;

            let mut block_infos_at_height_acc = Vec::new();
            for block_hashes_at_height in topo_sort_dag {
                // A height window can name blocks this node does not hold
                // (an LFS restore horizon); serve the held ones.
                let mut blocks_at_height: Vec<BlockMessage> =
                    Vec::with_capacity(block_hashes_at_height.len());
                for block_hash in block_hashes_at_height.iter() {
                    match casper.block_store().get(block_hash)? {
                        Some(block) => blocks_at_height.push(block),
                        None => tracing::debug!(
                            "get-blocks-by-heights skipping unheld block {}",
                            PrettyPrinter::build_string_bytes(block_hash)
                        ),
                    }
                }

                for block in blocks_at_height {
                    let block_info =
                        BlockAPI::get_block_info_with_dag(casper, &dag, &block, constructor)
                            .await?;
                    block_infos_at_height_acc.push(block_info);
                }
            }

            Ok(block_infos_at_height_acc)
        }

        let effective_end_block_number =
            clamp_end_block_number(start_block_number, end_block_number, max_blocks_limit);

        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            casper_response(
                casper.as_ref(),
                start_block_number,
                effective_end_block_number,
                constructor,
            )
            .await
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn visualize_dag<R: 'static, V, VFut>(
        engine_cell: &EngineCell,
        depth: i32,
        start_block_number: i32,
        visualizer: V,
        serialize: tokio::sync::oneshot::Receiver<R>,
    ) -> ApiErr<R>
    where
        V: FnOnce(Vec<Vec<Bytes>>, String) -> VFut,
        VFut: Future<Output = eyre::Result<()>>,
    {
        let error_message = "visual dag failed".to_string();

        async fn casper_response<R: 'static, V, VFut>(
            casper: &dyn MultiParentCasper,
            depth: i32,
            start_block_number: i32,
            visualizer: V,
            serialize: tokio::sync::oneshot::Receiver<R>,
        ) -> ApiErr<R>
        where
            V: FnOnce(Vec<Vec<Bytes>>, String) -> VFut,
            VFut: Future<Output = eyre::Result<()>>,
        {
            let dag = casper.block_dag().await?;

            let start_block_num = if start_block_number == 0 {
                dag.latest_block_number()
            } else {
                start_block_number as i64
            };

            let topo_sort_dag =
                dag.topo_sort(start_block_num - depth as i64, Some(start_block_num))?;

            let lfb_hash = dag.last_finalized_block();

            visualizer(topo_sort_dag, PrettyPrinter::build_string_bytes(&lfb_hash)).await?;

            // result <- serialize
            let result = serialize.await?;

            Ok(result)
        }

        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            casper_response(
                casper.as_ref(),
                depth,
                start_block_number,
                visualizer,
                serialize,
            )
            .await
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn machine_verifiable_dag(
        engine_cell: &EngineCell,
        depth: i32,
        max_depth_limit: i32,
    ) -> ApiErr<String> {
        let do_it = |(_casper, topo_sort): (&dyn MultiParentCasper, Vec<Vec<BlockHash>>)| -> ApiErr<String> {
            // case (_, topoSort) => ...
            // An unheld block (an LFS restore horizon) renders without edges.
            let fetch_parents = |block_hash: &BlockHash| -> Vec<BlockHash> {
                match _casper.block_store().get(block_hash) {
                    Ok(Some(block)) => block.header.parents_hash_list.clone(),
                    _ => Vec::new(),
                }
            };

            //string will be converted to an ApiErr<String>
            let result = topo_sort
                .into_iter()
                .flat_map(|block_hashes| {
                    block_hashes.into_iter().flat_map(|block_hash| {
                        let block_hash_str = PrettyPrinter::build_string_bytes(&block_hash);
                        fetch_parents(&block_hash).into_iter().map(move |parent_hash| {
                            format!("{} {}", block_hash_str, PrettyPrinter::build_string_bytes(&parent_hash))
                        })
                    })
                })
                .collect::<Vec<String>>()
                .join("\n");
            Ok(result)
        };

        BlockAPI::toposort_dag(engine_cell, depth, max_depth_limit, do_it).await
    }

    pub async fn get_blocks(
        engine_cell: &EngineCell,
        depth: i32,
        max_depth_limit: i32,
    ) -> ApiErr<Vec<LightBlockInfo>> {
        let effective_depth = clamp_depth(depth, max_depth_limit, "get-blocks");
        let error_message =
            "Could not get blocks, casper instance was not available yet.".to_string();

        let eng = engine_cell.get().await;
        let Some(casper) = eng.with_casper() else {
            return Err(eyre::eyre!("Error: {}", error_message));
        };

        let dag = casper.block_dag().await?;
        let latest_block_number = dag.latest_block_number();
        let topo_sort = dag.topo_sort(latest_block_number - effective_depth as i64, None)?;

        let mut block_infos_acc = Vec::new();
        for block_hashes_at_height in topo_sort {
            for block_hash in block_hashes_at_height {
                // A height window can name blocks this node does not hold
                // (an LFS restore horizon); serve the held ones.
                let Some(block) = casper.block_store().get(&block_hash)? else {
                    tracing::debug!(
                        "get-blocks skipping unheld block {}",
                        PrettyPrinter::build_string_bytes(&block_hash)
                    );
                    continue;
                };
                let block_info = BlockAPI::get_block_info_with_dag(
                    casper.as_ref(),
                    &dag,
                    &block,
                    Self::construct_light_block_info,
                )
                .await?;
                block_infos_acc.push(block_info);
            }
        }

        block_infos_acc.reverse();
        Ok(block_infos_acc)
    }

    /// Like `get_blocks` but returns full `BlockInfo` (with deploys).
    pub async fn get_blocks_full(
        engine_cell: &EngineCell,
        depth: i32,
        max_depth_limit: i32,
    ) -> ApiErr<Vec<BlockInfo>> {
        let effective_depth = clamp_depth(depth, max_depth_limit, "get-blocks-full");
        let error_message =
            "Could not get blocks, casper instance was not available yet.".to_string();

        let eng = engine_cell.get().await;
        let Some(casper) = eng.with_casper() else {
            return Err(eyre::eyre!("Error: {}", error_message));
        };

        let dag = casper.block_dag().await?;
        let latest_block_number = dag.latest_block_number();
        let topo_sort = dag.topo_sort(latest_block_number - effective_depth as i64, None)?;

        let mut block_infos_acc = Vec::new();
        for block_hashes_at_height in topo_sort {
            for block_hash in block_hashes_at_height {
                // A height window can name blocks this node does not hold
                // (an LFS restore horizon); serve the held ones.
                let Some(block) = casper.block_store().get(&block_hash)? else {
                    tracing::debug!(
                        "get-blocks-full skipping unheld block {}",
                        PrettyPrinter::build_string_bytes(&block_hash)
                    );
                    continue;
                };
                let block_info = BlockAPI::get_block_info_with_dag(
                    casper.as_ref(),
                    &dag,
                    &block,
                    Self::construct_block_info,
                )
                .await?;
                block_infos_acc.push(block_info);
            }
        }

        block_infos_acc.reverse();
        Ok(block_infos_acc)
    }

    pub async fn show_main_chain(
        engine_cell: &EngineCell,
        depth: i32,
        max_depth_limit: i32,
    ) -> Vec<LightBlockInfo> {
        let error_message =
            "Could not show main chain, casper instance was not available yet.".to_string();

        async fn casper_response(
            casper: &dyn MultiParentCasper,
            depth: i32,
        ) -> ApiErr<Vec<LightBlockInfo>> {
            let dag = casper.block_dag().await?;

            let mut dag_mut = dag;
            let tip_hashes = casper.estimator(&mut dag_mut).await?;

            let tip_hash = tip_hashes
                .first()
                .cloned()
                .ok_or_else(|| eyre::eyre!("No tip hashes found"))?;

            let tip = casper.block_store().get_unsafe(&tip_hash);

            let main_chain = proto_util::get_main_chain_until_depth(
                casper.block_store(),
                tip,
                Vec::new(),
                depth,
            )?;

            let mut block_infos = Vec::new();
            for block in main_chain {
                let block_info = BlockAPI::get_block_info_with_dag(
                    casper,
                    &dag_mut,
                    &block,
                    BlockAPI::construct_light_block_info,
                )
                .await?;
                block_infos.push(block_info);
            }

            Ok(block_infos)
        }

        let effective_depth = clamp_depth(depth, max_depth_limit, "show-main-chain");

        let eng = engine_cell.get().await;

        if let Some(casper) = eng.with_casper() {
            casper_response(casper.as_ref(), effective_depth)
                .await
                .unwrap_or_else(|_| Vec::new())
        } else {
            tracing::warn!("{}", error_message);
            Vec::new()
        }
    }

    pub async fn find_deploy(
        engine_cell: &EngineCell,
        deploy_id: &DeployId,
    ) -> ApiErr<LightBlockInfo> {
        let error_message =
            "Could not find block with deploy, casper instance was not available yet.".to_string();

        let eng = engine_cell.get().await;

        if let Some(casper) = eng.with_casper() {
            let dag = casper.block_dag().await?;
            // The sig's most recent canonical appearance, from the
            // lifecycle rows — a pure function of the DAG's bodies, never
            // of node-local insertion order.
            let maybe_block_hash = dag.deploy_canonical_appearance(deploy_id)?;

            // The canonical carrier can sit below an LFS restore horizon;
            // fall through to the recent-blocks scan instead of erroring.
            match maybe_block_hash
                .and_then(|block_hash| casper.block_store().get(&block_hash).ok().flatten())
            {
                Some(block) => {
                    let light_block_info =
                        BlockAPI::get_light_block_info(casper.as_ref(), &block).await?;
                    Ok(light_block_info)
                }
                None => {
                    if let Some(fallback_block_info) =
                        Self::find_deploy_by_recent_blocks(casper.as_ref(), &dag, deploy_id).await?
                    {
                        Ok(fallback_block_info)
                    } else {
                        Err(DeployNotFoundError {
                            deploy_id: PrettyPrinter::build_string_no_limit(deploy_id),
                        }
                        .into())
                    }
                }
            }
        } else {
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn find_offered_settlement_receipt(
        engine_cell: &EngineCell,
        deploy_id: &DeployId,
    ) -> ApiErr<Option<OfferedSettlementReceipt>> {
        let light_block = Self::find_deploy(engine_cell, deploy_id).await?;
        let block_hash: BlockHash = hex::decode(&light_block.block_hash)?.into();
        let eng = engine_cell.get().await;
        let casper = eng
            .with_casper()
            .ok_or_else(|| eyre::eyre!("Casper instance was not available"))?;
        let block = casper.block_store().get(&block_hash)?.ok_or_else(|| {
            eyre::eyre!("canonical deploy block is unavailable from block storage")
        })?;
        let processed = block
            .body
            .deploys
            .iter()
            .find(|deploy| deploy.identity_bytes() == deploy_id.as_slice())
            .ok_or_else(|| DeployNotFoundError {
                deploy_id: PrettyPrinter::build_string_no_limit(deploy_id),
            })?;
        let Some(offered) = processed.as_offered() else {
            return Ok(None);
        };
        let limits = offered_funded_v6_limits();
        let evidence = offered
            .evidence(limits.evidence)
            .map_err(|error| eyre::eyre!(error))?;
        if evidence.wallet_settlement.is_empty() {
            return Ok(None);
        }
        let receipt =
            NativeWalletReceiptV1::decode(evidence.wallet_settlement, NativeWalletReceiptLimits {
                wire: PhloWireLimits {
                    total_bytes: limits.evidence.field_bytes,
                    field_bytes: limits.evidence.field_bytes,
                },
                payers: limits.envelope.members.get(),
            })?;
        let resource_rev = evidence.resource_rev()?;
        if receipt.resource_rev != resource_rev
            || receipt.fee_rev != evidence.fee_rev
            || receipt.rev_spent()? != evidence.rev_spent()?
        {
            return Err(eyre::eyre!(
                "wallet settlement receipt differs from authenticated cost evidence"
            ));
        }
        Ok(Some(OfferedSettlementReceipt {
            deploy_id: deploy_id.to_vec(),
            block_hash,
            phlo_used: evidence.phlo_used,
            fresh_phlo: evidence.fresh_phlo,
            retained_phlo: evidence.retained_phlo,
            phlo_limit: evidence.phlo_limit,
            phlo_price: evidence.phlo_price,
            fee_rev: evidence.fee_rev,
            rev_spent: evidence.rev_spent()?,
            rev_ceiling: evidence.rev_ceiling()?,
            purses: receipt
                .rows
                .iter()
                .map(|row| OfferedPurseSettlement {
                    address: row.address.to_vec(),
                    resource_rev: row.resource_rev,
                    fee_rev: row.fee_rev,
                    post_balance: row.post_balance,
                })
                .collect(),
        }))
    }

    #[tracing::instrument(name = "get-block", target = "f1r3fly.block-api.get-block", skip_all)]
    pub async fn get_block(engine_cell: &EngineCell, hash: &str) -> ApiErr<BlockInfo> {
        let error_message =
            "Could not get block, casper instance was not available yet.".to_string();

        async fn casper_response(casper: &dyn MultiParentCasper, hash: &str) -> ApiErr<BlockInfo> {
            if hash.len() < 6 {
                return Err(eyre::Report::new(InvalidHashError(format!(
                    "'{}' is not a valid block hash (minimum 6 hex characters)",
                    hash
                ))));
            }

            let padded_hash = pad_hex_string(hash);

            let hash_byte_string = hex::decode(&padded_hash).map_err(|_| {
                eyre::Report::new(InvalidHashError(format!(
                    "'{}' is not valid block hash",
                    hash
                )))
            })?;

            let get_block = async {
                let block_hash = prost::bytes::Bytes::from(hash_byte_string);
                casper
                    .block_store()
                    .get(&block_hash)
                    .map_err(|e| eyre::eyre!(e.to_string()))
            };

            let find_block = async {
                let dag = casper
                    .block_dag()
                    .await
                    .map_err(|e| eyre::eyre!(e.to_string()))?;
                match dag.find(hash).map_err(|e| eyre::eyre!(e.to_string()))? {
                    Some(block_hash) => casper
                        .block_store()
                        .get(&block_hash)
                        .map_err(|e| eyre::eyre!(e.to_string())),
                    None => Ok(None),
                }
            };

            let block_f = if hash.len() == 64 {
                get_block.await
            } else {
                find_block.await
            };

            let block = block_f?.ok_or_else(|| {
                eyre::Report::new(BlockNotFoundError {
                    hash: hash.to_string(),
                })
            })?;

            let dag = casper.block_dag().await?;
            if dag.contains(&block.block_hash) {
                let block_info = BlockAPI::get_full_block_info(casper, &block).await?;
                Ok(block_info)
            } else {
                Err(eyre::eyre!(
                    "Error: Block with hash {} received but not added yet",
                    hash
                ))
            }
        }

        let eng = engine_cell.get().await;

        if let Some(casper) = eng.with_casper() {
            casper_response(casper.as_ref(), hash).await
        } else {
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    async fn get_block_info_with_dag<M: MultiParentCasper + ?Sized, A: Sized + Send>(
        casper: &M,
        dag: &KeyValueDagRepresentation,
        block: &BlockMessage,
        constructor: fn(&BlockMessage, f32, bool) -> A,
    ) -> ApiErr<A> {
        let is_finalized = dag.is_finalized(&block.block_hash);

        let normalized_fault_tolerance = if is_finalized {
            if let Ok(Some(meta)) = dag.lookup(&block.block_hash) {
                meta.fault_tolerance_value
            } else {
                Self::fault_tolerance_or_unknown(dag, &block.block_hash).await?
            }
        } else {
            Self::fault_tolerance_or_unknown(dag, &block.block_hash).await?
        };

        let weights_map = proto_util::weight_map(block);
        let weights_u64: HashMap<Bytes, u64> = weights_map
            .into_iter()
            .map(|(k, v)| (k, v as u64))
            .collect();

        let initial_fault = casper.normalized_initial_fault(weights_u64)?;
        let fault_tolerance = crate::rust::safety::initial_fault::display_projection(
            normalized_fault_tolerance,
            initial_fault,
        );

        let block_info = constructor(block, fault_tolerance, is_finalized);
        Ok(block_info)
    }

    /// An oracle walk that reaches history this node does not hold (an LFS
    /// restore horizon) reads as unknown fault tolerance, never as an API
    /// failure.
    async fn fault_tolerance_or_unknown(
        dag: &KeyValueDagRepresentation,
        block_hash: &BlockHash,
    ) -> ApiErr<f32> {
        let safety_oracle = CliqueOracleImpl;
        match safety_oracle
            .normalized_fault_tolerance(dag, block_hash)
            .await
        {
            Ok(ft) => Ok(ft),
            Err(KvStoreError::MissingBlock { hash, .. }) => {
                tracing::debug!(
                    "fault tolerance unknown for {}: history below the restore \
                     horizon ({})",
                    PrettyPrinter::build_string_bytes(block_hash),
                    PrettyPrinter::build_string_bytes(&hash)
                );
                Ok(MIN_FAULT_TOLERANCE)
            }
            Err(err) => Err(err.into()),
        }
    }

    async fn get_block_info<M: MultiParentCasper + ?Sized, A: Sized + Send>(
        casper: &M,
        block: &BlockMessage,
        constructor: fn(&BlockMessage, f32, bool) -> A,
    ) -> ApiErr<A> {
        let dag = casper.block_dag().await?;
        Self::get_block_info_with_dag(casper, &dag, block, constructor).await
    }

    async fn get_full_block_info<M: MultiParentCasper + ?Sized>(
        casper: &M,
        block: &BlockMessage,
    ) -> ApiErr<BlockInfo> {
        Self::get_block_info(casper, block, Self::construct_block_info).await
    }

    pub async fn get_light_block_info(
        casper: &dyn MultiParentCasper,
        block: &BlockMessage,
    ) -> ApiErr<LightBlockInfo> {
        Self::get_block_info(casper, block, Self::construct_light_block_info).await
    }

    fn construct_block_info(
        block: &BlockMessage,
        fault_tolerance: f32,
        is_finalized: bool,
    ) -> BlockInfo {
        let light_block_info =
            Self::construct_light_block_info(block, fault_tolerance, is_finalized);
        let deploys = block
            .body
            .deploys
            .iter()
            .map(|processed_deploy| processed_deploy.to_deploy_info())
            .collect();

        BlockInfo {
            block_info: Some(light_block_info).into(),
            deploys,
        }
    }

    fn construct_light_block_info(
        block: &BlockMessage,
        fault_tolerance: f32,
        is_finalized: bool,
    ) -> LightBlockInfo {
        LightBlockInfo {
            block_hash: PrettyPrinter::build_string_no_limit(&block.block_hash),
            sender: PrettyPrinter::build_string_no_limit(&block.sender),
            seq_num: block.seq_num as i64,
            sig: PrettyPrinter::build_string_no_limit(&block.sig),
            sig_algorithm: block.sig_algorithm.clone(),
            shard_id: block.shard_id.clone(),
            extra_bytes: block.extra_bytes.clone(),
            version: block.header.version,
            timestamp: block.header.timestamp,
            header_extra_bytes: block.header.extra_bytes.clone(),
            parents_hash_list: block
                .header
                .parents_hash_list
                .iter()
                .map(|h| PrettyPrinter::build_string_no_limit(h))
                .collect(),
            block_number: block.body.state.block_number,
            pre_state_hash: PrettyPrinter::build_string_no_limit(&block.body.state.pre_state_hash),
            post_state_hash: PrettyPrinter::build_string_no_limit(
                &block.body.state.post_state_hash,
            ),
            body_extra_bytes: block.body.extra_bytes.clone(),
            bonds: block
                .body
                .state
                .bonds
                .iter()
                .map(proto_util::bond_to_bond_info)
                .collect(),
            block_size: block.to_proto().encode_to_vec().len().to_string(),
            deploy_count: block.body.deploys.len() as i32,
            fault_tolerance,
            justifications: block
                .justifications
                .iter()
                .map(proto_util::justification_to_justification_info)
                .collect(),
            rejected_deploys: block
                .body
                .rejected_deploys
                .iter()
                .map(|r| RejectedDeployInfo {
                    sig: PrettyPrinter::build_string_no_limit(&r.sig),
                })
                .collect(),
            is_finalized,
        }
    }

    pub fn preview_private_names(
        deployer: &ByteString,
        timestamp: i64,
        name_qty: i32,
    ) -> ApiErr<Vec<ByteString>> {
        let mut rand = Tools::unforgeable_name_rng(&PublicKey::from_bytes(deployer), timestamp);
        let safe_qty = name_qty.clamp(0, 1024) as usize;
        let ids: Vec<BlockHash> = (0..safe_qty)
            .map(|_| rand.next().into_iter().map(|b| b as u8).collect())
            .collect();
        Ok(ids.into_iter().map(|bytes| bytes.to_vec()).collect())
    }

    pub async fn last_finalized_block(engine_cell: &EngineCell) -> ApiErr<BlockInfo> {
        let error_message =
            "Could not get last finalized block, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            let dag = casper.block_dag().await?;
            let lfb_hash = dag.last_finalized_block();
            let last_finalized_block = casper.block_store().get(&lfb_hash)?.ok_or_else(|| {
                eyre::eyre!(
                    "Error: Failure to find last finalized block with hash: {}",
                    PrettyPrinter::build_string_no_limit(&lfb_hash)
                )
            })?;

            // Use the same FT computation path as get_block for consistency.
            // Reads cached FT from DAG metadata (populated at finalization time,
            // propagated upward by propagate_ft_to_finalized_blocks).
            Ok(Self::get_block_info_with_dag(
                casper.as_ref(),
                &dag,
                &last_finalized_block,
                Self::construct_block_info,
            )
            .await?)
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn is_finalized(engine_cell: &EngineCell, hash: &str) -> ApiErr<bool> {
        let error_message =
            "Could not check if block is finalized, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            let dag = casper.block_dag().await?;
            let padded_hash = pad_hex_string(hash);
            let given_block_hash = hex::decode(&padded_hash).map_err(|_| {
                eyre::Report::new(InvalidHashError(format!(
                    "'{}' is not valid block hash",
                    hash
                )))
            })?;
            let result = dag.is_finalized(&given_block_hash.into());
            Ok(result)
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    /// Query the finalization status of a deploy by its signature. Clients
    /// should prefer this over block-hash finalization polling: after the
    /// merge fix, a block can finalize while some of its deploys' effects
    /// were dropped during merge — polling by block hash returns a
    /// misleading `true`. Polling by deploy sig via this API correctly
    /// reports the effect's canonical-state presence.
    ///
    /// Thin wrapper around
    /// `deploy_finalization_status::resolve` that unwraps the engine cell.
    pub async fn deploy_finalization_status(
        engine_cell: &EngineCell,
        sig: &[u8],
    ) -> ApiErr<crate::rust::api::deploy_finalization_status::DeployFinalizationStatus> {
        Self::deploy_finalization_status_with_known_block(engine_cell, sig, None).await
    }

    pub async fn deploy_finalization_status_with_known_block(
        engine_cell: &EngineCell,
        sig: &[u8],
        known_block_hash: Option<&BlockHash>,
    ) -> ApiErr<crate::rust::api::deploy_finalization_status::DeployFinalizationStatus> {
        let error_message =
            "Could not compute deploy finalization status, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        let Some(casper) = eng.with_casper() else {
            tracing::warn!("{}", error_message);
            return Err(eyre::eyre!("Error: {}", error_message));
        };

        let dag = casper.block_dag().await?;
        // A pure LOOKUP over the deploy-lifecycle register: terminal
        // verdicts were determined at their threshold crossings by
        // `finality::deploy_lifecycle` and persisted write-once — no
        // per-query parameters.
        match crate::rust::api::deploy_finalization_status::resolve(
            &dag,
            casper.block_store(),
            sig,
            known_block_hash,
        ) {
            Ok(status) => Ok(status),
            Err(err) => {
                // Convert the known-block inconsistency (a caller-claimed
                // block whose body does not list the sig) to
                // `pending_unknown` so HTTP/gRPC callers see a tractable
                // response. Genuine I/O failures keep propagating.
                if err
                    .downcast_ref::<crate::rust::api::deploy_finalization_status::DeployFinalizationCorruption>()
                    .is_some()
                {
                    Ok(crate::rust::api::deploy_finalization_status::DeployFinalizationStatus::pending_unknown())
                } else {
                    Err(err)
                }
            }
        }
    }

    /// Bulk snapshot of pending deploys from both `deploy_storage` (fresh,
    /// not yet proposed) and `rejected_deploy_buffer` (recovering after a
    /// merge conflict). Each entry is paired with an `is_rejected` flag.
    ///
    /// When `deployer` is `Some`, only deploys signed by that public key
    /// are returned. The result is capped at
    /// [`pending_deploys::PENDING_DEPLOYS_MAX_RESULTS`] entries; the
    /// `total_available` field reports the count that matched before
    /// truncation, so callers can detect truncation by comparing
    /// `deploys.len() < total_available`.
    ///
    /// The queue is **node-local**: deploys never gossip, so an observer
    /// node always answers empty (it rejects `doDeploy`). For cross-node
    /// deploy status, use `deployFinalizationStatus` — it is DAG-derived
    /// and consistent across nodes. This API is for validator-side
    /// introspection of the local proposer pool.
    ///
    /// Returns an error on bootstrapping nodes where Casper is not yet
    /// initialised (`with_casper()` returns `None`).
    pub async fn list_pending_deploys(
        engine_cell: &EngineCell,
        deployer: Option<&[u8]>,
    ) -> ApiErr<crate::rust::api::pending_deploys::PendingDeploysSnapshot> {
        use crate::rust::api::pending_deploys::{
            PendingDeploysSnapshot, PENDING_DEPLOYS_MAX_RESULTS,
        };

        let error_message =
            "Could not list pending deploys, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        let Some(casper) = eng.with_casper() else {
            tracing::warn!("{}", error_message);
            return Err(eyre::eyre!("Error: {}", error_message));
        };

        let mut deploys = casper.list_pending_deploys().await?;

        if let Some(pk) = deployer {
            deploys.retain(|(d, _)| d.pk.bytes.as_ref() == pk);
        }

        // Deterministic ordering before cap truncation: by timestamp, then
        // by signature bytes. Makes the truncation result reproducible
        // across calls for the same queue state.
        deploys.sort_by(|(a, _), (b, _)| {
            a.data
                .time_stamp
                .cmp(&b.data.time_stamp)
                .then_with(|| a.sig.as_ref().cmp(b.sig.as_ref()))
        });

        let total_available = deploys.len() as u32;
        deploys.truncate(PENDING_DEPLOYS_MAX_RESULTS);

        Ok(PendingDeploysSnapshot {
            deploys,
            total_available,
        })
    }

    pub async fn bond_status(engine_cell: &EngineCell, public_key: &ByteString) -> ApiErr<bool> {
        let error_message =
            "Could not check if validator is bonded, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            let last_finalized_block = casper.last_finalized_block().await?;
            let runtime_manager = casper.runtime_manager();
            let post_state_hash = &last_finalized_block.body.state.post_state_hash;
            let bonds = runtime_manager.compute_bonds(post_state_hash).await?;
            let validator_bond_opt = bonds.iter().find(|bond| bond.validator == *public_key);
            Ok(validator_bond_opt.is_some())
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    /// Explore the data or continuation in the tuple space for specific blockHash
    ///
    /// - `term`: the term you want to explore in the request. Be sure the first `new` should be `return`
    /// - `block_hash`: the block hash you want to explore
    /// - `use_pre_state_hash`: Each block has preStateHash and postStateHash. If `use_pre_state_hash` is true, the explore
    ///   would try to execute on preState.
    pub async fn exploratory_deploy(
        engine_cell: &EngineCell,
        term: String,
        block_hash: Option<String>,
        use_pre_state_hash: bool,
        dev_mode: bool,
        deployer: Option<PublicKey>,
    ) -> ApiErr<(Vec<Par>, LightBlockInfo, u64)> {
        let error_message =
            "Could not execute exploratory deploy, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            let is_read_only = casper.get_validator().is_none();
            if is_read_only || dev_mode {
                let runtime_manager = casper.runtime_manager();
                let execution_budget = runtime_manager.exploratory_deploy_execution_timeout_value();
                let permit = runtime_manager
                    .try_acquire_exploratory_deploy_permit()
                    .ok_or_else(|| {
                        metrics::counter!(
                            "exploratory_deploy.rejected",
                            "source" => "casper"
                        )
                        .increment(1);
                        eyre::Report::new(ExploratoryDeployBusyError::with_budget(execution_budget))
                    })?;

                let (state_hash, target_block) = if block_hash.is_none() {
                    let lfb = casper.last_finalized_block().await?;
                    (proto_util::post_state_hash(&lfb), Some(lfb))
                } else {
                    // Specific block requested: use its post-state
                    let hash_str = block_hash.as_ref().unwrap();
                    let padded_hash = pad_hex_string(hash_str);
                    let hash_byte_string = hex::decode(&padded_hash).map_err(|_| {
                        eyre::Report::new(InvalidHashError(format!(
                            "Input hash value is not valid hex string: {}",
                            hash_str
                        )))
                    })?;
                    let block_opt = casper.block_store().get(&hash_byte_string.into())?;

                    match block_opt {
                        Some(b) => {
                            let state = if use_pre_state_hash {
                                proto_util::pre_state_hash(&b)
                            } else {
                                proto_util::post_state_hash(&b)
                            };
                            (state, Some(b))
                        }
                        None => {
                            return Err(eyre::Report::new(BlockNotFoundError {
                                hash: hash_str.to_string(),
                            }));
                        }
                    }
                };

                match target_block {
                    Some(b) => {
                        let timeout = execution_budget;
                        let outcome =
                            Arc::new(AtomicU8::new(ExploratoryDeployOutcome::Failed as u8));
                        let task_outcome = outcome.clone();
                        let task_runtime_manager = runtime_manager.clone();
                        let task = tokio::spawn(async move {
                            let _permit = permit;
                            let _metrics = ExploratoryDeployMetrics::new(task_outcome.clone());
                            let result = task_runtime_manager
                                .play_exploratory_deploy(term, &state_hash, deployer)
                                .await;
                            if result.is_ok() {
                                task_outcome.store(
                                    ExploratoryDeployOutcome::Completed as u8,
                                    Ordering::Relaxed,
                                );
                            }
                            result
                        });

                        let (res, cost) =
                            match await_exploratory_deploy_task(task, timeout, outcome).await {
                                Ok(result) => result?,
                                Err(ExploratoryDeployTaskError::Join(error)) => {
                                    return Err(eyre::eyre!(
                                        "Exploratory query task failed: {}",
                                        error
                                    ));
                                }
                                Err(ExploratoryDeployTaskError::Timeout) => {
                                    return Err(eyre::Report::new(ExploratoryDeployTimeoutError {
                                        timeout_ms: u64::try_from(timeout.as_millis())
                                            .unwrap_or(u64::MAX),
                                    }));
                                }
                            };
                        let light_block_info =
                            Self::get_light_block_info(casper.as_ref(), &b).await?;
                        Ok((res, light_block_info, cost))
                    }
                    None => Err(eyre::eyre!(
                        "target block unexpectedly absent from block store (internal inconsistency)"
                    )),
                }
            } else {
                Err(eyre::Report::new(ExploratoryDeployReadOnlyError))
            }
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn get_latest_message(engine_cell: &EngineCell) -> ApiErr<BlockMetadata> {
        let error_message = "Could not get latest message, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            let validator_opt = casper.get_validator();
            let validator = validator_opt
                .ok_or_else(|| eyre::Report::new(LatestBlockMessageError::NodeReadOnlyError))?;
            let dag = casper.block_dag().await?;
            let latest_message_opt =
                dag.latest_message(&validator.public_key.bytes.clone().into())?;
            let latest_message = latest_message_opt
                .ok_or_else(|| eyre::Report::new(LatestBlockMessageError::NoBlockMessageError))?;
            Ok(latest_message)
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }

    pub async fn get_data_at_par(
        engine_cell: &EngineCell,
        par: &Par,
        block_hash: String,
        use_pre_state_hash: bool,
    ) -> ApiErr<(Vec<Par>, LightBlockInfo)> {
        async fn casper_response(
            casper: &dyn MultiParentCasper,
            par: &Par,
            block_hash: &str,
            use_pre_state_hash: bool,
        ) -> ApiErr<(Vec<Par>, LightBlockInfo)> {
            let padded_hash = pad_hex_string(block_hash);
            let hash_bytes = hex::decode(&padded_hash).map_err(|_| {
                eyre::Report::new(InvalidHashError(format!(
                    "'{}' is not valid block hash",
                    block_hash
                )))
            })?;
            let block_hash_bytes: BlockHash = hash_bytes.into();
            let block = casper
                .block_store()
                .get(&block_hash_bytes)
                .map_err(|e| eyre::eyre!(e.to_string()))?
                .ok_or_else(|| {
                    eyre::Report::new(BlockNotFoundError {
                        hash: block_hash.to_string(),
                    })
                })?;
            let sorted_par = ParSortMatcher::sort_match(par).term;
            let runtime_manager = casper.runtime_manager();
            let data = BlockAPI::get_data_with_block_info(
                casper,
                runtime_manager,
                &sorted_par,
                &block,
                use_pre_state_hash,
            )
            .await?;
            if let Some(data_with_block_info) = data {
                Ok((
                    data_with_block_info.post_block_data,
                    data_with_block_info.block.unwrap_or_default(),
                ))
            } else {
                let block_info = BlockAPI::get_light_block_info(casper, &block).await?;
                Ok((vec![], block_info))
            }
        }

        let error_message = "Could not get data at par, casper instance was not available yet.";
        let eng = engine_cell.get().await;
        if let Some(casper) = eng.with_casper() {
            casper_response(casper.as_ref(), par, &block_hash, use_pre_state_hash).await
        } else {
            tracing::warn!("{}", error_message);
            Err(eyre::eyre!("Error: {}", error_message))
        }
    }
}

#[cfg(test)]
mod resting_listening_tests;

#[cfg(test)]
mod tests {
    use std::future::pending;
    use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::Semaphore;

    use super::{
        await_exploratory_deploy_task, decode_offered_submission, deploy_is_block_expired,
        ExploratoryDeployOutcome, ExploratoryDeployTaskError,
    };

    #[test]
    fn offered_ingress_rejects_wrong_format_and_oversized_wire_before_admission() {
        let legacy = models::casper::DeployDataProto::default();
        assert!(decode_offered_submission(legacy.clone(), "test")
            .unwrap_err()
            .to_string()
            .contains("offered-funded authorization format"));
        let mut oversized = legacy;
        oversized.term = "x".repeat(
            models::rust::cost_protocol_limits::offered_funded_v6_limits()
                .envelope
                .payload
                .deploy_bytes
                + 1,
        );
        assert!(decode_offered_submission(oversized, "test")
            .unwrap_err()
            .to_string()
            .contains("syntax limit"));
    }

    struct DropSignal(Arc<AtomicBool>);

    impl Drop for DropSignal {
        fn drop(&mut self) { self.0.store(true, Ordering::Relaxed); }
    }

    #[tokio::test]
    async fn exploratory_timeout_aborts_and_joins_before_releasing_capacity() {
        let semaphore = Arc::new(Semaphore::new(1));
        let permit = semaphore.clone().try_acquire_owned().unwrap();
        let dropped = Arc::new(AtomicBool::new(false));
        let task_dropped = dropped.clone();
        let task = tokio::spawn(async move {
            let _permit = permit;
            let _drop_signal = DropSignal(task_dropped);
            pending::<()>().await;
        });
        let outcome = Arc::new(AtomicU8::new(ExploratoryDeployOutcome::Failed as u8));

        let result =
            await_exploratory_deploy_task(task, Duration::from_millis(10), outcome.clone()).await;

        assert!(matches!(result, Err(ExploratoryDeployTaskError::Timeout)));
        assert!(dropped.load(Ordering::Relaxed));
        assert_eq!(
            outcome.load(Ordering::Relaxed),
            ExploratoryDeployOutcome::TimedOut as u8
        );
        assert!(semaphore.try_acquire_owned().is_ok());
    }

    #[test]
    fn block_expiration_matches_proposer_window() {
        assert!(deploy_is_block_expired(0, 50, 50).unwrap());
        assert!(!deploy_is_block_expired(1, 50, 50).unwrap());
        assert!(!deploy_is_block_expired(0, 49, 50).unwrap());
    }
}
