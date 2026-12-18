use std::path::PathBuf;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use shared::rust::token_amount::TokenAmount;

use crate::rust::genesis::contracts::proof_of_stake::LeakyBucketGenesis;

/// Casper configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CasperConf {
    #[serde(rename = "fault-tolerance-threshold")]
    pub fault_tolerance_threshold: f32,

    #[serde(rename = "validator-public-key")]
    pub validator_public_key: Option<String>,
    #[serde(rename = "validator-private-key")]
    pub validator_private_key: Option<String>,
    #[serde(rename = "validator-private-key-path")]
    pub validator_private_key_path: Option<PathBuf>,
    /// File holding the last block the validator key signed. Required with a
    /// validator key; keep it off the data volume, so losing or rolling back
    /// that volume cannot also lose what the key signed.
    #[serde(rename = "signing-record-path", default)]
    pub signing_record_path: Option<PathBuf>,

    #[serde(rename = "shard-name")]
    pub shard_name: String,
    /// The shard's genesis block hash, in hex: the chain identity this node
    /// holds from startup, instead of learning it from a peer.
    #[serde(rename = "genesis-block-hash", default)]
    pub genesis_block_hash: Option<String>,
    #[serde(rename = "parent-shard-id")]
    pub parent_shard_id: String,

    #[serde(rename = "casper-loop-interval", deserialize_with = "de_duration")]
    pub casper_loop_interval: Duration,
    #[serde(rename = "finalization-rate")]
    pub finalization_rate: i32,
    #[serde(rename = "max-number-of-parents")]
    pub max_number_of_parents: i32,
    #[serde(rename = "max-parent-depth")]
    pub max_parent_depth: i32,
    #[serde(
        rename = "dag-hot-window-depth",
        default = "default_dag_hot_window_depth"
    )]
    pub dag_hot_window_depth: i64,
    /// Deploy validity window in blocks. Consensus-bearing (expiry and
    /// repeat-deploy validity rules read it), so the genesis value is baked
    /// into the PoS contract and adopted from chain at startup.
    #[serde(rename = "deploy-lifespan", default = "default_deploy_lifespan")]
    pub deploy_lifespan: i64,
    /// Wall-clock ceiling on user-deploy execution per proposed block.
    /// Zero means derived: `max-parent-depth * heartbeat.check-interval / 5`,
    /// resolved at launch — see `deploy_play_budget` on `CasperShardConf`
    /// for the semantics.
    #[serde(
        rename = "deploy-play-budget",
        deserialize_with = "de_duration",
        default = "default_deploy_play_budget"
    )]
    pub deploy_play_budget: Duration,
    #[serde(
        rename = "fork-choice-stale-threshold",
        deserialize_with = "de_duration"
    )]
    pub fork_choice_stale_threshold: Duration,
    #[serde(
        rename = "fork-choice-check-if-stale-interval",
        deserialize_with = "de_duration"
    )]
    pub fork_choice_check_if_stale_interval: Duration,
    #[serde(rename = "synchrony-constraint-threshold")]
    pub synchrony_constraint_threshold: f32,
    #[serde(rename = "height-constraint-threshold")]
    pub height_constraint_threshold: i64,

    #[serde(rename = "round-robin-dispatcher")]
    pub round_robin_dispatcher: RoundRobinDispatcher,

    #[serde(rename = "genesis-block-data")]
    pub genesis_block_data: GenesisBlockData,

    #[serde(rename = "genesis-ceremony")]
    pub genesis_ceremony: GenesisCeremony,

    #[serde(rename = "min-phlo-price")]
    pub min_phlo_price: TokenAmount,

    /// Largest phlo limit a user deploy may declare. Consensus-bearing (a
    /// block carrying a deploy above it is invalid), so the genesis value is
    /// baked into the PoS contract and adopted from chain at startup.
    #[serde(rename = "max-phlo-limit")]
    pub max_phlo_limit: i64,

    #[serde(rename = "heartbeat")]
    pub heartbeat_conf: HeartbeatConf,

    #[serde(
        rename = "synchrony-recovery-stall-window",
        deserialize_with = "de_duration",
        default = "default_synchrony_recovery_stall_window"
    )]
    pub synchrony_recovery_stall_window: Duration,
    #[serde(
        rename = "synchrony-recovery-cooldown",
        deserialize_with = "de_duration",
        default = "default_synchrony_recovery_cooldown"
    )]
    pub synchrony_recovery_cooldown: Duration,
    #[serde(
        rename = "synchrony-recovery-max-bypasses",
        default = "default_synchrony_recovery_max_bypasses"
    )]
    pub synchrony_recovery_max_bypasses: u32,
    #[serde(
        rename = "synchrony-finalized-baseline-enabled",
        default = "default_synchrony_finalized_baseline_enabled"
    )]
    pub synchrony_finalized_baseline_enabled: bool,
    #[serde(
        rename = "synchrony-finalized-baseline-max-distance",
        default = "default_synchrony_finalized_baseline_max_distance"
    )]
    pub synchrony_finalized_baseline_max_distance: u64,

    #[serde(
        rename = "max-user-deploys-per-block",
        default = "default_max_user_deploys_per_block"
    )]
    pub max_user_deploys_per_block: u32,

    #[serde(rename = "deploy-admission", default)]
    pub deploy_admission: block_storage::rust::deploy::key_value_deploy_storage::DeployPoolLimits,

    /// Enable background garbage collection for mergeable channels.
    /// When enabled, uses safe reachability-based GC (required for multi-parent mode).
    /// When disabled (default), mergeable data is retained.
    #[serde(
        rename = "enable-mergeable-channel-gc",
        default = "default_enable_mergeable_channel_gc"
    )]
    pub enable_mergeable_channel_gc: bool,

    /// Interval for garbage collecting mergeable channels (only when GC enabled).
    /// Background process that safely deletes mergeable data when provably unreachable.
    #[serde(
        rename = "mergeable-channels-gc-interval",
        deserialize_with = "de_duration",
        default = "default_mergeable_channels_gc_interval"
    )]
    pub mergeable_channels_gc_interval: Duration,

    /// Depth buffer for mergeable channels garbage collection (only when GC enabled).
    /// Additional safety margin beyond max-parent-depth before deleting data.
    #[serde(
        rename = "mergeable-channels-gc-depth-buffer",
        default = "default_mergeable_channels_gc_depth_buffer"
    )]
    pub mergeable_channels_gc_depth_buffer: i32,

    /// Delete finalized block bodies from the block store once no honest
    /// validator can still cite them. Piggybacks on the mergeable-channels
    /// GC pass. A block is deleted when every active validator has moved
    /// past it and its depth below the floor exceeds the sum of
    /// `max-parent-depth`, `mergeable-channels-gc-depth-buffer` and
    /// `deploy-lifespan`. The floor is the lowest floor of the local LFB and
    /// of each active validator's latest block. `max-parent-depth` and
    /// `deploy-lifespan` are the on-chain values. With the shipped values
    /// (25, 10 and 300), nothing is deleted until the floor is about 335
    /// blocks high.
    ///
    /// The same pass also deletes mergeable-channel data, and it uses this
    /// deeper horizon when this flag is on. With the flag off, the pass
    /// deletes mergeable-channel data at `max-parent-depth` plus
    /// `mergeable-channels-gc-depth-buffer` below the local LFB floor.
    /// Requires `enable-mergeable-channel-gc` to be on.
    #[serde(
        rename = "enable-block-store-gc",
        default = "default_enable_block_store_gc"
    )]
    pub enable_block_store_gc: bool,

    /// Mark-and-sweep the `rspace/history` radix-trie LMDB env, deleting
    /// nodes no retained state root can reach (issue #923, Option D).
    /// Shipped default off: first release of trie-store-mutating code.
    /// LMDB file does not shrink when enabled — reclaimed pages are
    /// reused by future writes; an offline compaction tool would be
    /// needed to reduce the on-disk footprint. Requires
    /// `enable-mergeable-channel-gc` for cadence (sweep runs on the same
    /// loop tick), but deletion is independent and does not require
    /// `enable-block-store-gc`.
    #[serde(
        rename = "enable-history-pruning",
        default = "default_enable_history_pruning"
    )]
    pub enable_history_pruning: bool,

    /// Maintain per-leaf refcounts for the `rspace/cold` leaf store
    /// (issue #1181). When on, every checkpoint commit walks the new
    /// root's tree and increments refcounts, and every retention-window
    /// slide walks each retiring root and decrements. Zero-valued
    /// entries are physically removed from the refcount sub-DB.
    /// Bookkeeping only in this release — a future commit lands the
    /// live GC worker that deletes cold entries once their refcount
    /// reaches zero.
    ///
    /// Shipped default off: first release of cold-store-mutating code,
    /// and enabling on an existing node triggers a one-time init walk
    /// that is proportional to the current retention window size.
    #[serde(
        rename = "enable-cold-gc-bookkeeping",
        default = "default_enable_cold_gc_bookkeeping"
    )]
    pub enable_cold_gc_bookkeeping: bool,

    /// Run the cold-store GC worker on every history-pruning pass
    /// (issue #1181, Phase 4). Scans `rspace/cold` and deletes
    /// entries no retained root references, in place. LMDB does not
    /// shrink the file — reclaimed pages are reused by future
    /// writes, so cold stops growing unboundedly but the on-disk
    /// footprint is set by the high-water mark.
    ///
    /// Requires `enable-cold-gc-bookkeeping = true` to be meaningful;
    /// if set true while bookkeeping is off, the sweep runs against
    /// a `NoopColdGc` that deletes nothing (safe no-op), but
    /// operators should fix the misconfiguration.
    ///
    /// Shipped default off: layer 2 of the opt-in rollout, enabled
    /// after bookkeeping has soaked.
    #[serde(
        rename = "enable-cold-gc-sweep",
        default = "default_enable_cold_gc_sweep"
    )]
    pub enable_cold_gc_sweep: bool,
}

