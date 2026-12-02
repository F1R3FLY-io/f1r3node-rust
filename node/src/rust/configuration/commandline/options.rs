//! Command-line options definition using clap
//!
//! This module defines all command-line arguments and subcommands for the F1r3fly node.

use std::path::PathBuf;
use std::time::Duration;

use casper::rust::util::comm::listen_at_name::Name;
use clap::builder::ValueParser;
use clap::{ArgAction, Args, Parser, Subcommand};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use humantime::parse_duration;
use shared::rust::token_amount::TokenAmount;

use super::cli_static_provisioning::{
    parse_cli_static_dir, parse_cli_static_file, CliStaticDirArg, CliStaticFileArg,
};
use super::converters::{PrivateKeyConverter, PublicKeyConverter, VecNameConverter};

pub const GRPC_INTERNAL_PORT: u16 = 40402;
pub const GRPC_EXTERNAL_PORT: u16 = 40401;

/// Parse an `i64` from CLI text, rejecting negative values.
///
/// Used for the heartbeat lag-cap flags whose downstream comparison
/// sites assume the cap is non-negative (`lag <= cap`); a negative
/// value would silently disable the corresponding code path.
fn parse_non_negative_i64(s: &str) -> Result<i64, String> {
    let v: i64 = s
        .parse()
        .map_err(|e: std::num::ParseIntError| e.to_string())?;
    if v < 0 {
        return Err(format!("value must be >= 0, got {}", v));
    }
    Ok(v)
}

fn parse_soak_observer(
    raw: &str,
) -> Result<crate::rust::configuration::model::SoakObserverConfig, String> {
    if raw.len() > crate::rust::soak_observer::MAX_CONFIG_BYTES {
        return Err("The observer configuration exceeds its size limit.".to_owned());
    }
    let config = serde_json::from_str(raw)
        .map_err(|_| "The observer configuration is invalid.".to_owned())?;
    crate::rust::soak_observer::validate_config(&config).map_err(|error| error.to_string())?;
    Ok(config)
}

/// F1r3fly node command-line interface
#[derive(Parser)]
#[command(
    name = "f1r3fly",
    version = env!("CARGO_PKG_VERSION"),
    about = "F1r3fly node | gRPC client",
    long_about = "F1r3fly node implementation with gRPC client capabilities"
)]
pub struct Options {
    /// Remote gRPC host for client calls
    #[arg(long = "grpc-host", default_value = "localhost")]
    pub grpc_host: String,

    /// Remote gRPC port for client calls
    #[arg(short = 'p', long = "grpc-port")]
    pub grpc_port: Option<u16>,

    /// Max inbound gRPC message size for client calls
    #[arg(
        short = 's',
        long = "grpc-max-recv-message-size",
        default_value = "16777216"
    )]
    pub grpc_max_recv_message_size: u32,

    /// Predefined set of defaults to use: default or docker
    #[arg(long = "profile")]
    pub profile: Option<String>,

    /// Override `logging.filter` from config. Examples: "info",
    /// "info,f1r3fly.casper=debug". `RUST_LOG`, if set, still wins.
    #[arg(long = "log-level")]
    pub log_level: Option<String>,

    /// Override `logging.format` from config. "json" (default) or "pretty"
    /// for human-readable terminal output.
    #[arg(long = "log-format", value_name = "FORMAT")]
    pub log_format: Option<String>,

    /// Override `logging.sink` from config. "stdout" (default), "file"
    /// (writes to <data-dir>/logs/node.log), or "both".
    #[arg(long = "log-sink", value_name = "SINK")]
    pub log_sink: Option<String>,

    #[command(subcommand)]
    pub subcommand: Option<OptionsSubCommand>,
}

#[derive(Subcommand, Debug, Clone)]
pub enum OptionsSubCommand {
    Run(RunOptions),
    Eval(EvalOptions),
    Repl,
    Deploy {
        phlo_limit: i64,
        #[arg(value_parser = TokenAmount::parse)]
        phlo_price: TokenAmount,
        valid_after_block: i64,
        #[arg(value_parser = ValueParser::new(PrivateKeyConverter::parse))]
        private_key: Option<PrivateKey>,
        private_key_path: Option<PathBuf>,
        location: String,
        shard_id: String,
        // Added by DR-134 (DR-66 item 2): the deploy is an owner-direct offer
        // that signs the genesis schedule of the shard.
        /// The hexadecimal genesis resource policy of the shard (the
        /// `resource-policy` of its genesis configuration). The deploy signs
        /// its schedule. Without it, the deploy signs the default resource
        /// schedule of the shipped configurations.
        #[arg(long = "resource-policy")]
        resource_policy: Option<String>,
    },
    FindDeploy {
        id: Vec<u8>,
    },
    Transfer(TransferOptions),
    WalletBalance(WalletBalanceOptions),
    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 row G9): Greg's cosign tooling is not taken, because the branch's v6.1 envelope reserves his cosigner fields 16 and 17 (F3); the CLI refuses `cosign` instead of accepting it and doing nothing. It was:
    // Cosign(CosignOptions),
    Propose(ProposeOptions),
    ShowBlock {
        hash: String,
    },
    ShowBlocks {
        depth: i32,
    },
    VisualizeDag {
        depth: i32,
        show_justification_lines: bool,
    },
    MachineVerifiableDag,
    Keygen {
        path: PathBuf,
    },
    LastFinalizedBlock,
    IsFinalized {
        hash: String,
    },
    BondStatus {
        #[arg(value_parser = ValueParser::new(PublicKeyConverter::parse))]
        public_key: PublicKey,
    },
    ContAtName {
        #[arg(value_parser = ValueParser::new(VecNameConverter::parse))]
        names: Vec<Name>,
    },
    Status,
}

