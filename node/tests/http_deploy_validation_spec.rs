use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use std::time::Duration;

use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use casper::rust::api::block_report_api::BlockReportAPI;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::report_store::ReportStore;
use casper::rust::safety_oracle::CliqueOracleImpl;
use comm::rust::discovery::node_discovery::NodeDiscovery;
use comm::rust::peer_node::{NodeIdentifier, PeerNode};
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::rp::rp_conf::{RPConf, RPConfCell};
use node::rust::api::admin_web_api::AdminWebApiImpl;
use node::rust::api::web_api::WebApiImpl;
use node::rust::web::shared_handlers::AppState;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::shared::f1r3fly_events::F1r3flyEvents;

struct StubNodeDiscovery;

#[async_trait::async_trait]
impl NodeDiscovery for StubNodeDiscovery {
    async fn discover(&self) -> Result<(), comm::rust::errors::CommError> { Ok(()) }

    fn peers(&self) -> Result<Vec<PeerNode>, comm::rust::errors::CommError> { Ok(vec![]) }

    fn remove_peer(&self, _peer: &PeerNode) -> Result<(), comm::rust::errors::CommError> { Ok(()) }
}

fn app_state(engine_cell: EngineCell) -> AppState {
    let local = PeerNode::new(
        NodeIdentifier::new("0a0b0c0d00000000000000000000000000000000")
            .expect("valid test node ID"),
        "localhost".to_string(),
        40400,
        40404,
    );
    let block_store = KeyValueBlockStore::new(
        Arc::new(InMemoryKeyValueStore::new()),
        Arc::new(InMemoryKeyValueStore::new()),
    );
    let block_report_api = BlockReportAPI::new(
        casper::rust::reporting_casper::noop(),
        ReportStore::new(Arc::new(InMemoryKeyValueStore::new())),
        engine_cell.clone(),
        block_store,
        CliqueOracleImpl,
        false,
    );
    let rp_conf_cell = RPConfCell::new(RPConf::new(
        local,
        "testnet".to_string(),
        comm::rust::rp::chain_id::ChainIdCell::unknown(),
        None,
        Duration::from_secs(1),
        8,
        2,
    ));
    let connections_cell = ConnectionsCell::new();
    let node_discovery: Arc<dyn NodeDiscovery + Send + Sync> = Arc::new(StubNodeDiscovery);
    let is_ready = Arc::new(AtomicBool::new(true));

    let engine_cell = Arc::new(engine_cell);
    let web_api = WebApiImpl::new(
        10,
        false,
        "testnet".to_string(),
        "root".to_string(),
        1.into(),
        "F1R3".to_string(),
        "F1R3".to_string(),
        8,
        true,
        false,
        block_report_api.clone(),
        models::rhoapi::Par::default(),
        engine_cell.clone(),
        rp_conf_cell.clone(),
        connections_cell.clone(),
        node_discovery.clone(),
        None,
        100,
        10,
        is_ready,
    );
    let events = F1r3flyEvents::new();
    AppState::new(
        Arc::new(AdminWebApiImpl::new(None, None, engine_cell)),
        Arc::new(web_api),
        Arc::new(block_report_api),
        rp_conf_cell,
        Arc::new(connections_cell),
        node_discovery,
        Arc::new(events.consume()),
        events.startup_buffer(),
    )
}

mod http_deploy_validation {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use axum::body::{to_bytes, Body};
    use axum::http::{Request, StatusCode};
    use axum::Router;
    use casper::rust::api::block_api::DeployValidationError;
    use casper::rust::casper::MultiParentCasper;
    use casper::rust::engine::engine::Engine;
    use casper::rust::errors::CasperError;
    // Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): the signing imports served the body-only request of the retired route, and the
    // tests post offers. It was:
    // git show 14b867d52:node/tests/http_deploy_validation_spec.rs | sed -n '110,114p'
    use models::rust::casper::protocol::casper_message::CasperMessage;
    use models::rust::deploy_request::OfferedDeployRequest;
    use node::rust::web::web_api_routes::WebApiRoutes;
    use serde_json::{json, Value};
    // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): the import of `TokenAmount` for the body-only request. Restore:
    // git show 14b867d52:node/tests/http_deploy_validation_spec.rs | sed -n '117,117p'
    use tower::ServiceExt;

    use super::*;

    struct AdmissionProbe(Arc<AtomicUsize>);

    #[async_trait::async_trait]
    impl Engine for AdmissionProbe {
        async fn init(&self) -> Result<(), CasperError> { Ok(()) }

        async fn handle(&self, _: PeerNode, _: CasperMessage) -> Result<(), CasperError> { Ok(()) }

        fn with_casper(&self) -> Option<Arc<dyn MultiParentCasper + Send + Sync>> {
            self.0.fetch_add(1, Ordering::SeqCst);
            None
        }
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): `signed_request`, the body-only request of the retired route `POST /deploy`.
    // Restore:
    // git show 14b867d52:node/tests/http_deploy_validation_spec.rs | sed -n '136,166p'

    async fn router() -> (Router, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let engine = EngineCell::init();
        engine.set(Arc::new(AdmissionProbe(calls.clone()))).await;
        let router = WebApiRoutes::create_router().with_state(app_state(engine));
        (router, calls)
    }

