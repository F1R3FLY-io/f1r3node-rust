// comm/src/main/scala/coop/rchain/comm/transport/HostnameTrustManagerFactory.scala

use std::sync::{Arc, LazyLock};

use crypto::rust::suite::transport::TransportProfile;
use crypto::rust::util::certificate_helper::CertificateHelper;
use p256::elliptic_curve::sec1::FromSec1Point;
use p256::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::{CertificateDer, PrivatePkcs8KeyDer, ServerName, SubjectPublicKeyInfoDer};
use rustls::{DigitallySignedStruct, DistinguishedName, Error as RustlsError, SignatureScheme};

use super::tls_provider;

static SIGNATURE_ALGORITHMS: LazyLock<WebPkiSupportedAlgorithms> =
    LazyLock::new(tls_provider::signature_verification_algorithms);

fn verify_tls12_handshake_signature(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, RustlsError> {
    rustls::crypto::verify_tls12_signature(message, cert, dss, &SIGNATURE_ALGORITHMS)
}

fn verify_tls13_handshake_signature(
    message: &[u8],
    cert: &CertificateDer<'_>,
    dss: &DigitallySignedStruct,
) -> Result<HandshakeSignatureValid, RustlsError> {
    let (_, parsed) = x509_parser::parse_x509_certificate(cert.as_ref())
        .map_err(|_| RustlsError::InvalidCertificate(rustls::CertificateError::BadEncoding))?;
    let spki = SubjectPublicKeyInfoDer::from(parsed.public_key().raw);
    rustls::crypto::verify_tls13_signature_with_raw_key(message, &spki, dss, &SIGNATURE_ALGORITHMS)
}

/// Custom error type for certificate validation
#[derive(Debug, Clone)]
pub enum CertificateValidationError {
    ValidationFailed(String),
    NotAllowedMethod,
    NoHandshakeSession,
    WrongAlgorithm,
    AddressHostnameMismatch,
    NoEndpointIdentification,
    UnknownIdentificationAlgorithm(String),
    ParsingError(String),
}

impl std::fmt::Display for CertificateValidationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ValidationFailed(msg) => write!(f, "Certificate validation failed: {}", msg),
            Self::NotAllowedMethod => write!(f, "Not allowed validation method"),
            Self::NoHandshakeSession => write!(f, "No handshake session"),
            Self::WrongAlgorithm => write!(f, "Certificate's public key has the wrong algorithm"),
            Self::AddressHostnameMismatch => {
                write!(f, "Certificate's public address doesn't match the hostname")
            }
            Self::NoEndpointIdentification => write!(f, "No endpoint identification algorithm"),
            Self::UnknownIdentificationAlgorithm(alg) => {
                write!(f, "Unknown identification algorithm: {}", alg)
            }
            Self::ParsingError(msg) => write!(f, "Certificate parsing error: {}", msg),
        }
    }
}

impl std::error::Error for CertificateValidationError {}

/// HostnameTrustManagerFactory - creates custom certificate verifiers for F1r3fly
pub struct HostnameTrustManagerFactory;

