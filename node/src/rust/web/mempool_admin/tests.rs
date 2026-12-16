use axum::body::{to_bytes, Body};
use axum::http::{header, Request};
use tower::ServiceExt;

use super::*;

struct Admin;

#[async_trait::async_trait]
impl AdminWebApi for Admin {
    async fn propose(&self) -> eyre::Result<String> { unreachable!() }

    async fn propose_result(&self) -> eyre::Result<String> { unreachable!() }

    async fn evict_pending_deploy(
        &self,
        sig: Vec<u8>,
        owner: Option<[u8; 32]>,
    ) -> eyre::Result<Option<MempoolEviction>> {
        Ok(match (sig.as_slice(), owner) {
            ([1], None) => Some(MempoolEviction::Removed),
            ([2], None) => Some(MempoolEviction::AlreadyIncluded),
            ([3], None) => Some(MempoolEviction::NotFound),
            ([4], Some(proof)) if proof == [0x11; 32] => Some(MempoolEviction::Removed),
            ([4], Some(_)) => Some(MempoolEviction::OwnershipMismatch),
            _ => unreachable!("the handler should reject invalid input"),
        })
    }

    async fn validator_liveness(
        &self,
    ) -> eyre::Result<crate::rust::api::serde_types::validator_liveness::ValidatorLivenessResponse>
    {
        unreachable!()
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
async fn owned_eviction_route_matches_the_live_admission_receipt() {
    let app = router(Arc::new(Admin));
    let owned = "/admin/deploys/04/evict-owned";
    for (body, status, outcome) in [
        (
            serde_json::json!({
                "reason": "operator review",
                "ownership_proof": "11".repeat(32),
            }),
            StatusCode::OK,
            Some("removed"),
        ),
        (
            serde_json::json!({
                "reason": "operator review",
                "ownership_proof": "22".repeat(32),
            }),
            StatusCode::CONFLICT,
            Some("ownership_mismatch"),
        ),
        (
            serde_json::json!({
                "reason": "operator review",
                "ownership_proof": "not-hex",
            }),
            StatusCode::BAD_REQUEST,
            None,
        ),
        (
            serde_json::json!({"reason": "operator review"}),
            StatusCode::UNPROCESSABLE_ENTITY,
            None,
        ),
    ] {
        let request = Request::post(owned)
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(body.to_string()))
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
async fn mempool_socket_rejects_relative_and_occupied_paths() {
    use std::os::unix::fs::PermissionsExt;

    assert!(bind(std::path::Path::new("relative.sock")).await.is_err());
    let dir = tempfile::tempdir().unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let path = dir.path().join("admin.sock");
    std::fs::write(&path, b"operator file").unwrap();
    let Err(error) = bind(&path).await else {
        panic!("bound an occupied socket path");
    };
    assert!(error.to_string().contains(&path.display().to_string()));
    assert_eq!(std::fs::read(path).unwrap(), b"operator file");
}
