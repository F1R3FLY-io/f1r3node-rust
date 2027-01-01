use std::sync::Arc;
use std::time::{Duration, Instant};

/// A /status response slower than this is logged as a warning, in both the
/// handler and the underlying API.
pub(crate) const STATUS_SLOW_THRESHOLD: Duration = Duration::from_millis(500);

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts, Path, Query, Request, State};
use axum::http::request::Parts;
use axum::http::{header, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use casper::rust::api::block_api::{
    BlockNotFoundError, BlockPrunedError, BlockUnavailableError, DeployExpiredError,
    DeployNotFoundError, DeployValidationError, ExploratoryDeployReadOnlyError,
    ExploratoryDeployRejection, InvalidHashError, InvalidPublicKeyError, LatestBlockMessageError,
    NoNewDeploysError, ProposeReadOnlyError, ProposeRefusal, ProposeRefusedError, PrunedStateError,
    ValidatorNotBondedError,
};
use casper::rust::api::block_report_api::BlockReportAPI;
use casper::rust::blocks::proposer::propose_result::NotReadyReason;
use casper::rust::casper::DeployError;
use casper::rust::errors::CasperError;
use comm::rust::discovery::node_discovery::NodeDiscovery;
use comm::rust::rp::connect::ConnectionsCell;
use models::rust::deploy_request::DeployRequest;
use rholang::rust::interpreter::errors::InterpreterError;
use serde::Serialize;
use serde_json::json;
use shared::rust::shared::f1r3fly_events::{EventStream, StartupBuffer};
use tracing::warn;
use utoipa::ToSchema;

use crate::rust::api::admin_web_api::AdminWebApi;
use crate::rust::api::serde_types::block_info::BlockInfoSerde;
use crate::rust::api::web_api::{
    ExploreDeployRequest, OfferedReceiptResponse, RhoDataResponse, SimpleExploreDeployRequest,
    ViewMode, WebApi,
};
use crate::rust::api::{DeployIngressBusy, DeployRequestLimiter, DeployRequestPermit};

#[derive(Clone)]
pub struct AppState {
    deploy_limiter: DeployRequestLimiter,
    pub admin_web_api: Arc<dyn AdminWebApi + Send + Sync + 'static>,
    pub web_api: Arc<dyn WebApi + Send + Sync + 'static>,
    pub block_report_api: Arc<BlockReportAPI>,
    pub rp_conf_cell: comm::rust::rp::rp_conf::RPConfCell,
    pub connections_cell: Arc<ConnectionsCell>,
    pub node_discovery: Arc<dyn NodeDiscovery + Send + Sync + 'static>,
    pub event_stream: Arc<EventStream>,
    pub startup_events: StartupBuffer,
}

impl AppState {
    pub fn new(
        admin_web_api: Arc<dyn AdminWebApi + Send + Sync + 'static>,
        web_api: Arc<dyn WebApi + Send + Sync + 'static>,
        block_report_api: Arc<BlockReportAPI>,
        rp_conf_cell: comm::rust::rp::rp_conf::RPConfCell,
        connections_cell: Arc<ConnectionsCell>,
        node_discovery: Arc<dyn NodeDiscovery + Send + Sync + 'static>,
        event_consumer: Arc<EventStream>,
        startup_events: StartupBuffer,
    ) -> Self {
        Self {
            deploy_limiter: DeployRequestLimiter::default(),
            admin_web_api,
            web_api,
            block_report_api,
            rp_conf_cell,
            connections_cell,
            node_discovery,
            event_stream: event_consumer,
            startup_events,
        }
    }

    pub(crate) fn with_deploy_limiter(mut self, limiter: DeployRequestLimiter) -> Self {
        self.deploy_limiter = limiter;
        self
    }
}

/// Structured error response returned by all API endpoints on failure.
/// Every non-2xx response body conforms to this schema.
#[derive(Debug, Serialize, ToSchema)]
pub struct ApiErrorResponse {
    /// Machine-readable error kind. Stable across node versions — safe to switch on in client code.
    ///
    /// **400 Bad Request:**
    /// `invalid_request_body`, `invalid_path_parameter`, `invalid_query_parameter`,
    /// `invalid_hash`, `illegal_argument`, `rholang_bad_term`,
    /// `readonly_node_required`, `deploy_expired`, `invalid_deploy_window`
    ///
    /// **404 Not Found:**
    /// `deploy_not_found`, `block_not_found`, `endpoint_not_found`
    ///
    /// **405 Method Not Allowed:**
    /// `method_not_allowed`
    ///
    /// **410 Gone:**
    /// `block_pruned` — the block was once held by this node and the
    /// retention sweep has advanced past its height, so the body has
    /// been deleted. Permanent on this node; consult an archive.
    ///
    /// `pruned_state` — a state-reading endpoint
    /// (`/explore-deploy`, `/explore-deploy-by-block-hash`,
    /// `/data-at-name-by-block-hash`) was asked to resolve the state at
    /// a target whose rspace history has been swept past this node's
    /// retention floor. The response body is a [`PrunedStateErrorResponse`]
    /// carrying `target_block_hash`, `target_block_height`, and
    /// `retention_floor` — the same fields the gRPC `pruned` oneof arm
    /// carries. Permanent on this node; consult an archive.
    ///
    /// **413 Payload Too Large:**
    /// `deploy_too_large`
    ///
    /// **415 Unsupported Media Type:**
    /// `invalid_request_body`
    ///
    /// **422 Unprocessable Entity:**
    /// `invalid_request_body`, `out_of_phlogistons`, `user_abort`,
    /// `rholang_execution_error`, `aggregate_error`
    ///
    /// **409 Conflict:**
    /// `no_new_deploys`, `duplicate_deploy`, `not_ready` with reason
    /// `foreign_signer` (body: [`NotReadyErrorResponse`])
    ///
    /// **500 Internal Server Error:**
    /// `interpreter_internal_error`, `signing_error`, `replay_failure`,
    /// `kv_store_error`, `history_error`, `system_runtime_error`,
    /// `stream_error`, `lock_error`, `other_error`, `unknown_error`
    ///
    /// **502 Bad Gateway:**
    /// `comm_error`, `external_service_error`
    ///
    /// **503 Service Unavailable:**
    /// `observer_busy`, `deploy_pool_full` — carry `Retry-After`; `deploy_pool_busy`,
    /// `deploy_admission_busy`, `validator_not_bonded`,
    /// `block_unavailable` — the DAG knows the hash but the body is
    /// not in the store and the retention sweep has not advanced past
    /// its height (LFS backfill horizon, pending-body race). Retry
    /// may succeed. `not_ready` — the node may not sign a block yet; the
    /// body is a [`NotReadyErrorResponse`] naming the reason.
    ///
    /// **504 Gateway Timeout:**
    /// `exploratory_timeout`
    pub error: String,
    /// Human-readable description of the error.
    pub message: String,
}

/// 410 Gone body for the state-reader endpoints when the target block's
/// rspace history has been swept past this node's retention floor. The
/// `target_block_hash`, `target_block_height`, and `retention_floor`
/// fields mirror the gRPC `PrunedStateInfo` oneof arm so a client
/// walking both surfaces can parse the same shape. `error` is always
/// `pruned_state`; `message` is the human-readable summary.
#[derive(Debug, Serialize, ToSchema)]
pub struct PrunedStateErrorResponse {
    /// Machine-readable error kind; always `pruned_state` for this body.
    pub error: String,
    /// Human-readable description of the pruning.
    pub message: String,
    /// Hex-encoded hash of the block whose state the reader was asked
    /// for. Matches the hex encoding used elsewhere in the web API.
    pub target_block_hash: String,
    /// Height of the target block when it was retained; sourced from the
    /// DAG metadata index, which is not swept.
    pub target_block_height: i64,
    /// The node's current rspace-history retention floor. The target
    /// block's height is strictly less than this value.
    pub retention_floor: i64,
}
const DEPLOY_POOL_FULL_RETRY_AFTER_SECS: u64 = 5;

/// Body of a `not_ready` propose refusal: the node may not sign a block yet.
/// 503 while it catches up; 409 for `foreign_signer`.
#[derive(Debug, Serialize, ToSchema)]
pub struct NotReadyErrorResponse {
    /// Machine-readable error kind; always `not_ready` for this body.
    pub error: String,
    /// Human-readable description, naming what the node waits on.
    pub message: String,
    /// Why the node may not sign yet: `history_incomplete`,
    /// `behind_network`, `own_block_pending`, `recovering` or `foreign_signer`.
    pub reason: String,
}

pub struct AppError(pub eyre::Error);

// Tell axum how to convert `AppError` into a response.
impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        // Issue #1165: a `PrunedStateError` carries three typed fields
        // (target hash, target height, retention floor) that the generic
        // `{error, message}` envelope would flatten into prose. The gRPC
        // path routes the same case to a `PrunedStateInfo` oneof arm;
        // the HTTP path emits 410 Gone with a body carrying the same
        // fields so a client walking either surface can reuse one parser.
        if let Some(response) = render_pruned_state(&self.0) {
            tracing::debug!("API error: {:#}", self.0);
            return response;
        }
        if let Some(response) = render_not_ready(&self.0) {
            tracing::debug!("API error: {:#}", self.0);
            return response;
        }

        let (status, error_kind, message) = classify_error(&self.0);

        if status.is_server_error() {
            tracing::warn!("API error: {:#}", self.0);
        } else {
            tracing::debug!("API error: {:#}", self.0);
        }

        let retry_after = retry_after_secs(&self.0);

        let mut response = (
            status,
            Json(ApiErrorResponse {
                error: error_kind.to_string(),
                message,
            }),
        )
            .into_response();

        if self.0.chain().any(|cause| {
            matches!(
                cause.downcast_ref::<DeployError>(),
                Some(DeployError::PhloLimitAboveCap { .. })
            )
        }) {
            response.headers_mut().insert(
                "x-deploy-refusal",
                HeaderValue::from_static("phlo_limit_above_cap"),
            );
        }

        if let Some(secs) = retry_after {
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from(secs));
        }

        response
    }
}

