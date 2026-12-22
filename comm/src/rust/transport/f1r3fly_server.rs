// F1r3fly Server for tonic's gRPC server with custom TLS acceptor
//
// This module provides F1r3flyServer::builder() to create tonic servers
// that use F1r3fly's custom TLS acceptor with HostnameTrustManager integration.

use std::io;
use std::net::SocketAddr;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};
use std::time::Duration;

use futures::task::AtomicWaker;
use tokio::io::{AsyncRead, AsyncWrite, ReadBuf};
use tokio::net::TcpListener;
use tokio::sync::mpsc;
use tokio_stream::wrappers::{ReceiverStream, TcpListenerStream};
use tonic::transport::server::{Connected, TcpConnectInfo};

use crate::rust::transport::f1r3fly_tls_connector::F1r3flyTlsAcceptor;
use crate::rust::transport::f1r3fly_tls_transport::{
    F1r3flyServerTlsTransport, F1r3flyTlsTransportError,
};

/// Fallback timeout for the server-side TLS handshake after accepting a TCP
/// connection, used only when a caller does not set `handshake_timeout` on
/// the builder. Without a timeout at all, a peer that stalls or goes silent
/// mid-handshake leaks the accepted socket (and its task) for the lifetime
/// of the process.
///
/// `DEFAULT_CONNECT_TIMEOUT` in `f1r3fly_connector.rs` is not what a running
/// client actually waits — `GrpcTransportClient` connects with the configured
/// `RPConf::default_timeout` via `new_with_timeout`. Callers should pass that
/// same value here (`.handshake_timeout(rp_config.default_timeout)`), or the
/// server can hold a stalled handshake for longer than the peer that opened
/// it is still waiting.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(30);

/// Inter-node keepalive settings, shared with `grpc_transport_receiver`.
pub const TCP_KEEPALIVE: Duration = Duration::from_secs(600);
pub const HTTP2_KEEPALIVE_INTERVAL: Duration = Duration::from_secs(30);
pub const HTTP2_KEEPALIVE_TIMEOUT: Duration = Duration::from_secs(5);
pub const HTTP2_MAX_CONCURRENT_STREAMS: u32 = 48;

/// Timeout for handing a completed handshake off to the connection channel.
/// The channel is bounded (`mpsc::channel(10)`); if the receiver (tonic's
/// accept loop) falls behind draining it, `send().await` blocks forever,
/// holding the already-established connection's socket open indefinitely.
/// Dropping the connection after this timeout bounds that hold time instead.
const CHANNEL_SEND_TIMEOUT: Duration = Duration::from_secs(5);

const ACCEPT_BACKOFF_INITIAL: Duration = Duration::from_millis(10);
const ACCEPT_BACKOFF_MAX: Duration = Duration::from_secs(1);
const ACCEPT_ERROR_SUMMARY_INTERVAL: Duration = Duration::from_secs(60);
const TIMER_ROUND_UP: Duration = Duration::from_nanos(999_999);

pub(crate) fn new_conn_id() -> String { format!("{:08x}", rand::random::<u32>()) }

#[derive(Default)]
struct AcceptErrorLog {
    last_error: Option<tokio::time::Instant>,
    summary_start: Option<tokio::time::Instant>,
    suppressed: u64,
}

impl AcceptErrorLog {
    fn record(&mut self, error: &io::Error) {
        let now = tokio::time::Instant::now();
        let summary_start = *self.summary_start.get_or_insert(now);
        if now.duration_since(summary_start) >= ACCEPT_ERROR_SUMMARY_INTERVAL {
            tracing::warn!(
                suppressed_errors = self.suppressed,
                "TCP listener accept errors suppressed since the last summary"
            );
            self.suppressed = 0;
            self.summary_start = Some(now);
        }
        if self
            .last_error
            .is_none_or(|last| now.duration_since(last) >= ACCEPT_BACKOFF_MAX)
        {
            tracing::error!(error = %error, "TCP listener accept failed");
            self.last_error = Some(now);
        } else {
            self.suppressed += 1;
        }
    }
}

/// F1r3fly Server Builder for creating tonic servers with custom TLS
///
/// This builder allows creating tonic gRPC servers that use F1r3fly's custom
/// TLS acceptor with HostnameTrustManager integration instead of standard TLS.
///
/// # Architecture
///
/// The builder creates a custom incoming stream that:
/// 1. Accepts TCP connections via TcpListener
/// 2. Performs TLS handshake using F1r3flyTlsAcceptor
/// 3. Wraps connected streams in F1r3flyServerTlsTransport
/// 4. Provides these to tonic as pre-established TLS connections
///
/// This approach bypasses tonic's built-in TLS configuration and gives us
/// full control over the TLS handshake and certificate verification process.
#[derive(Clone, Debug)]
pub struct F1r3flyServer {
    acceptor: F1r3flyTlsAcceptor,
    bind_addr: SocketAddr,
    tcp_keepalive: Option<Duration>,
    tcp_nodelay: bool,
    http2_keepalive_interval: Option<Duration>,
    http2_keepalive_timeout: Option<Duration>,
    handshake_timeout: Duration,
}