fn default_deploy_play_budget() -> Duration { Duration::ZERO }

fn default_deploy_lifespan() -> i64 { 50 }

fn default_synchrony_recovery_stall_window() -> Duration { Duration::from_secs(60) }

fn default_synchrony_recovery_cooldown() -> Duration { Duration::from_secs(20) }

fn default_synchrony_recovery_max_bypasses() -> u32 { 2 }

fn default_synchrony_finalized_baseline_enabled() -> bool { true }

fn default_synchrony_finalized_baseline_max_distance() -> u64 { 2048 }

fn default_max_user_deploys_per_block() -> u32 { 128 }

/// Matches the shipped defaults.conf value: a sparse operator conf that omits
/// the key must not silently disable GC. Public so the node's config tests
/// pin shipped-vs-fallback agreement.
pub fn default_enable_mergeable_channel_gc() -> bool { true }

fn default_mergeable_channels_gc_interval() -> Duration {
    Duration::from_secs(5 * 60) // 5 minutes
}

fn default_mergeable_channels_gc_depth_buffer() -> i32 { 10 }

/// Matches the shipped defaults.conf value: a sparse operator conf that
/// omits the key must not silently disable block-store GC. Public so the
/// node's config tests pin shipped-vs-fallback agreement.
pub fn default_enable_block_store_gc() -> bool { true }