    async fn response(router: Router, body: String, content_type: &str) -> (StatusCode, Value) {
        let response = router
            .oneshot(
                Request::builder()
                    .method("POST")
                    // Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's
                    // ruling of 2026-11-29): the offered deploy route; the body-only route retires.
                    // The line was `.uri("/deploy")`.
                    .uri("/deploy/offered")
                    .header("content-type", content_type)
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = to_bytes(response.into_body(), usize::MAX).await.unwrap();
        (status, serde_json::from_slice(&bytes).unwrap())
    }

    // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): `invalid_deploys_return_400_without_reaching_admission` and
    // `valid_exact_values_reach_admission_and_internal_failures_remain_500`, which checked the
    // body-only request of the retired route `POST /deploy`: its amounts, hexadecimal fields,
    // signature algorithm and signature, and its exact values on the way to admission. An offer
    // carries its deploy as canonical protobuf, whose decode refusals
    // `an_offered_request_decodes_only_its_canonical_encoding` (models/src/rust/deploy_request.rs)
    // and `offered_http_wire_decoding_preserves_full_proto_and_rejects_noncanonical_data`
    // (node/src/rust/api/web_api.rs) check. Restore:
    // git show 14b867d52:node/tests/http_deploy_validation_spec.rs | sed -n '193,264p'

    #[tokio::test]
    async fn invalid_json_fields_return_422_and_preserve_other_rejection_statuses() {
        // Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
        // 2026-11-29): the invalid JSON fields are those of an offer, the body of the active deploy
        // route. It was:
        // git show 14b867d52:node/tests/http_deploy_validation_spec.rs | sed -n '268,307p'
        let (router, calls) = router().await;
        for request in [
            json!({ "deployDataProtoBase64": 1 }),
            json!({ "deployDataProtoBase64": ["AA=="] }),
            json!({}),
        ] {
            let (status, body) =
                response(router.clone(), request.to_string(), "application/json").await;
            assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY, "{body}");
            assert_eq!(body["error"], "invalid_request_body");
        }
        for (text, content_type, expected) in [
            ("{", "application/json", StatusCode::BAD_REQUEST),
            ("{}", "text/plain", StatusCode::UNSUPPORTED_MEDIA_TYPE),
        ] {
            let (status, body) = response(router.clone(), text.into(), content_type).await;
            assert_eq!(status, expected);
            assert_eq!(body["error"], "invalid_request_body");
        }
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's ruling of
    // 2026-11-29): the programmatic refusal of an offer that does not decode keeps the validation
    // error type, as the refusal of a body-only request with invalid parameters did. It was:
    // git show 14b867d52:node/tests/http_deploy_validation_spec.rs | sed -n '319,327p'
    #[tokio::test]
    async fn programmatic_invalid_offers_retain_validation_error_type() {
        let web = app_state(EngineCell::init()).web_api;
        let request = OfferedDeployRequest {
            deploy_data_proto_base64: "not base64".into(),
        };
        let error = web
            .deploy_offered(request)
            .await
            .expect_err("an offer that is not base64 is refused");
        assert!(error.downcast_ref::<DeployValidationError>().is_some());
        assert!(error.to_string().contains("Invalid offered-funded base64"));
    }

    #[test]
    fn json_routes_document_extraction_errors_in_all_openapi_artifacts() {
        use node::rust::web::web_api_docs::{AdminApi, PublicApi};
        use utoipa::OpenApi;

        let static_api: Value =
            serde_json::from_str(include_str!("../../docs/rnode-api/rnode-openapi.json")).unwrap();
        for api in [PublicApi::openapi(), AdminApi::openapi()] {
            let api = serde_json::to_value(api).unwrap();
            for route in [
                // Retired by the ca-canary merge of 2026-11-28 (D.1-D.3, API sweep; the user's
                // ruling of 2026-11-29): the retired route `/deploy`. Restore:
                // git show 14b867d52:node/tests/http_deploy_validation_spec.rs | sed -n '339,339p'
                "/explore-deploy",
                "/explore-deploy-by-block-hash",
                "/api/prepare-deploy",
                "/api/data-at-name-by-block-hash",
                "/api/estimate-cost",
            ] {
                let responses = &api["paths"][route]["post"]["responses"];
                let static_route = route.strip_prefix("/api").unwrap_or(route);
                let static_responses = &static_api["paths"][static_route]["post"]["responses"];
                for status in ["400", "415", "422"] {
                    let response = &responses[status];
                    assert_eq!(
                        response["content"]["application/json"]["schema"]["$ref"],
                        "#/components/schemas/ApiErrorResponse",
                        "{route}: {status}"
                    );
                    assert_eq!(
                        static_responses[status]["schema"]["$ref"],
                        "#/definitions/ApiErrorResponse",
                        "{route}: {status}"
                    );
                }
                for status in ["415", "422"] {
                    for responses in [responses, static_responses] {
                        assert!(
                            responses[status]["description"]
                                .as_str()
                                .unwrap()
                                .contains("invalid_request_body"),
                            "{route}: {status}"
                        );
                    }
                }
                assert_eq!(
                    static_api["paths"][static_route]["post"]["consumes"],
                    json!(["application/json"])
                );
            }
            assert_eq!(
                api["components"]["schemas"]["ApiErrorResponse"]["required"],
                json!(["error", "message"])
            );
            let error_description = api["components"]["schemas"]["ApiErrorResponse"]["properties"]
                ["error"]["description"]
                .as_str()
                .unwrap();
            for heading in [
                "**415 Unsupported Media Type:**",
                "**422 Unprocessable Entity:**",
            ] {
                let section = error_description.split_once(heading).unwrap().1;
                assert!(section
                    .split("**")
                    .next()
                    .unwrap()
                    .contains("invalid_request_body"));
            }
        }
        assert_eq!(
            static_api["definitions"]["ApiErrorResponse"]["required"],
            json!(["error", "message"])
        );
    }
}