/// Error types for F1r3flyServer
#[derive(Debug, thiserror::Error)]
pub enum F1r3flyServerError {
    #[error("TLS transport error: {0}")]
    TlsTransport(#[from] F1r3flyTlsTransportError),
    #[error("IO error: {0}")]
    Io(#[from] io::Error),
    #[error("Address binding error: {0}")]
    Bind(String),
    #[error("Server configuration error: {0}")]
    Config(String),
}

impl F1r3flyServer {
    /// Create a new F1r3flyServer builder
    ///
    /// # Arguments
    /// * `network_id` - Network identifier for F1r3fly
    /// * `cert_pem` - Server certificate in PEM format
    /// * `key_pem` - Server private key in PEM format
    /// * `bind_addr` - Address to bind the server to
    pub fn builder(
        network_id: String,
        cert_pem: &str,
        key_pem: &str,
        bind_addr: SocketAddr,
    ) -> Result<Self, F1r3flyServerError> {
        // Create F1r3fly TLS acceptor with custom certificate verification
        let acceptor = F1r3flyTlsAcceptor::new(network_id, cert_pem, key_pem)
            .map_err(F1r3flyServerError::TlsTransport)?;

        Ok(Self {
            acceptor,
            bind_addr,
            tcp_keepalive: Some(TCP_KEEPALIVE),
            tcp_nodelay: true,
            http2_keepalive_interval: Some(HTTP2_KEEPALIVE_INTERVAL),
            http2_keepalive_timeout: Some(HTTP2_KEEPALIVE_TIMEOUT),
            // Falls back to the constant below; callers with an `RPConf` should
            // pass `rp_config.default_timeout` so a stalled handshake does not
            // outlive the timeout the peer that opened it is actually using.
            handshake_timeout: HANDSHAKE_TIMEOUT,
        })
    }

    /// Configure how long an in-flight TLS handshake may run before this
    /// server abandons it. Should match the peer's own connect timeout
    /// (`RPConf::default_timeout`) — a mismatch means one side gives up on a
    /// connection the other side is still holding open.
    pub fn handshake_timeout(mut self, timeout: Duration) -> Self {
        self.handshake_timeout = timeout;
        self
    }

    /// Configure TCP keepalive settings
    pub fn tcp_keepalive(mut self, keepalive: Option<Duration>) -> Self {
        self.tcp_keepalive = keepalive;
        self
    }

    /// Configure TCP nodelay (Nagle's algorithm)
    pub fn tcp_nodelay(mut self, nodelay: bool) -> Self {
        self.tcp_nodelay = nodelay;
        self
    }

    /// Configure HTTP/2 keepalive interval
    pub fn http2_keepalive_interval(mut self, interval: Option<Duration>) -> Self {
        self.http2_keepalive_interval = interval;
        self
    }

    /// Configure HTTP/2 keepalive timeout
    pub fn http2_keepalive_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.http2_keepalive_timeout = timeout;
        self
    }

    /// Create the custom incoming stream for tonic server
    ///
    /// This creates a stream of TLS-authenticated connections that tonic can use
    /// to serve gRPC requests. Each connection is pre-authenticated using F1r3fly's
    /// custom certificate verification.
    pub async fn incoming(self) -> Result<F1r3flyIncoming, F1r3flyServerError> {
        // Bind TCP listener
        let listener = TcpListener::bind(&self.bind_addr).await.map_err(|e| {
            F1r3flyServerError::Bind(format!("Failed to bind to {}: {}", self.bind_addr, e))
        })?;

        tracing::info!("F1r3fly server listening on {}", self.bind_addr);

        Ok(self.incoming_from_listener(listener))
    }

    /// Serve from a listener the caller already bound, so the caller knows
    /// the port before the server starts and no other process can take it.
    pub fn incoming_from_listener(self, listener: TcpListener) -> F1r3flyIncoming {
        self.incoming_from(TcpListenerStream::new(listener))
    }

    fn incoming_from<S>(self, mut tcp_listener_stream: S) -> F1r3flyIncoming
    where S: tokio_stream::Stream<Item = io::Result<tokio::net::TcpStream>> + Unpin + Send + 'static
    {
        // Create channel for connection results
        let (tx, rx) = mpsc::channel(10); // Buffer up to 10 connections

        let acceptor = self.acceptor;
        let tcp_keepalive = self.tcp_keepalive;
        let tcp_nodelay = self.tcp_nodelay;
        let handshake_timeout = self.handshake_timeout;

        // Spawn background task to handle incoming connections
        let listener_task = tokio::spawn(async move {
            use tokio_stream::StreamExt;

            let mut handshakes = tokio::task::JoinSet::new();
            let mut backoff = ACCEPT_BACKOFF_INITIAL;
            let mut accept_errors = AcceptErrorLog::default();

            loop {
                let accepted = tokio::select! {
                    biased;
                    _ = tx.closed() => break,
                    Some(joined) = handshakes.join_next(), if !handshakes.is_empty() => {
                        if let Err(e) = joined {
                            tracing::warn!("TLS handshake task ended abnormally: {e}");
                        }
                        continue;
                    }
                    accepted = tcp_listener_stream.next() => accepted,
                };

                match accepted {
                    Some(Ok(tcp_stream)) => {
                        backoff = ACCEPT_BACKOFF_INITIAL;

                        // Configure TCP socket options
                        if let Err(e) = tcp_stream.set_nodelay(tcp_nodelay) {
                            tracing::warn!("Failed to set TCP nodelay: {}", e);
                        }

                        if tcp_keepalive.is_some() {
                            tracing::debug!("TCP keepalive configuration requested but not implemented in tokio TcpStream");
                        }

                        // Get peer address
                        let peer_addr = tcp_stream
                            .peer_addr()
                            .unwrap_or_else(|_| std::net::SocketAddr::from(([0, 0, 0, 0], 0)));

                        let conn_id = new_conn_id();
                        // `accepted_at` must stay outside the spawned task:
                        // its subtraction from the task's first poll time is
                        // the scheduling-delay signal this diagnostic exists
                        // to surface. Moving it inside would always yield ~0.
                        let accepted_at = tokio::time::Instant::now();

                        // Spawn TLS handshake in background
                        let acceptor_clone = acceptor.clone();
                        let tx_clone = tx.clone();

                        handshakes.spawn(async move {
                            let first_poll_at = tokio::time::Instant::now();
                            let scheduling_delay = first_poll_at.saturating_duration_since(accepted_at);
                            tracing::debug!(
                                conn_id = %conn_id,
                                peer = %peer_addr,
                                scheduling_delay_ms = scheduling_delay.as_millis() as u64,
                                "F1r3fly TLS handshake task first poll (conn_id={}, peer={}, scheduling_delay_ms={})",
                                conn_id,
                                peer_addr,
                                scheduling_delay.as_millis() as u64,
                            );

                            let result = match tokio::time::timeout(
                                handshake_timeout,
                                acceptor_clone.accept(tcp_stream),
                            )
                            .await
                            {
                                Ok(Ok(f1r3fly_transport)) => {
                                    let handshake_ms = first_poll_at.elapsed().as_millis() as u64;
                                    tracing::debug!(
                                        conn_id = %conn_id,
                                        peer = %peer_addr,
                                        handshake_ms = handshake_ms,
                                        scheduling_delay_ms = scheduling_delay.as_millis() as u64,
                                        "F1r3fly TLS handshake successful for {} (handshake_ms={}, scheduling_delay_ms={})",
                                        peer_addr,
                                        handshake_ms,
                                        scheduling_delay.as_millis() as u64,
                                    );
                                    Ok(F1r3flyServerConnection::new(f1r3fly_transport, peer_addr))
                                }
                                Ok(Err(e)) => {
                                    let handshake_ms = first_poll_at.elapsed().as_millis() as u64;
                                    tracing::warn!(
                                        conn_id = %conn_id,
                                        peer = %peer_addr,
                                        handshake_ms = handshake_ms,
                                        scheduling_delay_ms = scheduling_delay.as_millis() as u64,
                                        "F1r3fly TLS handshake failed for {}: {} (handshake_ms={}, scheduling_delay_ms={})",
                                        peer_addr,
                                        e,
                                        handshake_ms,
                                        scheduling_delay.as_millis() as u64,
                                    );
                                    Err(F1r3flyServerError::TlsTransport(e))
                                }
                                Err(_elapsed) => {
                                    let handshake_ms = first_poll_at.elapsed().as_millis() as u64;
                                    tracing::warn!(
                                        conn_id = %conn_id,
                                        peer = %peer_addr,
                                        handshake_ms = handshake_ms,
                                        scheduling_delay_ms = scheduling_delay.as_millis() as u64,
                                        "F1r3fly TLS handshake timed out for {} after {:?} (handshake_ms={}, scheduling_delay_ms={})",
                                        peer_addr,
                                        handshake_timeout,
                                        handshake_ms,
                                        scheduling_delay.as_millis() as u64,
                                    );
                                    Err(F1r3flyServerError::Io(io::Error::new(
                                        io::ErrorKind::TimedOut,
                                        format!(
                                            "TLS handshake timed out after {:?}",
                                            handshake_timeout
                                        ),
                                    )))
                                }
                            };

                            // Send result through channel. If the receiver can't drain it in
                            // time, drop the connection instead of blocking this task (and
                            // holding its socket) indefinitely.
                            match tokio::time::timeout(CHANNEL_SEND_TIMEOUT, tx_clone.send(result))
                                .await
                            {
                                Ok(Ok(())) => {}
                                Ok(Err(_)) => {
                                    tracing::debug!(
                                        "Connection channel closed, stopping TLS handshake task"
                                    );
                                }
                                Err(_elapsed) => {
                                    tracing::warn!(
                                        "Dropping accepted connection for {}: receiver did not \
                                         drain connection channel within {:?}",
                                        peer_addr,
                                        CHANNEL_SEND_TIMEOUT
                                    );
                                }
                            }
                        });
                    }
                    Some(Err(e)) => {
                        accept_errors.record(&e);
                        if tx.send(Err(F1r3flyServerError::Io(e))).await.is_err() {
                            break;
                        }
                        let delay = backoff;
                        backoff = (backoff * 2).min(ACCEPT_BACKOFF_MAX);
                        tokio::select! {
                            _ = tx.closed() => break,
                            _ = tokio::time::sleep(delay.saturating_sub(TIMER_ROUND_UP)) => {}
                        }
                    }
                    None => {
                        tracing::info!("TCP listener closed");
                        break;
                    }
                }
            }

            drop(tcp_listener_stream);
            drop(handshakes);
        });

        F1r3flyIncoming {
            receiver: ReceiverStream::new(rx),
            _listener_task: listener_task,
        }
    }
}

/// F1r3fly incoming connection stream
///
/// This stream accepts TCP connections and performs F1r3fly TLS handshakes
/// to create authenticated connections for tonic. Uses a channel-based approach
/// to handle async TLS handshakes without blocking the stream.
pub struct F1r3flyIncoming {
    receiver: ReceiverStream<Result<F1r3flyServerConnection, F1r3flyServerError>>,
    _listener_task: tokio::task::JoinHandle<()>,
}

impl tokio_stream::Stream for F1r3flyIncoming {
    type Item = Result<F1r3flyServerConnection, F1r3flyServerError>;

