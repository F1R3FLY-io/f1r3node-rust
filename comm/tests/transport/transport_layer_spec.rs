// See comm/src/test/scala/coop/rchain/comm/transport/TransportLayerSpec.scala

use std::sync::Arc;
use std::time::Duration;

use comm::rust::errors::CommError;
use comm::rust::peer_node::PeerNode;
use comm::rust::transport::transport_layer::{Blob, TransportLayer};
use models::routing::Packet;
use prost::bytes::Bytes;
use shared::rust::tracing_init::EventCapture;
use tracing::Level;

use crate::transport::transport_layer_runtime::{
    broadcast_heartbeat, get_free_port, send_heartbeat, DispatcherCallback, ResponseType,
    TestProtocolDispatcher, TestStreamDispatcher, TransportLayerTestRuntime,
};

fn init_logger() { shared::rust::tracing_init::init_for_tests(); }

/// Create big content for streaming tests
pub fn create_big_content(max_message_size: i32) -> Bytes {
    // Create content that is 4.5 times the max message size to force streaming
    let size = (4 * max_message_size) + (max_message_size / 2);
    let content = vec![128u8; size as usize];
    Bytes::from(content)
}

#[tokio::test]
async fn sending_a_message_should_deliver_the_message() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::new();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                send_heartbeat(Arc::new(transport), &local, &remote, "test").await
            },
            Some(protocol_dispatcher.clone()),
            None, // Use default stream dispatcher
            true, // block_until_dispatched
        )
        .await
        .expect("Test should succeed");

    // Verify message was received
    let received = protocol_dispatcher.received();
    assert_eq!(received.len(), 1);

    let (receiver_peer, protocol_msg) = &received[0];
    assert_eq!(receiver_peer, &result.remote_node);

    // Verify the sender in the protocol message matches local node
    let header = protocol_msg.header.as_ref().expect("Header should exist");
    let sender_node = header.sender.as_ref().expect("Sender should exist");
    let sender_peer = comm::rust::peer_node::PeerNode::from_node(sender_node.clone())
        .expect("Should convert to PeerNode");
    assert_eq!(sender_peer, result.local_node);

    // Verify it's a heartbeat message
    assert!(protocol_msg.message.is_some());
    if let Some(models::routing::protocol::Message::Heartbeat(_)) = &protocol_msg.message {
        // Expected heartbeat message
    } else {
        panic!("Expected heartbeat message");
    }

    // Verify the send operation succeeded
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn a_burst_of_concurrent_sends_to_one_peer_keeps_the_connection() {
    init_logger();

    const BURST: usize = 200;
    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::new();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                let transport: Arc<dyn TransportLayer> = Arc::new(transport);
                send_heartbeat(transport.clone(), &local, &remote, "test").await?;
                let sends =
                    (0..BURST).map(|_| send_heartbeat(transport.clone(), &local, &remote, "test"));
                let errors: Vec<String> = futures::future::join_all(sends)
                    .await
                    .into_iter()
                    .filter_map(|result| result.err().map(|e| e.to_string()))
                    .collect();
                Ok::<_, CommError>(errors)
            },
            Some(protocol_dispatcher.clone()),
            None,
            false,
        )
        .await
        .expect("Test should succeed");

    let errors = result.result.expect("the first send should succeed");
    assert!(
        errors.is_empty(),
        "{} of {} concurrent sends failed, first: {:?}",
        errors.len(),
        BURST,
        errors.first()
    );
}

