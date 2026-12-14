use std::sync::Arc;

use casper::rust::api::block_report_api::BlockReportAPI;
use consensus_api::ConsensusError;
use consensus_runtime::ConsensusHandle;
use crypto::rust::signatures::signed::Signed;
use models::rust::casper::protocol::casper_message::DeployData;
use prost::Message;

use crate::rust::consensus::casper::api::admin_web_api::AdminWebApi;
use crate::rust::consensus::casper::api::servers::APIServers;
use crate::rust::consensus::casper::api::web_api::WebApi;
use crate::rust::consensus::casper::web::reporting_routes::ReportingHttpRoutes;

#[derive(Debug, thiserror::Error)]
#[error("{message}")]
pub(crate) struct ApiFailure {
    pub status: axum::http::StatusCode,
    pub kind: &'static str,
    pub message: String,
}

pub struct PreparedApplication {
    pub api_servers: APIServers,
    pub(crate) reporting_routes: ReportingHttpRoutes,
    pub web_api: Arc<dyn WebApi + Send + Sync>,
    pub admin_web_api: Arc<dyn AdminWebApi + Send + Sync>,
    pub(crate) block_report_api: Arc<BlockReportAPI>,
}

#[derive(Clone, PartialEq, Message)]
struct DeploySubmission {
    #[prost(message, optional, tag = "1")]
    deploy: Option<models::casper::DeployDataProto>,
    #[prost(bytes = "vec", optional, tag = "2")]
    owner: Option<Vec<u8>>,
}

pub fn encode_submission(
    deploy: models::casper::DeployDataProto,
    owner: Option<[u8; 32]>,
) -> Vec<u8> {
    DeploySubmission {
        deploy: Some(deploy),
        owner: owner.map(|owner| owner.to_vec()),
    }
    .encode_to_vec()
}

pub(crate) fn decode_submission(
    payload: &[u8],
) -> eyre::Result<(Signed<DeployData>, Option<[u8; 32]>)> {
    let submission = DeploySubmission::decode(payload)?;
    let owner = submission
        .owner
        .map(|owner| {
            owner
                .try_into()
                .map_err(|_| eyre::eyre!("Invalid deploy admission receipt"))
        })
        .transpose()?;
    let deploy = submission
        .deploy
        .ok_or_else(|| eyre::eyre!("Missing deploy submission"))?;
    Ok((
        DeployData::from_proto(deploy).map_err(|error| eyre::eyre!(error))?,
        owner,
    ))
}

pub async fn submit(
    handle: &ConsensusHandle,
    deploy: Signed<DeployData>,
    owner: Option<[u8; 32]>,
) -> eyre::Result<String> {
    handle
        .submit(encode_submission(DeployData::to_proto(deploy), owner))
        .await
        .map_err(|error| match error {
            ConsensusError::UnsupportedCapability(_) => {
                eyre::Report::new(casper::rust::api::block_api::DeployValidationError {
                    message: "Deploy was rejected because node is running in read-only mode."
                        .into(),
                })
            }
            ConsensusError::NotReady => {
                eyre::eyre!("Error: Could not deploy, casper instance was not available yet.")
            }
            error => restore_error(error),
        })
}

pub async fn propose(handle: &ConsensusHandle, is_async: bool) -> eyre::Result<String> {
    handle.propose(is_async).await.map_err(|error| match error {
        ConsensusError::UnsupportedCapability(_) => {
            eyre::Report::new(casper::rust::api::block_api::ProposeReadOnlyError)
        }
        ConsensusError::NotReady => {
            eyre::eyre!("Failure: casper instance is not available.")
        }
        error => restore_error(error),
    })
}

pub fn command_error(error: eyre::Report) -> ConsensusError {
    use casper::rust::api::block_api::{DeployValidationError, NoNewDeploysError};
    use casper::rust::casper::DeployError;
    let message = error.to_string();
    for cause in error.chain() {
        if let Some(DeployError::PhloLimitAboveCap {
            phlo_limit,
            max_phlo_limit,
        }) = cause.downcast_ref::<DeployError>()
        {
            return ConsensusError::Rejected {
                code: "casper.phlo-limit-above-cap",
                message,
                detail: [phlo_limit.to_le_bytes(), max_phlo_limit.to_le_bytes()].concat(),
            };
        }
        if let Some(DeployError::DuplicateDeploy(id)) = cause.downcast_ref::<DeployError>() {
            return ConsensusError::Rejected {
                code: "casper.duplicate-deploy".into(),
                message,
                detail: id.to_vec(),
            };
        }
        if cause.downcast_ref::<DeployValidationError>().is_some() {
            return ConsensusError::Rejected {
                code: "casper.deploy-validation".into(),
                message,
                detail: vec![],
            };
        }
        if cause.downcast_ref::<NoNewDeploysError>().is_some() {
            return ConsensusError::Rejected {
                code: "casper.no-new-deploys".into(),
                message,
                detail: vec![],
            };
        }
    }
    let (status, code, message) =
        crate::rust::consensus::casper::web::shared_handlers::classify_error(&error);
    ConsensusError::Rejected {
        code,
        message,
        detail: status.as_u16().to_le_bytes().to_vec(),
    }
}

