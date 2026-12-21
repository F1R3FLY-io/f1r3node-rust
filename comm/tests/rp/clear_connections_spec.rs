// See comm/src/test/scala/coop/rchain/comm/rp/ClearConnectionsSpec.scala

use std::sync::{Arc, Mutex};
use std::time::Duration;

use comm::rust::errors::{timeout, CommError};
use comm::rust::peer_node::{Endpoint, NodeIdentifier, PeerNode};
use comm::rust::rp::connect::{
    clear_connections, Connections, ConnectionsCell, PeerLivenessTracker,
};
use comm::rust::rp::rp_conf::{ClearConnectionsConf, RPConf};
use comm::rust::test_instances::{NodeDiscoveryStub, TransportLayerStub, NETWORK_ID};
use prost::bytes::Bytes;

/// Helper function to create a peer with given name and default host/port
fn peer(name: &str) -> PeerNode { peer_with_host(name, "host") }

/// Helper function to create a peer with given name and host
fn peer_with_host(name: &str, host: &str) -> PeerNode {
    let key = Bytes::from(name.as_bytes().to_vec());
    let id = NodeIdentifier { key };
    let endpoint = Endpoint::new(host.to_string(), 80, 80);
    PeerNode { id, endpoint }
}

/// Helper function to create a ConnectionsCell with given peers
fn mk_connections(peers: &[PeerNode]) -> ConnectionsCell {
    let connections_cell = ConnectionsCell::new();
    let connections = Connections::from_vec(peers.to_vec());
    connections_cell.flat_modify(|_| Ok(connections)).unwrap();
    connections_cell
}

/// Helper function to create RPConf for testing
fn conf(
    max_num_of_connections: usize,
    num_of_connections_pinged: Option<usize>,
    bootstrap: Option<PeerNode>,
) -> RPConf {
    RPConf {
        chain_id: comm::rust::rp::chain_id::ChainIdCell::unknown(),
        local: peer("src"),
        network_id: NETWORK_ID.to_string(),
        bootstrap,
        default_timeout: Duration::from_millis(1),
        max_num_of_connections,
        clear_connections: ClearConnectionsConf::new(num_of_connections_pinged.unwrap_or(5)),
        max_stream_message_size: 0,
    }
}

/// Always successful response function
fn always_success(
    _peer: &PeerNode,
    _protocol: &models::routing::Protocol,
) -> Result<(), CommError> {
    Ok(())
}

/// Always failing response function
fn always_fail(_peer: &PeerNode, _protocol: &models::routing::Protocol) -> Result<(), CommError> {
    Err(timeout())
}

/// NodeDiscovery implementation that tracks which peers were removed.
/// Used to verify bootstrap pinning behavior.
struct TrackingNodeDiscovery {
    removed_keys: Arc<Mutex<Vec<Bytes>>>,
}

impl TrackingNodeDiscovery {
    fn new() -> Self {
        Self {
            removed_keys: Arc::new(Mutex::new(Vec::new())),
        }
    }

    fn get_removed_keys(&self) -> Vec<Bytes> { self.removed_keys.lock().unwrap().clone() }
}

#[async_trait::async_trait]
impl comm::rust::discovery::node_discovery::NodeDiscovery for TrackingNodeDiscovery {
    async fn discover(&self) -> Result<(), CommError> { Ok(()) }

    fn peers(&self) -> Result<Vec<PeerNode>, CommError> { Ok(Vec::new()) }

