// See comm/src/main/scala/coop/rchain/comm/transport/TransportLayer.scala
// See comm/src/main/scala/coop/rchain/comm/transport/TransportLayerSyntax.scala
// See casper/src/main/scala/coop/rchain/casper/util/comm/CommUtil.scala

use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use models::casper::{
    ApprovedBlockRequestProto, BlockHashMessageProto, BlockRequestProto, ForkChoiceTipRequestProto,
    HasBlockRequestProto,
};
use models::routing::{Packet, Protocol};
use models::rust::block_hash::BlockHash;
use models::rust::casper::pretty_printer::PrettyPrinter;
use models::rust::casper::protocol::packet_type_tag::ToPacket;
use prost::bytes::Bytes;
use tracing::{info, warn};

use crate::rust::errors::CommError;
use crate::rust::peer_node::PeerNode;
use crate::rust::rp::connect::ConnectionsCell;
use crate::rust::rp::protocol_helper;
use crate::rust::rp::rp_conf::RPConf;
use crate::rust::transport::stream_observable::StreamObservable;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PeerStreamQueue {
    pub packets: usize,
    pub bytes: usize,
    pub capacity: usize,
}

impl Default for PeerStreamQueue {
    fn default() -> Self {
        Self {
            packets: 0,
            bytes: 0,
            capacity: usize::MAX,
        }
    }
}

pub struct StreamSlot {
    queue: Option<Arc<StreamObservable>>,
}

impl StreamSlot {
    pub fn unbounded() -> Self { Self { queue: None } }

    pub(crate) fn reserved(queue: Arc<StreamObservable>) -> Self { Self { queue: Some(queue) } }

    pub(crate) fn queue(&self) -> Option<&Arc<StreamObservable>> { self.queue.as_ref() }

    pub(crate) fn take_queue(&mut self) -> Option<Arc<StreamObservable>> { self.queue.take() }
}

impl Drop for StreamSlot {
    fn drop(&mut self) {
        if let Some(queue) = self.queue.take() {
            queue.release_reservation();
        }
    }
}

#[derive(Clone)]
pub struct Blob {
    pub sender: PeerNode,
    pub packet: Packet,
}

/// A fan-out succeeds if it reached at least one peer. One unreachable or
/// refusing peer must not fail the operation for the peers that received it.
pub(crate) fn best_effort(
    operation: &str,
    peers: &[PeerNode],
    results: Vec<Result<(), CommError>>,
) -> Result<(), CommError> {
    let mut first_error = None;
    let mut delivered = false;
    for (peer, result) in peers.iter().zip(results) {
        match result {
            Ok(()) => delivered = true,
            Err(error) => {
                tracing::debug!(peer = %peer.to_address(), error = %error, "{} to one peer failed", operation);
                first_error.get_or_insert(error);
            }
        }
    }
    match first_error {
        Some(error) if !delivered => Err(error),
        _ => Ok(()),
    }
}

#[async_trait]
pub trait TransportLayer {
    async fn send(&self, peer: &PeerNode, msg: &Protocol) -> Result<(), CommError>;

    async fn broadcast(&self, peers: &[PeerNode], msg: &Protocol) -> Result<(), CommError>;

    /// Broadcast, and also return the peers that refused the message because
    /// this node is on another chain. The default calls `broadcast` and reports
    /// no refusals; a transport that sees per-peer results overrides it.
    async fn broadcast_reporting_refusals(
        &self,
        peers: &[PeerNode],
        msg: &Protocol,
    ) -> (Result<(), CommError>, Vec<PeerNode>) {
        (self.broadcast(peers, msg).await, Vec::new())
    }

    async fn stream(&self, peer: &PeerNode, blob: &Blob) -> Result<(), CommError>;

    async fn stream_mult(&self, peers: &[PeerNode], blob: &Blob) -> Result<(), CommError>;

    fn queued_stream_bytes(&self) -> usize;

    fn peer_stream_queue(&self, _peer: &PeerNode) -> PeerStreamQueue { PeerStreamQueue::default() }

    async fn reserve_stream_slot(&self, _peer: &PeerNode) -> Result<Option<StreamSlot>, CommError> {
        Ok(Some(StreamSlot::unbounded()))
    }

    fn stream_slot_is_active(&self, _peer: &PeerNode, _slot: &StreamSlot) -> bool { true }

    async fn stream_in_slot(
        &self,
        peer: &PeerNode,
        blob: &Blob,
        slot: StreamSlot,
    ) -> Result<(), CommError> {
        drop(slot);
        self.stream(peer, blob).await
    }

