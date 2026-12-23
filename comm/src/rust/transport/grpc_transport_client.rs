// See comm/src/main/scala/coop/rchain/comm/transport/GrpcTransportClient.scala

use std::collections::HashMap;
use std::sync::{Arc, Weak};
use std::time::Duration;

use async_trait::async_trait;
use hex;
use models::routing::transport_layer_client::TransportLayerClient;
use models::routing::Protocol;
use prost::bytes::Bytes;
use tokio::sync::{Mutex, OnceCell};
use tonic::service::interceptor::InterceptedService;
use tonic::transport::Channel;

use crate::rust::errors::CommError;
use crate::rust::metrics_constants::{STREAM_OUTGOING_TIMEOUTS_METRIC, TRANSPORT_METRICS_SOURCE};
use crate::rust::peer_node::{NodeIdentifier, PeerNode};
use crate::rust::rp::chain_id::ChainIdCell;
use crate::rust::transport::f1r3fly_connector::{
    new_unreachable_peers, F1r3flyConnector, UnreachablePeers,
};
use crate::rust::transport::grpc_transport::{GrpcTransport, TransportLayerClientTrait};
use crate::rust::transport::packet_ops::{OutgoingPacketCache, PacketOps};
use crate::rust::transport::ssl_session_client_interceptor::SslSessionClientInterceptor;
use crate::rust::transport::stream_observable::StreamObservable;
use crate::rust::transport::transport_layer::{
    best_effort, Blob, PeerStreamQueue, StreamSlot, TransportLayer,
};
use crate::rust::utils::resolve_hostname_to_ip;

/// GRPC channel with a message buffer protecting it from resource exhaustion
#[derive(Debug)]
pub struct BufferedGrpcStreamChannel {
    /// Underlying gRPC channel
    pub grpc_transport: Channel,
    /// Pre-created transport client with SSL interceptor applied (for reuse)
    pub transport_client: Arc<
        tokio::sync::Mutex<
            TransportLayerClient<InterceptedService<Channel, SslSessionClientInterceptor>>,
        >,
    >,
    /// Buffer implementing some kind of overflow policy
    pub buffer: Arc<StreamObservable>,
    /// Buffer subscriber handle
    pub buffer_subscriber: tokio::task::JoinHandle<()>,
    /// Max message size (to be applied to individual service clients)
    pub max_message_size: i32,
}

impl BufferedGrpcStreamChannel {
    /// Create a new BufferedGrpcStreamChannel with pre-created client
    pub fn new(
        grpc_transport: Channel,
        transport_client: TransportLayerClient<
            InterceptedService<Channel, SslSessionClientInterceptor>,
        >,
        buffer: Arc<StreamObservable>,
        buffer_subscriber: tokio::task::JoinHandle<()>,
        max_message_size: i32,
    ) -> Self {
        Self {
            grpc_transport,
            transport_client: Arc::new(tokio::sync::Mutex::new(transport_client)),
            buffer,
            buffer_subscriber,
            max_message_size,
        }
    }

    /// Get a clone of the pre-created transport client (for use in tasks)
    pub fn get_transport_client(
        &self,
    ) -> Arc<
        tokio::sync::Mutex<
            TransportLayerClient<InterceptedService<Channel, SslSessionClientInterceptor>>,
        >,
    > {
        self.transport_client.clone()
    }
}

/// GrpcTransportClient - gRPC client implementation
#[derive(Clone)]
pub struct GrpcTransportClient {
    network_id: String,
    chain_id: ChainIdCell,
    cert: String,
    key: String,
    max_message_size: i32,
    packet_chunk_size: i32,
    client_queue_size: i32,
    channels_map: Arc<Mutex<HashMap<PeerNode, Arc<OnceCell<Arc<BufferedGrpcStreamChannel>>>>>>,
    dns_failures: Arc<Mutex<DnsFailures>>,
    unreachable_peers: UnreachablePeers,
    default_send_timeout: Duration,
    cache: OutgoingPacketCache,
    stream_queues: Arc<dashmap::DashMap<PeerNode, Weak<StreamObservable>>>,
}

const MIN_PEER_REQUEST_TIMEOUT: Duration = Duration::from_secs(1);
const MAX_CHANNEL_MAP_ENTRIES: usize = 1024;
const MAX_DNS_FAILURE_ENTRIES: usize = MAX_CHANNEL_MAP_ENTRIES;
/// Assumes a ~200 KB/s transfer floor when sizing per-packet send timeouts.
const STREAM_TIMEOUT_MICROS_PER_BYTE: u64 = 5;
const CHANNEL_LIVENESS_CHECK_TIMEOUT: Duration = Duration::from_millis(50);

#[derive(Default)]
struct DnsFailures {
    entries: HashMap<NodeIdentifier, (String, u64)>,
    next_seq: u64,
}

impl DnsFailures {
    fn mark(&mut self, peer: &PeerNode) -> bool {
        let address = peer.to_address();
        if self
            .entries
            .get(&peer.id)
            .is_some_and(|(marked, _)| *marked == address)
        {
            return false;
        }
        if !self.entries.contains_key(&peer.id) && self.entries.len() >= MAX_DNS_FAILURE_ENTRIES {
            let oldest = self
                .entries
                .iter()
                .min_by_key(|(_, (_, seq))| *seq)
                .map(|(id, _)| id.clone());
            if let Some(oldest) = oldest {
                self.entries.remove(&oldest);
            }
        }
        self.entries
            .insert(peer.id.clone(), (address, self.next_seq));
        self.next_seq += 1;
        true
    }

    fn remove(&mut self, peer_id: &NodeIdentifier) { self.entries.remove(peer_id); }

    #[cfg(test)]
    fn len(&self) -> usize { self.entries.len() }
}

fn stream_timeout(packet_size: usize, default_send_timeout: Duration) -> Duration {
    let packet_based_timeout =
        Duration::from_micros((packet_size as u64).saturating_mul(STREAM_TIMEOUT_MICROS_PER_BYTE));
    packet_based_timeout
        .max(default_send_timeout)
        .min(super::GRPC_REQUEST_TIMEOUT)
}

struct StreamAttempt {
    packet_size: usize,
    timeout: Duration,
    outcome: StreamOutcome,
}

enum StreamOutcome {
    Sent,
    Failed(CommError),
    TimedOut,
}

#[derive(Clone, Copy)]
enum ChannelStage {
    Connect,
    Request,
}