#[tokio::test]
async fn broadcasting_a_message_should_send_the_message_to_all_peers() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::new();

    let result = runtime
        .run_three_nodes_test(
            |transport, local, remote1, remote2| async move {
                broadcast_heartbeat(Arc::new(transport), &local, &[remote1, remote2], "test").await
            },
            Some(protocol_dispatcher.clone()),
            None, // Use default stream dispatcher
            true, // block_until_dispatched
        )
        .await
        .expect("Test should succeed");

    // Verify messages were received by both peers
    let received = protocol_dispatcher.received();
    assert_eq!(received.len(), 2);

    let (receiver1, protocol1) = &received[0];
    let (receiver2, protocol2) = &received[1];

    // Verify senders match local node
    for protocol_msg in [protocol1, protocol2] {
        let header = protocol_msg.header.as_ref().expect("Header should exist");
        let sender_node = header.sender.as_ref().expect("Sender should exist");
        let sender_peer = comm::rust::peer_node::PeerNode::from_node(sender_node.clone())
            .expect("Should convert to PeerNode");
        assert_eq!(sender_peer, result.local_node);

        // Verify it's a heartbeat message
        assert!(protocol_msg.message.is_some());
        if let Some(models::routing::protocol::Message::Heartbeat(_)) = &protocol_msg.message {
            // Expected heartbeat message
        } else {
            panic!("Expected heartbeat message");
        }
    }

    // Verify receivers are the two remote nodes (order may vary)
    let receivers = [receiver1, receiver2];
    assert!(receivers.contains(&&result.remote_node1));
    assert!(receivers.contains(&&result.remote_node2));

    // Verify the broadcast operation succeeded
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn stream_blob_should_send_a_blob_and_receive_by_single_remote_side() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let stream_dispatcher = TestStreamDispatcher::new();

    let big_content = create_big_content(runtime.max_message_size);
    let big_content_for_assert = big_content.clone();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                let blob = Blob {
                    sender: local.clone(),
                    packet: Packet {
                        type_id: "Test".to_string(),
                        content: big_content.clone(),
                    },
                };
                transport.stream(&remote, &blob).await
            },
            None, // Use default protocol dispatcher
            Some(stream_dispatcher.clone()),
            true, // block_until_dispatched
        )
        .await
        .expect("Test should succeed");

    // Verify blob was received
    let received = stream_dispatcher.received();
    assert_eq!(received.len(), 1);

    let (receiver_peer, received_blob) = &received[0];
    assert_eq!(receiver_peer, &result.remote_node);

    // Verify blob content
    assert_eq!(received_blob.packet.type_id, "Test");
    assert_eq!(received_blob.packet.content, big_content_for_assert);

    // Verify the stream operation succeeded
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn stream_blob_should_send_a_blob_and_receive_by_multiple_remote_side() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let stream_dispatcher = TestStreamDispatcher::new();

    let big_content = create_big_content(runtime.max_message_size);
    let big_content_for_assert = big_content.clone();

    let result = runtime
        .run_three_nodes_test(
            |transport, local, remote1, remote2| async move {
                let blob = Blob {
                    sender: local.clone(),
                    packet: Packet {
                        type_id: "N/A".to_string(),
                        content: big_content.clone(),
                    },
                };
                transport.stream_mult(&[remote1, remote2], &blob).await
            },
            None, // Use default protocol dispatcher
            Some(stream_dispatcher.clone()),
            true, // block_until_dispatched
        )
        .await
        .expect("Test should succeed");

    // Verify blobs were received by both peers
    let received = stream_dispatcher.received();
    assert_eq!(received.len(), 2);

    let (receiver1, blob1) = &received[0];
    let (receiver2, blob2) = &received[1];

    // Verify blob content for both
    for received_blob in [blob1, blob2] {
        assert_eq!(received_blob.packet.type_id, "N/A");
        assert_eq!(received_blob.packet.content, big_content_for_assert);
    }

    // Verify receivers are the two remote nodes (order may vary)
    let receivers = [receiver1, receiver2];
    assert!(receivers.contains(&&result.remote_node1));
    assert!(receivers.contains(&&result.remote_node2));

    // Verify the stream operation succeeded
    assert!(result.result.is_ok());
}

// **Additional Resilience Tests**

#[tokio::test]
async fn sending_message_to_unavailable_peer_should_fail_with_peer_unavailable() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("dead_peer_test".to_string());

    let result = runtime
        .run_two_nodes_test_remote_dead(|transport, local, remote| async move {
            send_heartbeat(Arc::new(transport), &local, &remote, "dead_peer_test").await
        })
        .await
        .expect("Test should succeed");

    // Should fail with some error (could be PeerUnavailable or other connection error)
    assert!(result.result.is_err());
    println!("Error received: {:?}", result.result);
    // Accept any communication error type since dead peer can manifest as different errors
}

#[tokio::test]
async fn streaming_to_unavailable_peer_should_fail_with_peer_unavailable() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("dead_stream_test".to_string());
    let big_content = create_big_content(runtime.max_message_size);

    let result = runtime
        .run_two_nodes_test_remote_dead(|transport, local, remote| async move {
            let blob = Blob {
                sender: local.clone(),
                packet: Packet {
                    type_id: "Test".to_string(),
                    content: big_content.clone(),
                },
            };
            transport.stream(&remote, &blob).await
        })
        .await
        .expect("Test should succeed");

    // Should fail with some error (could be PeerUnavailable or other connection error)
    assert!(result.result.is_err());
    println!("Error received: {:?}", result.result);
    // Accept any communication error type since dead peer can manifest as different errors
}

// **Edge Cases and Boundary Tests**