impl HostnameTrustManagerFactory {
    /// Get the singleton instance of HostnameTrustManagerFactory
    pub fn instance() -> &'static Self {
        static INSTANCE: std::sync::OnceLock<HostnameTrustManagerFactory> =
            std::sync::OnceLock::new();
        INSTANCE.get_or_init(|| {
            // Initialize rustls crypto provider once
            let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

            HostnameTrustManagerFactory {
                // Empty for now - singleton instance  
            }
        })
    }

    /// Create a hostname trust manager
    pub fn create_trust_manager(&self) -> Arc<HostnameTrustManager> {
        Arc::new(HostnameTrustManager::new())
    }

    /// Create a client certificate verifier
    ///
    /// This creates an F1r3flyClientCertVerifier that uses the same HostnameTrustManager
    /// logic for client certificate validation on the server side.
    pub fn create_client_cert_verifier(&self) -> Arc<F1r3flyClientCertVerifier> {
        let trust_manager = self.create_trust_manager();
        Arc::new(F1r3flyClientCertVerifier::with_trust_manager(trust_manager))
    }

    /// Create a rustls ClientConfig with F1r3fly's custom certificate verification
    ///
    /// # Arguments
    /// * `cert_pem` - Client certificate in PEM format
    /// * `key_pem` - Client private key in PEM format
    ///
    /// # Returns
    /// * `Ok(ClientConfig)` with F1r3fly certificate verification
    /// * `Err(CertificateValidationError)` if configuration fails
    pub fn client_config(
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<rustls::ClientConfig, CertificateValidationError> {
        Self::client_config_with_profile(cert_pem, key_pem, &tls_provider::node_transport_profile())
    }

    pub fn client_config_with_profile(
        cert_pem: &str,
        key_pem: &str,
        profile: &TransportProfile,
    ) -> Result<rustls::ClientConfig, CertificateValidationError> {
        // Parse certificate and key
        let cert_der = Self::parse_pem_certificate(cert_pem)?;
        let key_der = Self::parse_pem_private_key(key_pem)?;

        // Create custom certificate verifier
        let cert_verifier = HostnameTrustManagerFactory::instance().create_trust_manager();

        // Build client configuration
        let config = rustls::ClientConfig::builder_with_provider(
            tls_provider::crypto_provider(profile).into(),
        )
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| {
            CertificateValidationError::ValidationFailed(format!(
                "Failed to create client config builder: {}",
                e
            ))
        })?
        .dangerous() // Enter dangerous mode to use custom verifier
        .with_custom_certificate_verifier(cert_verifier)
        .with_client_auth_cert(vec![cert_der], key_der)
        .map_err(|e| {
            CertificateValidationError::ValidationFailed(format!(
                "Failed to configure client certificate: {}",
                e
            ))
        })?;

        // Advertise HTTP/2 via ALPN for symmetry with the server side
        // (see `server_config` below for the rationale). Tonic-to-tonic
        // peers ignore the field; BoringSSL-based gRPC peers require it.
        let mut config = config;
        config.alpn_protocols = vec![b"h2".to_vec()];

        Ok(config)
    }

    /// Create a rustls ServerConfig with F1r3fly's custom client certificate verification
    ///
    /// # Arguments
    /// * `cert_pem` - Server certificate in PEM format
    /// * `key_pem` - Server private key in PEM format
    ///
    /// # Returns
    /// * `Ok(ServerConfig)` with F1r3fly client certificate verification
    /// * `Err(CertificateValidationError)` if configuration fails
    pub fn server_config(
        cert_pem: &str,
        key_pem: &str,
    ) -> Result<rustls::ServerConfig, CertificateValidationError> {
        Self::server_config_with_profile(cert_pem, key_pem, &tls_provider::node_transport_profile())
    }

    pub fn server_config_with_profile(
        cert_pem: &str,
        key_pem: &str,
        profile: &TransportProfile,
    ) -> Result<rustls::ServerConfig, CertificateValidationError> {
        // Parse certificate and key
        let cert_der = Self::parse_pem_certificate(cert_pem)?;
        let key_der = Self::parse_pem_private_key(key_pem)?;

        // Create custom client certificate verifier
        let client_cert_verifier =
            HostnameTrustManagerFactory::instance().create_client_cert_verifier();

        // Build server configuration
        let config = rustls::ServerConfig::builder_with_provider(
            tls_provider::crypto_provider(profile).into(),
        )
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| {
            CertificateValidationError::ValidationFailed(format!(
                "Failed to create server config builder: {}",
                e
            ))
        })?
        .with_client_cert_verifier(client_cert_verifier)
        .with_single_cert(vec![cert_der], key_der)
        .map_err(|e| {
            CertificateValidationError::ValidationFailed(format!(
                "Failed to configure server certificate: {}",
                e
            ))
        })?;

        // Advertise HTTP/2 via ALPN. Tonic-to-tonic peers skip the ALPN
        // check (they layer HTTP/2 on the raw TLS stream regardless), but
        // BoringSSL-based gRPC clients (Python grpcio, system-integration
        // `NodeClient`) require the server to negotiate `h2` via ALPN or
        // they fail the handshake with "Cannot check peer: missing
        // selected ALPN property." Advertising `h2` is backwards-
        // compatible — tonic peers continue to ignore the ALPN field.
        let mut config = config;
        config.alpn_protocols = vec![b"h2".to_vec()];

        Ok(config)
    }

    /// Parse a PEM certificate into DER format
    fn parse_pem_certificate(
        pem_data: &str,
    ) -> Result<CertificateDer<'static>, CertificateValidationError> {
        use rustls_pemfile::Item;

        let mut cursor = std::io::Cursor::new(pem_data.as_bytes());

        // rustls_pemfile::read_all returns an iterator, so we need to collect and handle errors
        for item_result in rustls_pemfile::read_all(&mut cursor) {
            let item = item_result.map_err(|e| {
                CertificateValidationError::ParsingError(format!("Failed to parse PEM: {}", e))
            })?;

            if let Item::X509Certificate(cert_der) = item {
                return Ok(cert_der);
            }
        }

        Err(CertificateValidationError::ParsingError(
            "No certificate found in PEM data".to_string(),
        ))
    }

    /// Parse a PEM private key into DER format
    fn parse_pem_private_key(
        pem_data: &str,
    ) -> Result<rustls::pki_types::PrivateKeyDer<'static>, CertificateValidationError> {
        use rustls_pemfile::Item;

        let mut cursor = std::io::Cursor::new(pem_data);

        if let Some(item) = rustls_pemfile::read_one(&mut cursor).map_err(|e| {
            CertificateValidationError::ParsingError(format!("Failed to parse PEM: {}", e))
        })? {
            match item {
                Item::Pkcs1Key(key_der) => {
                    return Ok(rustls::pki_types::PrivateKeyDer::Pkcs1(key_der));
                }
                Item::Pkcs8Key(key_der) => {
                    let pkcs8_bytes = key_der.secret_pkcs8_der();

                    let secret_key: p256::SecretKey =
                        p256::SecretKey::from_pkcs8_der(pkcs8_bytes).unwrap();

                    // Re-encode using p256's PKCS#8 encoding to get rustls-compatible format
                    let rustls_compatible_pkcs8 = secret_key.to_pkcs8_der().unwrap();

                    // Convert to PrivatePkcs8KeyDer
                    let private_key_der: PrivatePkcs8KeyDer =
                        rustls_compatible_pkcs8.as_bytes().to_vec().into();

                    return Ok(rustls::pki_types::PrivateKeyDer::Pkcs8(private_key_der));
                }
                Item::Sec1Key(key_der) => {
                    tracing::info!("Parsing item 3: {:?}", key_der);
                    return Ok(rustls::pki_types::PrivateKeyDer::Sec1(key_der));
                }
                _ => {
                    return Err(CertificateValidationError::ParsingError(format!(
                        "Unknown key format: {:?}",
                        item
                    )))
                }
            }
        }

        Err(CertificateValidationError::ParsingError(
            "No private key found in PEM data".to_string(),
        ))
    }
}