/// Status of a `not_ready` refusal: the node is catching up and a retry can
/// succeed, except when another process signs with its key, which only an
/// operator can resolve.
fn not_ready_status(reason: NotReadyReason) -> StatusCode {
    match reason {
        NotReadyReason::ForeignSigner => StatusCode::CONFLICT,
        NotReadyReason::HistoryIncomplete
        | NotReadyReason::BehindNetwork { .. }
        | NotReadyReason::OwnBlockPending
        | NotReadyReason::Recovering => StatusCode::SERVICE_UNAVAILABLE,
    }
}

/// Walk the error chain for a `not_ready` propose refusal and build its body,
/// which names the reason. Returns `None` for every other error.
fn render_not_ready(err: &eyre::Error) -> Option<Response> {
    let reason = err.chain().find_map(|cause| {
        match cause.downcast_ref::<ProposeRefusedError>()?.refusal {
            ProposeRefusal::NotReady(reason) => Some(reason),
            _ => None,
        }
    })?;
    let body = NotReadyErrorResponse {
        error: "not_ready".to_string(),
        message: err.to_string(),
        reason: reason.as_str().to_string(),
    };
    Some((not_ready_status(reason), Json(body)).into_response())
}

/// Walk the error chain for a [`PrunedStateError`] and build its typed
/// 410 Gone body. Returns `None` for every other error so the generic
/// classifier keeps responsibility for the remaining HTTP mapping.
/// Mirrors `classify_pruned_state` in the gRPC service so both surfaces
/// pull from the same chain position.
fn render_pruned_state(err: &eyre::Error) -> Option<Response> {
    let pruned = err
        .chain()
        .find_map(|cause| cause.downcast_ref::<PrunedStateError>())?;
    let body = PrunedStateErrorResponse {
        error: "pruned_state".to_string(),
        message: err.to_string(),
        target_block_hash: hex::encode(&pruned.target_block_hash),
        target_block_height: pruned.target_block_height,
        retention_floor: pruned.retention_floor,
    };
    Some((StatusCode::GONE, Json(body)).into_response())
}

/// `Retry-After` hint for the rejections that carry one. Read from the error
/// variant rather than recomputed from the rendered message, so the header and
/// the body cannot disagree.
fn retry_after_secs(err: &eyre::Error) -> Option<u64> {
    if err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<DeployError>(),
            Some(DeployError::PoolFull { .. })
        )
    }) {
        return Some(DEPLOY_POOL_FULL_RETRY_AFTER_SECS);
    }
    match ExploratoryDeployRejection::classify(err) {
        Some(ExploratoryDeployRejection::Busy { retry_after_secs }) => Some(retry_after_secs),
        Some(ExploratoryDeployRejection::Timeout { .. }) | None => None,
    }
}

impl<E> From<E> for AppError
where E: Into<eyre::Error>
{
    fn from(err: E) -> Self { Self(err.into()) }
}

/// Json extractor that returns rejection errors as JSON instead of plain text
pub struct AppJson<T>(pub T);

pub struct DeployJson(pub DeployRequest, pub(crate) DeployRequestPermit);

impl FromRequest<AppState> for DeployJson {
    type Rejection = Response;

    async fn from_request(request: Request, state: &AppState) -> Result<Self, Self::Rejection> {
        let permit = state
            .deploy_limiter
            .try_acquire()
            .map_err(|error| AppError(error.into()).into_response())?;
        if !state.deploy_limiter.is_limited() {
            return AppJson::<DeployRequest>::from_request(request, &())
                .await
                .map(|AppJson(value)| Self(value, permit));
        }
        offload(move || async move {
            let parsed = AppJson::<DeployRequest>::from_request(request, &()).await;
            Ok(parsed.map(|AppJson(value)| Self(value, permit)))
        })
        .await
        .map_err(|error| AppError(error).into_response())?
    }
}

impl<T, S> FromRequest<S> for AppJson<T>
where
    Json<T>: FromRequest<S, Rejection = JsonRejection>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request(req: Request, state: &S) -> Result<Self, Self::Rejection> {
        match Json::<T>::from_request(req, state).await {
            Ok(Json(value)) => Ok(AppJson(value)),
            Err(rejection) => Err((
                rejection.status(),
                Json(json!({
                    "error": "invalid_request_body",
                    "message": rejection.body_text(),
                })),
            )
                .into_response()),
        }
    }
}

/// Path extractor that returns rejection errors as JSON instead of plain text
pub struct AppPath<T>(pub T);

impl<T, S> FromRequestParts<S> for AppPath<T>
where
    Path<T>: FromRequestParts<S, Rejection = PathRejection>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Path::<T>::from_request_parts(parts, state).await {
            Ok(Path(value)) => Ok(AppPath(value)),
            Err(rejection) => Err((
                rejection.status(),
                Json(json!({
                    "error": "invalid_path_parameter",
                    "message": rejection.body_text(),
                })),
            )
                .into_response()),
        }
    }
}

/// Query extractor that returns rejection errors as JSON instead of plain text
pub struct AppQuery<T>(pub T);

impl<T, S> FromRequestParts<S> for AppQuery<T>
where
    Query<T>: FromRequestParts<S, Rejection = QueryRejection>,
    S: Send + Sync,
{
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, state: &S) -> Result<Self, Self::Rejection> {
        match Query::<T>::from_request_parts(parts, state).await {
            Ok(Query(value)) => Ok(AppQuery(value)),
            Err(rejection) => Err((
                rejection.status(),
                Json(json!({
                    "error": "invalid_query_parameter",
                    "message": rejection.body_text(),
                })),
            )
                .into_response()),
        }
    }
}