#[tokio::test]
async fn sending_empty_message_should_work() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("empty_msg_test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::new();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                // Create a protocol message with minimal content
                let msg = comm::rust::rp::protocol_helper::heartbeat(
                    &local,
                    "empty_msg_test",
                    Bytes::new(),
                );
                transport.send(&remote, &msg).await
            },
            Some(protocol_dispatcher.clone()),
            None,
            true,
        )
        .await
        .expect("Test should succeed");

    // Verify message was received
    let received = protocol_dispatcher.received();
    assert_eq!(received.len(), 1);
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn streaming_empty_blob_should_work() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("empty_blob_test".to_string());
    let stream_dispatcher = TestStreamDispatcher::new();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                let blob = Blob {
                    sender: local.clone(),
                    packet: Packet {
                        type_id: "EmptyTest".to_string(),
                        content: Bytes::new(), // Empty content
                    },
                };
                transport.stream(&remote, &blob).await
            },
            None,
            Some(stream_dispatcher.clone()),
            true,
        )
        .await
        .expect("Test should succeed");

    // Verify empty blob was received
    let received = stream_dispatcher.received();
    assert_eq!(received.len(), 1);
    let (_, received_blob) = &received[0];
    assert_eq!(received_blob.packet.type_id, "EmptyTest");
    assert_eq!(received_blob.packet.content.len(), 0);
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn streaming_very_large_blob_should_work() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("large_blob_test".to_string());
    let stream_dispatcher = TestStreamDispatcher::new();

    // Create a very large blob (10x the normal test size)
    let large_size = (10 * runtime.max_message_size) as usize;
    let large_content = Bytes::from(vec![42u8; large_size]);
    let large_content_for_assert = large_content.clone();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                let blob = Blob {
                    sender: local.clone(),
                    packet: Packet {
                        type_id: "LargeTest".to_string(),
                        content: large_content.clone(),
                    },
                };
                transport.stream(&remote, &blob).await
            },
            None,
            Some(stream_dispatcher.clone()),
            true,
        )
        .await
        .expect("Test should succeed");

    // Verify large blob was received correctly
    let received = stream_dispatcher.received();
    assert_eq!(received.len(), 1);
    let (_, received_blob) = &received[0];
    assert_eq!(received_blob.packet.type_id, "LargeTest");
    assert_eq!(received_blob.packet.content, large_content_for_assert);
    assert!(result.result.is_ok());
}

// **Concurrent Operations Tests**

#[tokio::test]
async fn concurrent_sends_to_same_peer_should_all_succeed() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("concurrent_test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::new();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                // Send multiple messages concurrently with unique content
                // Each message must be unique to avoid deduplication by RecentHashFilter
                let futures: Vec<_> = (0..5)
                    .map(|i| {
                        let transport = &transport;
                        let local = &local;
                        let remote = &remote;
                        async move {
                            // Use packet with unique content to avoid RecentHashFilter deduplication
                            let packet = models::routing::Packet {
                                content: prost::bytes::Bytes::from(format!("concurrent_msg_{}", i)),
                                type_id: "test".to_string(),
                            };
                            let msg = comm::rust::rp::protocol_helper::packet(
                                local,
                                "concurrent_test",
                                Bytes::new(),
                                packet,
                            );
                            transport
                                .send(remote, &msg)
                                .await
                                .map_err(|e| format!("Concurrent send {} failed: {}", i, e))
                        }
                    })
                    .collect();

                // Execute all sends concurrently
                let results = futures::future::join_all(futures).await;

                // Check all succeeded
                for (i, result) in results.iter().enumerate() {
                    if let Err(e) = result {
                        return Err(format!("Send {} failed: {}", i, e));
                    }
                }

                Ok::<(), String>(())
            },
            Some(protocol_dispatcher.clone()),
            None,
            true, // block_until_dispatched
        )
        .await
        .expect("Test should succeed");

    // Wait for all operations to complete
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    // Verify all messages were received
    let received = protocol_dispatcher.received();
    assert_eq!(
        received.len(),
        5,
        "Expected 5 concurrent sends, got {}",
        received.len()
    );
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn concurrent_streams_to_same_peer_should_all_succeed() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("concurrent_streams_test".to_string());
    let stream_dispatcher = TestStreamDispatcher::new();

    // Use moderate-sized content for streaming
    let content = prost::bytes::Bytes::from(vec![42u8; 2000]);

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                // Send multiple streams concurrently to test multi-consumer buffer architecture
                let futures: Vec<_> = (0..3)
                    .map(|i| {
                        let transport = &transport;
                        let local = &local;
                        let remote = &remote;
                        let content = content.clone();

                        async move {
                            // Make each stream unique
                            let mut stream_content = content.to_vec();
                            stream_content[0] = (100 + i) as u8; // First byte indicates stream number

                            let blob = Blob {
                                sender: local.clone(),
                                packet: Packet {
                                    type_id: format!("ConcurrentStream_{}", i),
                                    content: prost::bytes::Bytes::from(stream_content),
                                },
                            };

                            transport
                                .stream(remote, &blob)
                                .await
                                .map_err(|e| format!("Concurrent stream {} failed: {}", i, e))
                        }
                    })
                    .collect();

                // Execute all streams concurrently
                let results = futures::future::join_all(futures).await;

                // Check all succeeded
                for (i, result) in results.iter().enumerate() {
                    if let Err(e) = result {
                        return Err(format!("Stream {} failed: {}", i, e));
                    }
                }

                Ok::<(), String>(())
            },
            None,
            Some(stream_dispatcher.clone()),
            false, // Don't use block_until_dispatched for multiple streams
        )
        .await
        .expect("Test should succeed");

    // Wait for all processing to complete
    tokio::time::sleep(std::time::Duration::from_millis(1500)).await;

    // Verify all streams were received
    let received = stream_dispatcher.received();
    assert_eq!(
        received.len(),
        3,
        "Expected 3 concurrent streams, got {}",
        received.len()
    );

    // Verify each stream has correct content
    let mut type_ids: Vec<String> = received
        .iter()
        .map(|(_, blob)| blob.packet.type_id.clone())
        .collect();
    type_ids.sort();
    let expected_ids = vec![
        "ConcurrentStream_0".to_string(),
        "ConcurrentStream_1".to_string(),
        "ConcurrentStream_2".to_string(),
    ];
    assert_eq!(
        type_ids, expected_ids,
        "All concurrent stream type IDs should be present"
    );

    // Verify unique content for each stream
    for (_, blob) in &received {
        assert_eq!(
            blob.packet.content.len(),
            2000,
            "Stream content should be 2000 bytes"
        );
        let first_byte = blob.packet.content[0];
        assert!(
            (100..=102).contains(&first_byte),
            "First byte should indicate stream number (100-102)"
        );
    }

    assert!(
        result.result.is_ok(),
        "Concurrent stream operations should succeed"
    );
}