/// Default off for the first release. Flip on after a soak run confirms
/// no `UnknownRootError` regressions. Public so the node's config tests
/// pin shipped-vs-fallback agreement.
pub fn default_enable_history_pruning() -> bool { false }

/// Default off for the first release. The init pass on flag flip walks
/// every currently-retained root's tree, so operators should expect a
/// startup delay proportional to the retention window on the first run.
/// Public so the node's config tests pin shipped-vs-fallback agreement.
pub fn default_enable_cold_gc_bookkeeping() -> bool { false }

/// Default off. Enable only after bookkeeping has been on long enough
/// for the audit comparator to show a clean report. Flipping this on
/// alone (without bookkeeping) is harmless but useless.
pub fn default_enable_cold_gc_sweep() -> bool { false }

fn default_dag_hot_window_depth() -> i64 { 1024 }

/// Round robin dispatcher configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RoundRobinDispatcher {
    #[serde(rename = "max-peer-queue-size")]
    pub max_peer_queue_size: u32,
    #[serde(rename = "give-up-after-skipped")]
    pub give_up_after_skipped: u32,
    #[serde(rename = "drop-peer-after-retries")]
    pub drop_peer_after_retries: u32,
}

/// Genesis block data configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenesisBlockData {
    #[serde(rename = "genesis-data-dir")]
    pub genesis_data_dir: String,
    #[serde(rename = "bonds-file")]
    pub bonds_file: String,
    #[serde(rename = "wallets-file")]
    pub wallets_file: String,

    #[serde(rename = "bond-minimum")]
    pub bond_minimum: TokenAmount,
    #[serde(rename = "bond-maximum")]
    pub bond_maximum: TokenAmount,

    #[serde(rename = "epoch-length")]
    pub epoch_length: i32,
    #[serde(rename = "quarantine-length")]
    pub quarantine_length: i32,

    #[serde(rename = "number-of-active-validators")]
    pub number_of_active_validators: u32,

    #[serde(rename = "leaky-bucket-reward-rate-ppm")]
    pub leaky_bucket_reward_rate_ppm: i64,
    #[serde(rename = "leaky-bucket-lambda-base-ppm")]
    pub leaky_bucket_lambda_base_ppm: i64,
    #[serde(rename = "leaky-bucket-theta-eject-ppm")]
    pub leaky_bucket_theta_eject_ppm: i64,
    #[serde(rename = "leaky-bucket-eject-observation-blocks")]
    pub leaky_bucket_eject_observation_blocks: i64,
    #[serde(rename = "leaky-bucket-breadth-exponent")]
    pub leaky_bucket_breadth_exponent: i64,
    #[serde(rename = "leaky-bucket-recency-reference-ppm")]
    pub leaky_bucket_recency_reference_ppm: i64,
    #[serde(rename = "leaky-bucket-vote-list-bound")]
    pub leaky_bucket_vote_list_bound: i64,
    #[serde(rename = "leaky-bucket-max-overflow-claim-minimum-bonds")]
    pub leaky_bucket_max_overflow_claim_minimum_bonds: i64,
    #[serde(rename = "leaky-bucket-failed-claim-fee-ppm")]
    pub leaky_bucket_failed_claim_fee_ppm: i64,

    #[serde(rename = "deploy-timestamp")]
    pub deploy_timestamp: Option<i64>,

    #[serde(rename = "genesis-block-number")]
    pub genesis_block_number: i64,

    #[serde(rename = "pos-multi-sig-public-keys")]
    pub pos_multi_sig_public_keys: Vec<String>,

    #[serde(rename = "pos-multi-sig-quorum")]
    pub pos_multi_sig_quorum: u32,

    /// Full display name of the native token. Substituted into the
    /// TokenMetadata Rholang contract at genesis and registered at
    /// `rho:system:tokenMetadata`. Immutable after genesis.
    #[serde(rename = "native-token-name")]
    pub native_token_name: String,

    /// Ticker symbol of the native token. Immutability rules are identical
    /// to `native-token-name`. Operators MUST set this in config before genesis.
    #[serde(rename = "native-token-symbol")]
    pub native_token_symbol: String,

    /// Number of decimal places used to display the native token
    /// (1 token = 10^decimals dust). Immutability rules are identical to
    /// `native-token-name`. Operators MUST set this in config before genesis.
    #[serde(rename = "native-token-decimals")]
    pub native_token_decimals: u32,
}

