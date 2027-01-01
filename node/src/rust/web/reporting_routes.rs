use axum::body::{Body, Bytes};
use axum::extract::State;
use axum::http::{header, StatusCode};
use axum::response::{IntoResponse, Json, Response};
use axum::routing::get;
use axum::Router;
use casper::rust::api::block_report_api::BlockReportError;
use casper::rust::report_store::EncodedBlockReport;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::rust::api::serde_types::deploy_info::{DeployInfoSerde, DeployInfoWithEventDataSerde};
use crate::rust::api::serde_types::light_block_info::LightBlockInfoSerde;
use crate::rust::api::serde_types::system_deploy_info::SystemDeployInfoWithEventSerde;
use crate::rust::web::shared_handlers::{AppQuery, AppState};

pub struct ReportingRoutes;

#[derive(Debug, Serialize, Deserialize, ToSchema)]
#[serde(tag = "type")]
pub enum ReportResponse {
    #[serde(rename = "block-traces-report")]
    BlockTracesReport {
        #[schema(value_type = Object)]
        report: Value,
    },
    #[serde(rename = "block-report-error")]
    BlockReportError { error_message: String },
}

#[derive(Debug, Deserialize)]
pub struct TraceQuery {
    #[serde(rename = "blockHash")]
    pub block_hash: String,
    #[serde(rename = "forceReplay")]
    pub force_replay: Option<bool>,
}

pub type ReportingHttpRoutes = Router<AppState>;

impl ReportingRoutes {
    pub fn create_router() -> Router<AppState> { Router::new().route("/trace", get(trace_handler)) }
}

#[utoipa::path(
        get,
        path = "/reporting/trace",
        params(
            ("blockHash" = String, Query, description = "Block hash to generate the trace report for"),
            ("forceReplay" = Option<bool>, Query, description = "If `true`, discards any cached trace and re-replays the block from scratch (default: `false`)"),
        ),
        responses(
            (status = 200, description = "Block trace report (tagged: block-traces-report or block-report-error)", body = ReportResponse),
            (status = 400, description = "Invalid parameters"),
        ),
        tag = "Reporting"
    )]