async fn send_cached_stream<T: TransportLayerClientTrait>(
    key: &str,
    client: &mut T,
    peer: &PeerNode,
    sender: &PeerNode,
    cache: &OutgoingPacketCache,
    network_id: &str,
    chain_id: Bytes,
    default_send_timeout: Duration,
    packet_chunk_size: usize,
) -> Result<StreamAttempt, CommError> {
    let packet = PacketOps::restore(key, cache)?;
    let packet_size = packet.content.len();
    let timeout = stream_timeout(packet_size, default_send_timeout);
    tracing::debug!(
        "Attempting to stream packet to {} with timeout: {}ms",
        peer.to_address(),
        timeout.as_millis()
    );
    let blob = Blob {
        sender: sender.clone(),
        packet,
    };
    let outcome = match tokio::time::timeout(
        timeout,
        GrpcTransport::stream(client, peer, network_id, chain_id, &blob, packet_chunk_size),
    )
    .await
    {
        Ok(Ok(())) => StreamOutcome::Sent,
        Ok(Err(error)) => StreamOutcome::Failed(error),
        Err(_) => StreamOutcome::TimedOut,
    };
    Ok(StreamAttempt {
        packet_size,
        timeout,
        outcome,
    })
}

impl GrpcTransportClient {
    /// Create a new GrpcTransportClient
    pub fn new(
        network_id: String,
        chain_id: ChainIdCell,
        cert: String,
        key: String,
        max_message_size: i32,
        packet_chunk_size: i32,
        client_queue_size: i32,
        channels_map: Arc<Mutex<HashMap<PeerNode, Arc<OnceCell<Arc<BufferedGrpcStreamChannel>>>>>>,
        network_timeout: Duration,
    ) -> Result<Self, CommError> {
        let effective_timeout = std::cmp::max(network_timeout, MIN_PEER_REQUEST_TIMEOUT);
        if effective_timeout != network_timeout {
            tracing::warn!(
                "Configured network timeout {}ms is too low; using minimum {}ms for peer requests",
                network_timeout.as_millis(),
                effective_timeout.as_millis()
            );
        }
        if effective_timeout > super::GRPC_REQUEST_TIMEOUT {
            tracing::warn!(
                configured_timeout_ms = effective_timeout.as_millis(),
                max_stream_timeout_ms = super::GRPC_REQUEST_TIMEOUT.as_millis(),
                "Configured network timeout exceeds the outgoing stream timeout limit"
            );
        }

        Ok(Self {
            network_id,
            chain_id,
            cert,
            key,
            max_message_size,
            packet_chunk_size,
            client_queue_size,
            channels_map,
            dns_failures: Arc::new(Mutex::new(DnsFailures::default())),
            unreachable_peers: new_unreachable_peers(),
            default_send_timeout: effective_timeout,
            cache: Arc::new(dashmap::DashMap::new()),
            stream_queues: Arc::new(dashmap::DashMap::new()),
        })
    }

    /// Record that a peer is unreachable; returns `true` when this is the
    /// first failure since the last success, so the caller can log the first
    /// failure at `WARN` and later failures at `DEBUG`.
    async fn mark_unreachable_peer(&self, peer: &PeerNode) -> bool {
        self.unreachable_peers
            .lock()
            .await
            .insert(peer.id.to_string())
    }

    /// Clear the "unreachable" mark for a peer. Returns `true` if the peer
    /// was previously marked.
    async fn clear_unreachable_peer(&self, peer: &PeerNode) -> bool {
        self.unreachable_peers
            .lock()
            .await
            .remove(&peer.id.to_string())
    }

    async fn mark_dns_failure(&self, peer: &PeerNode) -> bool {
        self.dns_failures.lock().await.mark(peer)
    }

    async fn clear_dns_failure(&self, peer: &PeerNode) {
        self.dns_failures.lock().await.remove(&peer.id);
    }

    async fn create_channel(
        &self,
        peer: &PeerNode,
    ) -> Result<BufferedGrpcStreamChannel, CommError> {
        tracing::info!("Creating new F1r3fly channel to peer {}", peer.to_address());

        // **F1r3fly Custom TLS Integration Architecture**
        // This method creates tonic gRPC channels using F1r3flyConnector with connect_with_connector()
        // providing direct integration of F1r3fly TLS verification with tonic's gRPC layer

        // Step 1: Create F1r3flyConnector with peer's F1r3fly address for TLS hostname verification
        let f1r3fly_id_hex = hex::encode(&peer.id.key);
        tracing::debug!(
            "Creating F1r3flyConnector with F1r3fly address for TLS hostname: {}",
            f1r3fly_id_hex
        );

        let f1r3fly_connector = F1r3flyConnector::new_with_timeout_and_tracker(
            self.network_id.clone(),
            &self.cert,
            &self.key,
            f1r3fly_id_hex.clone(),
            self.default_send_timeout,
            self.unreachable_peers.clone(),
        )
        .map_err(|e| CommError::ConfigError(format!("Failed to create F1r3flyConnector: {}", e)))?;

        let resolved_addr =
            match resolve_hostname_to_ip(&peer.endpoint.host, peer.endpoint.tcp_port).await {
                Ok(addr) => {
                    self.clear_dns_failure(peer).await;
                    addr
                }
                Err(error @ CommError::DnsResolutionFailed(_, _)) => {
                    if self.mark_dns_failure(peer).await {
                        tracing::warn!(
                            peer = %peer.to_address(),
                            error = %error,
                            "Peer hostname could not be resolved"
                        );
                    }
                    return Err(error);
                }
                Err(error) => return Err(error),
            };
        let uri_address = resolved_addr.ip().to_string();

        // Step 2: Create tonic Endpoint with HTTP scheme (not HTTPS)
        // since F1r3flyConnector handles TLS internally
        let endpoint_uri = format!("http://{}:{}/", uri_address, peer.endpoint.tcp_port);
        tracing::debug!(
            "Creating F1r3fly gRPC channel to {} with TLS hostname verification against: {}",
            endpoint_uri,
            f1r3fly_id_hex
        );

        let endpoint = Channel::from_shared(endpoint_uri.clone()).map_err(|e| {
            tracing::error!(uri = %endpoint_uri, host = %peer.endpoint.host, error = %e, "gRPC endpoint creation failed");
            CommError::InternalCommunicationError(format!("Invalid endpoint URI: {}", e))
        })?;

        // Step 3: Use F1r3flyConnector with tonic's connect_with_connector API
        // The F1r3flyConnector will handle TLS hostname verification against the F1r3fly address
        let grpc_channel = endpoint
            .connect_with_connector(f1r3fly_connector)
            .await
            .map_err(|e| {
                // F1r3flyConnector logs the underlying TCP/TLS failure with
                // first-WARN/then-DEBUG dedup. Log the wrapping gRPC-channel
                // error at DEBUG so one unreachable peer produces one WARN.
                tracing::debug!(uri = %endpoint_uri, error = %e, "F1r3flyConnector gRPC channel connect failed");
                CommError::InternalCommunicationError(format!(
                    "Failed to establish gRPC connection: {}",
                    e
                ))
            })?;

        tracing::info!("gRPC channel created for {}", peer.to_address());

        // Step 4: Create SSL session interceptor for application-level validation
        let ssl_interceptor = SslSessionClientInterceptor::new(self.network_id.clone());
        let intercepted_channel = InterceptedService::new(grpc_channel.clone(), ssl_interceptor);

        // Step 5: Create transport client with interceptor
        let transport_client = TransportLayerClient::new(intercepted_channel)
            .max_encoding_message_size(self.max_message_size as usize)
            .max_decoding_message_size(self.max_message_size as usize);

        // Step 6: Create stream buffer and handler
        let mut buffer = StreamObservable::new(
            peer.clone(),
            self.client_queue_size as usize,
            self.cache.clone(),
        );

        let mut subscription = buffer.subscribe().ok_or_else(|| {
            CommError::InternalCommunicationError(
                "Failed to create stream subscription".to_string(),
            )
        })?;

        // Create buffer subscriber
        let buffer = Arc::new(buffer);
        let buffer_subscriber = {
            let peer_clone = peer.clone();
            let buffer_for_task = buffer.clone();
            let cache_clone = self.cache.clone();
            let network_id = self.network_id.clone();
            let chain_id = self.chain_id.clone();
            let default_send_timeout = self.default_send_timeout;
            let packet_chunk_size = self.packet_chunk_size;

            // Clone the transport client for use in spawned task
            let client_for_task = Arc::new(tokio::sync::Mutex::new(transport_client.clone()));

            // Spawn task to handle stream messages
            tokio::spawn(async move {
                use tokio_stream::StreamExt;

                while let Some(stream_msg) = subscription.next().await {
                    // Call static stream_blob_file_with_client method with pre-created client
                    let timed_out = Self::stream_blob_file_with_client(
                        &stream_msg.key,
                        &peer_clone,
                        &stream_msg.sender,
                        &cache_clone,
                        &network_id,
                        &chain_id,
                        default_send_timeout,
                        packet_chunk_size,
                        client_for_task.clone(),
                    )
                    .await;

                    // Clean up cache
                    // This happens regardless of success/failure
                    cache_clone.remove(&stream_msg.key);
                    buffer_for_task.sent(&stream_msg);
                    if timed_out {
                        let dropped = buffer_for_task.close_and_discard();
                        tracing::warn!(peer = %peer_clone.to_address(), dropped, "Stopped outgoing stream queue after timeout");
                        break;
                    }
                }
            })
        };

        Ok(BufferedGrpcStreamChannel::new(
            grpc_channel,
            transport_client,
            buffer,
            buffer_subscriber,
            self.max_message_size,
        ))
    }