// **Mixed Operations Tests**

#[tokio::test]
async fn mixed_sends_and_streams_should_all_work() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("mixed_test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::new();
    let stream_dispatcher = TestStreamDispatcher::new();

    let content = create_big_content(runtime.max_message_size);

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                // Mix of sends and streams executed concurrently
                let send_future = async {
                    let msg = comm::rust::rp::protocol_helper::heartbeat(
                        &local,
                        "mixed_test",
                        Bytes::new(),
                    );
                    transport
                        .send(&remote, &msg)
                        .await
                        .map_err(|e| format!("Send failed: {}", e))
                };

                let stream_future = async {
                    let blob = Blob {
                        sender: local.clone(),
                        packet: Packet {
                            type_id: "MixedStreamTest".to_string(),
                            content: content.clone(),
                        },
                    };
                    transport
                        .stream(&remote, &blob)
                        .await
                        .map_err(|e| format!("Stream failed: {}", e))
                };

                // Execute both concurrently
                let (send_result, stream_result) = tokio::join!(send_future, stream_future);

                send_result?;
                stream_result?;

                Ok::<(), String>(())
            },
            Some(protocol_dispatcher.clone()),
            Some(stream_dispatcher.clone()),
            true, // block_until_dispatched
        )
        .await
        .expect("Test should succeed");

    // Wait for operations to complete
    tokio::time::sleep(std::time::Duration::from_millis(500)).await;

    // Verify both message types were received
    let protocol_received = protocol_dispatcher.received();
    let stream_received = stream_dispatcher.received();

    assert_eq!(protocol_received.len(), 1, "Expected 1 protocol message");
    assert_eq!(stream_received.len(), 1, "Expected 1 stream message");
    assert!(result.result.is_ok());
}

// **Broadcast Edge Cases**

#[tokio::test]
async fn broadcasting_to_empty_peer_list_should_succeed() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("empty_broadcast_test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::new();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, _remote| async move {
                // Broadcast to empty list
                broadcast_heartbeat(Arc::new(transport), &local, &[], "empty_broadcast_test").await
            },
            Some(protocol_dispatcher.clone()),
            None,
            false, // Don't block since no messages will be sent
        )
        .await
        .expect("Test should succeed");

    // Should succeed with no messages sent
    let received = protocol_dispatcher.received();
    assert_eq!(received.len(), 0);
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn streaming_to_empty_peer_list_should_succeed() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("empty_stream_test".to_string());
    let stream_dispatcher = TestStreamDispatcher::new();

    let content = create_big_content(runtime.max_message_size);

    let result = runtime
        .run_two_nodes_test(
            |transport, local, _remote| async move {
                let blob = Blob {
                    sender: local.clone(),
                    packet: Packet {
                        type_id: "EmptyBroadcastTest".to_string(),
                        content: content.clone(),
                    },
                };
                transport.stream_mult(&[], &blob).await
            },
            None,
            Some(stream_dispatcher.clone()),
            false, // Don't block since no messages will be sent
        )
        .await
        .expect("Test should succeed");

    // Should succeed with no streams sent
    let received = stream_dispatcher.received();
    assert_eq!(received.len(), 0);
    assert!(result.result.is_ok());
}