    /// Disconnect from a peer, shutting down any gRPC channels
    async fn disconnect(&self, peer: &PeerNode) -> Result<(), CommError>;

    async fn disconnect_if_idle(&self, peer: &PeerNode) -> Result<bool, CommError> {
        if self.peer_stream_queue(peer).packets > 0 {
            return Ok(false);
        }
        self.disconnect(peer).await?;
        Ok(true)
    }

    /// Get the set of peers that have active channels
    async fn get_channeled_peers(&self) -> Result<std::collections::HashSet<PeerNode>, CommError>;

    // See comm/src/main/scala/coop/rchain/comm/transport/TransportLayerSyntax.scala

    async fn send_packet_to_peer(
        &self,
        conf: &RPConf,
        peer: &PeerNode,
        msg: Packet,
    ) -> Result<(), CommError> {
        let protocol_msg =
            protocol_helper::packet(&conf.local, &conf.network_id, conf.chain_id.to_wire(), msg);
        self.send(peer, &protocol_msg).await
    }

    async fn send_message_to_peer(
        &self,
        conf: &RPConf,
        peer: &PeerNode,
        msg: Arc<dyn ToPacket + Send + Sync>,
    ) -> Result<(), CommError> {
        let packet = msg.mk_packet();
        self.send_packet_to_peer(conf, peer, packet).await
    }

    async fn stream_packet_to_peer(
        &self,
        conf: &RPConf,
        peer: &PeerNode,
        packet: Packet,
    ) -> Result<(), CommError> {
        let blob = Blob {
            sender: conf.local.clone(),
            packet,
        };
        self.stream(peer, &blob).await
    }

    async fn stream_message_to_peer(
        &self,
        conf: &RPConf,
        peer: &PeerNode,
        msg: Arc<dyn ToPacket + Send + Sync>,
    ) -> Result<(), CommError> {
        let packet = msg.mk_packet();
        self.stream_packet_to_peer(conf, peer, packet).await
    }

    async fn stream_message_in_slot(
        &self,
        conf: &RPConf,
        peer: &PeerNode,
        msg: Arc<dyn ToPacket + Send + Sync>,
        slot: StreamSlot,
    ) -> Result<(), CommError> {
        let blob = Blob {
            sender: conf.local.clone(),
            packet: msg.mk_packet(),
        };
        self.stream_in_slot(peer, &blob, slot).await
    }

    async fn send_to_bootstrap(
        &self,
        conf: &RPConf,
        msg: Arc<dyn ToPacket + Send + Sync>,
    ) -> Result<(), CommError> {
        let bootstrap = conf
            .bootstrap
            .as_ref()
            .ok_or_else(|| CommError::ConfigError("No bootstrap peer configured".to_string()))?;
        self.send_message_to_peer(conf, bootstrap, msg).await
    }

    // See casper/src/main/scala/coop/rchain/casper/util/comm/CommUtil.scala

    async fn send_packet_to_peers(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
        message: Packet,
        scope_size: Option<usize>,
    ) -> Result<(), CommError> {
        let max = scope_size.unwrap_or(conf.max_num_of_connections);
        let peers = connections_cell.random(max)?.into_vec();
        let protocol_msg = protocol_helper::packet(
            &conf.local,
            &conf.network_id,
            conf.chain_id.to_wire(),
            message,
        );
        let (result, refused) = self
            .broadcast_reporting_refusals(&peers, &protocol_msg)
            .await;

        // A connected peer that refuses us as a node of another chain will
        // refuse every later message too, so drop the connection now rather
        // than wait for the heartbeat cleanup to reach it.
        for peer in &refused {
            warn!("Disconnecting from {}: it is on another chain", peer);
            let _ = connections_cell.flat_modify(|connections| {
                if connections.iter().any(|known| known.id.key == peer.id.key) {
                    connections.remove_conn_and_report(peer.clone())
                } else {
                    Ok(connections)
                }
            });
            let _ = self.disconnect(peer).await;
        }

        result
    }

    async fn stream_packet_to_peers(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
        message: Packet,
        scope_size: Option<usize>,
    ) -> Result<(), CommError> {
        let max = scope_size.unwrap_or(conf.max_num_of_connections);
        let peers = connections_cell.random(max)?;
        let blob = Blob {
            sender: conf.local.clone(),
            packet: message,
        };
        self.stream_mult(&peers.0, &blob).await
    }