/// Maximum decimal places accepted for native token. Matches the de-facto
/// ERC-20 standard (ETH uses 18). Values above 18 exceed IEEE-754 double
/// safe-integer range (2^53), which breaks every JavaScript-based wallet
/// and block explorer. No production blockchain uses more than 18
/// (BTC=8, SOL=9, ATOM=6, DOT=10, KSM=12, ETH=18).
pub const MAX_NATIVE_TOKEN_DECIMALS: u32 = 18;

impl GenesisBlockData {
    pub fn leaky_bucket(&self) -> LeakyBucketGenesis {
        LeakyBucketGenesis {
            reward_rate_ppm: self.leaky_bucket_reward_rate_ppm,
            lambda_base_ppm: self.leaky_bucket_lambda_base_ppm,
            theta_eject_ppm: self.leaky_bucket_theta_eject_ppm,
            eject_observation_blocks: self.leaky_bucket_eject_observation_blocks,
            breadth_exponent: self.leaky_bucket_breadth_exponent,
            recency_reference_ppm: self.leaky_bucket_recency_reference_ppm,
            vote_list_bound: self.leaky_bucket_vote_list_bound,
            max_overflow_claim_minimum_bonds: self.leaky_bucket_max_overflow_claim_minimum_bonds,
            failed_claim_fee_ppm: self.leaky_bucket_failed_claim_fee_ppm,
        }
    }

