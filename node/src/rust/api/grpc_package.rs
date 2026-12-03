// See node/src/main/scala/coop/rchain/node/api/package.scala

use std::future::Future;
use std::pin::Pin;
use std::task::{Context, Poll};
use std::time::Duration;

use tonic::codec::Codec;
use tonic::codegen::http;
use tower::Service;

use super::{DeployIngressBusy, DeployRequestLimiter};

#[derive(Clone)]
pub(crate) struct DeployIngressService<S> {
    inner: S,
    limiter: DeployRequestLimiter,
}

impl<S> DeployIngressService<S> {
    pub(crate) fn new(inner: S, limiter: DeployRequestLimiter) -> Self { Self { inner, limiter } }
}

impl<S: tonic::server::NamedService> tonic::server::NamedService for DeployIngressService<S> {
    const NAME: &'static str = S::NAME;
}

impl<S, B> Service<http::Request<B>> for DeployIngressService<S>
where
    S: Service<http::Request<B>, Response = http::Response<tonic::body::Body>>,
    S::Future: Send + 'static,
    S::Error: 'static,
{
    type Response = S::Response;
    type Error = S::Error;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        self.inner.poll_ready(cx)
    }

    fn call(&mut self, mut request: http::Request<B>) -> Self::Future {
        let status_query = match request.uri().path() {
            "/casper.v1.DeployService/doDeploy" => false,
            "/casper.v1.DeployService/deployFinalizationStatus" => true,
            _ => return Box::pin(self.inner.call(request)),
        };
        let permit = match self.limiter.try_acquire() {
            Ok(permit) => permit,
            Err(error) => {
                return Box::pin(async move { Ok(deploy_busy_response(error, status_query)) })
            }
        };
        request.extensions_mut().insert(permit.clone());
        let response = self.inner.call(request);
        Box::pin(async move {
            let _permit = permit;
            response.await
        })
    }
}

fn deploy_busy_response(
    error: DeployIngressBusy,
    status_query: bool,
) -> http::Response<tonic::body::Body> {
    use models::casper::v1::{
        deploy_finalization_status_response, deploy_response, DeployFinalizationStatusResponse,
        DeployResponse,
    };
    use models::servicemodelapi::ServiceError;

    let error = ServiceError {
        messages: vec![error.to_string()],
    };
    if status_query {
        encode_grpc_response(DeployFinalizationStatusResponse {
            message: Some(deploy_finalization_status_response::Message::Error(error)),
        })
    } else {
        encode_grpc_response(DeployResponse {
            message: Some(deploy_response::Message::Error(error)),
        })
    }
}

fn encode_grpc_response<M: prost::Message + Send + 'static>(
    message: M,
) -> http::Response<tonic::body::Body> {
    let mut codec = tonic_prost::ProstCodec::<M, ()>::default();
    let body = tonic::codec::EncodeBody::new_server(
        codec.encoder(),
        tokio_stream::once(Ok(message)),
        None,
        Default::default(),
        None,
    );
    let mut response = http::Response::new(tonic::body::Body::new(body));
    response.headers_mut().insert(
        http::header::CONTENT_TYPE,
        http::HeaderValue::from_static("application/grpc"),
    );
    response
}

use models::casper::v1::deploy_service_server::DeployServiceServer;
use models::casper::v1::propose_service_server::ProposeServiceServer;
use tonic::transport::Server as TonicServer;

use crate::rust::api::deploy_grpc_service_v1::DeployGrpcServiceV1Impl;
use crate::rust::api::lsp_grpc_service::lsp::lsp_server::LspServer;
use crate::rust::api::lsp_grpc_service::LspGrpcServiceImpl;
use crate::rust::api::propose_grpc_service_v1::ProposeGrpcServiceV1Impl;
use crate::rust::api::repl_grpc_service::repl::repl_server::ReplServer;
use crate::rust::api::repl_grpc_service::ReplGrpcServiceImpl;

pub const FILE_DESCRIPTOR_SET: &[u8] =
    include_bytes!("../../../build/descriptors/reflection_protos.bin");