    async fn send_with_retry(
        &self,
        conf: &RPConf,
        message: Packet,
        peer: &PeerNode,
        retry_after: Duration,
        msg_type_name: &str,
    ) -> Result<(), CommError> {
        let protocol_msg = protocol_helper::packet(
            &conf.local,
            &conf.network_id,
            conf.chain_id.to_wire(),
            message,
        );

        info!("Starting to request {}", msg_type_name);

        loop {
            match self.send(peer, &protocol_msg).await {
                Ok(()) => {
                    info!("Successfully sent {} to {}", msg_type_name, peer);
                    return Ok(());
                }
                // The peer is on another network or chain and refuses every
                // retry until one of the two nodes restarts.
                Err(error @ (CommError::WrongNetwork(..) | CommError::WrongChainId(..))) => {
                    warn!("{} to {} refused: {}", msg_type_name, peer, error);
                    return Err(error);
                }
                Err(error) => {
                    warn!(
                        "Failed to send {} to {} because of {}. Retrying in {:?}...",
                        msg_type_name, peer, error, retry_after
                    );
                    tokio::time::sleep(retry_after).await;
                }
            }
        }
    }

    async fn request_for_block(
        &self,
        conf: &RPConf,
        peer: &PeerNode,
        hash: BlockHash,
    ) -> Result<(), CommError> {
        tracing::debug!(
            "Requesting {} from {}",
            PrettyPrinter::build_string_no_limit(&hash),
            peer.endpoint.host,
        );

        self.send_packet_to_peer(conf, peer, BlockRequestProto { hash }.mk_packet())
            .await
    }

    // CommUtilOps

    async fn send_message_to_peers(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
        message: Arc<dyn ToPacket + Send + Sync>,
        scope_size: Option<usize>,
    ) -> Result<(), CommError> {
        self.send_packet_to_peers(connections_cell, conf, message.mk_packet(), scope_size)
            .await
    }

    async fn stream_message_to_peers(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
        message: Arc<dyn ToPacket + Send + Sync>,
        scope_size: Option<usize>,
    ) -> Result<(), CommError> {
        self.stream_packet_to_peers(connections_cell, conf, message.mk_packet(), scope_size)
            .await
    }

    async fn send_block_hash(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
        hash: &BlockHash,
        block_creator: &Bytes,
    ) -> Result<(), CommError> {
        let result = self
            .send_message_to_peers(
                connections_cell,
                conf,
                Arc::new(BlockHashMessageProto {
                    hash: hash.clone(),
                    block_creator: block_creator.clone(),
                }),
                None,
            )
            .await;

        tracing::info!(
            "Sent hash {} to peers",
            PrettyPrinter::build_string_no_limit(hash)
        );

        result
    }

    async fn broadcast_has_block_request(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
        hash: &BlockHash,
    ) -> Result<(), CommError> {
        self.send_message_to_peers(
            connections_cell,
            conf,
            Arc::new(HasBlockRequestProto { hash: hash.clone() }),
            None,
        )
        .await
    }

    async fn broadcast_request_for_block(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
        hash: &BlockHash,
    ) -> Result<(), CommError> {
        self.send_message_to_peers(
            connections_cell,
            conf,
            Arc::new(BlockRequestProto { hash: hash.clone() }),
            None,
        )
        .await
    }

    async fn send_fork_choice_tip_request(
        &self,
        connections_cell: &ConnectionsCell,
        conf: &RPConf,
    ) -> Result<(), CommError> {
        let result = self
            .send_message_to_peers(
                connections_cell,
                conf,
                Arc::new(ForkChoiceTipRequestProto::default()),
                None,
            )
            .await;

        tracing::info!("Requested fork tip from peers");

        result
    }

