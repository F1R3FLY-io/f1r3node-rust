use axum::extract::{DefaultBodyLimit, Path as RoutePath, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use deploy_queue::engine::{EngineHandle, EvictionOutcome, OperatorDeploy};
use serde::{Deserialize, Serialize};

const MAX_EVICTION_REQUEST_BYTES: usize = 1024;
const DEFAULT_PENDING_PAGE_SIZE: usize = 50;

pub fn router(engine: EngineHandle, store: deploy_queue::store::QueueStore) -> Router {
    Router::new()
        .route(
            "/admin/deploy-events",
            get(move |Query(query): Query<EventQuery>| async move {
                tokio::task::spawn_blocking(move || store.events_after(query.after))
                    .await
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?
                    .map(Json)
                    .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
            }),
        )
        .route("/admin/deploys", get(list))
        .route("/admin/deploys/{id}/evict", post(evict))
        .layer(DefaultBodyLimit::max(MAX_EVICTION_REQUEST_BYTES))
        .with_state(engine)
}

#[derive(Deserialize)]
struct EventQuery {
    #[serde(default)]
    after: u64,
}

#[derive(Deserialize)]
struct ListQuery {
    limit: Option<usize>,
    after_sequence: Option<u64>,
}

async fn list(
    State(engine): State<EngineHandle>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<OperatorDeploy>>, StatusCode> {
    engine
        .pending_for_operator(
            query.limit.unwrap_or(DEFAULT_PENDING_PAGE_SIZE),
            query.after_sequence,
        )
        .await
        .map(Json)
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvictRequest {
    reason: String,
}

#[derive(Serialize)]
struct EvictResponse {
    outcome: EvictionOutcome,
    #[serde(skip_serializing_if = "Option::is_none")]
    ownership_proof: Option<String>,
}

async fn evict(
    State(engine): State<EngineHandle>,
    RoutePath(id): RoutePath<String>,
    Json(request): Json<EvictRequest>,
) -> Result<(StatusCode, Json<EvictResponse>), StatusCode> {
    let id = id.strip_prefix("0x").unwrap_or(&id);
    let reason = request.reason.trim();
    if id.is_empty() || id.len() > 256 || reason.is_empty() || reason.len() > 256 {
        return Err(StatusCode::BAD_REQUEST);
    }
    let sig = hex::decode(id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let (outcome, proof) = engine
        .evict_with_receipt(sig, reason.to_owned())
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    tracing::info!(deploy_id = %id, ?outcome, ?reason, "Operator requested queue eviction");
    let status = match outcome {
        EvictionOutcome::Removed | EvictionOutcome::RetriesStopped => StatusCode::OK,
        EvictionOutcome::AlreadyIncluded | EvictionOutcome::AlreadyDecided => StatusCode::CONFLICT,
        EvictionOutcome::NotFound => StatusCode::NOT_FOUND,
    };
    Ok((
        status,
        Json(EvictResponse {
            outcome,
            ownership_proof: proof.map(hex::encode),
        }),
    ))
}