fn classify_error(err: &eyre::Error) -> (StatusCode, &'static str, String) {
    for cause in err.chain() {
        if let Some(rejection) = ExploratoryDeployRejection::from_cause(cause) {
            let (status, kind) = match rejection {
                ExploratoryDeployRejection::Busy { .. } => {
                    (StatusCode::SERVICE_UNAVAILABLE, "observer_busy")
                }
                ExploratoryDeployRejection::Timeout { .. } => {
                    (StatusCode::GATEWAY_TIMEOUT, "exploratory_timeout")
                }
            };
            return (status, kind, cause.to_string());
        }
        if let Some(ce) = cause.downcast_ref::<CasperError>() {
            return classify_casper_error(ce);
        }
        match cause.downcast_ref::<DeployError>() {
            Some(DeployError::ParsingError(_)) => {
                return (
                    StatusCode::BAD_REQUEST,
                    "rholang_bad_term",
                    cause.to_string(),
                );
            }
            Some(DeployError::DuplicateDeploy(_)) => {
                return (StatusCode::CONFLICT, "duplicate_deploy", cause.to_string());
            }
            Some(DeployError::Evicted) => {
                return (StatusCode::GONE, "deploy_evicted", cause.to_string());
            }
            Some(DeployError::SeedReuse(_)) => {
                return (StatusCode::CONFLICT, "seed_reuse", cause.to_string());
            }
            Some(DeployError::PhloLimitAboveCap { .. }) => {
                return (
                    StatusCode::BAD_REQUEST,
                    "illegal_argument",
                    cause.to_string(),
                );
            }
            _ => {}
        }
        if cause.downcast_ref::<DeployExpiredError>().is_some() {
            return (StatusCode::BAD_REQUEST, "deploy_expired", cause.to_string());
        }
        if let Some(DeployError::InvalidFreshness) = cause.downcast_ref::<DeployError>() {
            return (
                StatusCode::BAD_REQUEST,
                "invalid_deploy_window",
                cause.to_string(),
            );
        }
        if matches!(
            cause.downcast_ref::<DeployError>(),
            Some(DeployError::PoolBusy { .. } | DeployError::PoolStorageFull)
        ) {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "deploy_pool_busy",
                cause.to_string(),
            );
        }
        if let Some(DeployError::RecordTooLarge { .. }) = cause.downcast_ref::<DeployError>() {
            return (
                StatusCode::PAYLOAD_TOO_LARGE,
                "deploy_too_large",
                cause.to_string(),
            );
        }
        if let Some(DeployError::AdmissionBusy) = cause.downcast_ref::<DeployError>() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "deploy_admission_busy",
                cause.to_string(),
            );
        }
        if cause.downcast_ref::<DeployIngressBusy>().is_some() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "deploy_admission_busy",
                cause.to_string(),
            );
        }
        if let Some(DeployError::PoolFull { .. }) = cause.downcast_ref::<DeployError>() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "deploy_pool_full",
                cause.to_string(),
            );
        }
        if cause.downcast_ref::<DeployNotFoundError>().is_some() {
            return (StatusCode::NOT_FOUND, "deploy_not_found", cause.to_string());
        }
        if cause.downcast_ref::<BlockNotFoundError>().is_some() {
            return (StatusCode::NOT_FOUND, "block_not_found", cause.to_string());
        }
        // `block_pruned` is distinct from `block_not_found`: the node knew
        // the block at some point but has since deleted it under the #923
        // retention sweep. HTTP 410 Gone carries exactly this meaning
        // ("resource was intentionally removed, consult an archive"), and
        // the typed body lets consumers walk /reporting/trace and tell a
        // deleted block apart from a gap.
        if cause.downcast_ref::<BlockPrunedError>().is_some() {
            return (StatusCode::GONE, "block_pruned", cause.to_string());
        }
        // `block_unavailable` is the retry-eligible cousin of
        // `block_pruned` (#1087): the DAG metadata lists the hash but
        // the body is not in the store AND the retention sweep has not
        // yet advanced past this height. Causes include LFS-restore
        // backfill horizons, pending-body races, or storage
        // inconsistency. HTTP 503 Service Unavailable signals a
        // retry-eligible miss rather than a permanent gap.
        if cause.downcast_ref::<BlockUnavailableError>().is_some() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "block_unavailable",
                cause.to_string(),
            );
        }
        if cause.downcast_ref::<InvalidHashError>().is_some() {
            return (StatusCode::BAD_REQUEST, "invalid_hash", cause.to_string());
        }
        if cause
            .downcast_ref::<ExploratoryDeployReadOnlyError>()
            .is_some()
        {
            return (
                StatusCode::BAD_REQUEST,
                "readonly_node_required",
                cause.to_string(),
            );
        }
        if cause.downcast_ref::<InvalidPublicKeyError>().is_some() {
            return (
                StatusCode::BAD_REQUEST,
                "illegal_argument",
                cause.to_string(),
            );
        }
        if let Some(e) = cause.downcast_ref::<LatestBlockMessageError>() {
            return match e {
                LatestBlockMessageError::NodeReadOnlyError => (
                    StatusCode::BAD_REQUEST,
                    "validator_node_required",
                    cause.to_string(),
                ),
                LatestBlockMessageError::NoBlockMessageError => {
                    (StatusCode::NOT_FOUND, "block_not_found", cause.to_string())
                }
            };
        }
        if cause.downcast_ref::<DeployValidationError>().is_some() {
            return (
                StatusCode::BAD_REQUEST,
                "illegal_argument",
                cause.to_string(),
            );
        }
        if cause.downcast_ref::<ValidatorNotBondedError>().is_some() {
            return (
                StatusCode::SERVICE_UNAVAILABLE,
                "validator_not_bonded",
                cause.to_string(),
            );
        }
        if cause.downcast_ref::<ProposeReadOnlyError>().is_some() {
            return (
                StatusCode::BAD_REQUEST,
                "readonly_node_required",
                cause.to_string(),
            );
        }
        if cause.downcast_ref::<NoNewDeploysError>().is_some() {
            return (StatusCode::CONFLICT, "no_new_deploys", cause.to_string());
        }
        if let Some(e) = cause.downcast_ref::<ProposeRefusedError>() {
            let (status, kind) = match e.refusal {
                ProposeRefusal::NotBonded => (StatusCode::CONFLICT, "validator_not_bonded"),
                ProposeRefusal::NotEnoughNewBlocks => {
                    (StatusCode::CONFLICT, "not_enough_new_blocks")
                }
                ProposeRefusal::TooFarAheadOfLastFinalized => {
                    (StatusCode::CONFLICT, "too_far_ahead_of_finalized")
                }
                ProposeRefusal::NotReady(reason) => (not_ready_status(reason), "not_ready"),
                ProposeRefusal::MissingBlock => (StatusCode::SERVICE_UNAVAILABLE, "missing_block"),
                ProposeRefusal::FloorDistanceHold => {
                    (StatusCode::SERVICE_UNAVAILABLE, "floor_distance_hold")
                }
            };
            return (status, kind, cause.to_string());
        }
    }

    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "unknown_error",
        err.to_string(),
    )
}

fn classify_casper_error(err: &CasperError) -> (StatusCode, &'static str, String) {
    use CasperError::*;
    use StatusCode as S;

    let internal = |kind| (S::INTERNAL_SERVER_ERROR, kind, err.to_string());

    match err {
        InterpreterError(ie) => classify_interpreter_error(ie),

        CommError(_) => (S::BAD_GATEWAY, "comm_error", err.to_string()),

        SlashAuth(_) => (S::FORBIDDEN, "slash_auth_error", err.to_string()),

        // The node is answering about history it does not have, not failing:
        // a node restored from a sync anchor is still filling in below it, and
        // the same request may succeed once it has. 503 tells the caller to
        // retry; the 500 class would say the node is broken.
        BlockNotHeld(..) => (S::SERVICE_UNAVAILABLE, "block_not_held", err.to_string()),

        // A hold until finality advances, not a node fault.
        FloorDistanceExceeded { .. } => (
            S::SERVICE_UNAVAILABLE,
            "floor_distance_hold",
            err.to_string(),
        ),

        SigningError(_) => internal("signing_error"),
        SigningRecord(_) => internal("signing_record_error"),
        // Issue #1256: an exhausted LMDB env is retryable, not a node fault.
        // A full deploy pool surfaces via `DeployError::PoolStorageFull`; this
        // arm catches `MapFull` leaking from other KV paths and gives clients
        // the same retry signal.
        KvStoreError(shared::rust::store::key_value_store::KvStoreError::MapFull) => {
            (S::SERVICE_UNAVAILABLE, "deploy_pool_busy", err.to_string())
        }
        KvStoreError(_) => internal("kv_store_error"),
        HistoryError(_) => internal("history_error"),
        RuntimeError(_) | PrunedStatePath(_) => internal("runtime_error"),
        SystemRuntimeError(_) => internal("system_runtime_error"),
        ReplayFailure(_) => internal("replay_failure"),
        StreamError(_) => internal("stream_error"),
        LockError(_) => internal("lock_error"),
        IncompatibleFinalizedFork(_) => internal("incompatible_finalized_fork"),
        Other(_) => internal("other_error"),
    }
}

