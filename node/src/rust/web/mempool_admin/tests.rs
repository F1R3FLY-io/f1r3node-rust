use axum::body::{to_bytes, Body};
use axum::http::{header, Request};
use tower::ServiceExt;

use super::*;

struct Admin;

#[async_trait::async_trait]
impl AdminWebApi for Admin {
    async fn propose(&self) -> eyre::Result<String> { unreachable!() }

    async fn propose_result(&self) -> eyre::Result<String> { unreachable!() }

    async fn evict_pending_deploy(&self, sig: Vec<u8>) -> eyre::Result<Option<MempoolEviction>> {
        Ok(match sig.as_slice() {
            [1] => Some(MempoolEviction::Removed),
            [2] => Some(MempoolEviction::AlreadyIncluded),
            [3] => Some(MempoolEviction::NotFound),
            _ => unreachable!("the handler should reject invalid input"),
        })
    }
}

#[tokio::test]
async fn eviction_route_reports_removal_and_refuses_included_or_invalid_requests() {
    let app = router(Arc::new(Admin));
    for (id, reason, status, outcome) in [
        ("01", "operator review", StatusCode::OK, Some("removed")),
        (
            "02",
            "operator review",
            StatusCode::CONFLICT,
            Some("already_included"),
        ),
        (
            "03",
            "operator review",
            StatusCode::NOT_FOUND,
            Some("not_found"),
        ),
        ("bad-hex", "operator review", StatusCode::BAD_REQUEST, None),
        ("01", "  ", StatusCode::BAD_REQUEST, None),
    ] {
        let request = Request::post(format!("/admin/deploys/{id}/evict"))
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(
                serde_json::json!({ "reason": reason }).to_string(),
            ))
            .unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        assert_eq!(response.status(), status);
        if let Some(expected) = outcome {
            let body = to_bytes(response.into_body(), 1024).await.unwrap();
            let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
            assert_eq!(body["outcome"], expected);
            assert_eq!(body["may_already_be_in_flight"], status == StatusCode::OK);
        }
    }
}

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