/// Run subcommand - Start RNode server
#[derive(Args, Debug, Clone)]
pub struct RunOptions {
    #[arg(long = "soak-observer", value_parser = parse_soak_observer, help = "Enable the local read-only observer with a bounded JSON configuration.")]
    pub soak_observer: Option<crate::rust::configuration::model::SoakObserverConfig>,

    /// Path to the configuration file for RNode server
    #[arg(short = 'c', long = "config-file")]
    pub config_file: Option<PathBuf>,

    /// Number of threads allocated for main scheduler
    #[arg(long = "thread-pool-size", hide = true)]
    pub thread_pool_size: Option<u32>,

    /// Start a stand-alone node
    #[arg(short = 's', long = "standalone", action = ArgAction::SetTrue)]
    pub standalone: bool,

    /// Address of RNode to bootstrap from when connecting to a network
    #[arg(short = 'b', long = "bootstrap")]
    pub bootstrap: Option<String>,

    /// ID of the F1r3fly network to connect to
    #[arg(long = "network-id")]
    pub network_id: Option<String>,

    /// Make node automatically trying to propose block after new block added or new deploy received
    #[arg(long = "autopropose", action = ArgAction::SetTrue)]
    pub autopropose: bool,

    /// Use this flag to disable UPnP
    #[arg(long = "no-upnp", action = ArgAction::SetTrue)]
    pub no_upnp: bool,

    /// Host IP address changes dynamically
    #[arg(long = "dynamic-ip", action = ArgAction::SetTrue)]
    pub dynamic_ip: bool,

    /// If node has to create genesis block but no bonds file is provided, bonds file with a list of random public keys is generated
    #[arg(long = "autogen-shard-size")]
    pub autogen_shard_size: Option<u32>,

    /// Disable the node to start from Last Finalized State, instead it will start from genesis
    #[arg(long = "disable-lfs", action = ArgAction::SetTrue)]
    pub disable_lfs: bool,

    /// Address to bind F1r3fly Protocol server
    #[arg(long = "host")]
    pub host: Option<String>,

    /// Use random ports in case F1r3fly Protocol port and/or Kademlia port are not free
    #[arg(long = "use-random-ports", action = ArgAction::SetTrue)]
    pub use_random_ports: bool,

    /// Allow connections to peers with private network addresses
    #[arg(long = "allow-private-addresses", action = ArgAction::SetTrue)]
    pub allow_private_addresses: bool,

    /// Disable the node respond to export state requests
    #[arg(long = "disable-state-exporter", action = ArgAction::SetTrue)]
    pub disable_state_exporter: bool,

    /// Default timeout for network calls
    #[arg(long = "network-timeout", value_parser = ValueParser::new(parse_duration))]
    pub network_timeout: Option<Duration>,

    /// Port used for node discovery based on Kademlia algorithm
    #[arg(long = "discovery-port", default_value = "40404")]
    pub discovery_port: Option<u16>,

    /// Peer discovery interval
    #[arg(long = "discovery-lookup-interval", value_parser = ValueParser::new(parse_duration))]
    pub discovery_lookup_interval: Option<Duration>,

    /// Peer discovery cleanup interval
    #[arg(long = "discovery-cleanup-interval", value_parser = ValueParser::new(parse_duration))]
    pub discovery_cleanup_interval: Option<Duration>,

    /// Check for first connection loop interval
    #[arg(long = "discovery-init-wait-loop-interval", value_parser = ValueParser::new(parse_duration))]
    pub discovery_init_wait_loop_interval: Option<Duration>,

    /// Peer discovery heartbeat batch size
    #[arg(long = "discovery-heartbeat-batch-size")]
    pub discovery_heartbeat_batch_size: Option<u32>,

    /// Consecutive failed heartbeats before a peer is dropped
    #[arg(long = "discovery-heartbeat-failure-threshold")]
    pub discovery_heartbeat_failure_threshold: Option<u32>,

    /// gRPC port serving F1r3fly Protocol messages
    #[arg(short = 'p', long = "protocol-port", default_value = "40400")]
    pub protocol_port: Option<u16>,

    /// Maximum message size for gRPC transport server
    #[arg(long = "protocol-grpc-max-recv-message-size")]
    pub protocol_grpc_max_recv_message_size: Option<u32>,

    /// Maximum size of messages that can be received via transport layer streams
    #[arg(long = "protocol-grpc-max-recv-stream-message-size")]
    pub protocol_grpc_max_recv_stream_message_size: Option<u32>,

    /// Chunk size for streaming packets between nodes
    #[arg(long = "protocol-grpc-stream-chunk-size")]
    pub protocol_grpc_stream_chunk_size: Option<u32>,

    /// Number of connected peers picked randomly for broadcasting and streaming
    #[arg(long = "protocol-max-connections")]
    pub protocol_max_connections: Option<u32>,

    /// Number of incoming message consumers
    #[arg(long = "protocol-max-message-consumers")]
    pub protocol_max_message_consumers: Option<u32>,

    /// Path to private key for TLS
    #[arg(short = 'k', long = "tls-key-path")]
    pub tls_key_path: Option<PathBuf>,

    /// Path to X.509 certificate for TLS
    #[arg(long = "tls-certificate-path")]
    pub tls_certificate_path: Option<PathBuf>,

    /// Address to bind API servers
    #[arg(long = "api-host")]
    pub api_host: Option<String>,

    /// Port for external gRPC API
    #[arg(short = 'e', long = "api-port-grpc-external", default_value = "40401")]
    pub api_port_grpc_external: Option<u16>,

    /// Port for internal gRPC API
    #[arg(short = 'i', long = "api-port-grpc-internal", default_value = "40402")]
    pub api_port_grpc_internal: Option<u16>,

    /// Maximum message size for gRPC API server
    #[arg(long = "api-grpc-max-recv-message-size")]
    pub api_grpc_max_recv_message_size: Option<u32>,

    /// Port for HTTP services
    #[arg(long = "api-port-http", default_value = "40403")]
    pub api_port_http: Option<u16>,