fn restore_error(error: ConsensusError) -> eyre::Report {
    use casper::rust::api::block_api::{DeployValidationError, NoNewDeploysError};
    use casper::rust::casper::DeployError;
    match error {
        ConsensusError::Rejected {
            code,
            message,
            detail,
        } => match code {
            "casper.phlo-limit-above-cap" => {
                if let Some((limit, cap)) = detail.as_slice().split_first_chunk::<8>() {
                    if let Ok(cap) = cap.try_into() {
                        return eyre::Report::new(DeployError::PhloLimitAboveCap {
                            phlo_limit: i64::from_le_bytes(*limit),
                            max_phlo_limit: i64::from_le_bytes(cap),
                        });
                    }
                }
                eyre::eyre!("Invalid deploy refusal detail")
            }
            "casper.duplicate-deploy" => {
                eyre::Report::new(DeployError::DuplicateDeploy(detail.into()))
            }
            "casper.deploy-validation" => eyre::Report::new(DeployValidationError { message }),
            "casper.no-new-deploys" => eyre::Report::new(NoNewDeploysError),
            _ => {
                let status = detail
                    .as_slice()
                    .try_into()
                    .ok()
                    .map(u16::from_le_bytes)
                    .and_then(|status| axum::http::StatusCode::from_u16(status).ok())
                    .unwrap_or(axum::http::StatusCode::INTERNAL_SERVER_ERROR);
                eyre::Report::new(ApiFailure {
                    status,
                    kind: code,
                    message,
                })
            }
        },
        error => eyre::eyre!(error),
    }
}

#[cfg(test)]
mod tests {
    use casper::rust::api::block_api::{DeployValidationError, NoNewDeploysError};
    use casper::rust::casper::DeployError;

    use super::*;

    #[tokio::test]
    async fn phlo_cap_refusal_header_survives_the_runtime_boundary() {
        use axum::response::IntoResponse;

        use crate::rust::consensus::casper::web::shared_handlers::AppError;

        let bridged = restore_error(command_error(
            DeployError::PhloLimitAboveCap {
                phlo_limit: 20_000_001,
                max_phlo_limit: 20_000_000,
            }
            .into(),
        ));
        let response = AppError(bridged).into_response();
        assert_eq!(response.status(), axum::http::StatusCode::BAD_REQUEST);
        assert_eq!(
            response.headers()["x-deploy-refusal"],
            "phlo_limit_above_cap"
        );
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(body["error"], "illegal_argument");
    }

    #[test]
    fn submission_rejects_invalid_receipt_lengths() {
        let payload = DeploySubmission {
            deploy: Some(models::casper::DeployDataProto::default()),
            owner: Some(vec![1; 31]),
        }
        .encode_to_vec();
        assert_eq!(
            decode_submission(&payload).unwrap_err().to_string(),
            "Invalid deploy admission receipt"
        );
    }

    #[tokio::test]
    async fn native_internal_errors_are_masked_after_runtime_round_trip() {
        use axum::response::IntoResponse;

        use crate::rust::consensus::casper::web::shared_handlers::AppError;

        let error = casper::rust::errors::CasperError::RuntimeError("private storage path".into());
        let bridged = restore_error(command_error(error.into()));
        assert!(bridged.to_string().contains("private storage path"));
        let response = AppError(bridged).into_response();
        assert_eq!(
            response.status(),
            axum::http::StatusCode::INTERNAL_SERVER_ERROR
        );
        let body = axum::body::to_bytes(response.into_body(), 1024)
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(
            body,
            serde_json::json!({
                "error": "runtime_error",
                "message": "Internal server error"
            })
        );
    }

    #[test]
    fn typed_api_errors_survive_the_runtime_boundary() {
        let duplicate = restore_error(command_error(
            DeployError::DuplicateDeploy(vec![1; 64].into()).into(),
        ));
        assert!(matches!(
            duplicate.downcast_ref::<DeployError>(),
            Some(DeployError::DuplicateDeploy(_))
        ));
        let validation = restore_error(command_error(
            DeployValidationError {
                message: "wrong shard".into(),
            }
            .into(),
        ));
        assert!(validation.downcast_ref::<DeployValidationError>().is_some());
        let empty = restore_error(command_error(NoNewDeploysError.into()));
        assert!(empty.downcast_ref::<NoNewDeploysError>().is_some());
        let native = casper::rust::errors::CasperError::RuntimeError("runtime failed".into());
        let bridged = restore_error(command_error(native.into()));
        let (status, kind, _) =
            crate::rust::consensus::casper::web::shared_handlers::classify_error(&bridged);
        assert_eq!(status, axum::http::StatusCode::INTERNAL_SERVER_ERROR);
        assert_eq!(kind, "runtime_error");
    }
}
