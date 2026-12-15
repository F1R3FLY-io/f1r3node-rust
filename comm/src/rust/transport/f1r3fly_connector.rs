// F1r3fly Connector for tonic's connect_with_connector API
// This implements Service<Uri> to provide custom TLS connections to tonic

use std::collections::HashSet;
use std::error::Error as StdError;
use std::future::Future;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use http::Uri;
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tower::Service;

use crate::rust::transport::f1r3fly_server::new_conn_id;
use crate::rust::transport::f1r3fly_tls_connector::F1r3flyTlsConnector;
use crate::rust::transport::f1r3fly_tls_transport::{
    F1r3flyClientTlsTransport, F1r3flyTlsTransportError,
};
use crate::rust::utils::resolve_hostname_to_ip;

/// Default connection timeout for F1r3fly connections (30 seconds)
const DEFAULT_CONNECT_TIMEOUT: Duration = Duration::from_secs(30);

/// Shared set of peers whose TCP connection most recently failed. Keys are the
/// hex-encoded peer node identifier (the same string used for TLS hostname
/// verification). Used to log the first failure for a peer at `WARN` and
/// subsequent failures at `DEBUG`, mirroring the pattern for DNS failures.
pub type UnreachablePeers = Arc<Mutex<HashSet<String>>>;

/// Build an empty [`UnreachablePeers`] tracker.
pub fn new_unreachable_peers() -> UnreachablePeers { Arc::new(Mutex::new(HashSet::new())) }

/// F1r3fly Connector for tonic's connect_with_connector API
///
/// This connector implements Service<Uri> and uses F1r3flyTlsConnector
/// to establish TLS connections with F1r3fly certificate verification.
/// It provides the bridge between tonic's channel creation and our custom TLS.
#[derive(Clone, Debug)]
pub struct F1r3flyConnector {
    tls_connector: F1r3flyTlsConnector,
    connect_timeout: Duration,
    /// F1r3fly address to use for TLS hostname verification (instead of IP address)
    peer_f1r3fly_address: String,
    /// Shared tracker of peers that most recently failed to connect; used to
    /// gate the log level of TCP connection failures.
    unreachable_peers: UnreachablePeers,
}