// Note: Deploy and Propose services are defined in the models crate
// These would be imported from models::casper::v1::{deploy_service_v1_server, propose_service_v1_server}

// RFC 9113 §6.5.2: SETTINGS_MAX_FRAME_SIZE must lie in [2^14, 2^24 - 1]. The
// configured gRPC message size doubles as the frame-size hint here, but the two
// are independent limits — a binary 16 MiB message size (2^24, the issue #20
// value) is one past the frame cap, and h2 asserts on out-of-range values,
// resetting every connection. The shipped default escapes only because
// defaults.conf's "16M" parses as SI 16,000,000. Clamp the frame size only;
// the message size is enforced by each service's decoder in
// `acquire_internal_server` and `acquire_external_server`.
const HTTP2_FRAME_SIZE_MIN: u32 = 1 << 14;
const HTTP2_FRAME_SIZE_MAX: u32 = (1 << 24) - 1;

fn http2_frame_size(max_message_size: usize) -> u32 {
    u32::try_from(max_message_size)
        .unwrap_or(HTTP2_FRAME_SIZE_MAX)
        .clamp(HTTP2_FRAME_SIZE_MIN, HTTP2_FRAME_SIZE_MAX)
}

/// Shared transport configuration for both the internal and external gRPC servers.
fn configure_server(
    max_message_size: usize,
    keep_alive_time: Duration,
    keep_alive_timeout: Duration,
    tcp_keepalive_time: Duration,
    request_timeout: Duration,
    max_connection_age: Duration,
    max_connection_age_grace: Duration,
) -> TonicServer {
    TonicServer::builder()
        .tcp_keepalive(Some(tcp_keepalive_time))
        .max_frame_size(Some(http2_frame_size(max_message_size)))
        .http2_keepalive_interval(Some(keep_alive_time))
        .http2_keepalive_timeout(Some(keep_alive_timeout))
        .http2_adaptive_window(Some(true))
        .timeout(request_timeout)
        .max_connection_age(max_connection_age)
        .max_connection_age_grace(max_connection_age_grace)
        .concurrency_limit_per_connection(1024)
}

/// Create an internal gRPC server with all services (Repl, Propose, Deploy, Lsp)
///
/// This function creates a gRPC server that includes all available services:
/// - REPL service for executing Rholang code
/// - Propose service for block proposals
/// - Deploy service for deploying contracts and querying blocks
/// - LSP service for code validation
///
/// Returns a router that can be started with `GrpcServer::start_with_router`.
///
/// # Arguments
/// * `repl_grpc_service` - REPL service implementation
/// * `deploy_grpc_service` - Deploy service implementation
/// * `propose_grpc_service` - Propose service implementation
/// * `lsp_grpc_service` - LSP service implementation
/// * `max_message_size` - Maximum inbound message size in bytes
/// * `keep_alive_time` - Duration for keep-alive ping interval
/// * `keep_alive_timeout` - Duration to wait for keep-alive ping acknowledgment
/// * `tcp_keepalive_time` - TCP keep-alive duration
/// * `request_timeout` - Per-request timeout
/// * `max_connection_age` - Maximum age of a connection before it is recycled
/// * `max_connection_age_grace` - Grace period for closing connections after max_connection_age
pub async fn acquire_internal_server(
    repl_grpc_service: ReplGrpcServiceImpl,
    deploy_grpc_service: DeployGrpcServiceV1Impl,
    propose_grpc_service: ProposeGrpcServiceV1Impl,
    lsp_grpc_service: LspGrpcServiceImpl,
    max_message_size: usize,
    keep_alive_time: Duration,
    keep_alive_timeout: Duration,
    tcp_keepalive_time: Duration,
    request_timeout: Duration,
    max_connection_age: Duration,
    max_connection_age_grace: Duration,
) -> Result<tonic::transport::server::Router, Box<dyn std::error::Error + Send + Sync>> {
    // Create adapter wrappers that implement the proto-generated server traits
    // Note: These adapters need to be implemented separately to bridge between
    // the trait-based service implementations and the proto-generated server traits
    let repl_server =
        ReplServer::new(repl_grpc_service).max_decoding_message_size(max_message_size);
    let lsp_server = LspServer::new(lsp_grpc_service).max_decoding_message_size(max_message_size);
    let propose_server =
        ProposeServiceServer::new(propose_grpc_service).max_decoding_message_size(max_message_size);
    let limiter = deploy_grpc_service.deploy_limiter().clone();
    let deploy_server = DeployIngressService::new(
        DeployServiceServer::new(deploy_grpc_service).max_decoding_message_size(max_message_size),
        limiter,
    );

    let reflection_service = tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(FILE_DESCRIPTOR_SET)
        .build_v1()?
        .max_decoding_message_size(max_message_size);

    // Build the server router with all services
    let router = configure_server(
        max_message_size,
        keep_alive_time,
        keep_alive_timeout,
        tcp_keepalive_time,
        request_timeout,
        max_connection_age,
        max_connection_age_grace,
    )
    .add_service(repl_server)
    .add_service(lsp_server)
    .add_service(deploy_server)
    .add_service(propose_server)
    .add_service(reflection_service);

    Ok(router)
}