    /// Port for admin HTTP services
    #[arg(short = 'a', long = "api-port-admin-http", default_value = "40405")]
    pub api_port_admin_http: Option<u16>,

    /// The max block numbers you can acquire from api
    #[arg(long = "api-max-blocks-limit")]
    pub api_max_blocks_limit: Option<u32>,

    /// Use this flag to enable reporting endpoints
    #[arg(long = "api-enable-reporting", action = ArgAction::SetTrue)]
    pub api_enable_reporting: bool,

    /// Concurrent exploratory queries admitted before further ones are rejected
    #[arg(long = "api-exploratory-deploy-max-concurrent")]
    pub api_exploratory_deploy_max_concurrent: Option<usize>,

    /// Maximum phlogiston available to one exploratory query
    #[arg(long = "api-exploratory-deploy-phlo-limit")]
    pub api_exploratory_deploy_phlo_limit: Option<i64>,

    /// Best-effort deadline for one exploratory query
    #[arg(
        long = "api-exploratory-deploy-execution-timeout",
        value_parser = ValueParser::new(parse_duration)
    )]
    pub api_exploratory_deploy_execution_timeout: Option<Duration>,

    /// Sets a custom keepalive time
    #[arg(long = "api-keep-alive-time", value_parser = ValueParser::new(parse_duration))]
    pub api_keep_alive_time: Option<Duration>,

    /// Sets a custom keepalive timeout
    #[arg(long = "api-keep-alive-timeout", value_parser = ValueParser::new(parse_duration))]
    pub api_keep_alive_timeout: Option<Duration>,

    /// TCP-level SO_KEEPALIVE idle duration for accepted API sockets
    #[arg(long = "api-tcp-keepalive-time", value_parser = ValueParser::new(parse_duration))]
    pub api_tcp_keepalive_time: Option<Duration>,

    /// Sets the deadline applied to every request handler
    #[arg(long = "api-request-timeout", value_parser = ValueParser::new(parse_duration))]
    pub api_request_timeout: Option<Duration>,

    /// Sets a custom max connection age
    #[arg(long = "api-max-connection-age", value_parser = ValueParser::new(parse_duration))]
    pub api_max_connection_age: Option<Duration>,

    /// Sets a custom grace time for the graceful connection termination
    #[arg(long = "api-max-connection-age-grace", value_parser = ValueParser::new(parse_duration))]
    pub api_max_connection_age_grace: Option<Duration>,

    /// Path to data directory
    #[arg(long = "data-dir")]
    pub data_dir: Option<PathBuf>,

    /// Name of the shard this node is connected to
    #[arg(long = "shard-name")]
    pub shard_name: Option<String>,

    /// Float value representing that the node tolerates up to fault-tolerance-threshold fraction of the total weight to equivocate
    #[arg(long = "fault-tolerance-threshold")]
    pub fault_tolerance_threshold: Option<f32>,

    /// Base16 encoding of the public key to use for signing a proposed blocks
    #[arg(long = "validator-public-key")]
    pub validator_public_key: Option<String>,

    /// Base16 encoding of the private key to use for signing a proposed blocks
    #[arg(long = "validator-private-key", hide = true)]
    pub validator_private_key: Option<String>,

    /// Path to the base16 encoded private key to use for signing a proposed blocks
    #[arg(long = "validator-private-key-path")]
    pub validator_private_key_path: Option<PathBuf>,

    /// Interval of the engine tick that runs until casper is initialized
    #[arg(long = "casper-loop-interval", value_parser = ValueParser::new(parse_duration))]
    pub casper_loop_interval: Option<Duration>,

    /// Finalization is called every `n` blocks
    #[arg(long = "finalization-rate")]
    pub finalization_rate: Option<i32>,

    /// Maximum number of block parents
    #[arg(long = "max-number-of-parents")]
    pub max_number_of_parents: Option<i32>,

    /// Maximum depth of block parents
    #[arg(long = "max-parent-depth")]
    pub max_parent_depth: Option<i32>,

    /// Node will request for fork choice tips if the latest FCT is more then forkChoiceStaleThreshold old
    #[arg(long = "fork-choice-stale-threshold", value_parser = ValueParser::new(parse_duration))]
    pub fork_choice_stale_threshold: Option<Duration>,

    /// Interval for check if fork choice tip is stale
    #[arg(long = "fork-choice-check-if-stale-interval", value_parser = ValueParser::new(parse_duration))]
    pub fork_choice_check_if_stale_interval: Option<Duration>,

    /// Float value representing that the node waits until at least synchrony-constraint-threshold fraction of the validators proposed at least one block
    #[arg(long = "synchrony-constraint-threshold")]
    pub synchrony_constraint_threshold: Option<f32>,

    /// Enable the finalized-baseline rescue path that lets a proposer bypass
    /// the synchrony-constraint threshold check when the LFB is recent. Set
    /// to `false` to exercise the pure rejection path in tests.
    #[arg(long = "synchrony-finalized-baseline-enabled")]
    pub synchrony_finalized_baseline_enabled: Option<bool>,

    /// Maximum block-height distance from the LFB at which the
    /// finalized-baseline rescue path may bypass the synchrony-constraint
    /// threshold. Beyond this distance the rescue does not apply.
    #[arg(long = "synchrony-finalized-baseline-max-distance")]
    pub synchrony_finalized_baseline_max_distance: Option<u64>,

    /// Long value representing how far ahead of the last finalized block the node is allowed to propose
    #[arg(long = "height-constraint-threshold")]
    pub height_constraint_threshold: Option<i64>,

    /// Hard cap on user deploys per block. The adaptive deploy cap
    /// adjusts within this ceiling. Higher values let one block absorb
    /// more submission and reduce the proposed-block-per-deploy ratio
    /// under sustained load.
    #[arg(long = "max-user-deploys-per-block")]
    pub max_user_deploys_per_block: Option<u32>,

    /// Fair round robin dispatcher individual peer packet queue size
    #[arg(long = "frrd-max-peer-queue-size")]
    pub frrd_max_peer_queue_size: Option<u32>,

    /// Fair round robin dispatcher give up and try next peer after skipped packets
    #[arg(long = "frrd-give-up-after-skipped")]
    pub frrd_give_up_after_skipped: Option<u32>,

    /// Fair round robin dispatcher drop inactive peer after round robin rounds
    #[arg(long = "frrd-drop-peer-after-retries")]
    pub frrd_drop_peer_after_retries: Option<u32>,

    /// Plain text file consisting of lines of the form `<pk> <stake>`, which defines the bond amounts for each validator at genesis
    #[arg(long = "bonds-file")]
    pub bonds_file: Option<String>,

    /// Plain text file consisting of lines of the form `<algorithm> <pk> <balance>`, which defines the wallets that exist at genesis
    #[arg(long = "wallets-file")]
    pub wallets_file: Option<String>,

    /// Minimum bond accepted by the PoS contract in the genesis block
    #[arg(long = "bond-minimum", value_parser = TokenAmount::parse)]
    pub bond_minimum: Option<TokenAmount>,

    /// Configure genesis blockNumber for hard fork
    #[arg(long = "genesis-block-number")]
    pub genesis_block_number: Option<i64>,

    /// Maximum bond accepted by the PoS contract in the genesis block
    #[arg(long = "bond-maximum", value_parser = TokenAmount::parse)]
    pub bond_maximum: Option<TokenAmount>,

    /// The length of the validation epoch in blocks
    #[arg(long = "epoch-length")]
    pub epoch_length: Option<i32>,

    /// The length of the quarantine time in blocks
    #[arg(long = "quarantine-length")]
    pub quarantine_length: Option<i32>,

    /// The number of the active validators
    #[arg(long = "number-of-active-validators")]
    pub number_of_active_validators: Option<u32>,

    /// Full display name of the native token. Baked into the TokenMetadata
    /// Rholang contract at genesis and exposed via /api/status. Must be
    /// non-empty, non-whitespace. Immutable after genesis.
    #[arg(long = "native-token-name")]
    pub native_token_name: Option<String>,

    /// Ticker symbol of the native token (e.g. "F1R3"). Same immutability
    /// rules as `--native-token-name`. Must be non-empty, non-whitespace.
    #[arg(long = "native-token-symbol")]
    pub native_token_symbol: Option<String>,

    /// Number of decimal places used to display the native token
    /// (1 token = 10^decimals dust). Accepts 0-18; values above 18 are
    /// rejected because they exceed IEEE-754 double safe-integer range
    /// (breaks JavaScript-based clients) and are not used by any major
    /// blockchain in practice (ETH=18, BTC=8, SOL=9, ATOM=6, DOT=10).
    #[arg(long = "native-token-decimals", value_parser = clap::value_parser!(u32).range(0..=18))]
    pub native_token_decimals: Option<u32>,

    /// Number of signatures from bonded validators required for Ceremony Master to approve the genesis block
    #[arg(long = "required-signatures")]
    pub required_signatures: Option<i32>,

    /// Each `approve-interval` Ceremony Master (CM) checks if it have gathered enough signatures to approve the genesis block
    #[arg(long = "approve-interval", value_parser = ValueParser::new(parse_duration))]
    pub approve_interval: Option<Duration>,

    /// Time window in which BlockApproval messages will be accumulated before checking conditions
    #[arg(long = "approve-duration", value_parser = ValueParser::new(parse_duration))]
    pub approve_duration: Option<Duration>,

    /// Start a node as a genesis validator
    #[arg(long = "genesis-validator", action = ArgAction::SetTrue)]
    pub genesis_validator: bool,

    /// Enable the Prometheus metrics reporter
    #[arg(long = "prometheus", action = ArgAction::SetTrue)]
    pub prometheus: bool,

    /// Enable the InfluxDB metrics reporter
    #[arg(long = "influxdb", action = ArgAction::SetTrue)]
    pub influxdb: bool,

    /// Enable the InfluxDB UDP metrics reporter
    #[arg(long = "influxdb-udp", action = ArgAction::SetTrue)]
    pub influxdb_udp: bool,

    /// Enable the Zipkin span reporter
    #[arg(long = "zipkin", action = ArgAction::SetTrue)]
    pub zipkin: bool,

    /// Enable Sigar host system metrics
    #[arg(long = "sigar", action = ArgAction::SetTrue)]
    pub sigar: bool,

    /// Timestamp for the deploys
    #[arg(long = "deploy-timestamp")]
    pub deploy_timestamp: Option<u64>,

    /// Enable all developer tools
    #[arg(long = "dev-mode", action = ArgAction::SetTrue)]
    pub dev_mode: bool,

    /// Private key for dummy deploys
    #[arg(long = "deployer-private-key")]
    pub deployer_private_key: Option<String>,

    /// MinPhloPrice
    #[arg(long = "min-phlo-price")]
    #[arg(value_parser = TokenAmount::parse)]
    pub min_phlo_price: Option<TokenAmount>,

    /// Maximum phlo limit a deploy may declare; written into genesis
    #[arg(long = "max-phlo-limit")]
    #[arg(value_parser = clap::value_parser!(i64).range(1..))]
    pub max_phlo_limit: Option<i64>,

    /// Enable ceremony master mode (creates genesis block if none found)
    #[arg(long = "ceremony-master-mode", action = ArgAction::SetTrue)]
    pub ceremony_master_mode: bool,

    /// Enable mergeable channel garbage collection
    #[arg(long = "enable-mergeable-channel-gc", action = ArgAction::SetTrue)]
    pub enable_mergeable_channel_gc: bool,

    /// Disable mergeable channel garbage collection.
    /// Takes precedence over --enable-mergeable-channel-gc if both are provided.
    #[arg(long = "disable-mergeable-channel-gc", action = ArgAction::SetTrue)]
    pub disable_mergeable_channel_gc: bool,

    /// Delete old finalized block bodies that no honest validator can still
    /// cite. Piggybacks on the mergeable-channel GC pass; has no effect when
    /// mergeable-channel GC is disabled.
    #[arg(long = "enable-block-store-gc", action = ArgAction::SetTrue)]
    pub enable_block_store_gc: bool,

    /// Disable block-store garbage collection.
    /// Takes precedence over --enable-block-store-gc if both are provided.
    #[arg(long = "disable-block-store-gc", action = ArgAction::SetTrue)]
    pub disable_block_store_gc: bool,

    /// Enable heartbeat block proposing for liveness
    #[arg(long = "heartbeat-enabled", action = ArgAction::SetTrue)]
    pub heartbeat_enabled: bool,

    /// Disable heartbeat block proposing for liveness.
    /// Takes precedence over --heartbeat-enabled if both are provided.
    #[arg(long = "heartbeat-disabled", action = ArgAction::SetTrue)]
    pub heartbeat_disabled: bool,

    /// Heartbeat check interval - how often to check if heartbeat is needed
    #[arg(long = "heartbeat-check-interval", value_parser = ValueParser::new(parse_duration))]
    pub heartbeat_check_interval: Option<Duration>,

    /// Maximum age of last finalized block before triggering heartbeat
    #[arg(long = "heartbeat-max-lfb-age", value_parser = ValueParser::new(parse_duration))]
    pub heartbeat_max_lfb_age: Option<Duration>,

    /// Minimum time between heartbeat self-proposals on the same validator.
    /// Tightens proposer cadence when lowered; raises empty-block churn risk
    /// under low load. Tune for stress tests that need higher block rates.
    #[arg(long = "heartbeat-self-propose-cooldown", value_parser = ValueParser::new(parse_duration))]
    pub heartbeat_self_propose_cooldown: Option<Duration>,

    /// Minimum age of LFB/frontier before stale-recovery, leader-recovery,
    /// and pending-deploy backstop are allowed to fire. Debounces empty-block
    /// churn when the cluster is healthy.
    #[arg(long = "heartbeat-stale-recovery-min-interval", value_parser = ValueParser::new(parse_duration))]
    pub heartbeat_stale_recovery_min_interval: Option<Duration>,

    /// When pending deploys land, opens a grace window during which lag caps
    /// relax to advanced.deploy-recovery-max-lag and self-propose-cooldown
    /// is bypassable. Burst-tolerance budget.
    #[arg(long = "heartbeat-deploy-finalization-grace", value_parser = ValueParser::new(parse_duration))]
    pub heartbeat_deploy_finalization_grace: Option<Duration>,

    /// EXPERIMENTAL: when this validator is already ahead of LFB, blocks of
    /// lag tolerated before "frontier-follow" proposing is throttled.
    /// Must be >= 0; negative values are rejected at parse time.
    #[arg(
        long = "heartbeat-advanced-frontier-chase-max-lag",
        value_parser = ValueParser::new(parse_non_negative_i64),
        hide_short_help = true
    )]
    pub heartbeat_advanced_frontier_chase_max_lag: Option<i64>,

    /// EXPERIMENTAL: if validator has pending deploys but is > N blocks
    /// ahead of LFB, suppress pending-deploy proposing. Lower → harder
    /// load-relief valve. Must be >= 0; negative values are rejected.
    #[arg(
        long = "heartbeat-advanced-pending-deploy-max-lag",
        value_parser = ValueParser::new(parse_non_negative_i64),
        hide_short_help = true
    )]
    pub heartbeat_advanced_pending_deploy_max_lag: Option<i64>,

    /// EXPERIMENTAL: during an active deploy-finalization grace window,
    /// the lag cap widens to this value. The "absolute safe lag during
    /// recovery" ceiling. Should be >= heartbeat-advanced-pending-deploy-
    /// max-lag to take effect; values below collapse to the pending
    /// floor and the knob has no effect. Must be >= 0.
    #[arg(
        long = "heartbeat-advanced-deploy-recovery-max-lag",
        value_parser = ValueParser::new(parse_non_negative_i64),
        hide_short_help = true
    )]
    pub heartbeat_advanced_deploy_recovery_max_lag: Option<i64>,

    #[arg(
        long = "heartbeat-advanced-empty-frontier-max-unfinalized-blocks",
        value_parser = ValueParser::new(parse_non_negative_i64),
        hide_short_help = true
    )]
    pub heartbeat_advanced_empty_frontier_max_unfinalized_blocks: Option<i64>,

    /// Oracle-bucket static-provisioning file entry.  Repeatable.
    /// Value syntax: `<logical-name>=<value>`, where `<value>` is
    /// a JSON string (bare path, defaults to mode `"r"`) or a JSON
    /// object `{"path":"...","mode":"r|r+|w|w+|a|a+"}`.
    #[arg(
        long = "oracle-static-file",
        value_name = "NAME=VALUE",
        action = ArgAction::Append,
        value_parser = ValueParser::new(parse_cli_static_file),
    )]
    pub oracle_static_files: Vec<CliStaticFileArg>,

    /// Oracle-bucket static-provisioning dir entry.  Repeatable.
    /// CLI default dir mode is `"r+"` (interactive opt-in to r/w);
    /// use object form to select `"r"` for read-only.
    #[arg(
        long = "oracle-static-dir",
        value_name = "NAME=VALUE",
        action = ArgAction::Append,
        value_parser = ValueParser::new(parse_cli_static_dir),
    )]
    pub oracle_static_dirs: Vec<CliStaticDirArg>,

    /// Consensus-bucket static-provisioning file entry.  Repeatable.
    /// Same syntax as `--oracle-static-file`.
    #[arg(
        long = "consensus-static-file",
        value_name = "NAME=VALUE",
        action = ArgAction::Append,
        value_parser = ValueParser::new(parse_cli_static_file),
    )]
    pub consensus_static_files: Vec<CliStaticFileArg>,

    /// Consensus-bucket static-provisioning dir entry.  Repeatable.
    /// Same syntax as `--oracle-static-dir`.
    #[arg(
        long = "consensus-static-dir",
        value_name = "NAME=VALUE",
        action = ArgAction::Append,
        value_parser = ValueParser::new(parse_cli_static_dir),
    )]
    pub consensus_static_dirs: Vec<CliStaticDirArg>,
}

