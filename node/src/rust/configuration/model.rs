//! Configuration model definitions
//!
//! This module contains the data structures that represent the node configuration,
//! including all the nested configuration sections.

use std::path::PathBuf;
use std::time::Duration;

use casper::rust::casper_conf::{de_duration, CasperConf};
use clap::Subcommand;
use comm::rust::transport::tls_provider;
use crypto::rust::suite::ids::BackendId;
use crypto::rust::suite::transport::TransportProfile;
use serde::{Deserialize, Serialize};
use shared::rust::tracing_init::LoggingConfig;

use crate::rust::configuration::commandline::cli_static_provisioning::{
    CliStaticDirArg, CliStaticFileArg,
};
use crate::rust::configuration::commandline::options::{
    BondStatusOptions, ContAtNameOptions, DataAtNameOptions, DeployOptions, EvalOptions,
    FindDeployOptions, IsFinalizedOptions, KeygenOptions, ProposeOptions, RunOptions,
    ShowBlockOptions, ShowBlocksOptions, VisualizeDagOptions,
};

/// Main node configuration structure
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeConf {
    #[serde(default)]
    pub standalone: bool,
    #[serde(default)]
    pub autopropose: bool,

    #[serde(rename = "protocol-server")]
    pub protocol_server: ProtocolServer,
    #[serde(rename = "protocol-client")]
    pub protocol_client: ProtocolClient,
    #[serde(rename = "peers-discovery")]
    pub peers_discovery: PeersDiscovery,
    #[serde(rename = "api-server")]
    pub api_server: ApiServer,
    pub storage: Storage,
    pub tls: TlsConf,
    pub casper: CasperConf,
    pub metrics: Metrics,

    #[serde(default)]
    pub logging: LoggingConfig,

    #[serde(rename = "dev-mode")]
    pub dev_mode: bool,
    pub dev: DevConf,

    /// OpenAI configuration - ported from Scala PR #123
    #[serde(default)]
    pub openai: OpenAIConf,

    #[serde(default, rename = "soak-observer")]
    pub soak_observer: Option<SoakObserverConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct SoakObserverConfig {
    pub directory: PathBuf,
    pub source_revision: String,
    pub approved_request_sha256: String,
    pub peer_pid: u32,
    pub peer_start_ticks: u64,
    pub session_timeout_ms: u64,
    pub max_sessions: u32,
}

/// Protocol server configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolServer {
    #[serde(rename = "network-id")]
    pub network_id: String,

    pub host: Option<String>,

    #[serde(rename = "allow-private-addresses")]
    pub allow_private_addresses: bool,

    #[serde(rename = "use-random-ports")]
    pub use_random_ports: bool,

    #[serde(rename = "dynamic-ip")]
    pub dynamic_ip: bool,

    #[serde(rename = "no-upnp")]
    pub no_upnp: bool,

    pub port: u16,

    #[serde(rename = "grpc-max-recv-message-size", deserialize_with = "de_bytes")]
    pub grpc_max_recv_message_size: u32,

    #[serde(
        rename = "grpc-max-recv-stream-message-size",
        deserialize_with = "de_bytes"
    )]
    pub grpc_max_recv_stream_message_size: u32,

    #[serde(rename = "max-message-consumers")]
    pub max_message_consumers: u32,

    #[serde(rename = "disable-state-exporter")]
    pub disable_state_exporter: bool,
}

/// Protocol client configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProtocolClient {
    #[serde(rename = "network-id")]
    pub network_id: String,

    #[serde(default)]
    pub bootstrap: String,

    #[serde(rename = "disable-lfs")]
    pub disable_lfs: bool,

    #[serde(rename = "batch-max-connections")]
    pub batch_max_connections: u32,

    #[serde(rename = "network-timeout", deserialize_with = "de_duration")]
    pub network_timeout: Duration,

    #[serde(rename = "grpc-max-recv-message-size", deserialize_with = "de_bytes")]
    pub grpc_max_recv_message_size: u32,

    #[serde(rename = "grpc-stream-chunk-size", deserialize_with = "de_bytes")]
    pub grpc_stream_chunk_size: u32,
}