fn classify_interpreter_error(ie: &InterpreterError) -> (StatusCode, &'static str, String) {
    use InterpreterError::*;
    use StatusCode as S;

    match ie {
        // === 400 Bad Request — term rejected before execution ===
        SyntaxError(_)
        | LexerError(_)
        | ParserError(_)
        | MixedJoinBindKinds { .. }
        | NormalizerError(_)
        | UnrecognizedNormalizerError(_)
        | TopLevelWildcardsNotAllowedError(_)
        | TopLevelFreeVariablesNotAllowedError(_)
        | TopLevelLogicalConnectivesNotAllowedError(_)
        | UnexpectedProcContext { .. }
        | UnexpectedReuseOfProcContextFree { .. }
        | UnexpectedNameContext { .. }
        | UnexpectedReuseOfNameContextFree { .. }
        | UnboundVariableRefSpan { .. }
        | UnboundVariableRefPos { .. }
        | ReceiveOnSameChannelsError { .. }
        | PatternReceiveError(_)
        | UnexpectedBundleContent(_) => (S::BAD_REQUEST, "rholang_bad_term", ie.to_string()),

        // Bad arguments to a system process (e.g. rho:io:stdout) — client error
        IllegalArgumentError(_) => (S::BAD_REQUEST, "illegal_argument", ie.to_string()),

        // === 422 Unprocessable Entity — term valid, execution failed ===
        OutOfPhlogistonsError => (
            S::UNPROCESSABLE_ENTITY,
            "out_of_phlogistons",
            ie.to_string(),
        ),
        NestingLimitExceeded { .. } => (
            S::UNPROCESSABLE_ENTITY,
            "nesting_limit_exceeded",
            ie.to_string(),
        ),
        HostWorkRejected => (
            S::UNPROCESSABLE_ENTITY,
            "host_work_rejected",
            ie.to_string(),
        ),
        FiringExhausted => (S::UNPROCESSABLE_ENTITY, "firing_exhausted", ie.to_string()),
        UserAbortError => (S::UNPROCESSABLE_ENTITY, "user_abort", ie.to_string()),

        ReduceError(_)
        | BitmaskBitsCleared { .. }
        | IfConditionTypeError { .. }
        | UnknownUrnError { .. }
        | MethodNotDefined { .. }
        | MethodArgumentNumberMismatch { .. }
        | OperatorNotDefined { .. }
        | OperatorExpectedError { .. }
        | SubstituteError(_)
        | SortMatchError(_) => (
            S::UNPROCESSABLE_ENTITY,
            "rholang_execution_error",
            ie.to_string(),
        ),

        // === 500 Internal Server Error — node-side problem ===
        BugFoundError(_)
        | RSpaceError(_)
        | SetupError(_)
        | IoError(_)
        | UndefinedRequiredProtobufFieldError(_)
        | EncodeError(_)
        | DecodeError(_)
        | CanNotReplayFailedNonDeterministicProcess
        | UnrecognizedInterpreterError(_) => (
            S::INTERNAL_SERVER_ERROR,
            "interpreter_internal_error",
            ie.to_string(),
        ),

        // === 502 Bad Gateway — upstream non-deterministic service failure ===
        OpenAIError(_)
        | OllamaError(_)
        | ChromaDBError(_)
        | NonDeterministicProcessFailure { .. }
        | ProduceFailureWithOutput { .. } => {
            (S::BAD_GATEWAY, "external_service_error", ie.to_string())
        }

        AggregateError { interpreter_errors } => {
            let msg = interpreter_errors
                .iter()
                .map(|e| e.to_string())
                .collect::<Vec<_>>()
                .join("; ");
            (S::UNPROCESSABLE_ENTITY, "aggregate_error", msg)
        }
    }
}

#[utoipa::path(
    get,
    path = "/status",
    responses(
        (status = 200, description = "Node status and connectivity information"),
        (status = 500, description = "Node is unable to report status", body = ApiErrorResponse),
    ),
    tag = "Status"
)]
pub async fn status_handler(State(app_state): State<AppState>) -> Response {
    let started = Instant::now();
    let web_api = app_state.web_api.clone();
    match offload(move || async move { web_api.status().await }).await {
        Ok(response) => {
            let elapsed = started.elapsed();
            if elapsed >= STATUS_SLOW_THRESHOLD {
                warn!(?elapsed, "HTTP /status handler responded slowly");
            }
            Json(response).into_response()
        }
        Err(e) => {
            let elapsed = started.elapsed();
            warn!(?elapsed, error = %e, "HTTP /status handler failed");
            AppError(e).into_response()
        }
    }
}