pub async fn trace_handler(
    State(app_state): State<AppState>,
    AppQuery(params): AppQuery<TraceQuery>,
) -> Response {
    if params.block_hash.is_empty() {
        let error_response = ReportResponse::BlockReportError {
            error_message: "blockHash query parameter is required and must not be empty"
                .to_string(),
        };
        return (StatusCode::BAD_REQUEST, Json(error_response)).into_response();
    }

    let block_hash = match Blake2b256Hash::try_from_hex(&params.block_hash) {
        Ok(hash) => hash,
        Err(_) => {
            let error_response = ReportResponse::BlockReportError {
                error_message: format!("'{}' is not a valid hex hash", params.block_hash),
            };
            return (StatusCode::BAD_REQUEST, Json(error_response)).into_response();
        }
    };

    let force_replay = params.force_replay.unwrap_or(false);

    match app_state
        .block_report_api
        .block_report_encoded(block_hash.to_bytes_prost(), force_replay)
        .await
    {
        Ok(report) => match stream_trace_report(report) {
            Ok(response) => response,
            Err(error_message) => (
                StatusCode::INTERNAL_SERVER_ERROR,
                Json(ReportResponse::BlockReportError { error_message }),
            )
                .into_response(),
        },
        Err(e) => {
            let status = match &e {
                BlockReportError::BlockNotFound(_) => StatusCode::NOT_FOUND,
                BlockReportError::ReadOnlyRequired => StatusCode::BAD_REQUEST,
                // Pruned pre-state does not come back, so this is terminal for
                // the block rather than something to retry.
                BlockReportError::StateUnavailable(_) => StatusCode::GONE,
                // Issue #1157: a pruned-state refusal is terminal for this
                // node — the state has been swept past the retention floor
                // and will not return. Same 410 Gone as StateUnavailable;
                // the typed field in the response body distinguishes the
                // two for clients that parse it.
                BlockReportError::PrunedState { .. } => StatusCode::GONE,
                BlockReportError::ExcessivePhloLimit { .. } => StatusCode::UNPROCESSABLE_ENTITY,
                BlockReportError::Busy => StatusCode::SERVICE_UNAVAILABLE,
                BlockReportError::CasperNotInitialized => StatusCode::INTERNAL_SERVER_ERROR,
                BlockReportError::ReplayFailed(_) => StatusCode::INTERNAL_SERVER_ERROR,
                BlockReportError::PostStateMismatch { .. } => StatusCode::INTERNAL_SERVER_ERROR,
                BlockReportError::BlockInfoError(_) => StatusCode::INTERNAL_SERVER_ERROR,
                BlockReportError::StoreError(_) => StatusCode::INTERNAL_SERVER_ERROR,
                BlockReportError::SemaphoreError(_) => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (
                status,
                Json(ReportResponse::BlockReportError {
                    error_message: e.to_string(),
                }),
            )
                .into_response()
        }
    }
}

/// The base64 post-state hash, serialized as `BlockEventInfoSerde` does.
#[derive(Serialize)]
struct PostStateHash(#[serde(with = "crate::rust::api::serde_types::base64_bytes")] Vec<u8>);

/// Sends the trace report as a JSON body that is written one deploy at a time.
///
/// A decoded report takes about 25 times its encoded size on the heap
/// (#1536), and the response used to build a JSON value of the whole report
/// besides. The deploy infos are checked first, because a conversion that
/// fails after the status is sent cannot change it.
fn stream_trace_report(report: EncodedBlockReport) -> Result<Response, String> {
    let mut invalid = None;
    report
        .for_each_deploy_info(|info| {
            if invalid.is_none() {
                invalid = DeployInfoSerde::try_from(info).err().map(|e| e.to_string());
            }
        })
        .map_err(|e| e.to_string())?;
    if let Some(error) = invalid {
        return Err(error);
    }

    let (sender, receiver) = tokio::sync::mpsc::channel::<Result<Bytes, std::io::Error>>(4);
    tokio::task::spawn_blocking(move || {
        let sent = write_trace_report(&report, |chunk| {
            sender.blocking_send(Ok(Bytes::from(chunk))).is_ok()
        });
        if let Err(error) = sent {
            tracing::warn!(
                target: "f1r3fly.node.web.reporting",
                %error,
                "Block trace report stopped while it was sent"
            );
            let _ = sender.blocking_send(Err(std::io::Error::other(error)));
        }
    });
    let body = Body::from_stream(tokio_stream::wrappers::ReceiverStream::new(receiver));
    Ok(([(header::CONTENT_TYPE, "application/json")], body).into_response())
}

/// Writes the JSON of `ReportResponse::BlockTracesReport` for `report` in
/// chunks, decoding one deploy at a time. Stops early when `write` returns
/// false, which means the client has gone.
///
/// The whole-report response serialized a `serde_json::Value`, so each part
/// goes through a `Value` here too, and the keys of the report come in the
/// order of a `serde_json::Map`. The bytes are then the same.
fn write_trace_report(
    report: &EncodedBlockReport,
    mut write: impl FnMut(Vec<u8>) -> bool,
) -> Result<(), String> {
    fn append<T: Serialize>(chunk: &mut Vec<u8>, value: &T) -> Result<(), String> {
        let value = serde_json::to_value(value).map_err(|e| e.to_string())?;
        serde_json::to_writer(chunk, &value).map_err(|e| e.to_string())
    }

    let mut keys = serde_json::Map::new();
    for key in ["blockInfo", "deploys", "systemDeploys", "postStateHash"] {
        keys.insert(key.to_string(), Value::Null);
    }

    if !write(br#"{"type":"block-traces-report","report":{"#.to_vec()) {
        return Ok(());
    }
    for (index, key) in keys.keys().enumerate() {
        let mut chunk = Vec::new();
        if index > 0 {
            chunk.push(b',');
        }
        append(&mut chunk, key)?;
        chunk.push(b':');
        let open = match key.as_str() {
            "blockInfo" => {
                let block_info = report
                    .block_info()
                    .map_err(|e| e.to_string())?
                    .map(LightBlockInfoSerde::from);
                append(&mut chunk, &block_info)?;
                write(chunk)
            }
            "postStateHash" => {
                let hash = report.post_state_hash().map_err(|e| e.to_string())?;
                append(&mut chunk, &PostStateHash(hash))?;
                write(chunk)
            }
            "deploys" => {
                chunk.push(b'[');
                write_array(chunk, &mut write, |visit| {
                    report.for_each_deploy(|deploy| {
                        visit(
                            DeployInfoWithEventDataSerde::try_from(deploy)
                                .map_err(|e| e.to_string())
                                .and_then(|deploy| {
                                    let mut item = Vec::new();
                                    append(&mut item, &deploy).map(|()| item)
                                }),
                        )
                    })
                })?
            }
            _ => {
                chunk.push(b'[');
                write_array(chunk, &mut write, |visit| {
                    report.for_each_system_deploy(|deploy| {
                        let mut item = Vec::new();
                        visit(
                            append(&mut item, &SystemDeployInfoWithEventSerde::from(deploy))
                                .map(|()| item),
                        )
                    })
                })?
            }
        };
        if !open {
            return Ok(());
        }
    }
    write(b"}}".to_vec());
    Ok(())
}

/// Writes `head`, then the items that `for_each` visits separated by commas,
/// then `]`. Returns whether the client is still there.
fn write_array(
    head: Vec<u8>,
    write: &mut impl FnMut(Vec<u8>) -> bool,
    for_each: impl FnOnce(
        &mut dyn FnMut(Result<Vec<u8>, String>),
    ) -> Result<(), casper::rust::report_store::ReportDecodeError>,
) -> Result<bool, String> {
    if !write(head) {
        return Ok(false);
    }
    let mut open = true;
    let mut failure = None;
    let mut first = true;
    for_each(&mut |item| {
        if !open || failure.is_some() {
            return;
        }
        match item {
            Ok(mut item) => {
                if !first {
                    item.insert(0, b',');
                }
                first = false;
                open = write(item);
            }
            Err(error) => failure = Some(error),
        }
    })
    .map_err(|e| e.to_string())?;
    if let Some(error) = failure {
        return Err(error);
    }
    Ok(open && write(b"]".to_vec()))
}

#[cfg(test)]
mod tests {
    use models::casper::{
        report_proto, BlockEventInfo, DeployInfo, DeployInfoWithEventData, LightBlockInfo,
        ReportProduceProto, ReportProto, SingleReport, SystemDeployInfoWithEventData,
    };
    use models::rhoapi::{Expr, ListParWithRandom, Par};

    use super::*;
    use crate::rust::api::serde_types::block_event_info::BlockEventInfoSerde;

    fn produce(value: i64) -> ReportProto {
        let par = Par {
            exprs: vec![Expr {
                expr_instance: Some(models::rhoapi::expr::ExprInstance::GInt(value)),
            }],
            ..Default::default()
        };
        ReportProto {
            report: Some(report_proto::Report::Produce(ReportProduceProto {
                channel: Some(par.clone()),
                data: Some(ListParWithRandom {
                    pars: vec![par],
                    ..Default::default()
                }),
            })),
        }
    }

    fn deploy(sig: &str, events: i64) -> DeployInfoWithEventData {
        DeployInfoWithEventData {
            deploy_info: Some(DeployInfo {
                sig: sig.to_string(),
                deployer: "04ab".to_string(),
                term: "Nil".to_string(),
                phlo_price: "1".to_string(),
                ..Default::default()
            }),
            report: vec![SingleReport {
                events: (0..events).map(produce).collect(),
                phase: 2,
            }],
        }
    }

    fn whole_report_json(report: BlockEventInfo) -> Vec<u8> {
        let serde = BlockEventInfoSerde::try_from(report).unwrap();
        serde_json::to_vec(&ReportResponse::BlockTracesReport {
            report: serde_json::to_value(&serde).unwrap(),
        })
        .unwrap()
    }

    fn streamed_json(report: &BlockEventInfo) -> Vec<u8> {
        let mut body = Vec::new();
        write_trace_report(&EncodedBlockReport::encode(report), |chunk| {
            body.extend(chunk);
            true
        })
        .unwrap();
        body
    }

    #[test]
    fn the_streamed_trace_report_is_the_json_of_the_whole_report() {
        let reports = [
            BlockEventInfo {
                block_info: Some(LightBlockInfo {
                    block_hash: "block".to_string(),
                    block_number: 7,
                    ..Default::default()
                }),
                deploys: vec![deploy("a", 3), deploy("b", 0), deploy("c", 2)],
                system_deploys: vec![SystemDeployInfoWithEventData {
                    system_deploy: None,
                    report: vec![SingleReport {
                        events: vec![produce(9)],
                        phase: 0,
                    }],
                }],
                post_state_hash: vec![7u8; 32].into(),
            },
            BlockEventInfo::default(),
        ];
        for report in reports {
            let streamed = streamed_json(&report);
            assert_eq!(
                String::from_utf8(streamed).unwrap(),
                String::from_utf8(whole_report_json(report)).unwrap()
            );
        }
    }

    #[test]
    fn the_streamed_trace_report_stops_when_the_client_is_gone() {
        let report = EncodedBlockReport::encode(&BlockEventInfo {
            deploys: vec![deploy("a", 1), deploy("b", 1)],
            ..Default::default()
        });
        let mut chunks = 0;
        write_trace_report(&report, |_| {
            chunks += 1;
            false
        })
        .unwrap();
        assert_eq!(chunks, 1);
    }
}