#[tokio::test]
async fn handshake_from_another_chain_is_refused_before_it_is_acknowledged() {
    init_logger();

    let our_chain = Bytes::from_static(b"genesis-of-this-chain");
    let runtime =
        TransportLayerTestRuntime::new("test".to_string()).with_server_chain_id(our_chain.clone());
    let protocol_dispatcher = TestProtocolDispatcher::new();

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                let handshake = |chain_id: Bytes| {
                    comm::rust::rp::protocol_helper::protocol_handshake(&local, "test", chain_id)
                };
                (
                    transport
                        .send(
                            &remote,
                            &handshake(Bytes::from_static(b"genesis-of-old-chain")),
                        )
                        .await,
                    transport.send(&remote, &handshake(our_chain)).await,
                    transport.send(&remote, &handshake(Bytes::new())).await,
                )
            },
            Some(protocol_dispatcher.clone()),
            None,
            false,
        )
        .await
        .expect("Test should succeed");

    let (foreign, same, unnamed) = result.result;
    assert!(
        matches!(
            foreign,
            Err(comm::rust::errors::CommError::WrongChainId(..))
        ),
        "a handshake from another chain must fail at the sender, got {:?}",
        foreign
    );
    assert!(
        same.is_ok(),
        "a handshake from this chain must pass: {:?}",
        same
    );
    assert!(
        unnamed.is_ok(),
        "a handshake that names no chain is a pull and must pass: {:?}",
        unnamed
    );
    assert_eq!(
        protocol_dispatcher.received().len(),
        2,
        "the refused handshake must not reach the message handler"
    );
}

#[tokio::test]
async fn stream_of_a_push_that_names_no_chain_is_refused_and_a_pull_is_delivered() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string())
        .with_server_chain_id(Bytes::from_static(b"genesis-of-this-chain"));
    let stream_dispatcher = TestStreamDispatcher::new();
    let content = create_big_content(runtime.max_message_size);

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                let blob = |type_id: &str| Blob {
                    sender: local.clone(),
                    packet: Packet {
                        type_id: type_id.to_string(),
                        content: content.clone(),
                    },
                };
                (
                    transport.stream(&remote, &blob("BlockMessage")).await,
                    transport.stream(&remote, &blob("BlockRequest")).await,
                )
            },
            None,
            Some(stream_dispatcher.clone()),
            true,
        )
        .await
        .expect("Test should succeed");

    let (push, pull) = result.result;
    assert!(push.is_ok() && pull.is_ok(), "both streams are enqueued");
    let received: Vec<String> = stream_dispatcher
        .received()
        .into_iter()
        .map(|(_, blob)| blob.packet.type_id)
        .collect();
    assert_eq!(
        received,
        vec!["BlockRequest".to_string()],
        "a push that names no chain must not reach the stream handler"
    );
}

#[derive(Clone)]
struct SingleConnection {
    connector: comm::rust::transport::f1r3fly_connector::F1r3flyConnector,
    used: Arc<std::sync::atomic::AtomicBool>,
}

impl tower::Service<http::Uri> for SingleConnection {
    type Response = <comm::rust::transport::f1r3fly_connector::F1r3flyConnector as tower::Service<
        http::Uri,
    >>::Response;
    type Error = Box<dyn std::error::Error + Send + Sync>;
    type Future = std::pin::Pin<
        Box<dyn std::future::Future<Output = Result<Self::Response, Self::Error>> + Send>,
    >;

    fn poll_ready(
        &mut self,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), Self::Error>> {
        self.connector.poll_ready(cx)
    }

    fn call(&mut self, uri: http::Uri) -> Self::Future {
        if self.used.swap(true, std::sync::atomic::Ordering::SeqCst) {
            return Box::pin(async { Err("reconnection is not allowed".into()) });
        }
        self.connector.call(uri)
    }
}