    /// Validates native-token-* fields. Called during config load so a
    /// misconfigured node fails startup loudly rather than baking bad
    /// values into genesis or serving misleading metadata via `/api/status`.
    pub fn validate_native_token(&self) -> Result<(), String> {
        if self.native_token_name.trim().is_empty() {
            return Err(format!(
                "native-token-name must be non-empty and non-whitespace; got {:?}",
                self.native_token_name
            ));
        }
        if self.native_token_symbol.trim().is_empty() {
            return Err(format!(
                "native-token-symbol must be non-empty and non-whitespace; got {:?}",
                self.native_token_symbol
            ));
        }
        if self.native_token_decimals > MAX_NATIVE_TOKEN_DECIMALS {
            return Err(format!(
                "native-token-decimals={} exceeds maximum of {} (industry standard; \
                 ETH=18, BTC=8, SOL=9, ATOM=6); values above {} exceed IEEE-754 \
                 double safe-integer range and break JavaScript clients",
                self.native_token_decimals, MAX_NATIVE_TOKEN_DECIMALS, MAX_NATIVE_TOKEN_DECIMALS
            ));
        }
        Ok(())
    }
}

/// Genesis ceremony configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GenesisCeremony {
    #[serde(rename = "required-signatures")]
    pub required_signatures: i32,

    #[serde(rename = "approve-interval", deserialize_with = "de_duration")]
    pub approve_interval: Duration,

    #[serde(rename = "approve-duration", deserialize_with = "de_duration")]
    pub approve_duration: Duration,

    #[serde(rename = "autogen-shard-size")]
    pub autogen_shard_size: u32,

    #[serde(rename = "genesis-validator-mode")]
    pub genesis_validator_mode: bool,

    #[serde(rename = "ceremony-master-mode")]
    pub ceremony_master_mode: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeartbeatConf {
    pub enabled: bool,
    #[serde(rename = "check-interval", deserialize_with = "de_duration")]
    pub check_interval: Duration,
    #[serde(rename = "max-lfb-age", deserialize_with = "de_duration")]
    pub max_lfb_age: Duration,
    #[serde(
        rename = "self-propose-cooldown",
        deserialize_with = "de_duration",
        default = "default_self_propose_cooldown"
    )]
    pub self_propose_cooldown: Duration,
    /// Explicit override for the stale-recovery pacing interval; `None`
    /// derives it from `check_interval`. Read it only through
    /// [`HeartbeatConf::resolved_stale_recovery_min_interval`].
    #[serde(
        rename = "stale-recovery-min-interval",
        deserialize_with = "de_opt_duration",
        default
    )]
    pub stale_recovery_min_interval: Option<Duration>,
    /// Time without a new finalized block before one additional, deterministic
    /// convergence proposal is allowed. This does not delay or replace the
    /// routine stale-LFB recovery governed by `max_lfb_age`.
    #[serde(
        rename = "finality-progress-timeout",
        deserialize_with = "de_duration",
        default = "default_finality_progress_timeout"
    )]
    pub finality_progress_timeout: Duration,
    /// When pending deploys land, opens a grace window during which lag caps
    /// relax to `advanced.deploy_recovery_max_lag` and self-propose-cooldown
    /// is bypassable. Burst-tolerance budget.
    #[serde(
        rename = "deploy-finalization-grace",
        deserialize_with = "de_duration",
        default = "default_deploy_finalization_grace"
    )]
    pub deploy_finalization_grace: Duration,
    /// EXPERIMENTAL tuning knobs. See [`HeartbeatAdvancedConf`].
    #[serde(default)]
    pub advanced: HeartbeatAdvancedConf,
}

impl Default for HeartbeatConf {
    fn default() -> Self {
        Self {
            enabled: false,
            check_interval: Duration::from_secs(5),
            max_lfb_age: Duration::from_secs(5),
            self_propose_cooldown: default_self_propose_cooldown(),
            stale_recovery_min_interval: None,
            finality_progress_timeout: default_finality_progress_timeout(),
            deploy_finalization_grace: default_deploy_finalization_grace(),
            advanced: HeartbeatAdvancedConf::default(),
        }
    }
}