/// Create an external gRPC server with only the Deploy service
///
/// This function creates a gRPC server that only includes the Deploy service,
/// intended for external access without internal administrative services.
///
/// Returns a router that can be started with `GrpcServer::start_with_router`.
///
/// # Arguments
/// * `deploy_grpc_service` - Deploy service implementation
/// * `max_message_size` - Maximum inbound message size in bytes
/// * `keep_alive_time` - Duration for keep-alive ping interval
/// * `keep_alive_timeout` - Duration to wait for keep-alive ping acknowledgment
/// * `tcp_keepalive_time` - TCP keep-alive duration
/// * `request_timeout` - Per-request timeout
/// * `max_connection_age` - Maximum age of a connection before it is recycled
/// * `max_connection_age_grace` - Grace period for closing connections after max_connection_age
pub fn acquire_external_server(
    deploy_grpc_service: DeployGrpcServiceV1Impl,
    max_message_size: usize,
    keep_alive_time: Duration,
    keep_alive_timeout: Duration,
    tcp_keepalive_time: Duration,
    request_timeout: Duration,
    max_connection_age: Duration,
    max_connection_age_grace: Duration,
) -> Result<tonic::transport::server::Router, Box<dyn std::error::Error + Send + Sync>> {
    // Create adapter wrappers that implement the proto-generated server traits
    // Note: These adapters need to be implemented separately to bridge between
    // the trait-based service implementations and the proto-generated server traits
    let limiter = deploy_grpc_service.deploy_limiter().clone();
    let deploy_server = DeployIngressService::new(
        DeployServiceServer::new(deploy_grpc_service).max_decoding_message_size(max_message_size),
        limiter,
    );

    let reflection_service = tonic_reflection::server::Builder::configure()
        .register_encoded_file_descriptor_set(FILE_DESCRIPTOR_SET)
        .build_v1()?
        .max_decoding_message_size(max_message_size);

    // Build the server router with all services
    let router = configure_server(
        max_message_size,
        keep_alive_time,
        keep_alive_timeout,
        tcp_keepalive_time,
        request_timeout,
        max_connection_age,
        max_connection_age_grace,
    )
    .add_service(deploy_server)
    .add_service(reflection_service);

    Ok(router)
}

#[cfg(test)]
mod tests {
    use std::panic;
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use tonic::transport::server::TcpIncoming;
    use tonic::transport::Endpoint;

    use super::{
        configure_server, http2_frame_size, FILE_DESCRIPTOR_SET, HTTP2_FRAME_SIZE_MAX,
        HTTP2_FRAME_SIZE_MIN,
    };

    // Binary 16 MiB — the issue #20 configuration, exactly one past the HTTP/2
    // frame-size cap. NOT the shipped default: defaults.conf's "16M" parses as
    // SI 16,000,000, which sits just under the cap.
    const ISSUE_20_MESSAGE_SIZE: usize = 16 * 1024 * 1024;