    /// Get or create a channel for the specified peer
    ///
    /// Uses atomic operations to ensure only one channel is created per peer,
    /// with proper cleanup and retry logic for terminated channels.
    async fn get_channel(
        &self,
        peer: &PeerNode,
    ) -> Result<Arc<BufferedGrpcStreamChannel>, CommError> {
        loop {
            // Create a new OnceCell for potential new channel
            let new_once_cell = Arc::new(OnceCell::new());
            let mut evicted_peer_ids = Vec::new();

            // Atomic operation: check if peer exists, if not add new OnceCell
            let (once_cell, is_new_channel) = {
                let mut channels_map = self.channels_map.lock().await;

                if let Some(existing_once_cell) = channels_map.get(peer) {
                    // Peer exists, use existing OnceCell
                    (existing_once_cell.clone(), false)
                } else {
                    // Peer doesn't exist, add new OnceCell
                    channels_map.insert(peer.clone(), new_once_cell.clone());
                    if channels_map.len() > MAX_CHANNEL_MAP_ENTRIES {
                        let overflow = channels_map.len() - MAX_CHANNEL_MAP_ENTRIES;
                        let victims: Vec<PeerNode> = channels_map
                            .keys()
                            .filter(|other_peer| *other_peer != peer)
                            .take(overflow)
                            .cloned()
                            .collect();
                        for victim in victims {
                            if let Some(victim_channel_cell) = channels_map.remove(&victim) {
                                if let Some(victim_channel) = victim_channel_cell.get() {
                                    victim_channel.buffer_subscriber.abort();
                                    victim_channel.buffer.close_and_discard();
                                    self.unpublish_stream_queue(&victim, victim_channel);
                                }
                                evicted_peer_ids.push(victim.id);
                            }
                        }
                    }
                    (new_once_cell, true)
                }
            };

            if !evicted_peer_ids.is_empty() {
                {
                    let mut failures = self.dns_failures.lock().await;
                    for peer_id in &evicted_peer_ids {
                        failures.remove(peer_id);
                    }
                }
                {
                    let mut unreachable = self.unreachable_peers.lock().await;
                    for peer_id in &evicted_peer_ids {
                        unreachable.remove(&peer_id.to_string());
                    }
                }
                tracing::debug!(
                    "Evicted {} stale/overflow gRPC channel entries (hard max: {})",
                    evicted_peer_ids.len(),
                    MAX_CHANNEL_MAP_ENTRIES
                );
            }

            // If this is a new channel, create it and store in OnceCell
            if is_new_channel {
                let channel = self.create_channel(peer).await?;
                let _ = once_cell.set(Arc::new(channel));
            }

            // Get the channel from OnceCell (wait if another thread is creating it)
            let channel = once_cell
                .get_or_try_init(|| async {
                    // This should not happen if logic is correct, but just in case
                    let ch = self.create_channel(peer).await?;
                    Ok(Arc::new(ch))
                })
                .await?;

            // Check if channel is terminated and handle cleanup/retry
            if Self::is_channel_terminated(channel).await {
                tracing::debug!(
                    "Channel to peer {} is terminated; removing from connections map",
                    peer.to_address()
                );

                // Clean up: cancel subscriber and remove from map
                channel.buffer_subscriber.abort();
                channel.buffer.close_and_discard();
                self.unpublish_stream_queue(peer, channel);

                {
                    let mut channels_map = self.channels_map.lock().await;
                    if channels_map
                        .get(peer)
                        .is_some_and(|current| Arc::ptr_eq(current, &once_cell))
                    {
                        channels_map.remove(peer);
                    }
                }
                // The unreachable and DNS marks survive channel teardown: the
                // next connect is likely to fail the same way (operator-stopped
                // peer, down host), and keeping the marks keeps that failure
                // at DEBUG. A successful resolve or (re)connect clears them.

                // Retry by continuing the loop
                continue;
            }

            if !self
                .publish_current_stream_queue(peer, &once_cell, channel)
                .await
            {
                tracing::debug!(
                    "Channel to peer {} was removed while it opened; retrying",
                    peer.to_address()
                );
                continue;
            }
            return Ok(channel.clone());
        }
    }

    async fn publish_current_stream_queue(
        &self,
        peer: &PeerNode,
        once_cell: &Arc<OnceCell<Arc<BufferedGrpcStreamChannel>>>,
        channel: &BufferedGrpcStreamChannel,
    ) -> bool {
        let channels_map = self.channels_map.lock().await;
        let current = channels_map
            .get(peer)
            .is_some_and(|current| Arc::ptr_eq(current, once_cell));
        if current {
            self.publish_stream_queue(peer, channel);
        } else {
            channel.buffer_subscriber.abort();
            channel.buffer.close_and_discard();
            self.unpublish_stream_queue(peer, channel);
        }
        current
    }