impl HeartbeatConf {
    /// The pacing interval for stale-LFB recovery, the pending-deploy
    /// backstop, and the empty-frontier cap exemption. Derived as 1.5 ticks:
    /// the gate is evaluated on heartbeat ticks, so this fires on the second
    /// tick after a validator's own block, with half a tick of margin against
    /// timing jitter in both directions.
    pub fn resolved_stale_recovery_min_interval(&self) -> Duration {
        self.stale_recovery_min_interval
            .unwrap_or(self.check_interval * 3 / 2)
    }
}

// Code fallbacks MUST equal the shipped defaults.conf values (pinned by the
// embedded-defaults test): a sparse operator conf omitting a key must get
// the same behavior every tested deployment runs, not an untested stranger.
fn default_self_propose_cooldown() -> Duration { Duration::from_secs(3) }

fn default_finality_progress_timeout() -> Duration { Duration::from_secs(30) }

fn default_deploy_finalization_grace() -> Duration { Duration::from_secs(25) }

/// EXPERIMENTAL: tuning knobs for the heartbeat proposer's lag caps.
///
/// These thresholds bound DAG width relative to replay cost in lieu of
/// adaptive backpressure. Treat as unstable API; field names may change.
///
/// All three fields must be non-negative; HOCON values < 0 are rejected
/// at deserialization time. The proposer treats these as caps on a
/// non-negative lag count (`lfb_lag_blocks`), so a negative value would
/// silently disable the corresponding code path (e.g. `lag <= cap` where
/// `cap < 0` is never true, leaving pending deploys unproposed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HeartbeatAdvancedConf {
    /// When this validator is already ahead of LFB, how many blocks of lag
    /// tolerate before "frontier-follow" proposing is throttled. `0` =
    /// never frontier-chase while ahead unless deploy recovery is active
    /// (which raises this dynamically).
    #[serde(
        rename = "frontier-chase-max-lag",
        deserialize_with = "de_non_negative_i64",
        default = "default_frontier_chase_max_lag"
    )]
    pub frontier_chase_max_lag: i64,
    /// If the validator has pending deploys but is already > N blocks
    /// ahead of LFB, suppress pending-deploy proposing. Prevents lag
    /// amplification: more deploys → more blocks → wider DAG → slower
    /// finalization → still "ahead" → keeps proposing forever. Lower →
    /// harder load-relief valve.
    #[serde(
        rename = "pending-deploy-max-lag",
        deserialize_with = "de_non_negative_i64",
        default = "default_pending_deploy_max_lag"
    )]
    pub pending_deploy_max_lag: i64,
    /// During an active deploy-finalization grace window, the lag cap
    /// widens to this value. The "absolute safe lag during recovery"
    /// ceiling.
    ///
    /// Invariant: must be `>= pending_deploy_max_lag` to take effect.
    /// The proposer computes the recovery cap as
    /// `max(pending_deploy_max_lag, deploy_recovery_max_lag)`, so a
    /// value below `pending_deploy_max_lag` collapses to that floor and
    /// the knob has no effect.
    #[serde(
        rename = "deploy-recovery-max-lag",
        deserialize_with = "de_non_negative_i64",
        default = "default_deploy_recovery_max_lag"
    )]
    pub deploy_recovery_max_lag: i64,
    /// Width cap on empty-frontier (heartbeat) proposals. Must satisfy
    /// hard finality-lag backpressure (8) < cap <= max-parent-depth
    /// (validated at startup).
    #[serde(
        rename = "empty-frontier-max-unfinalized-blocks",
        deserialize_with = "de_non_negative_i64",
        default = "default_empty_frontier_max_unfinalized_blocks"
    )]
    pub empty_frontier_max_unfinalized_blocks: i64,
}

impl Default for HeartbeatAdvancedConf {
    fn default() -> Self {
        Self {
            frontier_chase_max_lag: default_frontier_chase_max_lag(),
            pending_deploy_max_lag: default_pending_deploy_max_lag(),
            deploy_recovery_max_lag: default_deploy_recovery_max_lag(),
            empty_frontier_max_unfinalized_blocks: default_empty_frontier_max_unfinalized_blocks(),
        }
    }
}

fn default_frontier_chase_max_lag() -> i64 { 20 }

fn default_pending_deploy_max_lag() -> i64 { 20 }

fn default_deploy_recovery_max_lag() -> i64 { 64 }

fn default_empty_frontier_max_unfinalized_blocks() -> i64 { 12 }