    fn poll_next(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Option<Self::Item>> {
        // Simply poll the receiver stream
        Pin::new(&mut self.receiver).poll_next(cx)
    }
}

/// F1r3fly server connection wrapper
///
/// This wraps the F1r3flyServerTlsTransport to provide the necessary traits
/// for tonic server integration, including access to peer certificates.
#[derive(Debug)]
pub struct F1r3flyServerConnection {
    inner: F1r3flyServerTlsTransport<tokio::net::TcpStream>,
    peer_addr: SocketAddr,
    peer_certificates: Option<Vec<Vec<u8>>>,
    closer: ConnectionCloser,
}

/// Custom connection info that includes F1r3fly certificate data
#[derive(Clone, Debug)]
pub struct F1r3flyConnectInfo {
    pub tcp_info: TcpConnectInfo,
    pub peer_certificates: Option<Vec<Vec<u8>>>,
    pub closer: ConnectionCloser,
}

#[derive(Clone, Debug, Default)]
pub struct ConnectionCloser(Arc<ConnectionCloserState>);

#[derive(Debug, Default)]
struct ConnectionCloserState {
    closed: AtomicBool,
    waker: AtomicWaker,
}

impl ConnectionCloser {
    pub fn close(&self) {
        self.0.closed.store(true, Ordering::Release);
        self.0.waker.wake();
    }