/// Peers discovery configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeersDiscovery {
    pub host: Option<String>,
    pub port: u16,

    #[serde(rename = "lookup-interval", deserialize_with = "de_duration")]
    pub lookup_interval: Duration,

    #[serde(rename = "cleanup-interval", deserialize_with = "de_duration")]
    pub cleanup_interval: Duration,

    #[serde(rename = "heartbeat-batch-size")]
    pub heartbeat_batch_size: u32,

    #[serde(rename = "heartbeat-failure-threshold")]
    pub heartbeat_failure_threshold: u32,

    #[serde(rename = "init-wait-loop-interval", deserialize_with = "de_duration")]
    pub init_wait_loop_interval: Duration,
}

/// API server configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiServer {
    #[serde(default)]
    pub host: String,

    #[serde(rename = "port-grpc-external")]
    pub port_grpc_external: u16,
    #[serde(rename = "port-grpc-internal")]
    pub port_grpc_internal: u16,
    #[serde(rename = "grpc-max-recv-message-size", deserialize_with = "de_bytes")]
    pub grpc_max_recv_message_size: u32,

    #[serde(rename = "port-http")]
    pub port_http: u16,
    #[serde(rename = "port-admin-http")]
    pub port_admin_http: u16,
    #[serde(rename = "http-max-body-bytes", deserialize_with = "de_bytes")]
    pub http_max_body_bytes: u32,

    #[serde(rename = "deploy-max-inflight", default)]
    pub deploy_max_inflight: Option<usize>,

    #[serde(rename = "max-blocks-limit")]
    pub max_blocks_limit: u32,

    #[serde(rename = "enable-reporting")]
    pub enable_reporting: bool,

    #[serde(
        rename = "report-cache-retention-blocks",
        default,
        deserialize_with = "de_report_cache_retention"
    )]
    pub report_cache_retention_blocks: u32,

    #[serde(rename = "exploratory-deploy-max-concurrent")]
    pub exploratory_deploy_max_concurrent: usize,
    #[serde(rename = "exploratory-deploy-phlo-limit")]
    pub exploratory_deploy_phlo_limit: i64,
    #[serde(
        rename = "exploratory-deploy-execution-timeout",
        deserialize_with = "de_duration"
    )]
    pub exploratory_deploy_execution_timeout: Duration,

    #[serde(rename = "keep-alive-time", deserialize_with = "de_duration")]
    pub keep_alive_time: Duration,
    #[serde(rename = "keep-alive-timeout", deserialize_with = "de_duration")]
    pub keep_alive_timeout: Duration,
    #[serde(rename = "tcp-keepalive-time", deserialize_with = "de_duration")]
    pub tcp_keepalive_time: Duration,
    #[serde(rename = "request-timeout", deserialize_with = "de_duration")]
    pub request_timeout: Duration,
    #[serde(rename = "max-connection-age", deserialize_with = "de_duration")]
    pub max_connection_age: Duration,
    #[serde(rename = "max-connection-age-grace", deserialize_with = "de_duration")]
    pub max_connection_age_grace: Duration,
}

#[derive(Debug, Deserialize, Serialize, Clone)]
pub struct Storage {
    #[serde(rename = "data-dir")]
    pub data_dir: PathBuf,

    /// File I/O FIP static provisioning: operator-declared
    /// `oracle-static-files` / `oracle-static-dirs` /
    /// `consensus-static-files` / `consensus-static-dirs` HOCON
    /// blocks that assign Rholang-level logical names to on-disk
    /// paths.  See `file_io_provisioning` for schema details,
    /// mode-string whitelist, operator-ergonomic typo detector,
    /// and size caps.  All four buckets default to empty so a
    /// node config that doesn't provision any static entries
    /// parses unchanged.  `#[serde(flatten)]` lands the four
    /// kebab-case bucket keys directly under `storage {}` instead
    /// of under an intermediate `storage.file-io-provisioning` block.
    #[serde(default, flatten)]
    pub file_io_provisioning: super::file_io_provisioning::FileIoProvisioning,