/// Keygen subcommand - Generates a public/private key pair
#[derive(Args, Debug, Clone)]
pub struct KeygenOptions {
    /// Folder to save keyfiles
    #[arg(default_value = "./")]
    pub location: PathBuf,
}

/// Eval subcommand - Starts a thin client that will evaluate rholang in file on a existing running node
#[derive(Args, Debug, Clone)]
pub struct EvalOptions {
    /// Rholang files to evaluate
    pub file_names: Vec<String>,

    /// Print only unmatched sends
    #[arg(long = "print-unmatched-sends-only")]
    pub print_unmatched_sends_only: bool,

    /// Language to use
    #[arg(long = "language", default_value = "rholang")]
    pub language: String,
}

/// Deploy subcommand - Deploy a Rholang source file to Casper on an existing running node
#[derive(Args, Debug, Clone)]
pub struct DeployOptions {
    /// The amount of phlo to use for the transaction
    #[arg(long = "phlo-limit")]
    pub phlo_limit: u64,

    /// The price of phlo for this transaction in units dust/phlo
    #[arg(long = "phlo-price")]
    #[arg(value_parser = TokenAmount::parse)]
    pub phlo_price: TokenAmount,

    /// Set this value to one less than the current block height
    #[arg(long = "valid-after-block-number")]
    pub valid_after_block_number: Option<u64>,