/// Error type for F1r3flyConnector
#[derive(Debug, thiserror::Error)]
pub enum F1r3flyConnectorError {
    #[error("Failed to parse URI: {0}")]
    UriParseError(String),
    #[error("TLS connection failed: {0}")]
    TlsConnectionError(#[from] F1r3flyTlsTransportError),
    #[error("TCP connection failed: {0}")]
    TcpConnectionError(#[from] std::io::Error),
    #[error("DNS resolution failed: {0}")]
    DnsResolutionError(String),
    #[error("Connection timeout after {timeout:?}")]
    ConnectionTimeout { timeout: Duration },
}

impl F1r3flyConnector {
    /// Create a new F1r3flyConnector
    ///
    /// # Arguments
    /// * `network_id` - The network identifier
    /// * `cert` - PEM-encoded client certificate
    /// * `key` - PEM-encoded private key
    /// * `peer_f1r3fly_address` - The peer's F1r3fly address (hex-encoded) to use for TLS hostname verification
    pub fn new(
        network_id: String,
        cert: &str,
        key: &str,
        peer_f1r3fly_address: String,
    ) -> Result<Self, F1r3flyTlsTransportError> {
        let tls_connector = F1r3flyTlsConnector::new(network_id, cert, key)?;

        Ok(Self {
            tls_connector,
            connect_timeout: DEFAULT_CONNECT_TIMEOUT,
            peer_f1r3fly_address,
            unreachable_peers: new_unreachable_peers(),
        })
    }

    /// Create a new F1r3flyConnector with custom timeout
    ///
    /// # Arguments
    /// * `network_id` - The network identifier
    /// * `cert` - PEM-encoded client certificate
    /// * `key` - PEM-encoded private key
    /// * `peer_f1r3fly_address` - The peer's F1r3fly address (hex-encoded) to use for TLS hostname verification
    /// * `connect_timeout` - Maximum time to wait for connection establishment
    pub fn new_with_timeout(
        network_id: String,
        cert: &str,
        key: &str,
        peer_f1r3fly_address: String,
        connect_timeout: Duration,
    ) -> Result<Self, F1r3flyTlsTransportError> {
        Self::new_with_timeout_and_tracker(
            network_id,
            cert,
            key,
            peer_f1r3fly_address,
            connect_timeout,
            new_unreachable_peers(),
        )
    }

    /// Create a new F1r3flyConnector with custom timeout that shares an
    /// [`UnreachablePeers`] tracker with its caller. The tracker lets the
    /// caller log the first TCP failure for a peer at `WARN` and subsequent
    /// failures at `DEBUG`, and observe reconnects.
    pub fn new_with_timeout_and_tracker(
        network_id: String,
        cert: &str,
        key: &str,
        peer_f1r3fly_address: String,
        connect_timeout: Duration,
        unreachable_peers: UnreachablePeers,
    ) -> Result<Self, F1r3flyTlsTransportError> {
        let tls_connector = F1r3flyTlsConnector::new(network_id, cert, key)?;

        Ok(Self {
            tls_connector,
            connect_timeout,
            peer_f1r3fly_address,
            unreachable_peers,
        })
    }

    /// Extract host and port from URI and resolve to socket address
    /// Uses async DNS resolution to avoid blocking the runtime
    async fn extract_address(&self, uri: &Uri) -> Result<SocketAddr, F1r3flyConnectorError> {
        let host = uri
            .host()
            .ok_or_else(|| F1r3flyConnectorError::UriParseError("Missing host".to_string()))?;

        let port = uri
            .port_u16()
            .ok_or_else(|| F1r3flyConnectorError::UriParseError("Missing port".to_string()))?;

        // For hostnames, we need to resolve to an IP address
        // Try parsing as IP address first (fast path), if that fails, use async DNS resolution
        let addr_str = format!("{}:{}", host, port);

        match addr_str.parse::<SocketAddr>() {
            Ok(addr) => Ok(addr),
            Err(_) => {
                let resolved_addr = resolve_hostname_to_ip(host, port as u32)
                    .await
                    .map_err(|e| F1r3flyConnectorError::DnsResolutionError(e.to_string()))?;

                Ok(resolved_addr)
            }
        }
    }

    /// Get the configured connection timeout
    pub fn connect_timeout(&self) -> Duration { self.connect_timeout }

    /// Get the network ID for this connector
    pub fn network_id(&self) -> &str { self.tls_connector.network_id() }

    /// Get the peer F1r3fly address used for TLS hostname verification
    pub fn peer_f1r3fly_address(&self) -> &str { &self.peer_f1r3fly_address }
}

/// Record that a peer's TCP connection most recently failed. Returns `true`
/// when the entry is newly added (i.e. this is the first failure since the
/// last success or since startup), so callers can log the first failure at
/// `WARN` and subsequent failures at `DEBUG`.
async fn mark_unreachable(peers: &UnreachablePeers, peer_f1r3fly_address: &str) -> bool {
    peers.lock().await.insert(peer_f1r3fly_address.to_string())
}

/// Clear the "unreachable" mark for a peer. Returns `true` when the peer was
/// previously marked, so callers can log the reconnect.
async fn clear_unreachable(peers: &UnreachablePeers, peer_f1r3fly_address: &str) -> bool {
    peers.lock().await.remove(peer_f1r3fly_address)
}

impl Service<Uri> for F1r3flyConnector {
    type Response = F1r3flyClientTlsTransport<TcpStream>;
    type Error = Box<dyn StdError + Send + Sync>;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _cx: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        // F1r3flyConnector is always ready to accept connections
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let tls_connector = self.tls_connector.clone();
        let connect_timeout = self.connect_timeout;
        let peer_f1r3fly_address = self.peer_f1r3fly_address.clone();
        let unreachable_peers = self.unreachable_peers.clone();

        Box::pin(async move {
            let conn_id = new_conn_id();

            // Step 1: Extract and resolve address (with async DNS)
            let connector = F1r3flyConnector {
                tls_connector: tls_connector.clone(),
                connect_timeout,
                peer_f1r3fly_address: peer_f1r3fly_address.clone(),
                unreachable_peers: unreachable_peers.clone(),
            };

            let addr = connector.extract_address(&uri).await.map_err(|e| {
                if matches!(&e, F1r3flyConnectorError::DnsResolutionError(_)) {
                    tracing::debug!(conn_id = %conn_id, uri = %uri, error = %e, "F1r3flyConnector address resolution failed");
                } else {
                    tracing::error!(conn_id = %conn_id, uri = %uri, error = %e, "F1r3flyConnector address resolution failed");
                }
                Box::new(e) as Box<dyn StdError + Send + Sync>
            })?;

            // Step 2: Establish TCP connection with timeout
            let tcp_start = tokio::time::Instant::now();
            let tcp_result = tokio::time::timeout(connect_timeout, TcpStream::connect(addr)).await;
            let tcp_elapsed_ms = tcp_start.elapsed().as_millis() as u64;
            let tcp_stream = match tcp_result {
                Ok(Ok(stream)) => stream,
                Err(_) => {
                    let first = mark_unreachable(&unreachable_peers, &peer_f1r3fly_address).await;
                    if first {
                        tracing::warn!(conn_id = %conn_id, addr = %addr, tcp_elapsed_ms = tcp_elapsed_ms, timeout = ?connect_timeout, "F1r3flyConnector TCP connection timed out (conn_id={}, tcp_elapsed_ms={})", conn_id, tcp_elapsed_ms);
                    } else {
                        tracing::debug!(conn_id = %conn_id, addr = %addr, tcp_elapsed_ms = tcp_elapsed_ms, timeout = ?connect_timeout, "F1r3flyConnector TCP connection timed out (conn_id={}, tcp_elapsed_ms={})", conn_id, tcp_elapsed_ms);
                    }
                    return Err(Box::new(F1r3flyConnectorError::ConnectionTimeout {
                        timeout: connect_timeout,
                    }) as Box<dyn StdError + Send + Sync>);
                }
                Ok(Err(e)) => {
                    let first = mark_unreachable(&unreachable_peers, &peer_f1r3fly_address).await;
                    if first {
                        tracing::warn!(conn_id = %conn_id, addr = %addr, tcp_elapsed_ms = tcp_elapsed_ms, error = %e, "F1r3flyConnector TCP connection failed (conn_id={}, tcp_elapsed_ms={})", conn_id, tcp_elapsed_ms);
                    } else {
                        tracing::debug!(conn_id = %conn_id, addr = %addr, tcp_elapsed_ms = tcp_elapsed_ms, error = %e, "F1r3flyConnector TCP connection failed (conn_id={}, tcp_elapsed_ms={})", conn_id, tcp_elapsed_ms);
                    }
                    return Err(Box::new(F1r3flyConnectorError::TcpConnectionError(e))
                        as Box<dyn StdError + Send + Sync>);
                }
            };

            let local_addr = tcp_stream.local_addr().ok();
            let remote_addr = tcp_stream.peer_addr().ok();
            tracing::debug!(
                conn_id = %conn_id,
                local = ?local_addr,
                remote = ?remote_addr,
                tcp_elapsed_ms = tcp_elapsed_ms,
                "F1r3flyConnector TCP connection established (conn_id={}, local={:?}, remote={:?}, tcp_elapsed_ms={})",
                conn_id,
                local_addr,
                remote_addr,
                tcp_elapsed_ms,
            );

            // Step 3: Establish F1r3fly TLS connection with F1r3fly address as hostname
            let tls_start = tokio::time::Instant::now();
            let tls_timeout = tokio::time::timeout(
                connect_timeout,
                tls_connector.connect(tcp_stream, &peer_f1r3fly_address),
            )
            .await;
            let tls_transport = match tls_timeout {
                Err(_) => {
                    let tls_elapsed_ms = tls_start.elapsed().as_millis() as u64;
                    let first = mark_unreachable(&unreachable_peers, &peer_f1r3fly_address).await;
                    if first {
                        tracing::warn!(
                            conn_id = %conn_id,
                            addr = %addr,
                            local = ?local_addr,
                            remote = ?remote_addr,
                            tcp_elapsed_ms = tcp_elapsed_ms,
                            tls_elapsed_ms = tls_elapsed_ms,
                            timeout = ?connect_timeout,
                            "F1r3flyConnector TLS handshake timed out (conn_id={}, local={:?}, remote={:?}, tcp_elapsed_ms={}, tls_elapsed_ms={})",
                            conn_id, local_addr, remote_addr, tcp_elapsed_ms, tls_elapsed_ms,
                        );
                    } else {
                        tracing::debug!(
                            conn_id = %conn_id,
                            addr = %addr,
                            local = ?local_addr,
                            remote = ?remote_addr,
                            tcp_elapsed_ms = tcp_elapsed_ms,
                            tls_elapsed_ms = tls_elapsed_ms,
                            timeout = ?connect_timeout,
                            "F1r3flyConnector TLS handshake timed out (conn_id={}, local={:?}, remote={:?}, tcp_elapsed_ms={}, tls_elapsed_ms={})",
                            conn_id, local_addr, remote_addr, tcp_elapsed_ms, tls_elapsed_ms,
                        );
                    }
                    return Err(Box::new(F1r3flyConnectorError::ConnectionTimeout {
                        timeout: connect_timeout,
                    }) as Box<dyn StdError + Send + Sync>);
                }
                Ok(Err(e)) => {
                    let tls_elapsed_ms = tls_start.elapsed().as_millis() as u64;
                    let first = mark_unreachable(&unreachable_peers, &peer_f1r3fly_address).await;
                    if first {
                        tracing::warn!(
                            conn_id = %conn_id,
                            addr = %addr,
                            local = ?local_addr,
                            remote = ?remote_addr,
                            tcp_elapsed_ms = tcp_elapsed_ms,
                            tls_elapsed_ms = tls_elapsed_ms,
                            error = %e,
                            "F1r3flyConnector TLS handshake failed (conn_id={}, local={:?}, remote={:?}, tcp_elapsed_ms={}, tls_elapsed_ms={})",
                            conn_id, local_addr, remote_addr, tcp_elapsed_ms, tls_elapsed_ms,
                        );
                    } else {
                        tracing::debug!(
                            conn_id = %conn_id,
                            addr = %addr,
                            local = ?local_addr,
                            remote = ?remote_addr,
                            tcp_elapsed_ms = tcp_elapsed_ms,
                            tls_elapsed_ms = tls_elapsed_ms,
                            error = %e,
                            "F1r3flyConnector TLS handshake failed (conn_id={}, local={:?}, remote={:?}, tcp_elapsed_ms={}, tls_elapsed_ms={})",
                            conn_id, local_addr, remote_addr, tcp_elapsed_ms, tls_elapsed_ms,
                        );
                    }
                    return Err(Box::new(F1r3flyConnectorError::TlsConnectionError(e))
                        as Box<dyn StdError + Send + Sync>);
                }
                Ok(Ok(transport)) => transport,
            };
            let tls_elapsed_ms = tls_start.elapsed().as_millis() as u64;

            if clear_unreachable(&unreachable_peers, &peer_f1r3fly_address).await {
                tracing::info!(
                    conn_id = %conn_id,
                    addr = %addr,
                    peer = %peer_f1r3fly_address,
                    "F1r3flyConnector reconnected to previously unreachable peer"
                );
            }

            tracing::info!(
                conn_id = %conn_id,
                local = ?local_addr,
                remote = ?remote_addr,
                tcp_elapsed_ms = tcp_elapsed_ms,
                tls_elapsed_ms = tls_elapsed_ms,
                "F1r3flyConnector: TLS connection established to {} with hostname verification: {} (conn_id={}, local={:?}, remote={:?}, tcp_elapsed_ms={}, tls_elapsed_ms={})",
                addr,
                peer_f1r3fly_address,
                conn_id,
                local_addr,
                remote_addr,
                tcp_elapsed_ms,
                tls_elapsed_ms,
            );
            Ok(tls_transport)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Create a test F1r3flyConnector with valid certificates for error testing
    fn create_test_connector_with_invalid_certs(
    ) -> Result<F1r3flyConnector, F1r3flyTlsTransportError> {
        let network_id = "test".to_string();
        // Use properly formatted but invalid certificate data
        let cert = "-----BEGIN CERTIFICATE-----\nMIIBkTCB+wIJAMlyFqk69v+9MA0GCSqGSIb3DQEBCwUAMBQxEjAQBgNVBAMMCWxvY2FsaG9zdDAe\nFw0yMzAxMDEwMDAwMDBaFw0yNDAxMDEwMDAwMDBaMA0GCSqGSIb3DQEBCwUAA4GBQAA=\n-----END CERTIFICATE-----";
        let key = "-----BEGIN PRIVATE KEY-----\nMIGHAgEAMBMGByqGSM49AgEGCCqGSM49AwEHBG0wawIBAQQgABCDEFGHIJKLMNOP\nQRSTUVWXYZ0123456789+/=\n-----END PRIVATE KEY-----";

        F1r3flyConnector::new(network_id, cert, key, "test_f1r3fly_address".to_string())
    }

    // Helper to create a valid connector for testing
    fn create_valid_test_connector() -> F1r3flyConnector {
        use crypto::rust::util::certificate_helper::{CertificateHelper, CertificatePrinter};

        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_der = CertificateHelper::generate_certificate(&secret_key, &public_key)
            .expect("Failed to generate test certificate");
        let cert_pem = CertificatePrinter::print_certificate(&cert_der);
        let key_pem = CertificatePrinter::print_private_key_from_secret(&secret_key)
            .expect("Failed to print private key");

        // Extract F1r3fly address from the generated public key
        let f1r3fly_address = CertificateHelper::public_address(&public_key)
            .map(|addr| hex::encode(&addr))
            .unwrap_or_else(|| "test_f1r3fly_address".to_string());

        F1r3flyConnector::new("test".to_string(), &cert_pem, &key_pem, f1r3fly_address)
            .expect("Failed to create test connector")
    }

    #[tokio::test]
    async fn test_extract_address_valid_uri() {
        let connector = create_valid_test_connector();

        // Use IP address instead of hostname to avoid DNS resolution in tests
        let uri: Uri = "https://127.0.0.1:443".parse().unwrap();

        let result = connector.extract_address(&uri).await;
        if let Err(ref e) = result {
            println!("Extract address error: {:?}", e);
        }
        assert!(result.is_ok());

        let addr = result.unwrap();
        assert_eq!(addr.port(), 443);
        assert_eq!(addr.ip().to_string(), "127.0.0.1");
    }

    #[tokio::test]
    async fn test_extract_address_missing_port() {
        let connector = create_valid_test_connector();

        // Use IP address without port
        let uri: Uri = "https://127.0.0.1".parse().unwrap();

        let result = connector.extract_address(&uri).await;
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("Missing port"));
    }

    #[tokio::test]
    async fn test_extract_address_with_hostname_resolution() {
        let connector = create_valid_test_connector();

        // Test with localhost hostname which should resolve to 127.0.0.1
        let uri: Uri = "https://localhost:8080".parse().unwrap();

        let result = connector.extract_address(&uri).await;

        // This should either succeed (if localhost resolves) or fail with a resolution error
        // Both are acceptable outcomes depending on the test environment
        match result {
            Ok(addr) => {
                assert_eq!(addr.port(), 8080);
                // Should be either 127.0.0.1 or ::1 depending on the resolution
                assert!(addr.ip().is_loopback());
            }
            Err(e) => {
                // If resolution fails, that's also acceptable in test environments
                assert!(
                    e.to_string().contains("Failed to resolve")
                        || e.to_string().contains("DNS resolution failed")
                );
            }
        }
    }

    #[test]
    fn test_connector_poll_ready() {
        let mut connector = create_valid_test_connector();

        let waker = futures::task::noop_waker();
        let mut cx = Context::from_waker(&waker);

        let result = connector.poll_ready(&mut cx);
        assert!(matches!(result, Poll::Ready(Ok(()))));
    }

    #[test]
    fn test_connector_creation_with_invalid_certs() {
        // Test that connector creation properly handles invalid certificates
        let result = create_test_connector_with_invalid_certs();
        assert!(result.is_err());

        let error = result.unwrap_err();
        assert!(
            error.to_string().contains("Certificate parsing error")
                || error
                    .to_string()
                    .contains("Failed to create client TLS config")
        );
    }

    #[test]
    fn test_connector_with_custom_timeout() {
        use crypto::rust::util::certificate_helper::{CertificateHelper, CertificatePrinter};

        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_der = CertificateHelper::generate_certificate(&secret_key, &public_key)
            .expect("Failed to generate test certificate");
        let cert_pem = CertificatePrinter::print_certificate(&cert_der);
        let key_pem = CertificatePrinter::print_private_key_from_secret(&secret_key)
            .expect("Failed to print private key");

        let custom_timeout = Duration::from_secs(10);
        let connector = F1r3flyConnector::new_with_timeout(
            "test".to_string(),
            &cert_pem,
            &key_pem,
            "test_f1r3fly_address".to_string(),
            custom_timeout,
        )
        .expect("Failed to create connector with timeout");

        assert_eq!(connector.connect_timeout(), custom_timeout);
        assert_eq!(connector.network_id(), "test");
    }

    #[test]
    fn test_default_timeout() {
        let connector = create_valid_test_connector();
        assert_eq!(connector.connect_timeout(), DEFAULT_CONNECT_TIMEOUT);
    }

    #[tokio::test]
    async fn test_dns_resolution_error() {
        let connector = create_valid_test_connector();

        // Use a hostname that should not resolve
        let uri: Uri = "https://this-hostname-should-not-exist-12345.invalid:443"
            .parse()
            .unwrap();

        let result = connector.extract_address(&uri).await;
        assert!(result.is_err());

        let error = result.unwrap_err();
        assert!(matches!(
            error,
            F1r3flyConnectorError::DnsResolutionError(_)
        ));
    }

    #[test]
    fn test_error_display() {
        let timeout = Duration::from_secs(5);
        let timeout_error = F1r3flyConnectorError::ConnectionTimeout { timeout };
        assert!(timeout_error.to_string().contains("5s"));

        let dns_error = F1r3flyConnectorError::DnsResolutionError("test error".to_string());
        assert!(dns_error.to_string().contains("DNS resolution failed"));

        let uri_error = F1r3flyConnectorError::UriParseError("invalid URI".to_string());
        assert!(uri_error.to_string().contains("Failed to parse URI"));
    }

    /// Return a port that has been bound and immediately released, so the next
    /// TCP connect attempt to it on localhost refuses promptly.
    async fn released_localhost_port() -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        port
    }

    #[tokio::test]
    async fn tcp_connect_failure_is_logged_at_warn_then_debug_per_peer() {
        use crypto::rust::util::certificate_helper::{CertificateHelper, CertificatePrinter};
        use shared::rust::tracing_init::EventCapture;
        use tracing::Level;

        let capture = EventCapture::new();
        let _guard = capture.install();

        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_pem = CertificatePrinter::print_certificate(
            &CertificateHelper::generate_certificate(&secret_key, &public_key).unwrap(),
        );
        let key_pem = CertificatePrinter::print_private_key_from_secret(&secret_key).unwrap();
        let peer_address = hex::encode(CertificateHelper::public_address(&public_key).unwrap());

        let unreachable = new_unreachable_peers();
        let mut connector = F1r3flyConnector::new_with_timeout_and_tracker(
            "test".to_string(),
            &cert_pem,
            &key_pem,
            peer_address.clone(),
            Duration::from_secs(1),
            unreachable.clone(),
        )
        .unwrap();

        let port = released_localhost_port().await;
        let uri: Uri = format!("http://127.0.0.1:{port}/").parse().unwrap();

        // First attempt to the unreachable peer: WARN.
        let before = capture.events().len();
        let first = connector.call(uri.clone()).await;
        assert!(first.is_err(), "connect to a released port must fail");
        let first_events: Vec<_> = capture.events()[before..]
            .iter()
            .filter(|e| e.message.contains("F1r3flyConnector TCP connection"))
            .cloned()
            .collect();
        assert_eq!(
            first_events.len(),
            1,
            "exactly one TCP failure line: {first_events:?}"
        );
        assert_eq!(first_events[0].level, Level::WARN);

        // Second attempt to the same peer without any success in between: DEBUG.
        let before = capture.events().len();
        let second = connector.call(uri.clone()).await;
        assert!(second.is_err());
        let second_events: Vec<_> = capture.events()[before..]
            .iter()
            .filter(|e| e.message.contains("F1r3flyConnector TCP connection"))
            .cloned()
            .collect();
        assert_eq!(
            second_events.len(),
            1,
            "exactly one TCP failure line: {second_events:?}"
        );
        assert_eq!(second_events[0].level, Level::DEBUG);

        // No ERROR-level TCP connection lines at any point.
        assert!(capture
            .with_message("F1r3flyConnector TCP connection")
            .iter()
            .all(|e| e.level != Level::ERROR));

        // A different peer's first failure logs WARN independently.
        let other_peer = hex::encode([0x11; 20]);
        let mut other = F1r3flyConnector::new_with_timeout_and_tracker(
            "test".to_string(),
            &cert_pem,
            &key_pem,
            other_peer,
            Duration::from_secs(1),
            unreachable.clone(),
        )
        .unwrap();
        let before = capture.events().len();
        let _ = other.call(uri).await;
        let other_events: Vec<_> = capture.events()[before..]
            .iter()
            .filter(|e| e.message.contains("F1r3flyConnector TCP connection"))
            .cloned()
            .collect();
        assert_eq!(other_events.len(), 1);
        assert_eq!(other_events[0].level, Level::WARN);
    }

    #[tokio::test]
    async fn tcp_failure_log_carries_conn_id_and_tcp_elapsed_ms() {
        use shared::rust::tracing_init::EventCapture;

        let capture = EventCapture::new();
        let _guard = capture.install();

        let mut connector = create_valid_test_connector();
        let port = released_localhost_port().await;
        let uri: Uri = format!("http://127.0.0.1:{port}/").parse().unwrap();

        assert!(connector.call(uri).await.is_err());

        let events = capture.with_message("F1r3flyConnector TCP connection");
        assert!(!events.is_empty(), "connector must log TCP failure");
        let line = events.into_iter().next().unwrap();
        assert!(
            line.message.contains("conn_id=") && line.message.contains("tcp_elapsed_ms="),
            "diagnostic fields must be in the TCP failure log: {}",
            line.message
        );
    }

    #[tokio::test]
    async fn tls_handshake_against_plain_tcp_server_reports_tcp_and_tls_elapsed() {
        use shared::rust::tracing_init::EventCapture;

        let capture = EventCapture::new();
        let _guard = capture.install();

        // Plain TCP server (no TLS). The connector will complete the TCP
        // phase, then fail (or time out) during TLS; the diagnostic must
        // show both tcp_elapsed_ms and tls_elapsed_ms so a maintainer can
        // tell which interval consumed the deadline.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // Hold the connection open without doing TLS so the client
                // sits in the handshake until its deadline fires.
                drop(stream.into_std());
            }
        });