    /// CLI-only mirror of `RunOptions.oracle_static_files` /
    /// `oracle_static_dirs` / `consensus_static_files` /
    /// `consensus_static_dirs`.  `ConfigMapper::override_config_values`
    /// moves the parsed `Vec<CliStatic{File,Dir}Arg>` from `RunOptions`
    /// into these slots; `setup_node_program` threads them into
    /// `merge_and_validate` alongside `file_io_provisioning` so CLI
    /// `--*-static-{file,dir}` entries fold into the same validation
    /// pipeline as HOCON entries.  `#[serde(skip)]` keeps them off
    /// both the HOCON parse surface and any config serialization —
    /// they're transient boot-time data, not persisted config.
    #[serde(skip)]
    pub cli_oracle_static_files: Vec<CliStaticFileArg>,
    #[serde(skip)]
    pub cli_oracle_static_dirs: Vec<CliStaticDirArg>,
    #[serde(skip)]
    pub cli_consensus_static_files: Vec<CliStaticFileArg>,
    #[serde(skip)]
    pub cli_consensus_static_dirs: Vec<CliStaticDirArg>,
}

/// TLS configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TlsConf {
    #[serde(rename = "certificate-path")]
    pub certificate_path: PathBuf,
    #[serde(rename = "key-path")]
    pub key_path: PathBuf,
    #[serde(rename = "custom-certificate-location")]
    pub custom_certificate_location: bool,
    #[serde(rename = "custom-key-location")]
    pub custom_key_location: bool,
    #[serde(rename = "transport-profile", default = "default_transport_profile")]
    pub transport_profile: String,
    #[serde(rename = "crypto-backend", default = "default_crypto_backend")]
    pub crypto_backend: String,
}

pub fn default_transport_profile() -> String { TransportProfile::TRANSITIONAL.name.to_string() }

pub fn default_crypto_backend() -> String { BackendId::AwsLc.name().to_string() }

impl TlsConf {
    pub fn transport_profile(&self) -> eyre::Result<TransportProfile> {
        TransportProfile::from_name(&self.transport_profile).ok_or_else(|| {
            eyre::eyre!(
                "tls.transport-profile: unknown profile '{}'; expected one of: {}",
                self.transport_profile,
                TransportProfile::ALL
                    .iter()
                    .map(|profile| profile.name)
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
    }

    pub fn crypto_backend(&self) -> eyre::Result<BackendId> {
        BackendId::from_name(&self.crypto_backend).ok_or_else(|| {
            eyre::eyre!(
                "tls.crypto-backend: unknown backend '{}'; expected one of: {}",
                self.crypto_backend,
                BackendId::ALL
                    .iter()
                    .map(|backend| backend.name())
                    .collect::<Vec<_>>()
                    .join(", ")
            )
        })
    }

    pub fn transport_settings(&self) -> eyre::Result<(TransportProfile, BackendId)> {
        let profile = self.transport_profile()?;
        let backend = self.crypto_backend()?;
        if !tls_provider::has_transport_provider(backend) {
            return Err(eyre::eyre!(
                "tls.crypto-backend: backend '{}' has no transport provider",
                backend.name()
            ));
        }
        Ok((profile, backend))
    }
}

impl From<TlsConf> for comm::rust::transport::tls_conf::TlsConf {
    fn from(conf: TlsConf) -> Self {
        comm::rust::transport::tls_conf::TlsConf {
            certificate_path: conf.certificate_path,
            key_path: conf.key_path,
            custom_certificate_location: conf.custom_certificate_location,
            custom_key_location: conf.custom_key_location,
        }
    }
}

/// Metrics configuration. Combines reporter toggles with the (formerly
/// `kamon.conf`-resident) reporter endpoints — there is now one source of
/// truth for metrics config inside `defaults.conf`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Metrics {
    pub prometheus: bool,
    pub influxdb: bool,
    #[serde(rename = "influxdb-udp")]
    pub influxdb_udp: bool,
    pub zipkin: bool,
    pub sigar: bool,

    /// How often the metric reporters poll and emit. Drives the InfluxDB
    /// HTTP/UDP and Sigar (system-metrics) reporters.
    #[serde(
        rename = "tick-interval",
        default = "default_tick_interval",
        with = "duration_secs"
    )]
    pub tick_interval: Duration,

    /// Endpoint settings for the InfluxDB reporters (HTTP and UDP). Both
    /// reporters share the same hostname/port pair; protocol/auth/database
    /// only apply to the HTTP reporter.
    #[serde(rename = "influxdb-endpoint", default)]
    pub influxdb_endpoint: InfluxDbEndpoint,
}

fn default_tick_interval() -> Duration { Duration::from_secs(10) }