/// HostnameTrustManager - implements F1r3fly's custom certificate validation logic
/// Directly implements rustls ServerCertVerifier for seamless integration
#[derive(Debug)]
pub struct HostnameTrustManager;

impl HostnameTrustManager {
    pub fn new() -> Self { Self }

    /// Check client certificate trust
    pub fn check_client_trusted(
        &self,
        cert_der: &[u8],
        _auth_type: &str,
    ) -> Result<String, CertificateValidationError> {
        // Extract public key from certificate
        let public_key = self.extract_public_key_from_cert(cert_der)?;

        // Extract F1r3fly address
        let f1r3fly_address = CertificateHelper::public_address(&public_key)
            .map(|addr| hex::encode(&addr))
            .ok_or(CertificateValidationError::WrongAlgorithm)?;

        // Perform identity check with F1r3fly address as hostname
        self.check_identity(Some(&f1r3fly_address), cert_der, "https")?;

        Ok(f1r3fly_address)
    }

    /// Check server certificate trust  
    pub fn check_server_trusted(
        &self,
        cert_der: &[u8],
        _auth_type: &str,
        peer_hostname: Option<&str>,
    ) -> Result<(), CertificateValidationError> {
        // Standard hostname identity verification
        self.check_identity(peer_hostname, cert_der, "https")?;

        // Extract F1r3fly address from certificate
        let public_key = self.extract_public_key_from_cert(cert_der)?;
        let f1r3fly_address = CertificateHelper::public_address(&public_key)
            .map(|addr| hex::encode(&addr))
            .ok_or(CertificateValidationError::WrongAlgorithm)?;

        // Verify F1r3fly address matches hostname
        let peer_host = peer_hostname.unwrap_or("");
        if f1r3fly_address != peer_host {
            return Err(CertificateValidationError::AddressHostnameMismatch);
        }

        Ok(())
    }

    /// Extract secp256r1 public key from DER-encoded X.509 certificate
    fn extract_public_key_from_cert(
        &self,
        cert_der: &[u8],
    ) -> Result<p256::PublicKey, CertificateValidationError> {
        // Parse certificate
        let (_, cert) = x509_parser::parse_x509_certificate(cert_der)
            .map_err(|e| CertificateValidationError::ParsingError(format!("Invalid DER: {}", e)))?;

        // Extract public key bytes
        let public_key_info = cert.public_key();
        let public_key_bytes = public_key_info.subject_public_key.data.as_ref();

        // Convert to p256::PublicKey
        if CertificateHelper::is_uncompressed_point(public_key_bytes) {
            // Uncompressed secp256r1 point format
            let encoded_point = p256::Sec1Point::from_bytes(public_key_bytes)
                .map_err(|_| CertificateValidationError::WrongAlgorithm)?;

            let public_key = p256::PublicKey::from_sec1_point(&encoded_point);
            if public_key.is_some().into() {
                Ok(public_key.unwrap())
            } else {
                Err(CertificateValidationError::WrongAlgorithm)
            }
        } else {
            Err(CertificateValidationError::WrongAlgorithm)
        }
    }

    /// Perform hostname verification
    fn check_identity(
        &self,
        hostname: Option<&str>,
        cert_der: &[u8],
        algorithm: &str,
    ) -> Result<(), CertificateValidationError> {
        match algorithm.to_lowercase().as_str() {
            "https" => {
                if let Some(host) = hostname {
                    // Parse certificate to verify hostname against CN and SAN
                    let (_, cert) = x509_parser::parse_x509_certificate(cert_der).map_err(|e| {
                        tracing::warn!("Certificate parsing failed: {}", e);
                        CertificateValidationError::ParsingError(format!(
                            "Invalid certificate: {}",
                            e
                        ))
                    })?;

                    // Check CN field for hostname match
                    for attribute in cert.subject().iter() {
                        for name in attribute.iter() {
                            if name.attr_type() == &x509_parser::oid_registry::OID_X509_COMMON_NAME
                            {
                                if let Ok(cn_str) = name.attr_value().as_str() {
                                    if cn_str == host {
                                        return Ok(());
                                    }
                                }
                            }
                        }
                    }

                    // Check SAN (Subject Alternative Names) for hostname match
                    for extension in cert.extensions() {
                        if extension.oid == x509_parser::oid_registry::OID_X509_EXT_SUBJECT_ALT_NAME
                        {
                            if let x509_parser::extensions::ParsedExtension::SubjectAlternativeName(san) = &extension.parsed_extension() {
                                for name in &san.general_names {
                                    if let x509_parser::extensions::GeneralName::DNSName(dns_name) = name {
                                        if dns_name == &host {
                                            return Ok(());
                                        }
                                    }
                                }
                            }
                        }
                    }

                    tracing::warn!(
                        "Hostname verification failed: '{}' not found in certificate CN or SAN",
                        host
                    );
                    Err(CertificateValidationError::ValidationFailed(format!(
                        "Hostname '{}' not found in certificate CN or SAN",
                        host
                    )))
                } else {
                    tracing::warn!("No hostname provided for verification");
                    Err(CertificateValidationError::ValidationFailed(
                        "No hostname provided for verification".to_string(),
                    ))
                }
            }
            _ => {
                tracing::warn!("Unsupported algorithm: {}", algorithm);
                Err(CertificateValidationError::UnknownIdentificationAlgorithm(
                    algorithm.to_string(),
                ))
            }
        }
    }