    async fn request_approved_block(
        &self,
        conf: &RPConf,
        trim_state: Option<bool>,
    ) -> Result<(), CommError> {
        self.send_with_retry(
            conf,
            ApprovedBlockRequestProto {
                identifier: "".to_string(),
                trim_state: trim_state.unwrap_or(true),
            }
            .mk_packet(),
            conf.bootstrap.as_ref().ok_or_else(|| {
                CommError::ConfigError(
                    "StandaloneNodeSendToBootstrapError: No bootstrap peer configured".to_string(),
                )
            })?,
            Duration::from_secs(10),
            "ApprovedBlockRequest",
        )
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust::peer_node::{Endpoint, NodeIdentifier};
    use crate::rust::rp::connect::Connections;
    use crate::rust::test_instances::create_rp_conf_ask;

    fn peer(name: &str) -> PeerNode {
        PeerNode {
            id: NodeIdentifier {
                key: Bytes::from(name.as_bytes().to_vec()),
            },
            endpoint: Endpoint::new("host".to_string(), 40400, 40404),
        }
    }

    /// Test-only transport: every peer receives the broadcast except "foreign",
    /// which is reported as refusing this node's chain.
    struct RefusingTransport {
        disconnected: std::sync::Mutex<Vec<PeerNode>>,
    }

    #[async_trait]
    impl TransportLayer for RefusingTransport {
        fn queued_stream_bytes(&self) -> usize { 0 }

        async fn send(&self, _peer: &PeerNode, _msg: &Protocol) -> Result<(), CommError> { Ok(()) }

        async fn broadcast(&self, _peers: &[PeerNode], _msg: &Protocol) -> Result<(), CommError> {
            Ok(())
        }

        async fn broadcast_reporting_refusals(
            &self,
            peers: &[PeerNode],
            _msg: &Protocol,
        ) -> (Result<(), CommError>, Vec<PeerNode>) {
            let refused = peers
                .iter()
                .filter(|candidate| **candidate == peer("foreign"))
                .cloned()
                .collect();
            (Ok(()), refused)
        }

        async fn stream(&self, _peer: &PeerNode, _blob: &Blob) -> Result<(), CommError> { Ok(()) }

        async fn stream_mult(&self, _peers: &[PeerNode], _blob: &Blob) -> Result<(), CommError> {
            Ok(())
        }

        async fn disconnect(&self, peer: &PeerNode) -> Result<(), CommError> {
            self.disconnected.lock().unwrap().push(peer.clone());
            Ok(())
        }

        async fn get_channeled_peers(
            &self,
        ) -> Result<std::collections::HashSet<PeerNode>, CommError> {
            Ok(std::collections::HashSet::new())
        }
    }

    #[tokio::test]
    async fn broadcast_drops_a_connected_peer_that_refuses_our_chain() {
        let cell = ConnectionsCell::new();
        cell.flat_modify(|_| Ok(Connections::from_vec(vec![peer("foreign"), peer("good")])))
            .unwrap();
        let transport = RefusingTransport {
            disconnected: std::sync::Mutex::new(Vec::new()),
        };
        let conf = create_rp_conf_ask(peer("local"), None, None);
        let packet = Packet {
            type_id: "BlockHashMessage".to_string(),
            content: Bytes::new(),
        };

        transport
            .send_packet_to_peers(&cell, &conf, packet, None)
            .await
            .unwrap();

        assert_eq!(cell.read().unwrap().into_vec(), vec![peer("good")]);
        assert_eq!(*transport.disconnected.lock().unwrap(), vec![peer(
            "foreign"
        )]);
    }

    fn request_packet() -> Packet {
        Packet {
            type_id: "ApprovedBlockRequest".to_string(),
            content: Bytes::new(),
        }
    }

    #[tokio::test]
    async fn send_with_retry_stops_at_a_network_or_chain_refusal() {
        let refusals = [
            CommError::WrongNetwork("bootstrap".to_string(), "network mismatch".to_string()),
            CommError::WrongChainId("bootstrap".to_string(), "another chain".to_string()),
        ];

        for refusal in refusals {
            let transport = crate::rust::test_instances::TransportLayerStub::new();
            let response = refusal.clone();
            transport.set_responses(move |_, _| Err(response.clone()));
            let conf = create_rp_conf_ask(peer("local"), None, None);

            let result = tokio::time::timeout(
                Duration::from_secs(5),
                transport.send_with_retry(
                    &conf,
                    request_packet(),
                    &peer("bootstrap"),
                    Duration::from_secs(3600),
                    "ApprovedBlockRequest",
                ),
            )
            .await
            .expect("a refusal must end the retry loop");

            assert_eq!(result, Err(refusal));
            assert_eq!(transport.request_count(), 1);
        }
    }

    #[tokio::test]
    async fn send_with_retry_retries_a_transient_failure() {
        let transport = crate::rust::test_instances::TransportLayerStub::new();
        let attempts = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let counter = attempts.clone();
        transport.set_responses(move |_, _| {
            if counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
                Err(CommError::TimeOut)
            } else {
                Ok(())
            }
        });
        let conf = create_rp_conf_ask(peer("local"), None, None);

        transport
            .send_with_retry(
                &conf,
                request_packet(),
                &peer("bootstrap"),
                Duration::from_millis(1),
                "ApprovedBlockRequest",
            )
            .await
            .unwrap();

        assert_eq!(transport.request_count(), 2);
    }
}
