use std::time::Duration;

use comm::rust::rp::protocol_helper;
use comm::rust::transport::f1r3fly_connector::F1r3flyConnector;
use comm::rust::transport::ssl_session_client_interceptor::SslSessionClientInterceptor;
use models::routing::tl_response::Payload;
use models::routing::transport_layer_client::TransportLayerClient;
use models::routing::{Packet, TlRequest};
use prost::bytes::Bytes;
use tonic::transport::Endpoint;
use tonic::Code;

use super::transport_layer_runtime::{
    DispatcherCallback, TestProtocolDispatcher, TestStreamDispatcher, TransportLayerTestRuntime,
};

#[tokio::test]
async fn transport_receiver_enforces_configured_decoder_limit() {
    const NETWORK_ID: &str = "test";
    const MAX_MESSAGE_SIZE: i32 = 256;
    const TIMEOUT: Duration = Duration::from_secs(5);

    let mut runtime = TransportLayerTestRuntime::new(NETWORK_ID.to_string());
    runtime.max_message_size = MAX_MESSAGE_SIZE;
    let local = runtime
        .create_environment(0)
        .await
        .expect("client identity");
    let remote = runtime
        .create_bound_environment()
        .await
        .expect("bound receiver identity");
    let server = runtime.create_transport_layer_server(&remote);
    let dispatcher = TestProtocolDispatcher::new();
    let dispatched = DispatcherCallback::new();
    server
        .start(
            dispatcher.to_handler(remote.peer.clone(), Some(dispatched.clone())),
            TestStreamDispatcher::default().to_handler(remote.peer.clone(), None),
        )
        .await
        .expect("start transport receiver");

    let connector = F1r3flyConnector::new_with_timeout(
        NETWORK_ID.to_string(),
        &local.cert,
        &local.key,
        hex::encode(&remote.peer.id.key),
        TIMEOUT,
    )
    .expect("build TLS connector");
    let channel = Endpoint::from_shared(format!("http://{}:{}", remote.host, remote.port))
        .expect("valid receiver endpoint")
        .connect_timeout(TIMEOUT)
        .timeout(TIMEOUT)
        .connect_with_connector(connector)
        .await
        .expect("connect to transport receiver");
    let mut client = TransportLayerClient::with_interceptor(
        channel,
        SslSessionClientInterceptor::new(NETWORK_ID.to_string()),
    );

    let packet = |content| {
        protocol_helper::packet(&local.peer, NETWORK_ID, Bytes::new(), Packet {
            type_id: "test".to_string(),
            content,
        })
    };
    let accepted = packet(Bytes::from_static(b"accepted"));
    let response = client
        .send(TlRequest {
            protocol: Some(accepted.clone()),
        })
        .await
        .expect("under-limit request reaches receiver")
        .into_inner();
    assert!(matches!(response.payload, Some(Payload::Ack(_))));
    tokio::time::timeout(TIMEOUT, dispatched.wait_until_dispatched())
        .await
        .expect("under-limit request reaches dispatcher");

    let error = client
        .send(TlRequest {
            protocol: Some(packet(Bytes::from(vec![0; MAX_MESSAGE_SIZE as usize * 4]))),
        })
        .await
        .expect_err("over-limit request must be rejected by tonic");
    assert_eq!(error.code(), Code::OutOfRange);
    assert!(error.message().contains("decoded message length too large"));
    assert_eq!(dispatcher.received(), vec![(remote.peer, accepted)]);

    drop(client);
    server.stop().await.expect("stop transport receiver");
}