pub fn de_duration<'de, D>(deserializer: D) -> Result<Duration, D::Error>
where D: serde::Deserializer<'de> {
    use serde::de::Error as _;
    use serde::Deserialize;
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum DurIn {
        Str(String),
        Secs(u64),
        FloatSecs(f64),
    }
    match DurIn::deserialize(deserializer)? {
        DurIn::Str(s) => humantime::parse_duration(&s)
            .map_err(|e| D::Error::custom(format!("invalid duration {s:?}: {e}"))),
        DurIn::Secs(n) => Ok(Duration::from_secs(n)),
        DurIn::FloatSecs(f) => {
            if f < 0.0 {
                return Err(D::Error::custom("negative duration"));
            }
            Ok(Duration::from_secs_f64(f))
        }
    }
}

fn de_opt_duration<'de, D>(deserializer: D) -> Result<Option<Duration>, D::Error>
where D: serde::Deserializer<'de> {
    de_duration(deserializer).map(Some)
}

/// Reject negative `i64` values at deserialization time. The lag-cap
/// fields on `HeartbeatAdvancedConf` are typed as `i64` to match the
/// proposer's comparison sites, but a negative value silently disables
/// the corresponding code path — fail fast instead.
fn de_non_negative_i64<'de, D>(deserializer: D) -> Result<i64, D::Error>
where D: serde::Deserializer<'de> {
    use serde::de::Error as _;
    use serde::Deserialize;
    let v = i64::deserialize(deserializer)?;
    if v < 0 {
        return Err(D::Error::custom(format!("value must be >= 0, got {}", v)));
    }
    Ok(v)
}

#[cfg(test)]
mod native_token_validation_tests {
    use super::*;

    fn valid_genesis() -> GenesisBlockData {
        GenesisBlockData {
            genesis_data_dir: String::new(),
            bonds_file: String::new(),
            wallets_file: String::new(),
            bond_minimum: 0.into(),
            bond_maximum: 0.into(),
            epoch_length: 0,
            quarantine_length: 0,
            number_of_active_validators: 0,
            leaky_bucket_reward_rate_ppm: 0,
            leaky_bucket_lambda_base_ppm: 0,
            leaky_bucket_theta_eject_ppm: 0,
            leaky_bucket_eject_observation_blocks: 0,
            leaky_bucket_breadth_exponent: 0,
            leaky_bucket_recency_reference_ppm: 0,
            leaky_bucket_vote_list_bound: 0,
            leaky_bucket_max_overflow_claim_minimum_bonds: 0,
            leaky_bucket_failed_claim_fee_ppm: 0,
            deploy_timestamp: None,
            genesis_block_number: 0,
            pos_multi_sig_public_keys: Vec::new(),
            pos_multi_sig_quorum: 0,
            native_token_name: "F1R3FLY".into(),
            native_token_symbol: "F1R3".into(),
            native_token_decimals: 8,
        }
    }

    #[test]
    fn accepts_valid_baseline() { valid_genesis().validate_native_token().unwrap(); }

    #[test]
    fn rejects_empty_name() {
        let mut g = valid_genesis();
        g.native_token_name = String::new();
        let err = g.validate_native_token().unwrap_err();
        assert!(
            err.contains("native-token-name must be non-empty"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn rejects_whitespace_only_name() {
        let mut g = valid_genesis();
        g.native_token_name = "   ".into();
        let err = g.validate_native_token().unwrap_err();
        assert!(
            err.contains("native-token-name must be non-empty"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn rejects_empty_symbol() {
        let mut g = valid_genesis();
        g.native_token_symbol = String::new();
        let err = g.validate_native_token().unwrap_err();
        assert!(
            err.contains("native-token-symbol must be non-empty"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn rejects_whitespace_only_symbol() {
        let mut g = valid_genesis();
        g.native_token_symbol = "   ".into();
        let err = g.validate_native_token().unwrap_err();
        assert!(
            err.contains("native-token-symbol must be non-empty"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn rejects_decimals_above_max() {
        let mut g = valid_genesis();
        g.native_token_decimals = MAX_NATIVE_TOKEN_DECIMALS + 1;
        let err = g.validate_native_token().unwrap_err();
        assert!(
            err.contains("native-token-decimals=19"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn accepts_decimals_at_max() {
        let mut g = valid_genesis();
        g.native_token_decimals = MAX_NATIVE_TOKEN_DECIMALS;
        g.validate_native_token().unwrap();
    }
}