    /// The deployer's secp256k1 private key encoded as Base16
    #[arg(long = "private-key")]
    pub private_key: Option<String>,

    /// The deployer's file with encrypted private key
    #[arg(long = "private-key-path")]
    pub private_key_path: Option<PathBuf>,

    /// The name of the shard
    #[arg(long = "shard-id", default_value = "")]
    pub shard_id: String,

    /// Location of the Rholang file to deploy
    pub location: String,
}

#[derive(Args, Debug, Clone)]
pub struct TransferOptions {
    #[arg(long = "to", help = "REV address of the payee")]
    pub to: String,

    #[arg(
        long = "amount",
        help = "Amount of REV to transfer, in its smallest unit"
    )]
    pub amount: i64,

    #[arg(long = "phlo-limit", help = "Most phlo the transfer deploy may spend")]
    pub phlo_limit: i64,

    #[arg(long = "phlo-price", help = "REV paid per phlo")]
    pub phlo_price: TokenAmount,

    #[arg(
        long = "valid-after-block-number",
        default_value_t = 0,
        help = "Block number after which the deploy is valid"
    )]
    pub valid_after_block_number: i64,

    #[arg(
        long = "private-key",
        value_parser = ValueParser::new(PrivateKeyConverter::parse),
        help = "The payer's secp256k1 private key encoded as Base16"
    )]
    pub private_key: Option<PrivateKey>,

    #[arg(
        long = "private-key-path",
        help = "File with the payer's encrypted private key"
    )]
    pub private_key_path: Option<PathBuf>,

    #[arg(long = "shard-id", default_value = "", help = "The name of the shard")]
    pub shard_id: String,
}

// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 row G9): Greg's cosign tooling is not taken, because the branch's v6.1 envelope reserves his cosigner fields 16 and 17 (F3); the CLI refuses `cosign` instead of accepting it and doing nothing. It was:
// #[derive(Args, Debug, Clone)]
// pub struct CosignOptions {
//     #[command(subcommand)]
//     pub action: CosignAction,
// }
//
// #[derive(Subcommand, Debug, Clone)]
// pub enum CosignAction {
//     /// Sign a deploy as its deployer and write it to an envelope file
//     Prepare {
//         #[arg(long = "phlo-limit", help = "Most phlo the deploy may spend")]
//         phlo_limit: i64,
//
//         #[arg(long = "phlo-price", help = "REV paid per phlo")]
//         phlo_price: TokenAmount,
//
//         #[arg(
//             long = "valid-after-block-number",
//             default_value_t = 0,
//             help = "Block number after which the deploy is valid"
//         )]
//         valid_after_block_number: i64,
//
//         #[arg(
//             long = "private-key",
//             value_parser = ValueParser::new(PrivateKeyConverter::parse),
//             help = "The deployer's secp256k1 private key encoded as Base16"
//         )]
//         private_key: Option<PrivateKey>,
//
//         #[arg(
//             long = "private-key-path",
//             help = "File with the deployer's encrypted private key"
//         )]
//         private_key_path: Option<PathBuf>,
//
//         #[arg(long = "shard-id", default_value = "", help = "The name of the shard")]
//         shard_id: String,
//
//         #[arg(
//             long = "cosigner",
//             help = "A required cosigner's public key encoded as Base16 (repeat for each cosigner, in order)"
//         )]
//         cosigners: Vec<String>,
//
//         #[arg(long = "envelope", help = "Envelope file to write")]
//         envelope: String,
//
//         /// Location of the Rholang file to deploy
//         location: String,
//     },
//     /// Add a cosignature to an envelope file
//     Sign {
//         #[arg(long = "envelope", help = "Envelope file to cosign in place")]
//         envelope: String,
//
//         #[arg(
//             long = "private-key",
//             value_parser = ValueParser::new(PrivateKeyConverter::parse),
//             help = "The cosigner's secp256k1 private key encoded as Base16"
//         )]
//         private_key: Option<PrivateKey>,
//
//         #[arg(
//             long = "private-key-path",
//             help = "File with the cosigner's encrypted private key"
//         )]
//         private_key_path: Option<PathBuf>,
//     },
//     /// Submit a cosigned envelope file
//     Submit {
//         #[arg(long = "envelope", help = "Envelope file to submit")]
//         envelope: String,
//     },
// }