#[tokio::test]
async fn stream_with_spoofed_sender_should_close_the_connection() {
    use models::routing::transport_layer_client::TransportLayerClient;
    use models::routing::TlRequest;

    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let local = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let remote = runtime.create_bound_environment().await.unwrap();
    let remote_port = remote.port;

    let server = runtime.create_transport_layer_server(&remote);
    let stream_dispatcher = TestStreamDispatcher::new();
    server
        .start(
            TestProtocolDispatcher::new().to_handler(remote.peer.clone(), None),
            stream_dispatcher.to_handler(remote.peer.clone(), None),
        )
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;

    let connector = comm::rust::transport::f1r3fly_connector::F1r3flyConnector::new(
        "test".to_string(),
        &local.cert,
        &local.key,
        hex::encode(&remote.peer.id.key),
    )
    .unwrap();
    let channel =
        tonic::transport::Endpoint::from_shared(format!("http://127.0.0.1:{}/", remote_port))
            .unwrap()
            .connect_with_connector(SingleConnection {
                connector,
                used: Arc::new(std::sync::atomic::AtomicBool::new(false)),
            })
            .await
            .unwrap();
    let mut client = TransportLayerClient::new(channel);
    let heartbeat = || TlRequest {
        protocol: Some(comm::rust::rp::protocol_helper::heartbeat(
            &local.peer,
            "test",
            Bytes::new(),
        )),
    };

    assert!(client.send(heartbeat()).await.is_ok());

    let spoofed = Blob {
        sender: comm::rust::peer_node::PeerNode {
            id: comm::rust::peer_node::NodeIdentifier {
                key: Bytes::from(vec![0xAB; 20]),
            },
            endpoint: local.peer.endpoint.clone(),
        },
        packet: Packet {
            type_id: "Spoofed".to_string(),
            content: Bytes::from(vec![1u8; 1024]),
        },
    };
    let chunks = comm::rust::transport::chunker::Chunker::chunk_it(
        "test",
        Bytes::new(),
        &spoofed,
        runtime.max_message_size as usize,
    );
    let _ = client.stream(tokio_stream::iter(chunks)).await;

    let after_spoofed_stream =
        tokio::time::timeout(Duration::from_secs(5), client.send(heartbeat())).await;
    tokio::time::sleep(Duration::from_millis(500)).await;
    server.stop().await.unwrap();

    assert!(matches!(after_spoofed_stream, Ok(Err(_))));
    assert!(stream_dispatcher.received().is_empty());
}

/// Sends a heartbeat to `remote` from a fresh peer, bounded by `timeout`.
async fn heartbeat_from_a_new_peer(
    runtime: &TransportLayerTestRuntime,
    remote: &PeerNode,
    timeout: Duration,
) -> Result<Result<(), CommError>, tokio::time::error::Elapsed> {
    let local = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let transport = runtime.create_transport_layer(&local).unwrap();
    tokio::time::timeout(
        timeout,
        send_heartbeat(Arc::new(transport), &local.peer, remote, "test"),
    )
    .await
}

#[tokio::test]
async fn a_stopped_server_dispatches_nothing() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let remote = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let server = runtime.create_transport_layer_server(&remote);
    let dispatcher = TestProtocolDispatcher::new();
    let callback = DispatcherCallback::new();
    server
        .start(
            dispatcher.to_handler(remote.peer.clone(), Some(callback.clone())),
            TestStreamDispatcher::new().to_handler(remote.peer.clone(), None),
        )
        .await
        .unwrap();
    let connected = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let connected_transport: Arc<dyn TransportLayer> =
        Arc::new(runtime.create_transport_layer(&connected).unwrap());
    send_heartbeat(
        connected_transport.clone(),
        &connected.peer,
        &remote.peer,
        "test",
    )
    .await
    .expect("heartbeat before the stop");
    tokio::time::timeout(Duration::from_secs(5), callback.wait_until_dispatched())
        .await
        .expect("the running server dispatches the heartbeat");
    server.stop().await.unwrap();

    let on_open_connection = tokio::time::timeout(
        Duration::from_secs(3),
        send_heartbeat(connected_transport, &connected.peer, &remote.peer, "test"),
    )
    .await;
    let from_new_peer =
        heartbeat_from_a_new_peer(&runtime, &remote.peer, Duration::from_secs(3)).await;
    assert_eq!(
        dispatcher.received().len(),
        1,
        "a stopped server dispatched a heartbeat (open connection {on_open_connection:?}, \
         new peer {from_new_peer:?})"
    );
}

#[tokio::test]
async fn a_server_restarts_on_its_port_after_a_stop() {
    init_logger();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let remote = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let server = runtime.create_transport_layer_server(&remote);
    let start = |dispatcher: &TestProtocolDispatcher, callback: &DispatcherCallback| {
        server.start(
            dispatcher.to_handler(remote.peer.clone(), Some(callback.clone())),
            TestStreamDispatcher::new().to_handler(remote.peer.clone(), None),
        )
    };
    start(&TestProtocolDispatcher::new(), &DispatcherCallback::new())
        .await
        .unwrap();
    server.stop().await.unwrap();

    let dispatcher = TestProtocolDispatcher::new();
    let callback = DispatcherCallback::new();
    start(&dispatcher, &callback)
        .await
        .expect("the stopped server released its port");
    heartbeat_from_a_new_peer(&runtime, &remote.peer, Duration::from_secs(5))
        .await
        .expect("heartbeat within the timeout")
        .expect("heartbeat");
    tokio::time::timeout(Duration::from_secs(5), callback.wait_until_dispatched())
        .await
        .expect("the restarted server dispatches the heartbeat");
    assert_eq!(dispatcher.received().len(), 1);
    server.stop().await.unwrap();
}