#[utoipa::path(
    post,
    path = "/deploy",
    request_body = DeployRequest,
    responses(
        (status = 200, description = "Deploy accepted; returns the deploy ID (hex)", body = String),
        (status = 400, description = "Malformed JSON causes `invalid_request_body`. Invalid amounts after decoding, hexadecimal values, public keys, algorithms, and signatures cause `illegal_argument`. An invalid term causes `rholang_bad_term`. Admission failures cause `illegal_argument`: read-only node, shard ID mismatch, forbidden key, or phlo price below minimum. A closed validity window or a past expiration timestamp causes `deploy_expired`. A validity height beyond the admission horizon causes `invalid_deploy_window`.", body = ApiErrorResponse),
        (status = 409, description = "Deploy is already known (`duplicate_deploy`)", body = ApiErrorResponse),
        (status = 413, description = "Deploy record exceeds the configured pool byte limit (`deploy_too_large`)", body = ApiErrorResponse),
        (status = 415, description = "Unsupported content type (`invalid_request_body`)", body = ApiErrorResponse),
        (status = 422, description = "Invalid JSON field type or value, including deploy parameter names and values (`invalid_request_body`), or execution failed (`rholang_execution_error`, `out_of_phlogistons`, `user_abort`)", body = ApiErrorResponse),
        (status = 500, description = "Node-side failure (`interpreter_internal_error`, `replay_failure`, `signing_error`)", body = ApiErrorResponse),
        (status = 502, description = "Upstream or peer communication failure (`comm_error`, `external_service_error`)", body = ApiErrorResponse),
        (status = 503, description = "Retry later: the deploy pool is at its record or byte limit (`deploy_pool_busy`), admission changed during its attempts or the submission limit is reached (`deploy_admission_busy`), or the node's validator is not bonded (`validator_not_bonded`)", body = ApiErrorResponse),
    ),
    tag = "Deployment"
)]
pub async fn deploy_handler(
    State(app_state): State<AppState>,
    headers: axum::http::HeaderMap,
    DeployJson(request, permit): DeployJson,
) -> Response {
    let owner = match headers.get("x-queue-admission") {
        Some(value) => {
            let mut proof = [0; 32];
            if hex::decode_to_slice(value.as_bytes(), &mut proof).is_err() {
                return StatusCode::BAD_REQUEST.into_response();
            }
            Some(proof)
        }
        None => None,
    };
    let web_api = app_state.web_api.clone();
    match offload(move || async move {
        let _permit = permit;
        web_api.deploy(request, owner).await
    })
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

#[utoipa::path(
    get,
    path = "/deploy/offered/{deploy_id}/receipt",
    params(
        ("deploy_id" = String, Path, description = "Hex-encoded deploy ID (the deploy signature)"),
    ),
    responses(
        (status = 200, description = "Offer status: `unknown`, `pending`, `rejected` (with the reason, pre-state root and block number), `ordered`, `notRetained`, or `executed` (with the receipt from the block record)", body = OfferedReceiptResponse),
        (status = 400, description = "Deploy ID is empty or not hex (`invalid_hash`)", body = ApiErrorResponse),
        (status = 500, description = "Node-side failure", body = ApiErrorResponse),
    ),
    tag = "Deployment"
)]
pub async fn offered_receipt_handler(
    State(app_state): State<AppState>,
    AppPath(deploy_id): AppPath<String>,
) -> Response {
    let web_api = app_state.web_api.clone();
    match offload(move || async move { web_api.offered_receipt(deploy_id).await }).await {
        Ok(response) => Json(response).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

#[utoipa::path(
    post,
    path = "/explore-deploy",
    description = "Executes against the last finalized block post-state. Unfinalized DAG-tip state is not visible.",
    request_body = SimpleExploreDeployRequest,
    responses(
        (status = 200, description = "Exploratory deploy executed; returns channel data", body = RhoDataResponse),
        (status = 400, description = "Malformed request body, invalid Rholang term, or node is not read-only (`invalid_request_body`, `rholang_bad_term`, `readonly_node_required`)", body = ApiErrorResponse),
        (status = 410, description = "Target state swept past this node's rspace-history retention floor (`pruned_state`); consult an archive", body = PrunedStateErrorResponse),
        (status = 415, description = "Unsupported content type (`invalid_request_body`)", body = ApiErrorResponse),
        (status = 422, description = "Invalid JSON field type or value (`invalid_request_body`), or execution failed (`rholang_execution_error`, `out_of_phlogistons`, `user_abort`)", body = ApiErrorResponse),
        (status = 500, description = "Node-side failure (`interpreter_internal_error`)", body = ApiErrorResponse),
        (status = 502, description = "External service failure (`external_service_error`)", body = ApiErrorResponse),
        (status = 503, description = "Observer query capacity is occupied (`observer_busy`); carries `Retry-After`", body = ApiErrorResponse),
        (status = 504, description = "Exploratory execution exceeded its deadline (`exploratory_timeout`)", body = ApiErrorResponse),
    ),
    tag = "Deployment"
)]
pub async fn explore_deploy_handler(
    State(app_state): State<AppState>,
    AppJson(request): AppJson<SimpleExploreDeployRequest>,
) -> Response {
    let web_api = app_state.web_api.clone();
    match offload(
        move || async move { web_api.exploratory_deploy(request.term, None, false).await },
    )
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

#[utoipa::path(
    post,
    path = "/explore-deploy-by-block-hash",
    request_body = ExploreDeployRequest,
    responses(
        (status = 200, description = "Exploratory deploy executed against the specified block; returns channel data", body = RhoDataResponse),
        (status = 400, description = "Malformed request body, invalid Rholang term, a block hash shorter than 6 characters or with non-hex characters, or node is not read-only (`invalid_request_body`, `rholang_bad_term`, `invalid_hash`, `readonly_node_required`)", body = ApiErrorResponse),
        (status = 404, description = "No block matches the hash or prefix (`block_not_found`)", body = ApiErrorResponse),
        (status = 410, description = "Target state swept past this node's rspace-history retention floor (`pruned_state`, this body), or the block's body deleted by the retention sweep (`block_pruned`, the `error`/`message` envelope only); consult an archive", body = PrunedStateErrorResponse),
        (status = 415, description = "Unsupported content type (`invalid_request_body`)", body = ApiErrorResponse),
        (status = 422, description = "Invalid JSON field type or value (`invalid_request_body`), or execution failed (`rholang_execution_error`, `out_of_phlogistons`, `user_abort`)", body = ApiErrorResponse),
        (status = 500, description = "Node-side failure (`interpreter_internal_error`)", body = ApiErrorResponse),
        (status = 502, description = "External service failure (`external_service_error`)", body = ApiErrorResponse),
        (status = 503, description = "The block's body is not held yet (`block_unavailable`), or observer query capacity is occupied (`observer_busy`, carries `Retry-After`)", body = ApiErrorResponse),
        (status = 504, description = "Exploratory execution exceeded its deadline (`exploratory_timeout`)", body = ApiErrorResponse),
    ),
    tag = "Deployment"
)]
pub async fn explore_deploy_by_block_hash_handler(
    State(app_state): State<AppState>,
    AppJson(request): AppJson<ExploreDeployRequest>,
) -> Response {
    let block_hash = request.block_hash.trim().to_string();
    if block_hash.is_empty() {
        return AppError(eyre::Report::new(InvalidHashError(
            "blockHash is required".to_string(),
        )))
        .into_response();
    }

    let web_api = app_state.web_api.clone();
    match offload(move || async move {
        web_api
            .exploratory_deploy(request.term, Some(block_hash), request.use_pre_state_hash)
            .await
    })
    .await
    {
        Ok(response) => Json(response).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

#[utoipa::path(
    get,
    path = "/blocks",
    params(
        ("view" = Option<String>, Query, description = "Response view: `summary` (default) returns block headers only; `full` includes deploy list"),
    ),
    responses(
        (status = 200, description = "Most recent block; array of one element", body = Vec<BlockInfoSerde>),
        (status = 400, description = "Invalid query parameter (`invalid_query_parameter`)", body = ApiErrorResponse),
        (status = 500, description = "Node-side failure (`runtime_error`, `history_error`)", body = ApiErrorResponse),
    ),
    tag = "Blocks"
)]
pub async fn get_blocks_handler(
    State(app_state): State<AppState>,
    AppQuery(query): AppQuery<crate::rust::web::web_api_routes::ViewQuery>,
) -> Response {
    let view = match query.view.as_deref() {
        Some("full") => ViewMode::Full,
        _ => ViewMode::Summary,
    };
    let web_api = app_state.web_api.clone();
    match offload(move || async move { web_api.get_blocks(1, view).await }).await {
        Ok(response) => Json(response).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

#[utoipa::path(
    get,
    path = "/block/{hash}",
    params(
        ("hash" = String, Path, description = "Full 64-char hex block hash, or a hex prefix of at least 6 characters for prefix lookup"),
        ("view" = Option<String>, Query, description = "Response view: `full` (default) includes deploy list; `summary` returns block header only"),
    ),
    responses(
        (status = 200, description = "Block information", body = BlockInfoSerde),
        (status = 400, description = "Hash is shorter than 6 characters or contains non-hex characters (`invalid_hash`)", body = ApiErrorResponse),
        (status = 404, description = "No block matches the given hash or prefix (`block_not_found`)", body = ApiErrorResponse),
        (status = 410, description = "Block known to DAG but body deleted by retention sweep at or below `prune_floor` (`block_pruned`); consult an archive", body = ApiErrorResponse),
        (status = 500, description = "Node-side failure (`runtime_error`, `history_error`)", body = ApiErrorResponse),
        (status = 503, description = "Block known to DAG but body missing with `block_height > prune_floor` (`block_unavailable`); retry may succeed", body = ApiErrorResponse),
    ),
    tag = "Blocks"
)]
pub async fn get_block_handler(
    State(app_state): State<AppState>,
    AppPath(hash): AppPath<String>,
    AppQuery(query): AppQuery<crate::rust::web::web_api_routes::ViewQuery>,
) -> Response {
    let view = match query.view.as_deref() {
        Some("summary") => ViewMode::Summary,
        _ => ViewMode::Full,
    };
    let web_api = app_state.web_api.clone();
    match offload(move || async move { web_api.get_block(hash, view).await }).await {
        Ok(response) => Json(response).into_response(),
        Err(e) => AppError(e).into_response(),
    }
}