    #[test]
    fn frame_size_is_clamped_to_the_http2_range() {
        assert_eq!(
            http2_frame_size(ISSUE_20_MESSAGE_SIZE),
            HTTP2_FRAME_SIZE_MAX
        );
        assert_eq!(http2_frame_size(usize::MAX), HTTP2_FRAME_SIZE_MAX);
        assert_eq!(http2_frame_size(0), HTTP2_FRAME_SIZE_MIN);
        assert_eq!(http2_frame_size(1 << 20), 1 << 20);
    }

    /// Reads the server's initial SETTINGS frame off a raw HTTP/2 connection and
    /// returns the advertised SETTINGS_MAX_FRAME_SIZE (0x5), if present.
    async fn advertised_max_frame_size(addr: std::net::SocketAddr) -> Option<u32> {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let mut stream = tokio::net::TcpStream::connect(addr)
            .await
            .expect("tcp connect");
        stream
            .write_all(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n")
            .await
            .expect("client preface");
        stream
            .write_all(&[0, 0, 0, 4, 0, 0, 0, 0, 0])
            .await
            .expect("empty client SETTINGS");

        let mut header = [0u8; 9];
        stream.read_exact(&mut header).await.expect("frame header");
        let len = u32::from_be_bytes([0, header[0], header[1], header[2]]) as usize;
        assert_eq!(header[3], 0x4, "first server frame must be SETTINGS");
        let mut payload = vec![0u8; len];
        stream.read_exact(&mut payload).await.expect("payload");
        payload.chunks_exact(6).find_map(|s| {
            (u16::from_be_bytes([s[0], s[1]]) == 0x5)
                .then(|| u32::from_be_bytes([s[2], s[3], s[4], s[5]]))
        })
    }

    /// A binary 16 MiB message size — the issue #20 configuration — is one past
    /// the HTTP/2 frame-size cap (RFC 9113 §6.5.2). Passed through unclamped,
    /// h2 asserts on the invalid
    /// SETTINGS value (`DEFAULT_MAX_FRAME_SIZE <= val && val <= MAX_MAX_FRAME_SIZE`,
    /// h2 frame/settings.rs) — panicking the serving task and resetting every
    /// inbound connection (issue #20). The clamp must both keep the server
    /// alive and make it advertise the capped value.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn issue_20_message_size_advertises_clamped_frame_size() {
        let incoming =
            TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).expect("bind ephemeral port");
        let addr = incoming.local_addr().expect("resolve bound address");

        let reflection_service = tonic_reflection::server::Builder::configure()
            .register_encoded_file_descriptor_set(FILE_DESCRIPTOR_SET)
            .build_v1()
            .expect("build reflection service");

        let router = configure_server(
            ISSUE_20_MESSAGE_SIZE,
            Duration::from_secs(10),
            Duration::from_secs(5),
            Duration::from_secs(10),
            Duration::from_secs(30),
            Duration::from_secs(60),
            Duration::from_secs(5),
        )
        .add_service(reflection_service);

        let server = tokio::spawn(async move { router.serve_with_incoming(incoming).await });

        let advertised = advertised_max_frame_size(addr).await;
        server.abort();