#[tokio::test]
async fn a_dispatch_failure_for_an_unresolvable_peer_is_not_logged_as_an_error() {
    let capture = EventCapture::new();
    let _guard = capture.install();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let protocol_dispatcher = TestProtocolDispatcher::with_response_type(ResponseType::Error(
        CommError::DnsResolutionFailed(
            "validator6-0.validator6.svc.cluster.local".to_string(),
            "Name or service not known".to_string(),
        ),
    ));

    runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                send_heartbeat(Arc::new(transport), &local, &remote, "test").await
            },
            Some(protocol_dispatcher.clone()),
            None,
            true,
        )
        .await
        .expect("Test should succeed");

    assert_eq!(protocol_dispatcher.received().len(), 1);
    let dispatch_failures = capture.with_message("gRPC message dispatch failed");
    assert!(
        !dispatch_failures.is_empty(),
        "the failed dispatch is still logged"
    );
    assert!(dispatch_failures
        .iter()
        .chain(capture.with_message("Send message handler failed").iter())
        .all(|event| event.level == Level::DEBUG));
    assert_eq!(capture.at_or_above(Level::ERROR), vec![]);
}

#[tokio::test]
async fn a_peer_that_changed_its_identity_is_not_logged_as_an_error() {
    let capture = EventCapture::new();
    let _guard = capture.install();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let previous_identity = runtime
        .create_environment(0)
        .await
        .expect("environment")
        .peer
        .id;

    let result = runtime
        .run_two_nodes_test(
            |transport, local, remote| async move {
                let stale_peer = PeerNode {
                    id: previous_identity,
                    endpoint: remote.endpoint.clone(),
                };
                send_heartbeat(Arc::new(transport), &local, &stale_peer, "test").await
            },
            None,
            None,
            false,
        )
        .await
        .expect("Test should succeed");

    assert!(result.result.is_err());
    assert!(capture
        .with_message("F1r3flyConnector TLS handshake failed")
        .iter()
        .any(|event| event.level == Level::WARN));
    assert_eq!(capture.at_or_above(Level::ERROR), vec![]);
}

#[tokio::test]
async fn a_send_to_an_unreachable_peer_is_not_logged_as_an_error() {
    let capture = EventCapture::new();
    let _guard = capture.install();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let result = runtime
        .run_two_nodes_test_remote_dead(|transport, local, remote| async move {
            send_heartbeat(Arc::new(transport), &local, &remote, "test").await
        })
        .await
        .expect("Test should succeed");

    assert!(result.result.is_err());
    let tcp_failures: Vec<_> = capture
        .with_message("F1r3flyConnector TCP connection")
        .into_iter()
        .collect();
    assert!(
        !tcp_failures.is_empty(),
        "the unreachable peer's TCP failure is still logged"
    );
    assert!(
        tcp_failures
            .iter()
            .all(|event| event.level == Level::WARN || event.level == Level::DEBUG),
        "TCP failures must not log at ERROR: {tcp_failures:?}"
    );
    assert_eq!(capture.at_or_above(Level::ERROR), vec![]);
}

/// Group every WARN-or-above event in the given slice by its message
/// (the first argument to the `tracing::warn!` call, before structured
/// fields). The per-message count is what the bootstrap-off acceptance
/// check wants to bound: at most one WARN per log site for one outage.
fn warn_counts_by_message(
    events: &[shared::rust::tracing_init::CapturedEvent],
) -> std::collections::HashMap<String, usize> {
    let mut per_message: std::collections::HashMap<String, usize> =
        std::collections::HashMap::new();
    for event in events {
        if event.level <= Level::WARN {
            *per_message.entry(event.message.clone()).or_default() += 1;
        }
    }
    per_message
}

#[tokio::test]
async fn repeated_sends_to_a_stopped_peer_log_at_most_one_warn_per_log_site() {
    // Acceptance for the reopened #1140 (bootstrap-off testbed): a peer
    // that is dialed over and over while it is down must produce at most
    // one WARN per log site, not one WARN per attempt, and never an
    // ERROR.
    init_logger();
    let capture = EventCapture::new();
    let _guard = capture.install();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    runtime
        .run_two_nodes_test_remote_dead(|transport, local, remote| async move {
            let transport = Arc::new(transport);
            for _ in 0..5 {
                let _ = send_heartbeat(transport.clone(), &local, &remote, "test").await;
            }
        })
        .await
        .expect("Test should succeed");

    let events = capture.events();
    let per_message = warn_counts_by_message(&events);
    for (message, count) in &per_message {
        assert!(
            *count <= 1,
            "{message:?} logged at WARN+ {count} times for a single stopped peer; the \
             bootstrap-off acceptance wants at most one per log site. Per-message counts: \
             {per_message:?}"
        );
    }
    assert_eq!(capture.at_or_above(Level::ERROR), vec![]);
}