#[derive(Args, Debug, Clone)]
pub struct WalletBalanceOptions {
    #[arg(long = "address", help = "REV address of the wallet")]
    pub address: String,

    #[arg(
        long = "block-hash",
        help = "Block whose post-state is read; the last finalized block if absent"
    )]
    pub block_hash: Option<String>,
}

/// Show block subcommand - View properties of a block known by Casper
#[derive(Args, Debug, Clone)]
pub struct ShowBlockOptions {
    /// The hash value of the block
    pub hash: String,
}

/// Show blocks subcommand - View list of blocks in the current Casper view
#[derive(Args, Debug, Clone)]
pub struct ShowBlocksOptions {
    /// Lists blocks to the given depth in terms of block height
    #[arg(long = "depth")]
    pub depth: Option<u32>,
}

/// Visualize DAG subcommand - DAG in DOT format
#[derive(Args, Debug, Clone)]
pub struct VisualizeDagOptions {
    /// Depth in terms of block height
    #[arg(long = "depth")]
    pub depth: Option<u32>,

    /// If justification lines should be shown
    #[arg(long = "show-justification-lines")]
    pub show_justification_lines: bool,
}

/// Is finalized subcommand - Check if the given block has been finalized by Casper
#[derive(Args, Debug, Clone)]
pub struct IsFinalizedOptions {
    /// The hash value of the block to check
    pub hash: String,
}

/// Bond status subcommand - Check bond status for a validator
#[derive(Args, Debug, Clone)]
pub struct BondStatusOptions {
    /// Base16 encoding of the public key to check for bond status
    pub validator_public_key: String,
}

/// Data at name subcommand - Listen for data at the specified name
#[derive(Args, Debug, Clone)]
pub struct DataAtNameOptions {
    /// Type of the specified name
    #[arg(short = 't', long = "type")]
    pub type_of_name: String,

    /// Rholang name
    #[arg(short = 'c', long = "content")]
    pub content: String,
}

/// Cont at name subcommand - Listen for continuation at the specified name
#[derive(Args, Debug, Clone)]
pub struct ContAtNameOptions {
    /// Type of the specified name
    #[arg(short = 't', long = "type")]
    pub type_of_name: String,

    /// Rholang names
    #[arg(short = 'c', long = "content")]
    pub content: Vec<String>,
}

/// Find deploy subcommand - Searches for a block containing the deploy with provided id
#[derive(Args, Debug, Clone)]
pub struct FindDeployOptions {
    /// Id of the deploy
    #[arg(long = "deploy-id")]
    pub deploy_id: String,
}

/// Propose subcommand - Force Casper to propose a block based on its accumulated deploys
#[derive(Args, Debug, Clone)]
pub struct ProposeOptions {
    /// Print unmatched sends
    #[arg(long = "print-unmatched-sends")]
    pub print_unmatched_sends: bool,
}

#[cfg(test)]
mod native_token_clap_tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn rejects_negative_decimals() {
        let err = Options::try_parse_from(["f1r3fly", "run", "--native-token-decimals=-1"])
            .err()
            .expect("negative decimals should fail clap parse");
        let msg = err.to_string();
        assert!(
            msg.contains("--native-token-decimals") || msg.contains("-1"),
            "unexpected error: {msg}"
        );
    }

    #[test]
    fn rejects_decimals_above_clap_range() {
        let err = Options::try_parse_from(["f1r3fly", "run", "--native-token-decimals=19"])
            .err()
            .expect("decimals above 18 should fail clap range");
        let msg = err.to_string();
        assert!(
            msg.contains("--native-token-decimals") || msg.contains("19"),
            "unexpected error: {msg}"
        );
    }

    #[test]
    fn accepts_decimals_at_max() {
        let res = Options::try_parse_from(["f1r3fly", "run", "--native-token-decimals=18"]);
        assert!(res.is_ok(), "decimals=18 should parse cleanly");
    }
}

#[cfg(test)]
mod static_provisioning_clap_tests {
    use std::path::PathBuf;

    use clap::Parser;

    use super::*;
    use crate::rust::configuration::commandline::options::OptionsSubCommand;

    fn run_opts(args: &[&str]) -> RunOptions {
        let mut full = vec!["f1r3fly", "run"];
        full.extend_from_slice(args);
        let opts = Options::try_parse_from(full).expect("clap parse must succeed");
        match opts.subcommand {
            Some(OptionsSubCommand::Run(r)) => r,
            _ => panic!("expected Run subcommand"),
        }
    }