        assert_eq!(
            advertised,
            Some(HTTP2_FRAME_SIZE_MAX),
            "server must advertise the clamped frame size, not fall back to the 16 KiB default"
        );
    }

    const RESUMED_AFTER_COMPLETION: &str = "resumed after completion";
    const MAX_CONNECTION_AGE: Duration = Duration::from_millis(300);
    const MAX_CONNECTION_AGE_GRACE: Duration = Duration::from_secs(5);
    const CONNECTIONS: usize = 4;

    /// A connection reaching `max_connection_age` must not panic the task serving
    /// it. tonic's serve loop polls its connection-timeout future again after the
    /// graceful-shutdown branch runs, so that future must never be able to
    /// complete without also terminating the loop.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn connection_age_expiry_does_not_panic_the_serving_task() {
        let captured: Arc<Mutex<Vec<String>>> = Arc::new(Mutex::new(Vec::new()));
        let sink = Arc::clone(&captured);
        let original = panic::take_hook();
        panic::set_hook(Box::new(move |info| {
            let rendered = info.to_string();
            if rendered.contains(RESUMED_AFTER_COMPLETION) {
                if let Ok(mut hits) = sink.lock() {
                    hits.push(rendered);
                }
            }
            original(info);
        }));

        let incoming =
            TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).expect("bind ephemeral port");
        let addr = incoming.local_addr().expect("resolve bound address");

        let reflection_service = tonic_reflection::server::Builder::configure()
            .register_encoded_file_descriptor_set(FILE_DESCRIPTOR_SET)
            .build_v1()
            .expect("build reflection service");

        let router = configure_server(
            4 * 1024 * 1024,
            Duration::from_secs(10),
            Duration::from_secs(5),
            Duration::from_secs(10),
            Duration::from_secs(30),
            MAX_CONNECTION_AGE,
            MAX_CONNECTION_AGE_GRACE,
        )
        .add_service(reflection_service);

        let server = tokio::spawn(async move { router.serve_with_incoming(incoming).await });

        let mut channels = Vec::with_capacity(CONNECTIONS);
        for _ in 0..CONNECTIONS {
            channels.push(
                Endpoint::from_shared(format!("http://{addr}"))
                    .expect("valid endpoint")
                    .connect()
                    .await
                    .expect("connect to test server"),
            );
        }

        tokio::time::sleep(MAX_CONNECTION_AGE * 4).await;

        drop(channels);
        server.abort();

        let panics = captured.lock().expect("panic capture not poisoned").clone();
        let _ = panic::take_hook();

        assert!(
            panics.is_empty(),
            "serving task panicked when connections reached max_connection_age \
             ({} panic(s) across {CONNECTIONS} connections): {panics:#?}",
            panics.len(),
        );
    }
}

#[cfg(test)]
mod decoder_limits {
    use std::pin::Pin;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    use futures_util::Stream;
    use models::casper::v1::deploy_service_client::DeployServiceClient;
    use models::casper::v1::deploy_service_server::{DeployService, DeployServiceServer};
    use models::casper::v1::{
        BlockInfoResponse, BlockResponse, BondStatusResponse, ContinuationAtNameResponse,
        DeployFinalizationStatusResponse, DeployResponse, EventInfoResponse,
        ExploratoryDeployResponse, FindDeployResponse, IsFinalizedResponse,
        LastFinalizedBlockResponse, MachineVerifyResponse, PendingDeploysResponse,
        PrivateNamePreviewResponse, RhoDataResponse, StatusResponse, VisualizeBlocksResponse,
    };
    use models::casper::{
        BlockQuery, BlocksQuery, BlocksQueryByHeight, BondStatusQuery, ContinuationAtNameQuery,
        DataAtNameByBlockQuery, DeployDataProto, DeployFinalizationStatusQuery,
        ExploratoryDeployQuery, FindDeployQuery, IsFinalizedQuery, LastFinalizedBlockQuery,
        MachineVerifyQuery, PendingDeploysQuery, PrivateNamePreviewQuery, ReportQuery,
        VisualizeDagQuery,
    };
    use tonic::transport::server::TcpIncoming;
    use tonic::transport::Server;
    use tonic::{Code, Request, Response, Status};

    use super::{DeployIngressService, DeployRequestLimiter};

    type TestStream<T> = Pin<Box<dyn Stream<Item = Result<T, Status>> + Send>>;

    #[derive(Clone)]
    struct DeployProbe {
        calls: Arc<AtomicUsize>,
    }