mod duration_secs {
    use std::time::Duration;

    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_u64(d.as_secs())
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        // HOCON "10 seconds" deserializes via serde as a string in some
        // setups and as a u64 in others; accept either.
        #[derive(Deserialize)]
        #[serde(untagged)]
        enum Repr {
            Secs(u64),
            Text(String),
        }
        match Repr::deserialize(d)? {
            Repr::Secs(s) => Ok(Duration::from_secs(s)),
            Repr::Text(t) => parse_duration_string(&t).map_err(serde::de::Error::custom),
        }
    }

    fn parse_duration_string(s: &str) -> Result<Duration, String> {
        let parts: Vec<&str> = s.split_whitespace().collect();
        if parts.len() != 2 {
            return Err(format!("invalid duration: {}", s));
        }
        let n: u64 = parts[0]
            .parse()
            .map_err(|_| format!("invalid number: {}", parts[0]))?;
        let mult = match parts[1].to_lowercase().as_str() {
            "second" | "seconds" | "s" => 1,
            "minute" | "minutes" | "m" => 60,
            "hour" | "hours" | "h" => 3600,
            other => return Err(format!("unknown unit: {}", other)),
        };
        Ok(Duration::from_secs(n * mult))
    }
}

/// InfluxDB reporter endpoint. Mirrors the legacy `kamon.influxdb` schema
/// fields that the Rust reporter implementations actually consume.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct InfluxDbEndpoint {
    #[serde(default)]
    pub hostname: String,
    #[serde(default)]
    pub port: u16,
    #[serde(default)]
    pub database: String,
    #[serde(default = "default_influxdb_protocol")]
    pub protocol: String,
    #[serde(default)]
    pub user: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
}

fn default_influxdb_protocol() -> String { "http".to_string() }

/// Development configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DevConf {
    pub deployer_private_key: Option<String>,
}

/// OpenAI configuration
/// Ported from Scala PR #123 - Issue #127
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OpenAIConf {
    /// Enable or disable OpenAI service functionality
    /// Priority: 1. Environment variable OPENAI_ENABLED, 2. Config, 3. Default (false)
    #[serde(default)]
    pub enabled: bool,

    /// API key used by OpenAIService
    /// Resolution: 1. OPENAI_API_KEY env, 2. OPENAI_SCALA_CLIENT_API_KEY env, 3. Config
    #[serde(rename = "api-key", default)]
    pub api_key: String,

    /// Validate API key at startup by calling a lightweight endpoint
    #[serde(rename = "validate-api-key", default = "default_validate_api_key")]
    pub validate_api_key: bool,

    /// Timeout for API key validation call in seconds
    #[serde(
        rename = "validation-timeout-sec",
        default = "default_validation_timeout_sec"
    )]
    pub validation_timeout_sec: u64,
}

fn default_validate_api_key() -> bool { true }

fn default_validation_timeout_sec() -> u64 { 15 }

