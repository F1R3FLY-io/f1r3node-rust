use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::Duration;
use std::{fs, io};

use axum::extract::{DefaultBodyLimit, Path as RoutePath, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use deploy_queue::engine::{EngineHandle, EvictionOutcome, OperatorDeploy};
use serde::{Deserialize, Serialize};
use tokio::net::{UnixListener, UnixStream};

const MAX_EVICTION_REQUEST_BYTES: usize = 1024;
const DEFAULT_PENDING_PAGE_SIZE: usize = 50;

pub struct SocketPath {
    path: PathBuf,
    device: u64,
    inode: u64,
    _lock: fs::File,
}

impl Drop for SocketPath {
    fn drop(&mut self) {
        if let Ok(metadata) = fs::symlink_metadata(&self.path) {
            if metadata.file_type().is_socket()
                && metadata.dev() == self.device
                && metadata.ino() == self.inode
            {
                let _ = fs::remove_file(&self.path);
            }
        }
    }
}

pub async fn bind(path: &Path) -> io::Result<(UnixListener, SocketPath)> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let metadata = fs::symlink_metadata(parent)?;
    if !metadata.is_dir() || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the admin socket directory must be private",
        ));
    }
    let mut lock_path = path.as_os_str().to_owned();
    lock_path.push(".lock");
    let lock = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock_path)?;
    lock.try_lock()?;
    let listener = match UnixListener::bind(path) {
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            if !fs::symlink_metadata(path)?.file_type().is_socket() {
                return Err(error);
            }
            match tokio::time::timeout(Duration::from_secs(1), UnixStream::connect(path)).await {
                Ok(Err(probe)) if probe.kind() == io::ErrorKind::ConnectionRefused => {
                    fs::remove_file(path)?;
                    UnixListener::bind(path)?
                }
                _ => return Err(error),
            }
        }
        result => result?,
    };
    let metadata = fs::symlink_metadata(path)?;
    let socket = SocketPath {
        path: path.to_owned(),
        device: metadata.dev(),
        inode: metadata.ino(),
        _lock: lock,
    };
    fs::set_permissions(path, fs::Permissions::from_mode(0o600))?;
    Ok((listener, socket))
}

pub fn router(engine: EngineHandle) -> Router {
    Router::new()
        .route("/admin/deploys", get(list))
        .route("/admin/deploys/{id}/evict", post(evict))
        .layer(DefaultBodyLimit::max(MAX_EVICTION_REQUEST_BYTES))
        .with_state(engine)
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
    let outcome = engine
        .evict(sig, reason.to_owned())
        .await
        .map_err(|_| StatusCode::SERVICE_UNAVAILABLE)?;
    let status = match outcome {
        EvictionOutcome::Removed | EvictionOutcome::RetriesStopped => StatusCode::OK,
        EvictionOutcome::AlreadyIncluded | EvictionOutcome::AlreadyDecided => StatusCode::CONFLICT,
        EvictionOutcome::NotFound => StatusCode::NOT_FOUND,
    };
    Ok((status, Json(EvictResponse { outcome })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn restart_reclaims_a_stale_socket_and_preserves_active_paths() {
        let dir = tempfile::tempdir().unwrap();
        fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o700)).unwrap();
        let path = dir.path().join("admin.sock");
        let existing = UnixListener::bind(&path).unwrap();
        assert!(bind(&path).await.is_err());
        assert!(UnixStream::connect(&path).await.is_ok());
        drop(existing);
        let (listener, guard) = bind(&path).await.unwrap();
        assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
        assert!(bind(&path).await.is_err());
        let connection = UnixStream::connect(&path).await.unwrap();
        listener.accept().await.unwrap();
        drop((connection, listener, guard));
        assert!(!path.exists());
        fs::write(&path, b"operator file").unwrap();
        assert!(bind(&path).await.is_err());
        assert_eq!(fs::read(&path).unwrap(), b"operator file");
    }
}