pub async fn offload<F, Fut, T>(make_fut: F) -> Result<T, eyre::Error>
where
    F: FnOnce() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = eyre::Result<T>>,
    T: Send + 'static,
{
    match tokio::task::spawn_blocking(move || {
        tokio::runtime::Handle::current().block_on(make_fut())
    })
    .await
    {
        Ok(inner) => inner,
        Err(join_err) => Err(eyre::eyre!("handler task panicked: {}", join_err)),
    }
}

#[cfg(test)]
mod tests {
    use axum::http::{header, StatusCode};
    use axum::response::IntoResponse;
    use casper::rust::api::block_api::{ExploratoryDeployBusyError, ExploratoryDeployTimeoutError};

    use super::{classify_error, retry_after_secs, AppError};

    #[test]
    fn exploratory_deploy_busy_is_service_unavailable() {
        let error = eyre::Report::new(ExploratoryDeployBusyError {
            retry_after_secs: 15,
        });
        let (status, kind, _) = classify_error(&error);

        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(kind, "observer_busy");
        assert_eq!(retry_after_secs(&error), Some(15));
    }

    #[test]
    fn exploratory_deploy_busy_response_carries_retry_after() {
        let response = AppError(eyre::Report::new(ExploratoryDeployBusyError {
            retry_after_secs: 15,
        }))
        .into_response();

        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            response
                .headers()
                .get(header::RETRY_AFTER)
                .and_then(|value| value.to_str().ok()),
            Some("15")
        );
    }

    #[test]
    fn a_full_deploy_pool_is_service_unavailable_with_retry_after() {
        let error = eyre::Report::new(casper::rust::casper::DeployError::pool_full(8192, 8192));
        let (status, kind, _) = classify_error(&error);
        assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(kind, "deploy_pool_full");

        let response = AppError(error).into_response();
        assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert!(response.headers().get(header::RETRY_AFTER).is_some());
    }

    #[test]
    fn exploratory_deploy_timeout_response_has_no_retry_after() {
        let response = AppError(eyre::Report::new(ExploratoryDeployTimeoutError {
            timeout_ms: 15_000,
        }))
        .into_response();

        assert_eq!(response.status(), StatusCode::GATEWAY_TIMEOUT);
        assert!(response.headers().get(header::RETRY_AFTER).is_none());
    }

    #[test]
    fn exploratory_deploy_timeout_is_gateway_timeout() {
        let error = eyre::Report::new(ExploratoryDeployTimeoutError { timeout_ms: 15_000 });
        let (status, kind, _) = classify_error(&error);

        assert_eq!(status, StatusCode::GATEWAY_TIMEOUT);
        assert_eq!(kind, "exploratory_timeout");
    }

    mod pruned_state {
        use axum::body::to_bytes;
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use casper::rust::api::block_api::PrunedStateError;

        use super::super::{render_pruned_state, AppError};

        fn fixture() -> PrunedStateError {
            PrunedStateError {
                target_block_hash: prost::bytes::Bytes::from_static(&[0xab, 0xcd, 0xef]),
                target_block_height: 42,
                retention_floor: 100,
            }
        }

        // Issue #1165: when the chain carries a `PrunedStateError`, the
        // web response must be 410 Gone with a typed body that mirrors
        // the gRPC `PrunedStateInfo` oneof arm. A JSON client must be
        // able to read `target_block_hash`, `target_block_height`, and
        // `retention_floor` as separate fields rather than parsing
        // prose.
        #[tokio::test]
        async fn pruned_state_is_410_with_typed_body() {
            let response = AppError(eyre::Report::new(fixture())).into_response();

            assert_eq!(response.status(), StatusCode::GONE);

            let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["error"], "pruned_state");
            assert_eq!(body["target_block_hash"], "abcdef");
            assert_eq!(body["target_block_height"], 42);
            assert_eq!(body["retention_floor"], 100);
            assert!(
                body["message"]
                    .as_str()
                    .unwrap()
                    .contains("retention floor"),
                "message should quote the retention floor: {}",
                body["message"]
            );
        }

        // The error surfaces from BlockAPI wrapped in an eyre chain
        // (`?` from `BlockAPI::exploratory_deploy` and friends). The
        // detection must walk `err.chain()`, not just look at the
        // outermost cause — otherwise the fix would only apply to
        // bare `PrunedStateError` instances and miss the real path.
        #[tokio::test]
        async fn pruned_state_detected_through_eyre_wrap() {
            let wrapped = eyre::Report::new(fixture())
                .wrap_err("replay failed")
                .wrap_err("exploratory deploy failed");

            let response = AppError(wrapped).into_response();
            assert_eq!(response.status(), StatusCode::GONE);

            let bytes = to_bytes(response.into_body(), 1024).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
            assert_eq!(body["error"], "pruned_state");
            assert_eq!(body["target_block_height"], 42);
            assert_eq!(body["retention_floor"], 100);
        }

        // Unrelated errors must not hijack the pruned-state short-circuit;
        // they have to fall through to the generic `classify_error`
        // path so the existing error-kind routing still applies.
        #[test]
        fn render_pruned_state_returns_none_for_unrelated_errors() {
            let err = eyre::eyre!("some unrelated failure");
            assert!(render_pruned_state(&err).is_none());
        }
    }

    mod classification {
        use axum::http::StatusCode;
        use axum::response::IntoResponse;
        use casper::rust::api::block_api::{
            BlockNotFoundError, BlockPrunedError, BlockUnavailableError, DeployExpiredError,
            DeployNotFoundError, DeployValidationError, ExploratoryDeployReadOnlyError,
            InvalidHashError, InvalidPublicKeyError, LatestBlockMessageError, NoNewDeploysError,
            ProposeReadOnlyError, ProposeRefusal, ProposeRefusedError, ValidatorNotBondedError,
        };
        use casper::rust::blocks::proposer::propose_result::NotReadyReason;
        use casper::rust::casper::DeployError;
        use casper::rust::errors::CasperError;
        use rholang::rust::interpreter::errors::InterpreterError;

        use super::super::{classify_error, AppError};

        fn classify(err: impl std::error::Error + Send + Sync + 'static) -> (StatusCode, String) {
            let (status, kind, _message) = classify_error(&eyre::Report::new(err));
            (status, kind.to_string())
        }

        #[test]
        fn typed_block_api_errors_map_to_stable_kinds() {
            assert_eq!(
                classify(DeployNotFoundError {
                    deploy_id: "aa".to_string(),
                }),
                (StatusCode::NOT_FOUND, "deploy_not_found".to_string())
            );
            assert_eq!(
                classify(BlockNotFoundError {
                    hash: "bb".to_string(),
                }),
                (StatusCode::NOT_FOUND, "block_not_found".to_string())
            );
            // A pruned block is deliberately 410 Gone, not 404 Not Found:
            // the node held the block, the retention sweep has advanced
            // past its height, and the body is gone. Consumers walking
            // /reporting/trace can tell deleted history from a gap
            // without probing an archive node first.
            assert_eq!(
                classify(BlockPrunedError {
                    hash: "cc".to_string(),
                    block_height: 42,
                    prune_floor: 100,
                }),
                (StatusCode::GONE, "block_pruned".to_string())
            );
            // `block_unavailable` is the retry-eligible cousin: the DAG
            // metadata names the hash but the body is absent and the
            // retention sweep has NOT reached the height yet. HTTP 503
            // signals "retry later" distinctly from 410 "gone forever".
            assert_eq!(
                classify(BlockUnavailableError {
                    hash: "dd".to_string(),
                    block_height: 150,
                    prune_floor: 100,
                }),
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "block_unavailable".to_string()
                )
            );
            assert_eq!(
                classify(InvalidHashError("bad hash".to_string())),
                (StatusCode::BAD_REQUEST, "invalid_hash".to_string())
            );
            assert_eq!(
                classify(ExploratoryDeployReadOnlyError),
                (
                    StatusCode::BAD_REQUEST,
                    "readonly_node_required".to_string()
                )
            );
            assert_eq!(
                classify(InvalidPublicKeyError("bad key".to_string())),
                (StatusCode::BAD_REQUEST, "illegal_argument".to_string())
            );
            assert_eq!(
                classify(DeployValidationError {
                    message: "bad deploy".to_string(),
                }),
                (StatusCode::BAD_REQUEST, "illegal_argument".to_string())
            );
            assert_eq!(
                classify(DeployExpiredError {
                    message: "window closed".to_string(),
                }),
                (StatusCode::BAD_REQUEST, "deploy_expired".to_string())
            );
            assert_eq!(
                classify(ValidatorNotBondedError),
                (
                    StatusCode::SERVICE_UNAVAILABLE,
                    "validator_not_bonded".to_string()
                )
            );
            assert_eq!(
                classify(ProposeReadOnlyError),
                (
                    StatusCode::BAD_REQUEST,
                    "readonly_node_required".to_string()
                )
            );
            assert_eq!(
                classify(NoNewDeploysError),
                (StatusCode::CONFLICT, "no_new_deploys".to_string())
            );
        }

        #[test]
        fn latest_block_message_errors_split_by_variant() {
            assert_eq!(
                classify(LatestBlockMessageError::NodeReadOnlyError),
                (
                    StatusCode::BAD_REQUEST,
                    "validator_node_required".to_string()
                )
            );
            assert_eq!(
                classify(LatestBlockMessageError::NoBlockMessageError),
                (StatusCode::NOT_FOUND, "block_not_found".to_string())
            );
        }

        #[test]
        fn duplicate_deploy_and_seed_reuse_are_conflicts() {
            let err = DeployError::duplicate_deploy(vec![1u8, 2].into());
            assert_eq!(
                classify(err),
                (StatusCode::CONFLICT, "duplicate_deploy".to_string())
            );
            let err = DeployError::seed_reuse(vec![1u8, 2].into());
            assert_eq!(
                classify(err),
                (StatusCode::CONFLICT, "seed_reuse".to_string())
            );
        }

        #[test]
        fn a_phlo_limit_above_the_cap_is_an_illegal_argument() {
            assert_eq!(
                classify(DeployError::PhloLimitAboveCap {
                    phlo_limit: 20_000_001,
                    max_phlo_limit: 20_000_000,
                }),
                (StatusCode::BAD_REQUEST, "illegal_argument".to_string())
            );
        }

        #[test]
        fn invalid_deploy_window_is_a_client_error() {
            assert_eq!(
                classify(DeployError::InvalidFreshness),
                (StatusCode::BAD_REQUEST, "invalid_deploy_window".to_string())
            );
        }

        #[tokio::test]
        async fn deploy_parsing_errors_return_bad_term() {
            let err = DeployError::parsing_error("unexpected end of input".into());
            let response =
                AppError(eyre::Report::new(err).wrap_err("deploy failed")).into_response();
            assert_eq!(response.status(), StatusCode::BAD_REQUEST);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"], "rholang_bad_term");
            assert!(body["message"]
                .as_str()
                .unwrap()
                .contains("unexpected end of input"));
        }

        #[tokio::test]
        async fn a_record_above_the_pool_byte_limit_is_not_a_retryable_busy_error() {
            let response = AppError(
                DeployError::RecordTooLarge {
                    record_bytes: 101,
                    limit: 100,
                }
                .into(),
            )
            .into_response();
            assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"], "deploy_too_large");
        }

        #[tokio::test]
        async fn deploy_pool_busy_returns_a_retryable_json_error() {
            let response = AppError(
                DeployError::PoolBusy {
                    resource: "bytes",
                    required: 250,
                    limit: 200,
                }
                .into(),
            )
            .into_response();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"], "deploy_pool_busy");
            assert!(body["message"].as_str().unwrap().contains("Retry later"));
        }

        #[tokio::test]
        async fn deploy_pool_storage_full_maps_to_retryable_pool_busy() {
            let response = AppError(DeployError::PoolStorageFull.into()).into_response();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"], "deploy_pool_busy");
            let message = body["message"].as_str().unwrap();
            assert!(message.contains("MDB_MAP_FULL"));
            assert!(message.contains("Retry later"));
        }

        #[tokio::test]
        async fn kv_store_map_full_leaks_as_retryable_pool_busy() {
            use casper::rust::errors::CasperError;
            use shared::rust::store::key_value_store::KvStoreError;
            let error: eyre::Report = CasperError::KvStoreError(KvStoreError::MapFull).into();
            let response = AppError(error).into_response();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"], "deploy_pool_busy");
        }

        #[tokio::test]
        async fn deploy_admission_busy_returns_a_retryable_json_error() {
            let response = AppError(DeployError::AdmissionBusy.into()).into_response();
            assert_eq!(response.status(), StatusCode::SERVICE_UNAVAILABLE);
            let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["error"], "deploy_admission_busy");
            let message = body["message"].as_str().unwrap();
            assert!(message.contains("Deploy was not accepted"));
            assert!(message.contains("Retry later"));
        }

        #[tokio::test]
        async fn propose_refusals_map_to_stable_kinds() {
            let cases = [
                (
                    ProposeRefusal::NotBonded,
                    StatusCode::CONFLICT,
                    "validator_not_bonded",
                    None,
                ),
                (
                    ProposeRefusal::NotEnoughNewBlocks,
                    StatusCode::CONFLICT,
                    "not_enough_new_blocks",
                    None,
                ),
                (
                    ProposeRefusal::TooFarAheadOfLastFinalized,
                    StatusCode::CONFLICT,
                    "too_far_ahead_of_finalized",
                    None,
                ),
                (
                    ProposeRefusal::NotReady(NotReadyReason::HistoryIncomplete),
                    StatusCode::SERVICE_UNAVAILABLE,
                    "not_ready",
                    Some("history_incomplete"),
                ),
                (
                    ProposeRefusal::NotReady(NotReadyReason::BehindNetwork {
                        local_tip: 12,
                        network_height: 40,
                    }),
                    StatusCode::SERVICE_UNAVAILABLE,
                    "not_ready",
                    Some("behind_network"),
                ),
                (
                    ProposeRefusal::NotReady(NotReadyReason::OwnBlockPending),
                    StatusCode::SERVICE_UNAVAILABLE,
                    "not_ready",
                    Some("own_block_pending"),
                ),
                (
                    ProposeRefusal::NotReady(NotReadyReason::ForeignSigner),
                    StatusCode::CONFLICT,
                    "not_ready",
                    Some("foreign_signer"),
                ),
                (
                    ProposeRefusal::MissingBlock,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "missing_block",
                    None,
                ),
                (
                    ProposeRefusal::FloorDistanceHold,
                    StatusCode::SERVICE_UNAVAILABLE,
                    "floor_distance_hold",
                    None,
                ),
            ];
            for (refusal, status, kind, reason) in cases {
                let message = format!("Failure: refused {:?} (seqNum 3)", refusal);
                let error = eyre::Report::new(ProposeRefusedError {
                    refusal,
                    message: message.clone(),
                });
                let (got_status, got_kind, got_message) = classify_error(&error);
                assert_eq!((got_status, got_kind), (status, kind));
                assert_eq!(got_message, message);
                let response = AppError(error).into_response();
                assert_eq!(response.status(), status);
                let body = axum::body::to_bytes(response.into_body(), usize::MAX)
                    .await
                    .unwrap();
                let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
                assert_eq!(body["error"], kind);
                assert_eq!(body["message"], message);
                match reason {
                    Some(reason) => assert_eq!(body["reason"], reason),
                    None => assert!(body.get("reason").is_none(), "{kind} names no reason"),
                }
            }
        }

        #[test]
        fn unknown_error_falls_back_to_internal_server_error() {
            let (status, kind, _) = classify_error(&eyre::eyre!("something odd"));
            assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
            assert_eq!(kind, "unknown_error");
        }

        #[test]
        fn casper_errors_map_to_stable_kinds() {
            let cases = vec![
                (
                    CasperError::CommError(comm::rust::errors::CommError::UnknownCommError(
                        "peer gone".to_string(),
                    )),
                    StatusCode::BAD_GATEWAY,
                    "comm_error",
                ),
                (
                    CasperError::SigningError("sig".to_string()),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "signing_error",
                ),
                (
                    CasperError::RuntimeError("rt".to_string()),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "runtime_error",
                ),
                (
                    CasperError::StreamError("st".to_string()),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "stream_error",
                ),
                (
                    CasperError::LockError("lk".to_string()),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "lock_error",
                ),
                (
                    CasperError::IncompatibleFinalizedFork("fork".to_string()),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "incompatible_finalized_fork",
                ),
                (
                    CasperError::Other("misc".to_string()),
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "other_error",
                ),
                (
                    CasperError::BlockNotHeld(
                        vec![0xab].into(),
                        shared::rust::store::key_value_store::MissingBlockContext::new(""),
                    ),
                    StatusCode::SERVICE_UNAVAILABLE,
                    "block_not_held",
                ),
            ];

            for (err, expected_status, expected_kind) in cases {
                let (status, kind) = classify(err);
                assert_eq!(status, expected_status, "kind {expected_kind}");
                assert_eq!(kind, expected_kind);
            }
        }

        #[test]
        fn interpreter_bad_term_errors_are_bad_request() {
            for err in [
                InterpreterError::SyntaxError("boom".to_string()),
                InterpreterError::LexerError("boom".to_string()),
                InterpreterError::ParserError("boom".to_string()),
                InterpreterError::PatternReceiveError("boom".to_string()),
            ] {
                let (status, kind) = classify(CasperError::InterpreterError(err));
                assert_eq!(status, StatusCode::BAD_REQUEST);
                assert_eq!(kind, "rholang_bad_term");
            }
        }

        #[test]
        fn interpreter_illegal_argument_is_bad_request() {
            let (status, kind) = classify(CasperError::InterpreterError(
                InterpreterError::IllegalArgumentError("bad arg".to_string()),
            ));
            assert_eq!(status, StatusCode::BAD_REQUEST);
            assert_eq!(kind, "illegal_argument");
        }

        #[test]
        fn interpreter_execution_failures_are_unprocessable() {
            assert_eq!(
                classify(CasperError::InterpreterError(
                    InterpreterError::OutOfPhlogistonsError
                )),
                (
                    StatusCode::UNPROCESSABLE_ENTITY,
                    "out_of_phlogistons".to_string()
                )
            );
            assert_eq!(
                classify(CasperError::InterpreterError(
                    InterpreterError::UserAbortError
                )),
                (StatusCode::UNPROCESSABLE_ENTITY, "user_abort".to_string())
            );
            for err in [
                InterpreterError::ReduceError("boom".to_string()),
                InterpreterError::MethodNotDefined {
                    method: "nth".to_string(),
                    other_type: "Int".to_string(),
                },
                InterpreterError::SubstituteError("boom".to_string()),
            ] {
                let (status, kind) = classify(CasperError::InterpreterError(err));
                assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
                assert_eq!(kind, "rholang_execution_error");
            }
        }

        #[test]
        fn interpreter_internal_errors_are_internal_server_error() {
            for err in [
                InterpreterError::BugFoundError("boom".to_string()),
                InterpreterError::SetupError("boom".to_string()),
            ] {
                let (status, kind) = classify(CasperError::InterpreterError(err));
                assert_eq!(status, StatusCode::INTERNAL_SERVER_ERROR);
                assert_eq!(kind, "interpreter_internal_error");
            }
        }

        #[test]
        fn interpreter_external_service_errors_are_bad_gateway() {
            for err in [
                InterpreterError::OpenAIError("api down".to_string()),
                InterpreterError::OllamaError("api down".to_string()),
            ] {
                let (status, kind) = classify(CasperError::InterpreterError(err));
                assert_eq!(status, StatusCode::BAD_GATEWAY);
                assert_eq!(kind, "external_service_error");
            }
        }

        #[test]
        fn interpreter_aggregate_error_joins_messages() {
            let err = CasperError::InterpreterError(InterpreterError::AggregateError {
                interpreter_errors: vec![
                    InterpreterError::ReduceError("first".to_string()),
                    InterpreterError::ReduceError("second".to_string()),
                ],
            });
            let (status, kind, message) = classify_error(&eyre::Report::new(err));
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
            assert_eq!(kind, "aggregate_error");
            assert!(
                message.contains("first") && message.contains("second"),
                "{message}"
            );
        }
    }

    mod extractors {
        use axum::body::Body;
        use axum::http::{Request, StatusCode};
        use axum::response::IntoResponse;
        use axum::routing::{get, post};
        use axum::Router;
        use tower::ServiceExt;

        use super::super::{offload, AppJson, AppPath, AppQuery};

        #[derive(serde::Deserialize)]
        struct TypedBody {
            #[allow(dead_code)]
            value: i64,
        }

        #[derive(serde::Deserialize)]
        struct TypedQuery {
            #[allow(dead_code)]
            count: i64,
        }

        fn router() -> Router {
            Router::new()
                .route(
                    "/json",
                    post(|AppJson(_body): AppJson<TypedBody>| async { "ok".into_response() }),
                )
                .route(
                    "/path/{id}",
                    get(|AppPath(_id): AppPath<i64>| async { "ok".into_response() }),
                )
                .route(
                    "/query",
                    get(|AppQuery(_q): AppQuery<TypedQuery>| async { "ok".into_response() }),
                )
        }

        async fn body_json(response: axum::response::Response) -> serde_json::Value {
            let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice(&bytes).unwrap()
        }

        #[tokio::test]
        async fn app_json_accepts_valid_body_and_rejects_malformed_body_as_json() {
            let ok = router()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/json")
                        .header("content-type", "application/json")
                        .body(Body::from(r#"{"value": 3}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(ok.status(), StatusCode::OK);

            let bad = router()
                .oneshot(
                    Request::builder()
                        .method("POST")
                        .uri("/json")
                        .header("content-type", "application/json")
                        .body(Body::from(r#"{"value": "not a number"}"#))
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(bad.status(), StatusCode::UNPROCESSABLE_ENTITY);
            let json = body_json(bad).await;
            assert_eq!(json["error"], "invalid_request_body");
            assert!(json["message"].as_str().is_some());
        }

        #[tokio::test]
        async fn app_path_rejects_non_integer_segment_as_json() {
            let ok = router()
                .oneshot(
                    Request::builder()
                        .uri("/path/42")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(ok.status(), StatusCode::OK);

            let bad = router()
                .oneshot(
                    Request::builder()
                        .uri("/path/not-a-number")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
            let json = body_json(bad).await;
            assert_eq!(json["error"], "invalid_path_parameter");
        }

        #[tokio::test]
        async fn app_query_rejects_unparsable_query_as_json() {
            let ok = router()
                .oneshot(
                    Request::builder()
                        .uri("/query?count=5")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(ok.status(), StatusCode::OK);

            let bad = router()
                .oneshot(
                    Request::builder()
                        .uri("/query?count=many")
                        .body(Body::empty())
                        .unwrap(),
                )
                .await
                .unwrap();
            assert_eq!(bad.status(), StatusCode::BAD_REQUEST);
            let json = body_json(bad).await;
            assert_eq!(json["error"], "invalid_query_parameter");
        }

        #[tokio::test(flavor = "multi_thread")]
        async fn offload_propagates_ok_and_err_results() {
            let ok: Result<i32, eyre::Error> = offload(|| async { Ok(5) }).await;
            assert_eq!(ok.unwrap(), 5);

            let err: Result<i32, eyre::Error> =
                offload(|| async { Err(eyre::eyre!("expected failure")) }).await;
            assert!(err.unwrap_err().to_string().contains("expected failure"));
        }
    }
}