    fn remove_peer(&self, peer: &PeerNode) -> Result<(), CommError> {
        self.removed_keys.lock().unwrap().push(peer.id.key.clone());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Threshold 1: a peer is evicted by its first failed heartbeat. The tests
    /// below make a single cleanup pass each, so the streak never advances and
    /// this isolates the behaviour under test from the failure-tolerance window.
    fn evict_on_first_failure() -> PeerLivenessTracker { PeerLivenessTracker::new(1).unwrap() }

    #[tokio::test]
    async fn test_clear_connections_small_number_should_not_clear_any() {
        // given
        let connections = mk_connections(&[peer("A"), peer("B")]);
        let rp_conf = conf(5, None, None);
        let transport = TransportLayerStub::new();
        transport.set_responses(always_success);
        let discovery = NodeDiscoveryStub::new();

        // when
        let (cleared, failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then
        let final_connections = connections.read().unwrap();
        assert_eq!(final_connections.len(), 2);
        assert!(final_connections.as_slice().contains(&peer("A")));
        assert!(final_connections.as_slice().contains(&peer("B")));
        assert_eq!(cleared, 0);
        assert!(failed_peers.is_empty());
    }

    #[tokio::test]
    async fn test_clear_connections_should_report_zero_cleared() {
        // given
        let connections = mk_connections(&[peer("A"), peer("B")]);
        let rp_conf = conf(5, None, None);
        let transport = TransportLayerStub::new();
        transport.set_responses(always_success);
        let discovery = NodeDiscoveryStub::new();

        // when
        let (cleared, failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then
        assert_eq!(cleared, 0);
        assert!(failed_peers.is_empty());
    }

    #[tokio::test]
    async fn test_clear_connections_should_ping_first_few_nodes_with_heartbeat() {
        // given
        let connections = mk_connections(&[peer("A"), peer("B"), peer("C"), peer("D")]);
        let rp_conf = conf(5, Some(2), None);
        let transport = TransportLayerStub::new();
        transport.set_responses(always_success);
        let discovery = NodeDiscoveryStub::new();

        // when
        let _ = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then
        assert_eq!(transport.request_count(), 2);
        let requests = transport.get_all_requests();
        let peer_names: Vec<String> = requests
            .iter()
            .map(|req| String::from_utf8(req.peer.id.key.to_vec()).unwrap())
            .collect();
        assert!(peer_names.contains(&"A".to_string()));
        assert!(peer_names.contains(&"B".to_string()));
    }

    #[tokio::test]
    async fn test_clear_connections_should_remove_peers_that_did_not_respond() {
        // given
        let connections = mk_connections(&[peer("A"), peer("B"), peer("C"), peer("D")]);
        let rp_conf = conf(5, Some(2), None);
        let transport = TransportLayerStub::new();

        // Set responses: A fails, others succeed
        transport.set_responses(|peer, _protocol| {
            let peer_name = String::from_utf8(peer.id.key.to_vec()).unwrap();
            if peer_name == "A" {
                always_fail(peer, _protocol)
            } else {
                always_success(peer, _protocol)
            }
        });
        let discovery = NodeDiscoveryStub::new();

        // when
        let (cleared, failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then
        let final_connections = connections.read().unwrap();
        assert_eq!(final_connections.len(), 3);
        assert!(!final_connections.as_slice().contains(&peer("A")));
        assert!(final_connections.as_slice().contains(&peer("B")));
        assert!(final_connections.as_slice().contains(&peer("C")));
        assert!(final_connections.as_slice().contains(&peer("D")));

        // Verify failed peers are returned
        assert_eq!(cleared, 1);
        assert_eq!(failed_peers.len(), 1);
        assert!(failed_peers.contains(&peer("A")));
    }

    #[tokio::test]
    async fn test_clear_connections_should_put_responding_peers_to_end_of_list() {
        // given
        let connections = mk_connections(&[peer("A"), peer("B"), peer("C"), peer("D")]);
        let rp_conf = conf(5, Some(3), None);
        let transport = TransportLayerStub::new();

        // Set responses: A fails, others succeed
        transport.set_responses(|peer, _protocol| {
            let peer_name = String::from_utf8(peer.id.key.to_vec()).unwrap();
            if peer_name == "A" {
                always_fail(peer, _protocol)
            } else {
                always_success(peer, _protocol)
            }
        });
        let discovery = NodeDiscoveryStub::new();

        // when
        let _ = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then
        let final_connections = connections.read().unwrap();
        assert_eq!(final_connections.len(), 3);

        // The order should be: D (not pinged), B, C (pinged and successful, moved to end)
        let connection_vec = final_connections.as_slice();
        assert_eq!(connection_vec[0], peer("D"));
        assert_eq!(connection_vec[1], peer("B"));
        assert_eq!(connection_vec[2], peer("C"));
    }

    #[tokio::test]
    async fn test_clear_connections_should_report_number_of_removed_connections() {
        // given
        let connections = mk_connections(&[peer("A"), peer("B"), peer("C"), peer("D")]);
        let rp_conf = conf(5, Some(3), None);
        let transport = TransportLayerStub::new();

        // Set responses: A fails, others succeed
        transport.set_responses(|peer, _protocol| {
            let peer_name = String::from_utf8(peer.id.key.to_vec()).unwrap();
            if peer_name == "A" {
                always_fail(peer, _protocol)
            } else {
                always_success(peer, _protocol)
            }
        });
        let discovery = NodeDiscoveryStub::new();

        // when
        let (cleared, failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then
        assert_eq!(cleared, 1);
        assert_eq!(failed_peers.len(), 1);
        assert!(failed_peers.contains(&peer("A")));
    }

    #[tokio::test]
    async fn test_should_not_remove_bootstrap_peer_from_kademlia_when_heartbeat_fails() {
        // given: peer("A") is the bootstrap peer and its heartbeat fails
        let connections = mk_connections(&[peer("A"), peer("B")]);
        let rp_conf = conf(5, Some(2), Some(peer("A")));
        let transport = TransportLayerStub::new();
        transport.set_responses(|peer, _protocol| {
            let peer_name = String::from_utf8(peer.id.key.to_vec()).unwrap();
            if peer_name == "A" {
                always_fail(peer, _protocol)
            } else {
                always_success(peer, _protocol)
            }
        });
        let discovery = TrackingNodeDiscovery::new();

        // when
        let (cleared, _failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then: peer("A") should NOT have been removed from Kademlia
        assert_eq!(cleared, 1);
        let removed_keys = discovery.get_removed_keys();
        assert!(
            !removed_keys.contains(&peer("A").id.key),
            "Bootstrap peer should not be removed from KademliaStore"
        );

        // but peer("A") SHOULD be removed from ConnectionsCell (TCP cleanup)
        let final_connections = connections.read().unwrap();
        assert!(!final_connections.as_slice().contains(&peer("A")));
        assert!(final_connections.as_slice().contains(&peer("B")));
    }

    #[tokio::test]
    async fn test_should_still_remove_non_bootstrap_peers_from_kademlia_when_heartbeat_fails() {
        // given: peer("BOOT") is the bootstrap, but peer("A") fails heartbeat
        let connections = mk_connections(&[peer("A"), peer("B")]);
        let rp_conf = conf(5, Some(2), Some(peer("BOOT")));
        let transport = TransportLayerStub::new();
        transport.set_responses(|peer, _protocol| {
            let peer_name = String::from_utf8(peer.id.key.to_vec()).unwrap();
            if peer_name == "A" {
                always_fail(peer, _protocol)
            } else {
                always_success(peer, _protocol)
            }
        });
        let discovery = TrackingNodeDiscovery::new();

        // when
        let (cleared, _failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut evict_on_first_failure(),
        )
        .await
        .unwrap();

        // then: peer("A") SHOULD have been removed from Kademlia (it's not bootstrap)
        assert_eq!(cleared, 1);
        let removed_keys = discovery.get_removed_keys();
        assert!(
            removed_keys.contains(&peer("A").id.key),
            "Non-bootstrap peer should be removed from KademliaStore"
        );
    }

    #[tokio::test]
    async fn test_clear_connections_should_require_consecutive_failures() {
        let connections = mk_connections(&[peer("A"), peer("B")]);
        let rp_conf = conf(5, Some(2), None);
        let transport = TransportLayerStub::new();
        transport.set_responses(|remote, protocol| {
            if remote.id.key == peer("A").id.key {
                always_fail(remote, protocol)
            } else {
                always_success(remote, protocol)
            }
        });
        let discovery = NodeDiscoveryStub::new();
        let mut liveness = PeerLivenessTracker::new(3).unwrap();

        for expected_streak in 1..3 {
            let (cleared, failed_peers) = clear_connections(
                &connections,
                &rp_conf,
                &transport,
                &discovery,
                &mut liveness,
            )
            .await
            .unwrap();

            assert_eq!(cleared, 0);
            assert!(failed_peers.is_empty());
            assert_eq!(liveness.streak(&peer("A").id.key), expected_streak);
            assert!(connections.read().unwrap().as_slice().contains(&peer("A")));
        }

        let (cleared, failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut liveness,
        )
        .await
        .unwrap();

        assert_eq!(cleared, 1);
        assert_eq!(failed_peers, vec![peer("A")]);
        assert!(!connections.read().unwrap().as_slice().contains(&peer("A")));
    }

    #[tokio::test]
    async fn test_clear_connections_should_reset_failure_streak_after_success() {
        let connections = mk_connections(&[peer("A")]);
        let rp_conf = conf(5, Some(1), None);
        let transport = TransportLayerStub::new();
        let discovery = NodeDiscoveryStub::new();
        let mut liveness = PeerLivenessTracker::new(3).unwrap();

        transport.set_responses(always_fail);
        clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut liveness,
        )
        .await
        .unwrap();
        assert_eq!(liveness.streak(&peer("A").id.key), 1);

        transport.set_responses(always_success);
        clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut liveness,
        )
        .await
        .unwrap();
        assert_eq!(liveness.streak(&peer("A").id.key), 0);

        transport.set_responses(always_fail);
        let (cleared, _) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut liveness,
        )
        .await
        .unwrap();
        assert_eq!(cleared, 0);
        assert_eq!(liveness.streak(&peer("A").id.key), 1);
    }

    #[tokio::test]
    async fn test_peer_liveness_tracker_rejects_a_zero_threshold() {
        assert!(PeerLivenessTracker::new(0).is_err());
    }

    #[tokio::test]
    async fn test_clear_connections_forgets_streaks_for_disconnected_peers() {
        let connections = mk_connections(&[peer("A"), peer("B")]);
        let rp_conf = conf(5, Some(2), None);
        let transport = TransportLayerStub::new();
        transport.set_responses(always_fail);
        let discovery = NodeDiscoveryStub::new();
        let mut liveness = PeerLivenessTracker::new(3).unwrap();

        clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut liveness,
        )
        .await
        .unwrap();
        assert_eq!(liveness.streak(&peer("A").id.key), 1);

        // Drop A from the connection set behind the tracker's back, as a peer
        // removed elsewhere would be, and confirm the next pass discards its count.
        connections
            .flat_modify(|conns| conns.remove_conns(vec![peer("A")]))
            .unwrap();
        clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut liveness,
        )
        .await
        .unwrap();

        assert_eq!(liveness.streak(&peer("A").id.key), 0);
        assert_eq!(liveness.streak(&peer("B").id.key), 2);
    }

    #[tokio::test]
    async fn test_clear_connections_evicts_a_refusing_peer_without_waiting_for_a_streak() {
        let connections = mk_connections(&[peer("A"), peer("B")]);
        let rp_conf = conf(5, Some(2), None);
        let transport = TransportLayerStub::new();
        transport.set_responses(|remote, protocol| {
            if remote.id.key == peer("A").id.key {
                Err(CommError::WrongChainId(
                    "A".to_string(),
                    "peer is on another chain".to_string(),
                ))
            } else {
                always_success(remote, protocol)
            }
        });
        let discovery = TrackingNodeDiscovery::new();
        let mut liveness = PeerLivenessTracker::new(3).unwrap();

        let (cleared, failed_peers) = clear_connections(
            &connections,
            &rp_conf,
            &transport,
            &discovery,
            &mut liveness,
        )
        .await
        .unwrap();

        assert_eq!(cleared, 1);
        assert_eq!(failed_peers, vec![peer("A")]);
        assert!(!connections.read().unwrap().as_slice().contains(&peer("A")));
        assert_eq!(discovery.get_removed_keys(), vec![peer("A").id.key]);
    }

    #[tokio::test]
    async fn test_clear_connections_evicts_a_pinned_bootstrap_that_refuses_our_network_or_chain() {
        let refusals = [
            CommError::WrongNetwork("A".to_string(), "network mismatch".to_string()),
            CommError::WrongChainId("A".to_string(), "peer is on another chain".to_string()),
        ];

        for refusal in refusals {
            let connections = mk_connections(&[peer("A"), peer("B")]);
            let rp_conf = conf(5, Some(2), Some(peer("A")));
            let transport = TransportLayerStub::new();
            let response = refusal.clone();
            transport.set_responses(move |remote, protocol| {
                if remote.id.key == peer("A").id.key {
                    Err(response.clone())
                } else {
                    always_success(remote, protocol)
                }
            });
            let discovery = TrackingNodeDiscovery::new();

            let (cleared, failed_peers) = clear_connections(
                &connections,
                &rp_conf,
                &transport,
                &discovery,
                &mut PeerLivenessTracker::new(3).unwrap(),
            )
            .await
            .unwrap();

            assert_eq!(cleared, 1, "{refusal:?}");
            assert_eq!(failed_peers, vec![peer("A")], "{refusal:?}");
            assert!(!connections.read().unwrap().as_slice().contains(&peer("A")));
            assert_eq!(
                discovery.get_removed_keys(),
                vec![peer("A").id.key],
                "{refusal:?} kept the pinned bootstrap in the routing table"
            );
        }
    }
}

mod orphaned_channels {
    use std::collections::HashSet;