    fn publish_stream_queue(&self, peer: &PeerNode, channel: &BufferedGrpcStreamChannel) {
        let published = self
            .stream_queues
            .get(peer)
            .is_some_and(|queue| std::ptr::eq(queue.as_ptr(), Arc::as_ptr(&channel.buffer)));
        if !published {
            self.stream_queues
                .insert(peer.clone(), Arc::downgrade(&channel.buffer));
        }
    }

    fn unpublish_stream_queue(&self, peer: &PeerNode, channel: &BufferedGrpcStreamChannel) {
        self.stream_queues.remove_if(peer, |_, queue| {
            std::ptr::eq(queue.as_ptr(), Arc::as_ptr(&channel.buffer))
        });
    }

    /// Execute a request with a gRPC client, handling timeouts and errors
    async fn with_client<A, F, Fut>(
        &self,
        peer: &PeerNode,
        timeout: Duration,
        request: F,
    ) -> Result<A, CommError>
    where
        F: FnOnce(
            TransportLayerClient<InterceptedService<Channel, SslSessionClientInterceptor>>,
        ) -> Fut,
        Fut: std::future::Future<Output = Result<A, CommError>>,
    {
        // Apply timeout to the entire operation
        let timed_operation = tokio::time::timeout(timeout, async {
            let channel = self
                .get_channel(peer)
                .await
                .map_err(|error| (error, ChannelStage::Connect))?;

            let client_guard = channel.transport_client.lock().await;
            let client = client_guard.clone(); // Clone the client for use
            drop(client_guard); // Release the lock immediately

            let result = request(client)
                .await
                .map_err(|error| (error, ChannelStage::Request))?;

            // Return control to caller thread
            // In Rust, this is handled automatically by the async runtime
            tokio::task::yield_now().await;

            Ok::<A, (CommError, ChannelStage)>(result)
        });

        // Handle timeout and other errors
        match timed_operation.await {
            Ok(Ok(success)) => {
                if self.clear_unreachable_peer(peer).await {
                    tracing::info!(
                        peer = %peer.to_address(),
                        "Reconnected to previously unreachable peer"
                    );
                }
                Ok(success)
            }
            Ok(Err((comm_error, stage))) => {
                match (&comm_error, stage) {
                    (CommError::DnsResolutionFailed(_, _), _) => {}
                    (CommError::ConfigError(_), _) => {
                        tracing::error!(peer = %peer.to_address(), error = %comm_error, "gRPC request failed");
                    }
                    (CommError::InternalCommunicationError(_), ChannelStage::Connect) => {
                        // F1r3flyConnector already logged the TCP/TLS failure
                        // at WARN (first) or DEBUG (repeat). Mark this peer so
                        // the outer `find_and_connect` layer can skip its own
                        // WARN too, and keep this inner log at DEBUG.
                        self.mark_unreachable_peer(peer).await;
                        tracing::debug!(peer = %peer.to_address(), error = %comm_error, "gRPC request failed");
                    }
                    (_, ChannelStage::Connect) => {
                        tracing::warn!(peer = %peer.to_address(), error = %comm_error, "gRPC request failed");
                    }
                    (CommError::PeerUnavailable(_), ChannelStage::Request) => {
                        // A cached channel whose peer went away surfaces here
                        // on every request while tonic keeps retrying the
                        // broken connection. Treat it like the connect-stage
                        // failures it reflects: warn once per peer, debug
                        // thereafter until the peer returns.
                        if self.mark_unreachable_peer(peer).await {
                            tracing::warn!(peer = %peer.to_address(), error = %comm_error, "gRPC request failed");
                        } else {
                            tracing::debug!(peer = %peer.to_address(), error = %comm_error, "gRPC request failed");
                        }
                    }
                    (_, ChannelStage::Request) => {
                        tracing::error!(peer = %peer.to_address(), error = %comm_error, "gRPC request failed");
                    }
                }
                Err(comm_error)
            }
            Err(_timeout_error) => {
                let timeout_error = crate::rust::errors::protocol_exception(format!(
                    "Request to {} timed out after {}ms",
                    peer.to_address(),
                    timeout.as_millis()
                ));
                // A request timeout against a peer we already know is
                // unreachable is one more line in a known outage: once per
                // episode is enough.
                if self.mark_unreachable_peer(peer).await {
                    tracing::warn!("Request timeout: {}", timeout_error);
                } else {
                    tracing::debug!("Request timeout: {}", timeout_error);
                }
                Err(timeout_error)
            }
        }
    }

    /// Stream a blob file from cache to a peer using pre-created client
    ///
    /// This method uses a pre-created transport client, eliminating the need for
    /// complex connection management in spawned tasks.
    ///
    /// Returns true when the stream hit a deadline, so the caller stops this
    /// peer's queue.
    async fn stream_blob_file_with_client(
        key: &str,
        peer: &PeerNode,
        sender: &PeerNode,
        cache: &OutgoingPacketCache,
        network_id: &str,
        chain_id: &ChainIdCell,
        default_send_timeout: Duration,
        packet_chunk_size: i32,
        client: Arc<
            tokio::sync::Mutex<
                TransportLayerClient<InterceptedService<Channel, SslSessionClientInterceptor>>,
            >,
        >,
    ) -> bool {
        let mut client_guard = client.lock().await;
        let attempt = send_cached_stream(
            key,
            &mut *client_guard,
            peer,
            sender,
            cache,
            network_id,
            chain_id.to_wire(),
            default_send_timeout,
            packet_chunk_size as usize,
        )
        .await;
        drop(client_guard);

        let timed_out = matches!(
            &attempt,
            Ok(StreamAttempt {
                outcome: StreamOutcome::TimedOut | StreamOutcome::Failed(CommError::TimeOut),
                ..
            })
        );
        match attempt {
            Ok(StreamAttempt {
                packet_size,
                timeout,
                outcome,
            }) => match outcome {
                StreamOutcome::Sent => {
                    tracing::debug!("Streamed packet {} to {}", key, peer.to_address());
                }
                // The result of a stream does not reach the caller, so the
                // peer is not dropped here: it refuses the next heartbeat
                // too, and `clear_connections` evicts it then.
                StreamOutcome::Failed(
                    error @ (CommError::WrongNetwork(..) | CommError::WrongChainId(..)),
                ) => {
                    tracing::warn!(
                        "Stream of packet {} to {} refused: {}",
                        key,
                        peer.to_address(),
                        error
                    );
                }
                StreamOutcome::Failed(error) => {
                    if matches!(&error, CommError::TimeOut) {
                        metrics::counter!(STREAM_OUTGOING_TIMEOUTS_METRIC, "source" => TRANSPORT_METRICS_SOURCE)
                                .increment(1);
                    }
                    tracing::warn!(
                        key = %key,
                        peer = %peer.to_address(),
                        packet_size_bytes = packet_size,
                        timeout_ms = timeout.as_millis(),
                        error = %error,
                        "Outgoing stream failed"
                    );
                }
                StreamOutcome::TimedOut => {
                    metrics::counter!(STREAM_OUTGOING_TIMEOUTS_METRIC, "source" => TRANSPORT_METRICS_SOURCE)
                            .increment(1);
                    tracing::warn!(
                        key = %key,
                        peer = %peer.to_address(),
                        packet_size_bytes = packet_size,
                        timeout_ms = timeout.as_millis(),
                        "Outgoing stream timed out"
                    );
                }
            },
            Err(error) => {
                tracing::error!(key = %key, peer = %peer.to_address(), error = %error, "packet streaming failed");
            }
        }
        timed_out
    }