    pub fn is_closed(&self) -> bool { self.0.closed.load(Ordering::Acquire) }

    fn poll_closed(&self, cx: &Context<'_>) -> Poll<io::Error> {
        self.0.waker.register(cx.waker());
        if self.is_closed() {
            Poll::Ready(io::Error::new(
                io::ErrorKind::ConnectionAborted,
                "Connection closed by the receiver",
            ))
        } else {
            Poll::Pending
        }
    }
}

impl F1r3flyServerConnection {
    /// Create a new F1r3flyServerConnection and extract certificates
    pub fn new(
        transport: F1r3flyServerTlsTransport<tokio::net::TcpStream>,
        peer_addr: SocketAddr,
    ) -> Self {
        // Extract peer certificates from TLS session
        let peer_certificates = transport.peer_certificates();

        tracing::debug!(
            "F1r3flyServerConnection: Extracted {} peer certificates for {}",
            peer_certificates.as_ref().map_or(0, |certs| certs.len()),
            peer_addr
        );

        Self {
            inner: transport,
            peer_addr,
            peer_certificates,
            closer: ConnectionCloser::default(),
        }
    }
}

impl AsyncRead for F1r3flyServerConnection {
    fn poll_read(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &mut ReadBuf<'_>,
    ) -> Poll<io::Result<()>> {
        if let Poll::Ready(error) = self.closer.poll_closed(cx) {
            return Poll::Ready(Err(error));
        }
        Pin::new(&mut self.inner).poll_read(cx, buf)
    }
}

impl AsyncWrite for F1r3flyServerConnection {
    fn poll_write(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
        buf: &[u8],
    ) -> Poll<Result<usize, io::Error>> {
        if let Poll::Ready(error) = self.closer.poll_closed(cx) {
            return Poll::Ready(Err(error));
        }
        Pin::new(&mut self.inner).poll_write(cx, buf)
    }