    #[test]
    fn single_oracle_static_file_parses() {
        let r = run_opts(&[r#"--oracle-static-file=cfg=/etc/cfg.json"#]);
        assert_eq!(r.oracle_static_files.len(), 1);
        assert_eq!(r.oracle_static_files[0].logical_name, "cfg");
        assert_eq!(
            r.oracle_static_files[0].entry.path,
            PathBuf::from("/etc/cfg.json")
        );
        assert_eq!(r.oracle_static_files[0].entry.mode, "r");
    }

    #[test]
    fn repeated_oracle_static_file_flags_accumulate() {
        let r = run_opts(&[
            "--oracle-static-file",
            "a=/etc/a.json",
            "--oracle-static-file",
            "b=/etc/b.json",
        ]);
        assert_eq!(r.oracle_static_files.len(), 2);
    }

    /// CLI dir default mode is `"r+"` (interactive opt-in to r/w).
    /// Diverges from config default `"r"` per spec §1252.
    #[test]
    fn oracle_static_dir_bare_defaults_to_rplus() {
        let r = run_opts(&[r#"--oracle-static-dir=logs/=/var/log/rnode"#]);
        assert_eq!(r.oracle_static_dirs.len(), 1);
        assert_eq!(r.oracle_static_dirs[0].entry.mode, "r+");
    }

    #[test]
    fn all_four_flags_populate_separate_buckets() {
        let r = run_opts(&[
            "--oracle-static-file",
            "of=/x/of",
            "--oracle-static-dir",
            "od=/x/od",
            "--consensus-static-file",
            "cf=/x/cf",
            "--consensus-static-dir",
            "cd=/x/cd",
        ]);
        assert_eq!(r.oracle_static_files.len(), 1);
        assert_eq!(r.oracle_static_dirs.len(), 1);
        assert_eq!(r.consensus_static_files.len(), 1);
        assert_eq!(r.consensus_static_dirs.len(), 1);
    }

    #[test]
    fn clap_surfaces_parse_errors() {
        let result = Options::try_parse_from([
            "f1r3fly",
            "run",
            "--oracle-static-file",
            "cfg=relative/path",
        ]);
        let msg = match result {
            Err(e) => e.to_string(),
            Ok(_) => panic!("relative path must fail"),
        };
        assert!(
            msg.contains("not absolute"),
            "clap must surface the parser's error; got {msg}"
        );
    }
}

#[cfg(test)]
mod wallet_clap_tests {
    use clap::Parser;

    use super::*;

    const KEY: &str = "5a0bde2f5857124b1379c78535b07a278e3b9cefbcacc02e62ab3294c02765a1";

    #[test]
    fn transfer_parses_named_flags() {
        let opts = Options::try_parse_from([
            "f1r3fly",
            "transfer",
            "--to",
            "1111gW5kkGxHg7xDg6dRkZx2f7qxTizJzaCH9VEM1oJKWRvSX9Sk5",
            "--amount",
            "100",
            "--phlo-limit",
            "100000",
            "--phlo-price",
            "1",
            "--private-key",
            KEY,
            "--shard-id",
            "root",
        ])
        .expect("clap parse must succeed");
        let Some(OptionsSubCommand::Transfer(t)) = opts.subcommand else {
            panic!("expected Transfer subcommand");
        };
        assert_eq!(
            t.to,
            "1111gW5kkGxHg7xDg6dRkZx2f7qxTizJzaCH9VEM1oJKWRvSX9Sk5"
        );
        assert_eq!(
            (t.amount, t.phlo_limit, t.phlo_price),
            (100, 100000, 1.into())
        );
        assert_eq!(t.valid_after_block_number, 0);
        assert!(t.private_key.is_some());
        assert_eq!(t.shard_id, "root");
    }

    #[test]
    fn transfer_requires_a_payee_and_an_amount() {
        let missing = Options::try_parse_from(["f1r3fly", "transfer", "--amount", "1"]);
        assert!(missing.is_err());
    }

    #[test]
    fn wallet_balance_parses() {
        let opts = Options::try_parse_from(["f1r3fly", "wallet-balance", "--address", "abc"])
            .expect("clap parse must succeed");
        let Some(OptionsSubCommand::WalletBalance(q)) = opts.subcommand else {
            panic!("expected WalletBalance subcommand");
        };
        assert_eq!(q.address, "abc");
        assert!(q.block_hash.is_none());
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 row G9): Greg's cosign tooling is not taken, because the branch's v6.1 envelope reserves his cosigner fields 16 and 17 (F3); the CLI refuses `cosign` instead of accepting it and doing nothing. It was:
    // #[test]
    // fn cosign_prepare_sign_and_submit_parse() {
    //     let opts = Options::try_parse_from([
    //         "f1r3fly",
    //         "cosign",
    //         "prepare",
    //         "--phlo-limit",
    //         "1000",
    //         "--phlo-price",
    //         "2",
    //         "--private-key",
    //         KEY,
    //         "--cosigner",
    //         "04aa",
    //         "--cosigner",
    //         "04bb",
    //         "--envelope",
    //         "e.hex",
    //         "deploy.rho",
    //     ])
    //     .expect("clap parse must succeed");
    //     let Some(OptionsSubCommand::Cosign(c)) = opts.subcommand else {
    //         panic!("expected Cosign subcommand");
    //     };
    //     let CosignAction::Prepare {
    //         phlo_limit,
    //         phlo_price,
    //         envelope,
    //         location,
    //         cosigners,
    //         ..
    //     } = c.action
    //     else {
    //         panic!("expected prepare");
    //     };
    //     assert_eq!((phlo_limit, phlo_price), (1000, 2.into()));
    //     assert_eq!(cosigners, vec!["04aa".to_string(), "04bb".to_string()]);
    //     assert_eq!(
    //         (envelope.as_str(), location.as_str()),
    //         ("e.hex", "deploy.rho")
    //     );
    //
    //     let opts = Options::try_parse_from([
    //         "f1r3fly",
    //         "cosign",
    //         "sign",
    //         "--envelope",
    //         "e.hex",
    //         "--private-key",
    //         KEY,
    //     ])
    //     .expect("clap parse must succeed");
    //     assert!(matches!(
    //         opts.subcommand,
    //         Some(OptionsSubCommand::Cosign(CosignOptions {
    //             action: CosignAction::Sign { .. }
    //         }))
    //     ));
    //
    //     let opts = Options::try_parse_from(["f1r3fly", "cosign", "submit", "--envelope", "e.hex"])
    //         .expect("clap parse must succeed");
    //     assert!(matches!(
    //         opts.subcommand,
    //         Some(OptionsSubCommand::Cosign(CosignOptions {
    //             action: CosignAction::Submit { .. }
    //         }))
    //     ));
    // }

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 4, A4 row G9): the CLI refuses `cosign`.
    #[test]
    fn cosign_is_refused() {
        for args in [
            &["f1r3fly", "cosign", "submit", "--envelope", "e.hex"][..],
            &["f1r3fly", "cosign", "sign", "--envelope", "e.hex"][..],
        ] {
            assert!(Options::try_parse_from(args).is_err());
        }
    }
}