    /// Get accepted issuers
    pub fn get_accepted_issuers(&self) -> Vec<Vec<u8>> {
        // Return empty list - we use custom validation, not CA-based
        Vec::new()
    }
}

/// Implement rustls ServerCertVerifier directly
impl ServerCertVerifier for HostnameTrustManager {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<ServerCertVerified, RustlsError> {
        // Convert server_name to hostname string for our existing validation logic
        let hostname = match server_name {
            ServerName::DnsName(dns_name) => Some(dns_name.as_ref()),
            ServerName::IpAddress(ip) => {
                // Convert IP to string representation
                let ip_str = format!("{:?}", ip);
                Some(ip_str.leak() as &str) // Leak string to get 'static lifetime
            }
            _ => None,
        };

        // Use our existing server trust validation logic
        self.check_server_trusted(end_entity.as_ref(), "RSA", hostname)
            .map_err(|_| {
                RustlsError::InvalidCertificate(
                    rustls::CertificateError::ApplicationVerificationFailure,
                )
            })?;

        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls12_handshake_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, RustlsError> {
        verify_tls13_handshake_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PKCS1_SHA256,
        ]
    }
}

/// Custom ClientCertVerifier that uses HostnameTrustManager for F1r3fly client certificate validation
///
/// This implements the server-side client certificate verification using the same HostnameTrustManager
/// logic that's used for server certificate verification on the client side.
#[derive(Debug)]
pub struct F1r3flyClientCertVerifier {
    trust_manager: Arc<HostnameTrustManager>,
}

impl F1r3flyClientCertVerifier {
    pub fn new() -> Self {
        let trust_manager = HostnameTrustManagerFactory::instance().create_trust_manager();
        Self { trust_manager }
    }

    /// Create with existing trust manager
    ///
    /// This allows creating the verifier with a pre-existing trust manager,
    /// following the same pattern as the client side SSL context creation.
    pub fn with_trust_manager(trust_manager: Arc<HostnameTrustManager>) -> Self {
        Self { trust_manager }
    }
}