    use comm::rust::rp::connect::disconnect_orphaned_channels;
    use comm::rust::transport::transport_layer::{Blob, PeerStreamQueue, TransportLayer};
    use models::routing::Protocol;

    use super::*;

    struct ChanneledTransport {
        channeled: HashSet<PeerNode>,
        queued: HashSet<PeerNode>,
        disconnected: Mutex<Vec<PeerNode>>,
    }

    #[async_trait::async_trait]
    impl TransportLayer for ChanneledTransport {
        async fn send(&self, _peer: &PeerNode, _msg: &Protocol) -> Result<(), CommError> { Ok(()) }

        async fn broadcast(&self, _peers: &[PeerNode], _msg: &Protocol) -> Result<(), CommError> {
            Ok(())
        }

        async fn stream(&self, _peer: &PeerNode, _blob: &Blob) -> Result<(), CommError> { Ok(()) }

        async fn stream_mult(&self, _peers: &[PeerNode], _blob: &Blob) -> Result<(), CommError> {
            Ok(())
        }

        fn queued_stream_bytes(&self) -> usize { 0 }

        fn peer_stream_queue(&self, peer: &PeerNode) -> PeerStreamQueue {
            PeerStreamQueue {
                packets: usize::from(self.queued.contains(peer)),
                bytes: 0,
                capacity: 100,
            }
        }

        async fn disconnect(&self, peer: &PeerNode) -> Result<(), CommError> {
            self.disconnected.lock().unwrap().push(peer.clone());
            Ok(())
        }

        async fn get_channeled_peers(&self) -> Result<HashSet<PeerNode>, CommError> {
            Ok(self.channeled.clone())
        }
    }

    #[tokio::test]
    async fn an_orphaned_channel_with_queued_packets_is_kept_until_they_are_sent() {
        let connections = mk_connections(&[peer("connected")]);
        let mut transport = ChanneledTransport {
            channeled: [peer("connected"), peer("idle"), peer("exporting")].into(),
            queued: [peer("exporting")].into(),
            disconnected: Mutex::new(Vec::new()),
        };

        let disconnected = disconnect_orphaned_channels(&connections, &transport)
            .await
            .unwrap();

        assert_eq!(disconnected, vec![peer("idle")]);
        assert_eq!(*transport.disconnected.lock().unwrap(), vec![peer("idle")]);

        transport.queued.clear();
        transport.channeled.remove(&peer("idle"));
        let disconnected = disconnect_orphaned_channels(&connections, &transport)
            .await
            .unwrap();

        assert_eq!(disconnected, vec![peer("exporting")]);
    }
}
