use std::sync::Arc;

use axum::extract::{DefaultBodyLimit, Path, State};
use axum::http::StatusCode;
use axum::routing::post;
use axum::{Json, Router};
use block_storage::rust::deploy::key_value_deploy_storage::MempoolEviction;
use eyre::WrapErr;
use serde::{Deserialize, Serialize};
use shared::rust::admin_socket::{self, SocketPath};
use tokio::net::UnixListener;

use crate::rust::api::admin_web_api::AdminWebApi;

const MAX_REQUEST_BYTES: usize = 1024;
const MAX_REASON_BYTES: usize = 256;
const MAX_SIGNATURE_HEX_BYTES: usize = 256;

pub(crate) async fn bind(path: &std::path::Path) -> eyre::Result<(UnixListener, SocketPath)> {
    eyre::ensure!(
        path.is_absolute(),
        "The mempool admin socket requires an absolute path"
    );
    admin_socket::bind(path)
        .await
        .wrap_err_with(|| format!("Failed to bind mempool admin socket at {}", path.display()))
}

pub(crate) async fn serve(
    (listener, _socket_path): (UnixListener, SocketPath),
    api: Arc<dyn AdminWebApi + Send + Sync>,
) -> eyre::Result<()> {
    axum::serve(listener, router(api)).await?;
    Ok(())
}

fn router(api: Arc<dyn AdminWebApi + Send + Sync>) -> Router {
    Router::new()
        .route("/admin/deploys/{id}/evict", post(evict))
        .route("/admin/deploys/{id}/evict-owned", post(evict_owned))
        .layer(DefaultBodyLimit::max(MAX_REQUEST_BYTES))
        .with_state(api)
}

#[cfg(test)]
mod tests;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct EvictRequest {
    reason: String,
}

#[derive(Serialize)]
struct EvictResponse {
    outcome: MempoolEviction,
    may_already_be_in_flight: bool,
}

async fn evict(
    State(api): State<Arc<dyn AdminWebApi + Send + Sync>>,
    Path(id): Path<String>,
    Json(request): Json<EvictRequest>,
) -> Result<(StatusCode, Json<EvictResponse>), StatusCode> {
    apply_eviction(api, id, request.reason, None).await
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OwnedEvictRequest {
    reason: String,
    ownership_proof: String,
}

async fn evict_owned(
    State(api): State<Arc<dyn AdminWebApi + Send + Sync>>,
    Path(id): Path<String>,
    Json(request): Json<OwnedEvictRequest>,
) -> Result<(StatusCode, Json<EvictResponse>), StatusCode> {
    let mut proof = [0; 32];
    hex::decode_to_slice(request.ownership_proof, &mut proof)
        .map_err(|_| StatusCode::BAD_REQUEST)?;
    apply_eviction(api, id, request.reason, Some(proof)).await
}

async fn apply_eviction(
    api: Arc<dyn AdminWebApi + Send + Sync>,
    id: String,
    reason: String,
    owner: Option<[u8; 32]>,
) -> Result<(StatusCode, Json<EvictResponse>), StatusCode> {
    let id = id.strip_prefix("0x").unwrap_or(&id);
    let reason = reason.trim();
    if id.is_empty()
        || id.len() > MAX_SIGNATURE_HEX_BYTES
        || reason.is_empty()
        || reason.len() > MAX_REASON_BYTES
    {
        return Err(StatusCode::BAD_REQUEST);
    }
    let sig = hex::decode(id).map_err(|_| StatusCode::BAD_REQUEST)?;
    let outcome = match owner {
        Some(proof) => api.evict_owned_deploy(sig, proof).await,
        None => api.evict_pending_deploy(sig).await,
    }
    .map_err(|error| {
        tracing::error!(%error, "Mempool eviction failed");
        StatusCode::INTERNAL_SERVER_ERROR
    })?
    .ok_or(StatusCode::SERVICE_UNAVAILABLE)?;
    let status = match outcome {
        MempoolEviction::Removed | MempoolEviction::AlreadyEvicted => StatusCode::OK,
        MempoolEviction::AlreadyIncluded | MempoolEviction::OwnershipMismatch => {
            StatusCode::CONFLICT
        }
        MempoolEviction::NotFound => StatusCode::NOT_FOUND,
    };
    let may_already_be_in_flight = matches!(
        outcome,
        MempoolEviction::Removed | MempoolEviction::AlreadyEvicted
    );
    tracing::info!(deploy_id = %id, ?outcome, ?reason, "Operator requested mempool eviction");
    Ok((
        status,
        Json(EvictResponse {
            outcome,
            may_already_be_in_flight,
        }),
    ))
}