    /// Check if a channel is terminated
    async fn is_channel_terminated(channel: &BufferedGrpcStreamChannel) -> bool {
        if channel.buffer.is_complete() {
            return true;
        }
        // 1. First check: Is the buffer subscriber task finished?
        // This indicates the streaming mechanism is broken
        if channel.buffer_subscriber.is_finished() {
            tracing::debug!("Channel terminated: buffer subscriber task finished");
            return true;
        }

        // 2. Second check: Test if the channel can create a client
        let test_result = tokio::time::timeout(CHANNEL_LIVENESS_CHECK_TIMEOUT, async {
            // Try to create a transport client - this will fail if channel is terminated
            let _client = channel.get_transport_client();
            // If we got here, the channel is still functional
            false
        })
        .await;

        match test_result {
            Ok(is_terminated) => is_terminated,
            Err(_timeout) => {
                // Timeout suggests the channel is not responsive
                tracing::debug!("Channel terminated: client creation timed out");
                true
            }
        }
    }
}

#[async_trait]
impl TransportLayer for GrpcTransportClient {
    /// Send a Protocol message to a peer
    async fn send(&self, peer: &PeerNode, msg: &Protocol) -> Result<(), CommError> {
        self.with_client(peer, self.default_send_timeout, |mut client| async move {
            GrpcTransport::send(&mut client, peer, msg).await
        })
        .await
    }

    /// Broadcast a Protocol message to multiple peers in parallel
    async fn broadcast(&self, peers: &[PeerNode], msg: &Protocol) -> Result<(), CommError> {
        self.broadcast_reporting_refusals(peers, msg).await.0
    }

    async fn broadcast_reporting_refusals(
        &self,
        peers: &[PeerNode],
        msg: &Protocol,
    ) -> (Result<(), CommError>, Vec<PeerNode>) {
        if peers.is_empty() {
            return (Ok(()), Vec::new());
        }

        // Create a vector of futures for parallel execution
        let send_futures: Vec<_> = peers.iter().map(|peer| self.send(peer, msg)).collect();

        // Execute all sends in parallel and collect results
        let results = futures::future::join_all(send_futures).await;

        let refused = peers
            .iter()
            .zip(&results)
            .filter(|(_, result)| matches!(result, Err(CommError::WrongChainId(..))))
            .map(|(peer, _)| peer.clone())
            .collect();
        (best_effort("broadcast", peers, results), refused)
    }

    /// Stream a blob to a peer by enqueueing it in the buffer
    async fn stream(&self, peer: &PeerNode, blob: &Blob) -> Result<(), CommError> {
        loop {
            let channel = self.get_channel(peer).await?;
            match channel.buffer.enque(blob).await {
                Err(CommError::PeerUnavailable(_)) if channel.buffer.is_complete() => continue,
                result => return result,
            }
        }
    }

    /// Stream a blob to multiple peers in parallel
    async fn stream_mult(&self, peers: &[PeerNode], blob: &Blob) -> Result<(), CommError> {
        if peers.is_empty() {
            return Ok(());
        }

        // Create a vector of futures for parallel execution
        let stream_futures: Vec<_> = peers.iter().map(|peer| self.stream(peer, blob)).collect();

        // Execute all streams in parallel and collect results
        let results = futures::future::join_all(stream_futures).await;

        best_effort("stream", peers, results)
    }

    fn queued_stream_bytes(&self) -> usize {
        self.cache
            .iter()
            .map(|entry| entry.value().content.len())
            .sum()
    }

    async fn reserve_stream_slot(&self, peer: &PeerNode) -> Result<Option<StreamSlot>, CommError> {
        let published = self
            .stream_queues
            .get(peer)
            .and_then(|queue| queue.upgrade())
            .filter(|queue| !queue.is_complete());
        let queue = match published {
            Some(queue) => queue,
            None => Arc::clone(&self.get_channel(peer).await?.buffer),
        };
        Ok(queue.try_reserve().then(|| StreamSlot::reserved(queue)))
    }

    fn stream_slot_is_active(&self, peer: &PeerNode, slot: &StreamSlot) -> bool {
        slot.queue().is_none_or(|queue| {
            !queue.is_complete()
                && self
                    .stream_queues
                    .get(peer)
                    .is_some_and(|active| std::ptr::eq(active.as_ptr(), Arc::as_ptr(queue)))
        })
    }

    async fn stream_in_slot(
        &self,
        peer: &PeerNode,
        blob: &Blob,
        mut slot: StreamSlot,
    ) -> Result<(), CommError> {
        loop {
            let Some(queue) = slot.take_queue() else {
                return self.stream(peer, blob).await;
            };
            match queue.enque_reserved(blob).await {
                Err(CommError::PeerUnavailable(_)) if queue.is_complete() => {}
                result => return result,
            }
            slot = self.reserve_stream_slot(peer).await?.ok_or_else(|| {
                CommError::PeerUnavailable(format!(
                    "{}: the replacement stream queue is full",
                    peer.to_address()
                ))
            })?;
        }
    }

    fn peer_stream_queue(&self, peer: &PeerNode) -> PeerStreamQueue {
        match self
            .stream_queues
            .get(peer)
            .and_then(|queue| queue.upgrade())
        {
            Some(queue) => queue.queued(),
            None => PeerStreamQueue {
                capacity: self.client_queue_size.max(0) as usize,
                ..PeerStreamQueue::default()
            },
        }
    }

    /// Disconnect from a peer, shutting down any gRPC channels
    async fn disconnect(&self, peer: &PeerNode) -> Result<(), CommError> {
        // Do NOT clear the unreachable or DNS mark here. `clear_connections`
        // disconnects a peer after its heartbeat streak evicts it, and
        // `find_and_connect` immediately dials it again. Clearing the mark
        // would turn every eviction cycle into a fresh WARN for the same
        // outage. A successful resolve or (re)connect clears it instead.
        let mut channels_map = self.channels_map.lock().await;
        if let Some(channel_cell) = channels_map.remove(peer) {
            tracing::info!("Shutting down gRPC channel to peer {}", peer.to_address());
            // If the channel was initialized, abort its buffer subscriber
            if let Some(channel) = channel_cell.get() {
                channel.buffer_subscriber.abort();
                channel.buffer.close_and_discard();
                self.unpublish_stream_queue(peer, channel);
            }
            // The channel itself will be dropped when removed from the map
        }
        Ok(())
    }