        use crypto::rust::util::certificate_helper::{CertificateHelper, CertificatePrinter};
        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_pem = CertificatePrinter::print_certificate(
            &CertificateHelper::generate_certificate(&secret_key, &public_key).unwrap(),
        );
        let key_pem = CertificatePrinter::print_private_key_from_secret(&secret_key).unwrap();
        let peer_address = hex::encode(CertificateHelper::public_address(&public_key).unwrap());

        let mut connector = F1r3flyConnector::new_with_timeout(
            "test".to_string(),
            &cert_pem,
            &key_pem,
            peer_address,
            Duration::from_millis(250),
        )
        .unwrap();

        let uri: Uri = format!("http://{addr}/").parse().unwrap();
        assert!(connector.call(uri).await.is_err());

        let tls_events = capture.with_message("F1r3flyConnector TLS handshake");
        assert!(
            !tls_events.is_empty(),
            "connector must log TLS handshake outcome"
        );
        let line = tls_events.into_iter().next().unwrap();
        assert!(
            line.message.contains("conn_id=")
                && line.message.contains("tcp_elapsed_ms=")
                && line.message.contains("tls_elapsed_ms="),
            "TLS diagnostic must include both intervals: {}",
            line.message
        );

        server_task.abort();
    }

    #[tokio::test]
    async fn tls_handshake_failure_is_logged_at_warn_then_debug_per_peer() {
        use crypto::rust::util::certificate_helper::{CertificateHelper, CertificatePrinter};
        use shared::rust::tracing_init::EventCapture;
        use tracing::Level;

        let capture = EventCapture::new();
        let _guard = capture.install();

        // Plain TCP server (no TLS). The connector completes the TCP
        // phase on every attempt, then the TLS handshake fails or times
        // out. The first failure logs WARN, repeats log DEBUG — the
        // same dedup rule as TCP. This covers the `tls-stall` mode of
        // the bootstrap-off testbed.
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server_task = tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                // Hold the connection open without doing TLS.
                drop(stream.into_std());
            }
        });

        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_pem = CertificatePrinter::print_certificate(
            &CertificateHelper::generate_certificate(&secret_key, &public_key).unwrap(),
        );
        let key_pem = CertificatePrinter::print_private_key_from_secret(&secret_key).unwrap();
        let peer_address = hex::encode(CertificateHelper::public_address(&public_key).unwrap());

        let unreachable = new_unreachable_peers();
        let mut connector = F1r3flyConnector::new_with_timeout_and_tracker(
            "test".to_string(),
            &cert_pem,
            &key_pem,
            peer_address,
            Duration::from_millis(250),
            unreachable.clone(),
        )
        .unwrap();

        let uri: Uri = format!("http://{addr}/").parse().unwrap();

        // First attempt: a TLS handshake line at WARN.
        let before = capture.events().len();
        assert!(connector.call(uri.clone()).await.is_err());
        let first: Vec<_> = capture.events()[before..]
            .iter()
            .filter(|e| e.message.contains("F1r3flyConnector TLS handshake"))
            .cloned()
            .collect();
        assert_eq!(first.len(), 1, "exactly one TLS handshake line: {first:?}");
        assert_eq!(first[0].level, Level::WARN);

        // Second attempt: DEBUG, not WARN or ERROR.
        let before = capture.events().len();
        assert!(connector.call(uri.clone()).await.is_err());
        let second: Vec<_> = capture.events()[before..]
            .iter()
            .filter(|e| e.message.contains("F1r3flyConnector TLS handshake"))
            .cloned()
            .collect();
        assert_eq!(
            second.len(),
            1,
            "exactly one TLS handshake line: {second:?}"
        );
        assert_eq!(second[0].level, Level::DEBUG);

        // No ERROR-level TLS handshake lines at any point.
        assert!(capture
            .with_message("F1r3flyConnector TLS handshake")
            .iter()
            .all(|e| e.level != Level::ERROR));

        server_task.abort();
    }
}