impl rustls::server::danger::ClientCertVerifier for F1r3flyClientCertVerifier {
    fn verify_client_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _now: rustls::pki_types::UnixTime,
    ) -> Result<rustls::server::danger::ClientCertVerified, RustlsError> {
        // Use HostnameTrustManager's client certificate validation
        match self
            .trust_manager
            .check_client_trusted(end_entity.as_ref(), "RSA")
        {
            Ok(_f1r3fly_address) => {
                // Client certificate is valid
                Ok(rustls::server::danger::ClientCertVerified::assertion())
            }
            Err(_validation_error) => {
                // Client certificate validation failed
                Err(RustlsError::InvalidCertificate(
                    rustls::CertificateError::ApplicationVerificationFailure,
                ))
            }
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, RustlsError> {
        verify_tls12_handshake_signature(message, cert, dss)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, RustlsError> {
        verify_tls13_handshake_signature(message, cert, dss)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        vec![
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PKCS1_SHA256,
        ]
    }

    fn client_auth_mandatory(&self) -> bool {
        // Require client certificates (equivalent to ClientAuth.REQUIRE)
        true
    }

    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        // Return empty list - we use custom F1r3fly validation, not CA-based
        &[]
    }
}

#[cfg(test)]
mod tests {
    use crypto::rust::util::certificate_helper::CertificatePrinter;

    use super::*;

    fn generated_cert_and_address() -> (Vec<u8>, String) {
        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_der = CertificateHelper::generate_certificate(&secret_key, &public_key)
            .expect("certificate generation");
        let address =
            hex::encode(CertificateHelper::public_address(&public_key).expect("public address"));
        (cert_der, address)
    }

    fn generated_pem_pair() -> (String, String) {
        let (secret_key, public_key) = CertificateHelper::generate_key_pair();
        let cert_der = CertificateHelper::generate_certificate(&secret_key, &public_key)
            .expect("certificate generation");
        let cert_pem = CertificatePrinter::print_certificate(&cert_der);
        let key_pem =
            CertificatePrinter::print_private_key_from_secret(&secret_key).expect("key pem");
        (cert_pem, key_pem)
    }

    #[test]
    fn test_validation_error_display_messages() {
        let cases: Vec<(CertificateValidationError, &str)> = vec![
            (
                CertificateValidationError::ValidationFailed("x".to_string()),
                "Certificate validation failed: x",
            ),
            (
                CertificateValidationError::NotAllowedMethod,
                "Not allowed validation method",
            ),
            (
                CertificateValidationError::NoHandshakeSession,
                "No handshake session",
            ),
            (
                CertificateValidationError::WrongAlgorithm,
                "Certificate's public key has the wrong algorithm",
            ),
            (
                CertificateValidationError::AddressHostnameMismatch,
                "Certificate's public address doesn't match the hostname",
            ),
            (
                CertificateValidationError::NoEndpointIdentification,
                "No endpoint identification algorithm",
            ),
            (
                CertificateValidationError::UnknownIdentificationAlgorithm("md5".to_string()),
                "Unknown identification algorithm: md5",
            ),
            (
                CertificateValidationError::ParsingError("bad der".to_string()),
                "Certificate parsing error: bad der",
            ),
        ];

        for (error, expected) in cases {
            assert_eq!(error.to_string(), expected);
        }
    }

    #[test]
    fn test_check_server_trusted_requires_hostname() {
        let manager = HostnameTrustManager::new();
        let (cert_der, _) = generated_cert_and_address();

        let result = manager.check_server_trusted(&cert_der, "RSA", None);
        match result.unwrap_err() {
            CertificateValidationError::ValidationFailed(msg) => {
                assert!(msg.contains("No hostname provided"));
            }
            other => panic!("unexpected error: {:?}", other),
        }
    }

    #[test]
    fn test_check_identity_rejects_unknown_algorithm() {
        let manager = HostnameTrustManager::new();
        let (cert_der, address) = generated_cert_and_address();

        let result = manager.check_identity(Some(&address), &cert_der, "ldaps");
        assert!(matches!(
            result.unwrap_err(),
            CertificateValidationError::UnknownIdentificationAlgorithm(alg) if alg == "ldaps"
        ));
    }

    #[test]
    fn test_check_identity_rejects_garbage_certificate() {
        let manager = HostnameTrustManager::new();
        let result = manager.check_identity(Some("host"), b"not a certificate", "https");
        assert!(matches!(
            result.unwrap_err(),
            CertificateValidationError::ParsingError(_)
        ));
    }

    #[test]
    fn test_extract_public_key_rejects_garbage() {
        let manager = HostnameTrustManager::new();
        let result = manager.extract_public_key_from_cert(b"junk bytes");
        assert!(matches!(
            result.unwrap_err(),
            CertificateValidationError::ParsingError(_)
        ));
    }

    #[test]
    fn test_get_accepted_issuers_is_empty() {
        let manager = HostnameTrustManager::new();
        assert!(manager.get_accepted_issuers().is_empty());
    }

    #[test]
    fn test_parse_pem_certificate_round_trip() {
        let (cert_pem, _) = generated_pem_pair();
        let cert_der = HostnameTrustManagerFactory::parse_pem_certificate(&cert_pem).unwrap();
        assert!(!cert_der.as_ref().is_empty());
    }

    #[test]
    fn test_parse_pem_certificate_rejects_input_without_certificate() {
        let result = HostnameTrustManagerFactory::parse_pem_certificate("no pem here");
        assert!(matches!(
            result.unwrap_err(),
            CertificateValidationError::ParsingError(msg) if msg.contains("No certificate found")
        ));
    }

    #[test]
    fn test_parse_pem_private_key_round_trip() {
        let (_, key_pem) = generated_pem_pair();
        let key_der = HostnameTrustManagerFactory::parse_pem_private_key(&key_pem).unwrap();
        assert!(matches!(
            key_der,
            rustls::pki_types::PrivateKeyDer::Pkcs8(_)
        ));
    }

    #[test]
    fn test_parse_pem_private_key_rejects_input_without_key() {
        let result = HostnameTrustManagerFactory::parse_pem_private_key("no pem here");
        assert!(matches!(
            result.unwrap_err(),
            CertificateValidationError::ParsingError(msg) if msg.contains("No private key found")
        ));
    }

    #[test]
    fn test_client_and_server_config_advertise_h2() {
        let (cert_pem, key_pem) = generated_pem_pair();

        let client_config =
            HostnameTrustManagerFactory::client_config(&cert_pem, &key_pem).unwrap();
        assert_eq!(client_config.alpn_protocols, vec![b"h2".to_vec()]);

        let server_config =
            HostnameTrustManagerFactory::server_config(&cert_pem, &key_pem).unwrap();
        assert_eq!(server_config.alpn_protocols, vec![b"h2".to_vec()]);
    }

    #[test]
    fn test_verify_server_cert_via_rustls_trait() {
        let manager = HostnameTrustManager::new();
        let (cert_der, address) = generated_cert_and_address();
        let cert = CertificateDer::from(cert_der);

        let matching_name = ServerName::try_from(address.clone()).unwrap();
        let result = manager.verify_server_cert(
            &cert,
            &[],
            &matching_name,
            &[],
            rustls::pki_types::UnixTime::now(),
        );
        assert!(result.is_ok());

        let wrong_name = ServerName::try_from("wrong.example.com".to_string()).unwrap();
        let result = manager.verify_server_cert(
            &cert,
            &[],
            &wrong_name,
            &[],
            rustls::pki_types::UnixTime::now(),
        );
        assert!(matches!(
            result.unwrap_err(),
            RustlsError::InvalidCertificate(
                rustls::CertificateError::ApplicationVerificationFailure
            )
        ));
    }

    #[test]
    fn test_supported_verify_schemes() {
        let manager = HostnameTrustManager::new();
        assert_eq!(manager.supported_verify_schemes(), vec![
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PKCS1_SHA256,
        ]);
    }

    #[test]
    fn test_client_cert_verifier_accepts_valid_and_rejects_garbage() {
        use rustls::server::danger::ClientCertVerifier;

        let verifier = F1r3flyClientCertVerifier::new();
        let (cert_der, _) = generated_cert_and_address();
        let cert = CertificateDer::from(cert_der);

        let result = verifier.verify_client_cert(&cert, &[], rustls::pki_types::UnixTime::now());
        assert!(result.is_ok());

        let garbage = CertificateDer::from(b"garbage".to_vec());
        let result = verifier.verify_client_cert(&garbage, &[], rustls::pki_types::UnixTime::now());
        assert!(result.is_err());

        assert!(verifier.client_auth_mandatory());
        assert!(verifier.root_hint_subjects().is_empty());
        assert_eq!(verifier.supported_verify_schemes(), vec![
            SignatureScheme::ECDSA_NISTP256_SHA256,
            SignatureScheme::RSA_PSS_SHA256,
            SignatureScheme::RSA_PKCS1_SHA256,
        ]);
    }

    #[test]
    fn test_hostname_trust_manager_factory_singleton() {
        let factory1 = HostnameTrustManagerFactory::instance();
        let factory2 = HostnameTrustManagerFactory::instance();

        // Should be the same instance (singleton pattern)
        assert!(std::ptr::eq(factory1, factory2));
    }

    #[test]
    fn test_create_trust_manager() {
        let factory = HostnameTrustManagerFactory::instance();
        let _trust_manager = factory.create_trust_manager();

        // Should create successfully without panicking
    }

    #[test]
    fn test_client_trusted_validation() {
        let manager = HostnameTrustManager::new();

        // Generate test certificate
        let (secret_key, public_key) = CertificateHelper::generate_key_pair();

        if let Ok(cert_der) = CertificateHelper::generate_certificate(&secret_key, &public_key) {
            // Test client certificate validation
            let result = manager.check_client_trusted(&cert_der, "RSA");
            assert!(
                result.is_ok(),
                "Should validate client certificate successfully"
            );
        }
    }

    #[test]
    fn test_server_trusted_validation() {
        let manager = HostnameTrustManager::new();

        // Generate test certificate
        let (secret_key, public_key) = CertificateHelper::generate_key_pair();

        if let (Ok(cert_der), Some(expected_address)) = (
            CertificateHelper::generate_certificate(&secret_key, &public_key),
            CertificateHelper::public_address(&public_key),
        ) {
            let expected_hex = hex::encode(&expected_address);

            // Test server certificate validation with F1r3fly address as hostname (should pass)
            let result = manager.check_server_trusted(&cert_der, "RSA", Some(&expected_hex));
            assert!(
                result.is_ok(),
                "Should validate server certificate when hostname matches F1r3fly address"
            );

            // Test server certificate validation with wrong hostname (should fail)
            let result = manager.check_server_trusted(&cert_der, "RSA", Some("wrong_hostname"));
            assert!(
                result.is_err(),
                "Should reject server certificate when hostname doesn't match certificate CN/SAN"
            );

            // Verify the error is ValidationFailed (from hostname verification, not address mismatch)
            if let Err(error) = result {
                match error {
                    CertificateValidationError::AddressHostnameMismatch => {
                        // Expected - hostname doesn't match F1r3fly address
                    }
                    CertificateValidationError::ValidationFailed(msg) => {
                        assert!(msg.contains("not found in certificate"));
                    }
                    _ => panic!(
                        "Expected AddressHostnameMismatch or ValidationFailed error, got: {:?}",
                        error
                    ),
                }
            }
        }
    }

    #[derive(Debug)]
    struct FixedClientCert(Arc<rustls::sign::CertifiedKey>);

    impl rustls::client::ResolvesClientCert for FixedClientCert {
        fn resolve(
            &self,
            _root_hint_subjects: &[&[u8]],
            _sigschemes: &[SignatureScheme],
        ) -> Option<Arc<rustls::sign::CertifiedKey>> {
            Some(self.0.clone())
        }

        fn has_certs(&self) -> bool { true }
    }

    async fn server_handshake_error(client_cert: &str, client_key: &str) -> Option<RustlsError> {
        let (server_cert, server_key) = generated_pem_pair();
        let server_der = HostnameTrustManagerFactory::parse_pem_certificate(&server_cert).unwrap();
        let server_address = HostnameTrustManager::new()
            .check_client_trusted(&server_der, "RSA")
            .unwrap();

        let signing_key = rustls::crypto::aws_lc_rs::sign::any_supported_type(
            &HostnameTrustManagerFactory::parse_pem_private_key(client_key).unwrap(),
        )
        .unwrap();
        let client_config = rustls::ClientConfig::builder_with_provider(
            tls_provider::crypto_provider(&tls_provider::node_transport_profile()).into(),
        )
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(
            HostnameTrustManagerFactory::instance().create_trust_manager(),
        )
        .with_client_cert_resolver(Arc::new(FixedClientCert(Arc::new(
            rustls::sign::CertifiedKey::new(
                vec![HostnameTrustManagerFactory::parse_pem_certificate(client_cert).unwrap()],
                signing_key,
            ),
        ))));
        let server_config =
            HostnameTrustManagerFactory::server_config(&server_cert, &server_key).unwrap();

        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (_, server_result) = tokio::join!(
            tokio_rustls::TlsConnector::from(Arc::new(client_config))
                .connect(ServerName::try_from(server_address).unwrap(), client_io),
            tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io)
        );
        server_result.err().map(|error| {
            error
                .get_ref()
                .and_then(|inner| inner.downcast_ref::<RustlsError>())
                .cloned()
                .unwrap_or_else(|| RustlsError::General(error.to_string()))
        })
    }

    async fn negotiated_group(
        client_profile: &TransportProfile,
        server_profile: &TransportProfile,
    ) -> Result<rustls::NamedGroup, String> {
        let (client_cert, client_key) = generated_pem_pair();
        let (server_cert, server_key) = generated_pem_pair();
        let server_der = HostnameTrustManagerFactory::parse_pem_certificate(&server_cert).unwrap();
        let server_address = HostnameTrustManager::new()
            .check_client_trusted(&server_der, "RSA")
            .unwrap();
        let client_config = HostnameTrustManagerFactory::client_config_with_profile(
            &client_cert,
            &client_key,
            client_profile,
        )
        .unwrap();
        let server_config = HostnameTrustManagerFactory::server_config_with_profile(
            &server_cert,
            &server_key,
            server_profile,
        )
        .unwrap();

        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (client_result, server_result) = tokio::join!(
            tokio_rustls::TlsConnector::from(Arc::new(client_config))
                .connect(ServerName::try_from(server_address).unwrap(), client_io),
            tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io)
        );
        let client = client_result.map_err(|error| error.to_string())?;
        let server = server_result.map_err(|error| error.to_string())?;
        let client_group = client
            .get_ref()
            .1
            .negotiated_key_exchange_group()
            .unwrap()
            .name();
        let server_group = server
            .get_ref()
            .1
            .negotiated_key_exchange_group()
            .unwrap()
            .name();
        assert_eq!(client_group, server_group);
        Ok(client_group)
    }

    fn earlier_release_client_config(cert_pem: &str, key_pem: &str) -> rustls::ClientConfig {
        let mut config = rustls::ClientConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .dangerous()
        .with_custom_certificate_verifier(
            HostnameTrustManagerFactory::instance().create_trust_manager(),
        )
        .with_client_auth_cert(
            vec![HostnameTrustManagerFactory::parse_pem_certificate(cert_pem).unwrap()],
            HostnameTrustManagerFactory::parse_pem_private_key(key_pem).unwrap(),
        )
        .unwrap();
        config.alpn_protocols = vec![b"h2".to_vec()];
        config
    }

    fn earlier_release_server_config(cert_pem: &str, key_pem: &str) -> rustls::ServerConfig {
        let mut config = rustls::ServerConfig::builder_with_provider(
            rustls::crypto::ring::default_provider().into(),
        )
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_client_cert_verifier(
            HostnameTrustManagerFactory::instance().create_client_cert_verifier(),
        )
        .with_single_cert(
            vec![HostnameTrustManagerFactory::parse_pem_certificate(cert_pem).unwrap()],
            HostnameTrustManagerFactory::parse_pem_private_key(key_pem).unwrap(),
        )
        .unwrap();
        config.alpn_protocols = vec![b"h2".to_vec()];
        config
    }

    async fn handshake(
        client_config: rustls::ClientConfig,
        server_config: rustls::ServerConfig,
        server_cert: &str,
    ) -> Result<(rustls::NamedGroup, rustls::CipherSuite), String> {
        let server_der = HostnameTrustManagerFactory::parse_pem_certificate(server_cert).unwrap();
        let server_address = HostnameTrustManager::new()
            .check_client_trusted(&server_der, "RSA")
            .unwrap();
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (client_result, server_result) = tokio::join!(
            tokio_rustls::TlsConnector::from(Arc::new(client_config))
                .connect(ServerName::try_from(server_address).unwrap(), client_io),
            tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io)
        );
        let client = client_result.map_err(|error| error.to_string())?;
        let server = server_result.map_err(|error| error.to_string())?;
        let group = client
            .get_ref()
            .1
            .negotiated_key_exchange_group()
            .unwrap()
            .name();
        assert_eq!(
            group,
            server
                .get_ref()
                .1
                .negotiated_key_exchange_group()
                .unwrap()
                .name()
        );
        let suite = client
            .get_ref()
            .1
            .negotiated_cipher_suite()
            .unwrap()
            .suite();
        assert_eq!(
            suite,
            server
                .get_ref()
                .1
                .negotiated_cipher_suite()
                .unwrap()
                .suite()
        );
        Ok((group, suite))
    }

    async fn earlier_release_as_client(
        server_profile: &TransportProfile,
    ) -> Result<(rustls::NamedGroup, rustls::CipherSuite), String> {
        let (client_cert, client_key) = generated_pem_pair();
        let (server_cert, server_key) = generated_pem_pair();
        handshake(
            earlier_release_client_config(&client_cert, &client_key),
            HostnameTrustManagerFactory::server_config_with_profile(
                &server_cert,
                &server_key,
                server_profile,
            )
            .unwrap(),
            &server_cert,
        )
        .await
    }

    async fn earlier_release_as_server(
        client_profile: &TransportProfile,
    ) -> Result<(rustls::NamedGroup, rustls::CipherSuite), String> {
        let (client_cert, client_key) = generated_pem_pair();
        let (server_cert, server_key) = generated_pem_pair();
        handshake(
            HostnameTrustManagerFactory::client_config_with_profile(
                &client_cert,
                &client_key,
                client_profile,
            )
            .unwrap(),
            earlier_release_server_config(&server_cert, &server_key),
            &server_cert,
        )
        .await
    }

    #[test]
    fn the_classical_profile_offers_what_the_earlier_release_offered() {
        let earlier = rustls::crypto::ring::default_provider();
        let classical = tls_provider::crypto_provider(&TransportProfile::CLASSICAL);
        let groups = |provider: &rustls::crypto::CryptoProvider| -> Vec<rustls::NamedGroup> {
            provider
                .kx_groups
                .iter()
                .map(|group| group.name())
                .collect()
        };
        let tls13_suites = |provider: &rustls::crypto::CryptoProvider| -> Vec<rustls::CipherSuite> {
            provider
                .cipher_suites
                .iter()
                .filter(|suite| suite.tls13().is_some())
                .map(|suite| suite.suite())
                .collect()
        };
        assert_eq!(groups(&classical), groups(&earlier));
        assert_eq!(tls13_suites(&classical), tls13_suites(&earlier));
    }

    #[tokio::test]
    async fn the_earlier_release_connects_to_the_default_profile_in_both_directions() {
        let expected = Ok((
            rustls::NamedGroup::X25519,
            rustls::CipherSuite::TLS13_AES_256_GCM_SHA384,
        ));
        assert_eq!(
            earlier_release_as_client(&TransportProfile::TRANSITIONAL).await,
            expected
        );
        assert_eq!(
            earlier_release_as_server(&TransportProfile::TRANSITIONAL).await,
            expected
        );
    }

    #[tokio::test]
    async fn the_earlier_release_connects_to_the_classical_profile_in_both_directions() {
        assert_eq!(
            earlier_release_as_client(&TransportProfile::CLASSICAL)
                .await
                .map(|(group, _)| group),
            Ok(rustls::NamedGroup::X25519)
        );
        assert_eq!(
            earlier_release_as_server(&TransportProfile::CLASSICAL)
                .await
                .map(|(group, _)| group),
            Ok(rustls::NamedGroup::X25519)
        );
    }

    #[tokio::test]
    async fn every_strict_profile_refuses_the_earlier_release_in_both_directions() {
        for profile in [
            TransportProfile::POST_QUANTUM,
            TransportProfile::CNSA2,
            TransportProfile::HYBRID,
        ] {
            assert!(
                earlier_release_as_client(&profile).await.is_err(),
                "{} accepted an earlier client",
                profile.name
            );
            assert!(
                earlier_release_as_server(&profile).await.is_err(),
                "{} connected to an earlier server",
                profile.name
            );
        }
    }

    #[tokio::test]
    async fn two_transitional_nodes_negotiate_ml_kem_1024() {
        assert_eq!(
            negotiated_group(
                &TransportProfile::TRANSITIONAL,
                &TransportProfile::TRANSITIONAL
            )
            .await,
            Ok(rustls::NamedGroup::MLKEM1024)
        );
    }

    #[tokio::test]
    async fn a_transitional_node_still_connects_to_a_classical_node_in_both_directions() {
        assert_eq!(
            negotiated_group(
                &TransportProfile::TRANSITIONAL,
                &TransportProfile::CLASSICAL
            )
            .await,
            Ok(rustls::NamedGroup::X25519)
        );
        assert_eq!(
            negotiated_group(
                &TransportProfile::CLASSICAL,
                &TransportProfile::TRANSITIONAL
            )
            .await,
            Ok(rustls::NamedGroup::X25519)
        );
    }

    #[tokio::test]
    async fn a_transitional_node_meets_each_strict_profile_on_its_post_quantum_group() {
        for strict in [TransportProfile::POST_QUANTUM, TransportProfile::CNSA2] {
            assert_eq!(
                negotiated_group(&TransportProfile::TRANSITIONAL, &strict).await,
                Ok(rustls::NamedGroup::MLKEM1024)
            );
            assert_eq!(
                negotiated_group(&strict, &TransportProfile::TRANSITIONAL).await,
                Ok(rustls::NamedGroup::MLKEM1024)
            );
        }
        assert_eq!(
            negotiated_group(&TransportProfile::TRANSITIONAL, &TransportProfile::HYBRID).await,
            Ok(rustls::NamedGroup::X25519MLKEM768)
        );
    }

    #[tokio::test]
    async fn a_strict_node_refuses_a_classical_node_in_both_directions() {
        for strict in [
            TransportProfile::POST_QUANTUM,
            TransportProfile::CNSA2,
            TransportProfile::HYBRID,
        ] {
            assert!(negotiated_group(&TransportProfile::CLASSICAL, &strict)
                .await
                .is_err());
            assert!(negotiated_group(&strict, &TransportProfile::CLASSICAL)
                .await
                .is_err());
        }
    }

    #[tokio::test]
    async fn the_cnsa2_profile_negotiates_aes_256() {
        let (client_cert, client_key) = generated_pem_pair();
        let (server_cert, server_key) = generated_pem_pair();
        let server_der = HostnameTrustManagerFactory::parse_pem_certificate(&server_cert).unwrap();
        let server_address = HostnameTrustManager::new()
            .check_client_trusted(&server_der, "RSA")
            .unwrap();
        let client_config = HostnameTrustManagerFactory::client_config_with_profile(
            &client_cert,
            &client_key,
            &TransportProfile::TRANSITIONAL,
        )
        .unwrap();
        let server_config = HostnameTrustManagerFactory::server_config_with_profile(
            &server_cert,
            &server_key,
            &TransportProfile::CNSA2,
        )
        .unwrap();
        let (client_io, server_io) = tokio::io::duplex(64 * 1024);
        let (client, server) = tokio::join!(
            tokio_rustls::TlsConnector::from(Arc::new(client_config))
                .connect(ServerName::try_from(server_address).unwrap(), client_io),
            tokio_rustls::TlsAcceptor::from(Arc::new(server_config)).accept(server_io)
        );
        server.unwrap();
        assert_eq!(
            client
                .unwrap()
                .get_ref()
                .1
                .negotiated_cipher_suite()
                .unwrap()
                .suite(),
            rustls::CipherSuite::TLS13_AES_256_GCM_SHA384
        );
    }

    #[tokio::test]
    async fn server_rejects_client_certificate_without_its_private_key() {
        let (victim_cert, victim_key) = generated_pem_pair();
        let (_, attacker_key) = generated_pem_pair();

        assert_eq!(
            server_handshake_error(&victim_cert, &victim_key).await,
            None
        );
        assert_eq!(
            server_handshake_error(&victim_cert, &attacker_key).await,
            Some(RustlsError::InvalidCertificate(
                rustls::CertificateError::BadSignature
            ))
        );
    }
}