    async fn disconnect_if_idle(&self, peer: &PeerNode) -> Result<bool, CommError> {
        self.clear_dns_failure(peer).await;
        let mut channels_map = self.channels_map.lock().await;
        if let Some(channel) = channels_map.get(peer).and_then(|cell| cell.get()) {
            if !channel.buffer_subscriber.is_finished() && !channel.buffer.close_if_idle() {
                return Ok(false);
            }
            channel.buffer_subscriber.abort();
            channel.buffer.close_and_discard();
            self.unpublish_stream_queue(peer, channel);
        }
        if channels_map.remove(peer).is_some() {
            tracing::info!(
                "Shutting down idle gRPC channel to peer {}",
                peer.to_address()
            );
        }
        Ok(true)
    }

    /// Get the set of peers that have active channels
    async fn get_channeled_peers(&self) -> Result<std::collections::HashSet<PeerNode>, CommError> {
        let channels_map = self.channels_map.lock().await;
        Ok(channels_map.keys().cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use models::routing::tl_response::Payload;
    use models::routing::{Ack, Chunk, Packet, TlRequest, TlResponse};
    use rand::{RngCore, SeedableRng};
    use tokio_stream::StreamExt;
    use tonic::Status;

    use super::*;
    use crate::rust::peer_node::{Endpoint, NodeIdentifier};
    use crate::rust::transport::chunker::Chunker;

    struct SlowClient {
        chunk_delay: Duration,
    }

    #[async_trait::async_trait]
    impl TransportLayerClientTrait for SlowClient {
        async fn send(&mut self, _: TlRequest) -> Result<TlResponse, Status> {
            panic!("unexpected unary request")
        }

        async fn stream<S>(&mut self, mut input: S) -> Result<TlResponse, Status>
        where S: tokio_stream::Stream<Item = Chunk> + Send + Unpin + 'static {
            while input.next().await.is_some() {
                tokio::time::sleep(self.chunk_delay).await;
            }
            Ok(TlResponse {
                payload: Some(Payload::Ack(Ack { header: None })),
            })
        }
    }

    fn peer(name: &str) -> PeerNode {
        PeerNode {
            id: NodeIdentifier {
                key: Bytes::from(name.as_bytes().to_vec()),
            },
            endpoint: Endpoint::new("host".to_string(), 40400, 40404),
        }
    }

    fn client(network_timeout: Duration) -> GrpcTransportClient {
        GrpcTransportClient::new(
            "test".to_string(),
            ChainIdCell::unknown(),
            "cert".to_string(),
            "key".to_string(),
            1024,
            256,
            16,
            Arc::new(Mutex::new(HashMap::new())),
            network_timeout,
        )
        .unwrap()
    }

    fn page(type_id: &str) -> Blob {
        Blob {
            sender: peer("server"),
            packet: Packet {
                type_id: type_id.to_string(),
                content: Bytes::from_static(b"page"),
            },
        }
    }

    fn idle_channel(
        client: &GrpcTransportClient,
        peer: &PeerNode,
    ) -> (
        Arc<BufferedGrpcStreamChannel>,
        impl tokio_stream::Stream<Item = crate::rust::transport::stream_observable::Stream> + Unpin,
    ) {
        let grpc = tonic::transport::Endpoint::from_static("http://127.0.0.1:9").connect_lazy();
        let transport_client = TransportLayerClient::new(InterceptedService::new(
            grpc.clone(),
            SslSessionClientInterceptor::new("test".to_string()),
        ));
        let mut buffer = StreamObservable::new(peer.clone(), 4, client.cache.clone());
        let subscription = buffer.subscribe().unwrap();
        let channel = BufferedGrpcStreamChannel::new(
            grpc,
            transport_client,
            Arc::new(buffer),
            tokio::spawn(std::future::pending()),
            1024,
        );
        (Arc::new(channel), subscription)
    }

    #[tokio::test]
    async fn a_reserved_page_moves_only_into_a_place_reserved_in_the_replacement_queue() {
        let client = client(Duration::from_secs(5));
        let peer = peer("a");
        let closed_slot = || {
            let original = Arc::new(StreamObservable::new(peer.clone(), 1, client.cache.clone()));
            assert!(original.try_reserve());
            let slot = StreamSlot::reserved(Arc::clone(&original));
            original.close_and_discard();
            slot
        };

        let full = Arc::new(StreamObservable::new(peer.clone(), 1, client.cache.clone()));
        full.enque(&page("BlockMessage")).await.unwrap();
        client
            .stream_queues
            .insert(peer.clone(), Arc::downgrade(&full));
        let result = client
            .stream_in_slot(&peer, &page("StoreItemsMessage"), closed_slot())
            .await;
        assert!(
            matches!(result, Err(CommError::PeerUnavailable(_))),
            "a page without a place reports a failure: {result:?}"
        );
        assert_eq!(full.queued().packets, 1);
        assert_eq!(client.cache.len(), 1);

        let open = Arc::new(StreamObservable::new(peer.clone(), 2, client.cache.clone()));
        open.enque(&page("BlockMessage")).await.unwrap();
        client
            .stream_queues
            .insert(peer.clone(), Arc::downgrade(&open));
        client
            .stream_in_slot(&peer, &page("StoreItemsMessage"), closed_slot())
            .await
            .unwrap();
        assert_eq!(open.queued().packets, 2);
        assert!(client
            .cache
            .iter()
            .any(|entry| entry.value().type_id == "StoreItemsMessage"));
    }

    #[tokio::test]
    async fn a_channel_removed_from_the_map_while_it_opened_is_not_published() {
        let client = client(Duration::from_secs(5));
        let peer = peer("a");
        let (channel, _subscription) = idle_channel(&client, &peer);
        let opened = Arc::new(OnceCell::new_with(Some(Arc::clone(&channel))));

        client
            .channels_map
            .lock()
            .await
            .insert(peer.clone(), Arc::new(OnceCell::new()));
        assert!(
            !client
                .publish_current_stream_queue(&peer, &opened, &channel)
                .await
        );
        assert!(client.stream_queues.get(&peer).is_none());
        assert!(channel.buffer.is_complete());
        tokio::time::timeout(Duration::from_secs(5), async {
            while !channel.buffer_subscriber.is_finished() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the detached subscriber stops");

        let (channel, _subscription) = idle_channel(&client, &peer);
        let opened = Arc::new(OnceCell::new_with(Some(Arc::clone(&channel))));
        client
            .channels_map
            .lock()
            .await
            .insert(peer.clone(), Arc::clone(&opened));
        assert!(
            client
                .publish_current_stream_queue(&peer, &opened, &channel)
                .await
        );
        assert!(client
            .stream_queues
            .get(&peer)
            .and_then(|queue| queue.upgrade())
            .is_some_and(|queue| Arc::ptr_eq(&queue, &channel.buffer)));
    }

    #[tokio::test]
    async fn an_orphaned_channel_is_kept_while_its_last_packet_is_being_sent() {
        let client = client(Duration::from_secs(5));
        let peer = peer("a");
        let (channel, mut subscription) = idle_channel(&client, &peer);
        client.channels_map.lock().await.insert(
            peer.clone(),
            Arc::new(OnceCell::new_with(Some(Arc::clone(&channel)))),
        );
        client.publish_stream_queue(&peer, &channel);
        channel
            .buffer
            .enque(&page("StoreItemsMessage"))
            .await
            .unwrap();
        let sending = subscription.next().await.unwrap();
        let connections = crate::rust::rp::connect::ConnectionsCell::new();

        let disconnected =
            crate::rust::rp::connect::disconnect_orphaned_channels(&connections, &client)
                .await
                .unwrap();
        assert!(disconnected.is_empty());
        assert!(!channel.buffer.is_complete());

        channel.buffer.sent(&sending);
        let disconnected =
            crate::rust::rp::connect::disconnect_orphaned_channels(&connections, &client)
                .await
                .unwrap();
        assert_eq!(disconnected, vec![peer]);
    }

    #[tokio::test]
    async fn a_page_enqueued_while_orphan_cleanup_is_paused_is_delivered() {
        let client = client(Duration::from_secs(5));
        let peer = peer("a");
        let (channel, mut subscription) = idle_channel(&client, &peer);
        client.channels_map.lock().await.insert(
            peer.clone(),
            Arc::new(OnceCell::new_with(Some(Arc::clone(&channel)))),
        );
        client.publish_stream_queue(&peer, &channel);
        let connections = crate::rust::rp::connect::ConnectionsCell::new();

        let pause = client.dns_failures.lock().await;
        let cleanup = crate::rust::rp::connect::disconnect_orphaned_channels(&connections, &client);
        tokio::pin!(cleanup);
        assert!(futures::poll!(cleanup.as_mut()).is_pending());

        let slot = client.reserve_stream_slot(&peer).await.unwrap().unwrap();
        client
            .stream_in_slot(&peer, &page("StoreItemsMessage"), slot)
            .await
            .unwrap();
        drop(pause);

        assert!(cleanup.await.unwrap().is_empty());
        assert!(!channel.buffer_subscriber.is_finished());
        let sent = tokio::time::timeout(Duration::from_secs(5), subscription.next())
            .await
            .unwrap()
            .expect("the accepted page is delivered");
        assert_eq!(
            client.cache.get(&sent.key).unwrap().type_id,
            "StoreItemsMessage"
        );
    }

    #[tokio::test]
    async fn a_stream_slot_is_active_only_in_the_open_published_queue() {
        let client = client(Duration::from_secs(5));
        let peer = peer("a");
        let queue = || Arc::new(StreamObservable::new(peer.clone(), 1, client.cache.clone()));
        let publish = |queue: &Arc<StreamObservable>| {
            client
                .stream_queues
                .insert(peer.clone(), Arc::downgrade(queue));
        };
        let (original, replacement) = (queue(), queue());
        publish(&original);
        let slot = client.reserve_stream_slot(&peer).await.unwrap().unwrap();
        assert!(client.stream_slot_is_active(&peer, &slot));

        publish(&replacement);
        assert!(!client.stream_slot_is_active(&peer, &slot));

        publish(&original);
        original.close_and_discard();
        assert!(!client.stream_slot_is_active(&peer, &slot));
    }

    #[test]
    fn new_accepts_normal_and_too_low_timeouts() {
        client(Duration::from_secs(5));
        client(Duration::from_millis(1));
    }

    #[test]
    fn queued_stream_bytes_sums_the_unsent_packets() {
        let client = client(Duration::from_secs(5));
        assert_eq!(client.queued_stream_bytes(), 0);

        let packet = |len: usize| Packet {
            type_id: "test".to_string(),
            content: Bytes::from(vec![0; len]),
        };
        client.cache.insert("a".to_string(), packet(10));
        client.cache.insert("b".to_string(), packet(32));
        assert_eq!(client.queued_stream_bytes(), 42);

        client.cache.remove("a");
        assert_eq!(client.queued_stream_bytes(), 32);
    }

    #[test]
    fn peer_stream_queue_of_a_peer_without_a_channel_is_empty() {
        let client = client(Duration::from_secs(5));
        let peer = PeerNode {
            id: NodeIdentifier {
                key: Bytes::from_static(b"no-channel"),
            },
            endpoint: Endpoint::new("peer.invalid".to_string(), 1, 1),
        };
        assert_eq!(client.peer_stream_queue(&peer), PeerStreamQueue {
            packets: 0,
            bytes: 0,
            capacity: 16,
        });
    }

    #[test]
    fn stream_timeout_preserves_small_packet_budget_and_caps_large_packets() {
        assert_eq!(
            stream_timeout(1, Duration::from_secs(5)),
            Duration::from_secs(5)
        );
        assert_eq!(
            stream_timeout(10_000_000, Duration::from_secs(5)),
            crate::rust::transport::GRPC_REQUEST_TIMEOUT
        );
        assert_eq!(
            stream_timeout(1, Duration::from_secs(60)),
            crate::rust::transport::GRPC_REQUEST_TIMEOUT
        );
    }

    #[tokio::test(start_paused = true)]
    async fn slow_stream_completes_before_deadline_and_times_out_after_it() {
        let sender = peer("sender");
        let receiver = peer("receiver");

        for (stream_duration, should_timeout) in [
            (Duration::from_secs(26), false),
            (Duration::from_secs(32), true),
        ] {
            let cache = Arc::new(dashmap::DashMap::new());
            let mut content = vec![0; 6 * 1024 * 1024];
            rand::rngs::StdRng::seed_from_u64(1).fill_bytes(&mut content);
            let packet = Packet {
                type_id: "test".to_string(),
                content: Bytes::from(content),
            };
            let blob = Blob {
                sender: sender.clone(),
                packet: packet.clone(),
            };
            let chunk_size = 64 * 1024;
            let chunk_count =
                Chunker::chunk_it("test", Bytes::new(), &blob, chunk_size).len() as u32;
            let mut client = SlowClient {
                chunk_delay: stream_duration / chunk_count,
            };
            let key = PacketOps::store(&packet, &cache).unwrap();
            assert_eq!(cache.len(), 1);
            let start = tokio::time::Instant::now();
            let attempt = send_cached_stream(
                &key,
                &mut client,
                &receiver,
                &sender,
                &cache,
                "test",
                Bytes::new(),
                Duration::from_secs(1),
                chunk_size,
            )
            .await
            .unwrap();
            assert_eq!(attempt.packet_size, 6 * 1024 * 1024);
            assert_eq!(
                attempt.timeout,
                crate::rust::transport::GRPC_REQUEST_TIMEOUT
            );

            if should_timeout {
                assert!(matches!(attempt.outcome, StreamOutcome::TimedOut));
                assert_eq!(start.elapsed(), attempt.timeout);
            } else {
                assert!(matches!(attempt.outcome, StreamOutcome::Sent));
                assert!(start.elapsed() >= Duration::from_secs(25));
                assert!(start.elapsed() < attempt.timeout);
            }
            assert!(cache.is_empty());
        }
    }

    #[tokio::test]
    async fn unreachable_warning_state_is_per_peer_and_resets_after_reconnect() {
        let client = client(Duration::from_secs(5));
        let first = peer("first");
        let second = peer("second");

        // First failure for a peer returns true (newly marked -> WARN).
        assert!(client.mark_unreachable_peer(&first).await);
        // Subsequent failures for the same peer return false (-> DEBUG).
        assert!(!client.mark_unreachable_peer(&first).await);
        // A different peer tracks independently.
        assert!(client.mark_unreachable_peer(&second).await);
        // Clearing the peer means the next failure is a new WARN.
        assert!(client.clear_unreachable_peer(&first).await);
        assert!(!client.clear_unreachable_peer(&first).await);
        assert!(client.mark_unreachable_peer(&first).await);
    }

    #[tokio::test]
    async fn dns_warning_state_is_per_peer_and_resets_after_resolution() {
        let client = client(Duration::from_secs(5));
        let first = peer("first");
        let second = peer("second");
        let mut changed = first.clone();
        changed.endpoint.host = "other-host".to_string();

        assert!(client.mark_dns_failure(&first).await);
        assert!(!client.mark_dns_failure(&first).await);
        assert!(client.mark_dns_failure(&second).await);
        assert!(client.mark_dns_failure(&changed).await);
        assert!(!client.mark_dns_failure(&changed).await);

        client.clear_dns_failure(&changed).await;
        assert!(client.mark_dns_failure(&first).await);
    }

    #[tokio::test]
    async fn disconnect_unknown_peer_is_a_noop() {
        let c = client(Duration::from_secs(5));
        assert!(c.disconnect(&peer("unknown")).await.is_ok());
    }

    #[tokio::test]
    async fn disconnect_does_not_clear_the_unreachable_mark() {
        // `clear_connections` evicts a peer after a heartbeat streak and
        // calls `disconnect`. `find_and_connect` then retries the same
        // peer at once. If `disconnect` cleared the mark, every eviction
        // cycle would relog WARN for the same outage. This test pins the
        // "clear only on reconnect" behavior from the reopened #1140.
        let c = client(Duration::from_secs(5));
        let p = peer("stopped");
        assert!(c.mark_unreachable_peer(&p).await);
        c.disconnect(&p).await.unwrap();
        assert!(
            !c.mark_unreachable_peer(&p).await,
            "disconnect must not clear the unreachable mark"
        );
    }

    #[tokio::test]
    async fn disconnect_does_not_clear_the_dns_mark() {
        let c = client(Duration::from_secs(5));
        let p = peer("unresolvable");
        assert!(c.mark_dns_failure(&p).await);
        c.disconnect(&p).await.unwrap();
        assert!(
            !c.mark_dns_failure(&p).await,
            "disconnect must not clear the DNS mark"
        );
    }

    #[tokio::test]
    async fn dns_failures_stay_bounded_under_peer_churn() {
        let c = client(Duration::from_secs(5));
        let churn = MAX_DNS_FAILURE_ENTRIES + 16;
        for i in 0..churn {
            let p = peer(&format!("churn-{i}"));
            assert!(c.mark_dns_failure(&p).await);
            c.disconnect(&p).await.unwrap();
            assert!(c.dns_failures.lock().await.len() <= MAX_DNS_FAILURE_ENTRIES);
        }
        assert_eq!(c.dns_failures.lock().await.len(), MAX_DNS_FAILURE_ENTRIES);
        assert!(
            !c.mark_dns_failure(&peer(&format!("churn-{}", churn - 1)))
                .await,
            "the newest mark must survive eviction"
        );
        assert!(
            c.mark_dns_failure(&peer("churn-0")).await,
            "the oldest mark must be evicted first"
        );
    }

    #[tokio::test]
    async fn dns_failures_eviction_keeps_a_remarked_peer() {
        let c = client(Duration::from_secs(5));
        for i in 0..MAX_DNS_FAILURE_ENTRIES {
            assert!(c.mark_dns_failure(&peer(&format!("full-{i}"))).await);
        }
        let mut moved = peer("full-0");
        moved.endpoint.host = "moved-host".to_string();
        assert!(c.mark_dns_failure(&moved).await);
        assert!(c.mark_dns_failure(&peer("newcomer")).await);
        assert_eq!(c.dns_failures.lock().await.len(), MAX_DNS_FAILURE_ENTRIES);
        assert!(!c.mark_dns_failure(&moved).await);
        assert!(c.mark_dns_failure(&peer("full-1")).await);
    }

    #[tokio::test]
    async fn terminated_channel_cleanup_does_not_clear_the_dns_mark() {
        let c = client(Duration::from_secs(5));
        let mut p = peer("terminated");
        p.endpoint.host = "unresolvable.invalid".to_string();

        let grpc_channel = Channel::from_static("http://127.0.0.1:1").connect_lazy();
        let transport_client = TransportLayerClient::new(InterceptedService::new(
            grpc_channel.clone(),
            SslSessionClientInterceptor::new("test".to_string()),
        ));
        let buffer = Arc::new(StreamObservable::new(
            p.clone(),
            16,
            Arc::new(dashmap::DashMap::new()),
        ));
        buffer.close_and_discard();
        let terminated = BufferedGrpcStreamChannel::new(
            grpc_channel,
            transport_client,
            buffer,
            tokio::spawn(async {}),
            1024,
        );
        c.channels_map.lock().await.insert(
            p.clone(),
            Arc::new(OnceCell::new_with(Some(Arc::new(terminated)))),
        );

        assert!(c.mark_dns_failure(&p).await);
        assert!(c.get_channel(&p).await.is_err());
        assert!(
            !c.mark_dns_failure(&p).await,
            "terminated-channel cleanup must not clear the DNS mark"
        );
    }

    #[tokio::test]
    async fn broadcast_and_stream_mult_with_no_peers_succeed() {
        let c = client(Duration::from_secs(5));
        let msg = Protocol::default();
        assert!(c.broadcast(&[], &msg).await.is_ok());

        let blob = crate::rust::rp::protocol_helper::blob(&peer("s"), "T", b"x");
        assert!(c.stream_mult(&[], &blob).await.is_ok());

        assert!(c.get_channeled_peers().await.unwrap().is_empty());
    }

    #[test]
    fn best_effort_fails_only_when_no_peer_was_reached() {
        let peers = [peer("a"), peer("b")];
        let refused = || CommError::WrongNetwork("b".to_string(), "other chain".to_string());

        assert!(best_effort("broadcast", &peers, vec![Ok(()), Err(refused())]).is_ok());
        assert!(matches!(
            best_effort("broadcast", &peers, vec![
                Err(CommError::TimeOut),
                Err(refused())
            ]),
            Err(CommError::TimeOut)
        ));
    }
}