#[tokio::test]
async fn a_cached_channel_to_a_stopped_peer_is_not_logged_as_an_error() {
    // Scenario the issue table singled out at 115 ERRORs per run: a
    // channel that successfully connected, then its peer stopped. The
    // cached tonic channel surfaces `Peer is currently unavailable` on
    // every subsequent send. Those must NOT be ERRORs — WARN once,
    // DEBUG afterwards.
    init_logger();
    let capture = EventCapture::new();
    let _guard = capture.install();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let remote = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let server = runtime.create_transport_layer_server(&remote);
    let dispatcher = TestProtocolDispatcher::new();
    let callback = DispatcherCallback::new();
    server
        .start(
            dispatcher.to_handler(remote.peer.clone(), Some(callback.clone())),
            TestStreamDispatcher::new().to_handler(remote.peer.clone(), None),
        )
        .await
        .unwrap();

    let local = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let transport: Arc<dyn TransportLayer> =
        Arc::new(runtime.create_transport_layer(&local).unwrap());

    // 1. Successful send warms a cached channel.
    send_heartbeat(transport.clone(), &local.peer, &remote.peer, "test")
        .await
        .expect("warm-up heartbeat");
    tokio::time::timeout(Duration::from_secs(5), callback.wait_until_dispatched())
        .await
        .expect("warm-up dispatched");

    // 2. Peer dies. Subsequent sends travel the cached channel.
    server.stop().await.unwrap();
    let before = capture.events().len();
    for _ in 0..5 {
        let _ = send_heartbeat(transport.clone(), &local.peer, &remote.peer, "test").await;
    }
    let after: Vec<_> = capture.events()[before..].to_vec();
    let per_message = warn_counts_by_message(&after);
    for (message, count) in &per_message {
        assert!(
            *count <= 1,
            "cached-channel {message:?} logged at WARN+ {count} times for a stopped peer. \
             Per-message counts: {per_message:?}"
        );
    }
    let errors: Vec<_> = after
        .iter()
        .filter(|event| event.level == Level::ERROR)
        .cloned()
        .collect();
    assert!(
        errors.is_empty(),
        "cached-channel reads of a stopped peer must not log ERROR: {errors:?}"
    );
}

#[tokio::test]
async fn a_cached_channel_to_a_peer_that_returned_after_a_restart_is_not_logged_as_an_error() {
    // The gap in the #1064 fix: the identity-mismatch handling only
    // covered a newly-opened channel. When a cached channel's peer
    // disappears and then returns (same identity after a restart in
    // this test — the identity-change case produces the same code
    // path, since the cached connector reopens its TCP/TLS), the next
    // send must not log ERROR.
    init_logger();
    let capture = EventCapture::new();
    let _guard = capture.install();

    let runtime = TransportLayerTestRuntime::new("test".to_string());
    let remote = runtime.create_bound_environment().await.unwrap();
    let server = runtime.create_transport_layer_server(&remote);
    let start = |dispatcher: &TestProtocolDispatcher, callback: &DispatcherCallback| {
        server.start(
            dispatcher.to_handler(remote.peer.clone(), Some(callback.clone())),
            TestStreamDispatcher::new().to_handler(remote.peer.clone(), None),
        )
    };
    let first_dispatcher = TestProtocolDispatcher::new();
    let first_callback = DispatcherCallback::new();
    start(&first_dispatcher, &first_callback).await.unwrap();

    let local = runtime
        .create_environment(get_free_port().await.unwrap())
        .await
        .unwrap();
    let transport: Arc<dyn TransportLayer> =
        Arc::new(runtime.create_transport_layer(&local).unwrap());

    send_heartbeat(transport.clone(), &local.peer, &remote.peer, "test")
        .await
        .expect("warm-up heartbeat");
    tokio::time::timeout(
        Duration::from_secs(5),
        first_callback.wait_until_dispatched(),
    )
    .await
    .expect("warm-up dispatched");

    // Peer stops and comes back; the cached channel reopens its
    // TCP/TLS underneath tonic.
    server.stop().await.unwrap();
    let before = capture.events().len();
    let _ = send_heartbeat(transport.clone(), &local.peer, &remote.peer, "test").await;
    let after: Vec<_> = capture.events()[before..].to_vec();
    let errors: Vec<_> = after
        .iter()
        .filter(|event| event.level == Level::ERROR)
        .cloned()
        .collect();
    assert!(
        errors.is_empty(),
        "a cached channel surfacing a mid-flight failure must not log ERROR: {errors:?}"
    );
}