impl Default for OpenAIConf {
    fn default() -> Self {
        Self {
            enabled: false,
            api_key: String::new(),
            validate_api_key: true,
            validation_timeout_sec: 15,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Profile {
    pub name: &'static str,
    /// (path, description)
    pub data_dir: (PathBuf, &'static str),
}

/// Command enumeration for CLI operations
#[derive(Debug, Clone, Subcommand)]
pub enum Command {
    /// Start RNode server
    Run(RunOptions),

    /// Generates a public/private key pair
    Keygen(KeygenOptions),

    /// View properties of the last finalized block known by Casper
    LastFinalizedBlock,

    /// Check if the given block has been finalized by Casper
    IsFinalized(IsFinalizedOptions),

    /// Starts a thin client, that will connect to existing node
    Repl,

    /// Starts a thin client that will evaluate rholang in file on a existing running node
    Eval(EvalOptions),

    /// Deploy a Rholang source file to Casper on an existing running node
    Deploy(DeployOptions),

    /// View properties of a block known by Casper
    ShowBlock(ShowBlockOptions),

    /// View list of blocks in the current Casper view
    ShowBlocks(ShowBlocksOptions),

    /// DAG in DOT format
    Vdag(VisualizeDagOptions),

    /// Machine Verifiable Dag
    Mvdag,

    /// Listen for data at the specified name
    ListenDataAtName(DataAtNameOptions),

    /// Listen for continuation at the specified name
    ListenContAtName(ContAtNameOptions),

    /// Searches for a block containing the deploy with provided id
    FindDeploy(FindDeployOptions),

    /// Force Casper to propose a block based on its accumulated deploys
    Propose(ProposeOptions),

    /// Check bond status for a validator
    BondStatus(BondStatusOptions),

    /// Get RNode status information
    Status,
}

// Accept integers (bytes) or strings like "256K", "16M", "2G".
fn de_bytes<'de, D>(deserializer: D) -> Result<u32, D::Error>
where D: serde::Deserializer<'de> {
    use serde::de::Error as _;
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum BytesIn {
        Num(u32),
        Str(String),
    }
    fn parse_bytes(s: &str) -> Option<u32> {
        byte_unit::Byte::parse_str(s, true)
            .ok()
            .map(|num| num.as_u64() as u32)
    }
    match BytesIn::deserialize(deserializer)? {
        BytesIn::Num(n) => Ok(n),
        BytesIn::Str(s) => {
            parse_bytes(&s).ok_or_else(|| D::Error::custom(format!("invalid byte size {s:?}")))
        }
    }
}

// The HOCON deserializer casts integers, so a negative or too large value
// would wrap into the u32 range; read it as i64 and check the range.
fn de_report_cache_retention<'de, D>(deserializer: D) -> Result<u32, D::Error>
where D: serde::Deserializer<'de> {
    use serde::de::Error as _;
    let value = i64::deserialize(deserializer)?;
    u32::try_from(value).map_err(|_| {
        D::Error::custom(format!(
            "report-cache-retention-blocks must be between 0 and {}, got {value}",
            u32::MAX
        ))
    })
}

#[cfg(test)]
mod transport_settings_tests {
    use super::*;

    fn parse_tls(extra: &str) -> Result<TlsConf, String> {
        let text = format!(
            r#"
            certificate-path = "/tmp/node.certificate.pem"
            key-path = "/tmp/node.key.pem"
            custom-certificate-location = false
            custom-key-location = false
            {extra}
            "#
        );
        hocon::HoconLoader::new()
            .load_str(&text)
            .map_err(|e| format!("hocon load: {e}"))?
            .resolve()
            .map_err(|e| format!("hocon resolve: {e}"))
    }

    #[test]
    fn a_file_without_the_keys_gets_the_transitional_profile_and_aws_lc() {
        let tls = parse_tls("").expect("the block parses");
        assert_eq!(tls.transport_profile, "transitional");
        assert_eq!(tls.crypto_backend, "aws-lc");
        assert_eq!(
            tls.transport_settings().expect("the defaults are valid"),
            (TransportProfile::TRANSITIONAL, BackendId::AwsLc)
        );
    }

    #[test]
    fn every_profile_name_is_accepted() {
        for profile in TransportProfile::ALL {
            let tls = parse_tls(&format!("transport-profile = {}", profile.name))
                .expect("the block parses");
            assert_eq!(tls.transport_profile().expect("a known profile"), *profile);
        }
    }

    #[test]
    fn an_unknown_profile_is_refused_with_the_valid_names() {
        let tls = parse_tls("transport-profile = quantum").expect("the block parses");
        let message = tls.transport_settings().expect_err("refused").to_string();
        assert_eq!(
            message,
            "tls.transport-profile: unknown profile 'quantum'; expected one of: classical, \
             transitional, post-quantum, cnsa2, hybrid"
        );
    }

    #[test]
    fn an_unknown_backend_is_refused_with_the_valid_names() {
        let tls = parse_tls("crypto-backend = openssl").expect("the block parses");
        let message = tls.transport_settings().expect_err("refused").to_string();
        assert_eq!(
            message,
            "tls.crypto-backend: unknown backend 'openssl'; expected one of: aws-lc, rustcrypto"
        );
    }

    #[test]
    fn a_backend_without_a_transport_provider_is_refused() {
        let tls = parse_tls("crypto-backend = rustcrypto").expect("the block parses");
        assert_eq!(
            tls.crypto_backend().expect("a known backend"),
            BackendId::RustCrypto
        );
        let message = tls.transport_settings().expect_err("refused").to_string();
        assert_eq!(
            message,
            "tls.crypto-backend: backend 'rustcrypto' has no transport provider"
        );
    }

    #[test]
    fn the_embedded_defaults_name_a_valid_profile_and_backend() {
        let defaults = include_str!("../../main/resources/defaults.conf");
        assert!(defaults.contains("transport-profile = transitional"));
        assert!(defaults.contains("crypto-backend = aws-lc"));
    }
}