    fn poll_flush(mut self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Result<(), io::Error>> {
        Pin::new(&mut self.inner).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Result<(), io::Error>> {
        Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

impl Connected for F1r3flyServerConnection {
    type ConnectInfo = F1r3flyConnectInfo;

    fn connect_info(&self) -> Self::ConnectInfo {
        F1r3flyConnectInfo {
            tcp_info: TcpConnectInfo {
                local_addr: None, // Would need to store this if required
                remote_addr: Some(self.peer_addr),
            },
            peer_certificates: self.peer_certificates.clone(),
            closer: self.closer.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use crypto::rust::util::certificate_helper::{CertificateHelper, CertificatePrinter};

    use super::*;

    #[test]
    fn test_f1r3fly_server_builder_creation() {
        // Generate test certificates
        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_der = CertificateHelper::generate_certificate(&secret_key, &public_key)
            .expect("Failed to generate test certificate");
        let cert_pem = CertificatePrinter::print_certificate(&cert_der);
        let key_pem = CertificatePrinter::print_private_key_from_secret(&secret_key)
            .expect("Failed to print private key");

        let bind_addr = "127.0.0.1:0".parse().unwrap();

        let server =
            F1r3flyServer::builder("test_network".to_string(), &cert_pem, &key_pem, bind_addr);

        assert!(server.is_ok());
        let server = server.unwrap();
        assert_eq!(server.bind_addr, bind_addr);
        assert!(server.tcp_nodelay);
        assert_eq!(server.tcp_keepalive, Some(Duration::from_secs(600)));
    }

    #[test]
    fn test_f1r3fly_server_configuration() {
        // Generate test certificates
        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_der = CertificateHelper::generate_certificate(&secret_key, &public_key)
            .expect("Failed to generate test certificate");
        let cert_pem = CertificatePrinter::print_certificate(&cert_der);
        let key_pem = CertificatePrinter::print_private_key_from_secret(&secret_key)
            .expect("Failed to print private key");

        let bind_addr = "127.0.0.1:0".parse().unwrap();

        let server =
            F1r3flyServer::builder("test_network".to_string(), &cert_pem, &key_pem, bind_addr)
                .unwrap()
                .tcp_keepalive(Some(Duration::from_secs(300)))
                .tcp_nodelay(false)
                .http2_keepalive_interval(Some(Duration::from_secs(60)))
                .http2_keepalive_timeout(Some(Duration::from_secs(10)));

        assert_eq!(server.tcp_keepalive, Some(Duration::from_secs(300)));
        assert!(!server.tcp_nodelay);
        assert_eq!(
            server.http2_keepalive_interval,
            Some(Duration::from_secs(60))
        );
        assert_eq!(
            server.http2_keepalive_timeout,
            Some(Duration::from_secs(10))
        );
    }

    #[test]
    fn test_f1r3fly_server_builder_invalid_certs() {
        let bind_addr = "127.0.0.1:0".parse().unwrap();

        let result = F1r3flyServer::builder(
            "test_network".to_string(),
            "invalid cert",
            "invalid key",
            bind_addr,
        );

        assert!(result.is_err());
    }
}

#[cfg(test)]
#[path = "f1r3fly_server_resource_tests.rs"]
mod resource_tests;