    macro_rules! impl_deploy_probe {
        (
            unary { $( $unary_name:ident : $unary_request:ty => $unary_response:ty ),* $(,)? }
            stream { $( $stream_name:ident : $stream_request:ty => $stream_type:ident ),* $(,)? }
        ) => {
            #[async_trait::async_trait]
            impl DeployService for DeployProbe {
                type visualizeDagStream = TestStream<VisualizeBlocksResponse>;
                type showMainChainStream = TestStream<BlockInfoResponse>;
                type getBlocksStream = TestStream<BlockInfoResponse>;
                type getBlocksByHeightsStream = TestStream<BlockInfoResponse>;

                async fn do_deploy(
                    &self,
                    _: Request<DeployDataProto>,
                ) -> Result<Response<DeployResponse>, Status> {
                    self.calls.fetch_add(1, Ordering::SeqCst);
                    Ok(Response::new(DeployResponse::default()))
                }

                $(
                    async fn $unary_name(
                        &self,
                        _: Request<$unary_request>,
                    ) -> Result<Response<$unary_response>, Status> {
                        Err(Status::unimplemented(stringify!($unary_name)))
                    }
                )*

                $(
                    async fn $stream_name(
                        &self,
                        _: Request<$stream_request>,
                    ) -> Result<Response<Self::$stream_type>, Status> {
                        Err(Status::unimplemented(stringify!($stream_name)))
                    }
                )*
            }
        };
    }

    impl_deploy_probe! {
        unary {
            get_block: BlockQuery => BlockResponse,
            machine_verifiable_dag: MachineVerifyQuery => MachineVerifyResponse,
            get_data_at_name: DataAtNameByBlockQuery => RhoDataResponse,
            listen_for_continuation_at_name: ContinuationAtNameQuery => ContinuationAtNameResponse,
            find_deploy: FindDeployQuery => FindDeployResponse,
            preview_private_names: PrivateNamePreviewQuery => PrivateNamePreviewResponse,
            last_finalized_block: LastFinalizedBlockQuery => LastFinalizedBlockResponse,
            is_finalized: IsFinalizedQuery => IsFinalizedResponse,
            deploy_finalization_status: DeployFinalizationStatusQuery => DeployFinalizationStatusResponse,
            get_pending_deploys: PendingDeploysQuery => PendingDeploysResponse,
            bond_status: BondStatusQuery => BondStatusResponse,
            exploratory_deploy: ExploratoryDeployQuery => ExploratoryDeployResponse,
            get_event_by_hash: ReportQuery => EventInfoResponse,
            status: () => StatusResponse,
        }
        stream {
            visualize_dag: VisualizeDagQuery => visualizeDagStream,
            show_main_chain: BlocksQuery => showMainChainStream,
            get_blocks: BlocksQuery => getBlocksStream,
            get_blocks_by_heights: BlocksQueryByHeight => getBlocksByHeightsStream,
        }
    }

    #[tokio::test]
    async fn deploy_decoder_rejects_oversized_protobuf_before_dispatch() {
        const MAX_MESSAGE_SIZE: usize = 256;

        let calls = Arc::new(AtomicUsize::new(0));
        let server = DeployIngressService::new(
            DeployServiceServer::new(DeployProbe {
                calls: Arc::clone(&calls),
            })
            .max_decoding_message_size(MAX_MESSAGE_SIZE),
            DeployRequestLimiter::default(),
        );

        let incoming =
            TcpIncoming::bind("127.0.0.1:0".parse().unwrap()).expect("bind ephemeral port");
        let addr = incoming.local_addr().expect("resolve bound address");
        let server = tokio::spawn(
            Server::builder()
                .add_service(server)
                .serve_with_incoming(incoming),
        );

        let mut client = DeployServiceClient::connect(format!("http://{addr}"))
            .await
            .expect("connect test client");

        client
            .do_deploy(DeployDataProto {
                term: "@0!(0)".to_owned(),
                ..DeployDataProto::default()
            })
            .await
            .expect("under-limit request reaches handler");
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        let error = client
            .do_deploy(DeployDataProto {
                term: "x".repeat(MAX_MESSAGE_SIZE * 4),
                ..DeployDataProto::default()
            })
            .await
            .expect_err("over-limit request must be rejected by tonic");
        assert_eq!(error.code(), Code::OutOfRange);
        assert!(error.message().contains("decoded message length too large"));
        assert_eq!(calls.load(Ordering::SeqCst), 1);

        server.abort();
    }
}
