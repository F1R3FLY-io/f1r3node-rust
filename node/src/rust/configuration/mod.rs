//! Configuration module for F1r3fly node.
//!
//! This module provides configuration management for the F1r3fly node,
//! including command-line argument parsing, configuration file loading,
//! and configuration merging with proper precedence.

pub mod boot_validation;
pub mod commandline;
pub mod config_check;
pub mod file_io_provisioning;
pub mod model;
pub mod provisioning_merge;

pub use commandline::Options;
pub use model::{NodeConf, Profile};

/// Embedded HOCON defaults — what every node starts from before applying
/// the optional `<data-dir>/f1r3fly.conf` override and CLI flags. Baked in
/// at compile time so the binary is self-contained (no `DEFAULT_DIR` env
/// var, no on-disk `node/src/main/resources/defaults.conf` lookup).
const EMBEDDED_DEFAULTS: &str = include_str!("../../main/resources/defaults.conf");

/// Default config file name, checked at `<data-dir>/DEFAULT_CONFIG_FILE_NAME`
/// when `--config-file` is not given.
const DEFAULT_CONFIG_FILE_NAME: &str = "f1r3fly.conf";

/// Legacy config file name from before the F1R3FLY rename. Used only as a
/// fallback when the default file is absent.
///
/// TODO(#246): remove this fallback once `asi-chain-testbed` and
/// `system-integration` stop mounting `rnode.conf` — both still hardcode
/// that path as of this writing, so dropping it today would silently
/// strand every container built from either repo on embedded defaults.
const LEGACY_CONFIG_FILE_NAME: &str = "rnode.conf";

/// Configuration building and parsing functionality
pub mod builder {
    use std::collections::HashMap;
    use std::env;
    use std::path::PathBuf;

    use casper::rust::blocks::proposer::block_creator::FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS;

    use super::*;
    use crate::rust::configuration::commandline::ConfigMapper;

    /// Builds Configuration instance from CLI options.
    /// If config file is provided as part of CLI options, it shall be parsed and merged
    /// with CLI options having higher priority.
    ///
    /// Returns the resolved configuration along with any non-fatal warning
    /// messages produced during validation. The caller is responsible for
    /// emitting the warnings via `tracing::warn!` after the tracing
    /// subscriber has been installed.
    pub fn build(
        options: Options,
    ) -> eyre::Result<(NodeConf, Profile, Option<PathBuf>, Vec<String>)> {
        let profile = options
            .profile
            .as_ref()
            .and_then(|p| profiles().get(p).cloned())
            .unwrap_or_else(|| default_profile());

        let (data_dir, explicit_config_file) = options
            .subcommand
            .as_ref()
            .and_then(|subcommand| match &subcommand {
                &commandline::options::OptionsSubCommand::Run(run_options) => Some((
                    run_options
                        .data_dir
                        .clone()
                        .unwrap_or_else(|| profile.data_dir.0.clone()),
                    run_options.config_file.clone(),
                )),
                _ => None,
            })
            .unwrap_or_else(|| (profile.data_dir.0.clone(), None));

        let (config_file, mut warnings) = resolve_config_file_path(&data_dir, explicit_config_file);

        // Build configuration from multiple sources with proper precedence:
        // 1. CLI options (highest priority)
        // 2. Config file (`<data-dir>/f1r3fly.conf` or `--config-file <path>`)
        // 3. Embedded defaults baked into the binary (lowest priority)
        let default_config = hocon::HoconLoader::new().load_str(super::EMBEDDED_DEFAULTS)?;

        // Merging the embedded defaults with the optional override
        let merged_config = config_file
            .as_ref()
            .map(|config_file| default_config.load_file(config_file))
            .unwrap_or(Ok(default_config))?;

        let mut node_conf: NodeConf = merged_config.resolve()?;

        // Set data_dir if it's empty (HOCON couldn't resolve ${default-data-dir})
        if node_conf.storage.data_dir.as_os_str().is_empty() {
            node_conf.storage.data_dir = data_dir.clone();
            // Also fix TLS paths which depend on data_dir
            node_conf.tls.certificate_path = data_dir.join("node.certificate.pem");
            node_conf.tls.key_path = data_dir.join("node.key.pem");
            // Fix genesis data dir which also depends on data_dir
            node_conf.casper.genesis_block_data.genesis_data_dir =
                data_dir.join("genesis").to_string_lossy().to_string();
            node_conf.casper.genesis_block_data.bonds_file = data_dir
                .join("genesis")
                .join("bonds.txt")
                .to_string_lossy()
                .to_string();
            node_conf.casper.genesis_block_data.wallets_file = data_dir
                .join("genesis")
                .join("wallets.txt")
                .to_string_lossy()
                .to_string();
        }

        // override config values with CLI options
        node_conf.override_config_values(options);

        // Validate configuration, collecting non-fatal warnings to emit
        // after the tracing subscriber is installed.
        warnings.extend(validate_config(&node_conf)?);

        let (node_conf, dev_warnings) = check_dev_mode(node_conf);
        warnings.extend(dev_warnings);

        Ok((node_conf, profile, config_file, warnings))
    }

    /// Validate configuration parameters. Returns non-fatal warning
    /// messages; fatal errors are returned via `Err`.
    pub(crate) fn validate_config(node_conf: &NodeConf) -> eyre::Result<Vec<String>> {
        if let Some(config) = &node_conf.soak_observer {
            crate::rust::soak_observer::validate_config(config)?;
        }
        let mut warnings = Vec::new();
        let pos_multi_sig_quorum = node_conf.casper.genesis_block_data.pos_multi_sig_quorum;
        let pos_multi_sig_public_keys_length = node_conf
            .casper
            .genesis_block_data
            .pos_multi_sig_public_keys
            .len();

        if pos_multi_sig_quorum > pos_multi_sig_public_keys_length as u32 {
            eyre::bail!(
                "defaults.conf: The value 'pos-multi-sig-quorum' should be less or equal the length of 'pos-multi-sig-public-keys' \
                (the actual values are '{}' and '{}' respectively)",
                pos_multi_sig_quorum,
                pos_multi_sig_public_keys_length
            );
        }

        // Reject empty/whitespace native token name/symbol and out-of-range
        // decimals before the node starts. Catches misconfigured shell variable
        // expansion, typos, and values outside the industry-standard range.
        node_conf
            .casper
            .genesis_block_data
            .validate_native_token()
            .map_err(|e| eyre::eyre!("native token config invalid: {}", e))?;

        // The proposer computes its recovery cap as
        // `max(pending_deploy_max_lag, deploy_recovery_max_lag)`. When
        // deploy_recovery is set below pending_deploy, the recovery knob
        // collapses to the pending floor and has no effect — warn the
        // operator instead of letting the misconfiguration sit silently.
        let pending_deploy_max_lag = node_conf
            .casper
            .heartbeat_conf
            .advanced
            .pending_deploy_max_lag;
        let deploy_recovery_max_lag = node_conf
            .casper
            .heartbeat_conf
            .advanced
            .deploy_recovery_max_lag;
        if deploy_recovery_max_lag < pending_deploy_max_lag {
            warnings.push(format!(
                "casper.heartbeat.advanced.deploy-recovery-max-lag ({}) is less than \
                pending-deploy-max-lag ({}); the recovery knob has no effect under this \
                configuration. Set deploy-recovery-max-lag >= pending-deploy-max-lag.",
                deploy_recovery_max_lag, pending_deploy_max_lag,
            ));
        }

        // `disable-lfs = true` tells the node to bootstrap by replaying
        // every block from genesis forward instead of starting from the
        // last-finalized-state anchor. That replay needs:
        //   - every block body from genesis onward (to know what to
        //     replay), and
        //   - every intermediate historical trie state (so each block's
        //     deploys can apply against the prior state).
        //
        // Either GC flag makes the local store a non-conformant target
        // for that replay. `enable-block-store-gc = true` removes
        // finalized block bodies past the citation horizon, so a replay
        // that walks past the horizon hits the pruned gap and fails
        // with no path to recover on this node (block bodies are
        // primary data; there is no recompute). `enable-history-pruning
        // = true` sweeps the historical radix trie, so a replay that
        // tries to `reset` to a pre-pruned state can hit `MissingNode`
        // at a descendant.
        //
        // We cannot validate the whole shard's configuration — remote
        // peers may have the opposite flags — but we can and do refuse
        // the combination on THIS node, which is the one whose startup
        // would miscarry.
        if node_conf.protocol_client.disable_lfs {
            if node_conf.casper.enable_block_store_gc {
                eyre::bail!(
                    "protocol-client.disable-lfs = true and casper.enable-block-store-gc = true \
                    are mutually exclusive: a genesis-forward bootstrap needs every finalized \
                    block body, but block-store GC removes bodies past the citation horizon. \
                    Choose one: either keep LFS enabled (disable-lfs = false) to join from the \
                    last-finalized-state anchor, or turn off block-store GC on this node."
                );
            }
            if node_conf.casper.enable_history_pruning {
                eyre::bail!(
                    "protocol-client.disable-lfs = true and casper.enable-history-pruning = true \
                    are mutually exclusive: a genesis-forward bootstrap walks the full history \
                    trie, but history pruning sweeps trie nodes past the retention window and a \
                    later reset into a swept subtree surfaces a MissingNode. Choose one: either \
                    keep LFS enabled (disable-lfs = false) to join from the last-finalized-state \
                    anchor, or turn off history pruning on this node."
                );
            }
        }

        // A negative threshold weakens "finalized" from a BFT certificate
        // (mutual-witnessing clique; revert requires >= theta equivocating
        // stake) to bare majority agreement per snapshot, which can flip
        // between views under concurrent proposal. Legitimate for test/dev
        // shards that want instant finalization; a production shard should
        // run theta >= 0 — make the choice visible, never accidental.
        let ftt = node_conf.casper.fault_tolerance_threshold;
        if ftt < 0.0 {
            warnings.push(format!(
                "casper.fault-tolerance-threshold ({}) is negative: finalization is bare \
                majority agreement per snapshot, not a BFT certificate. This is a test/dev \
                regime; production shards should use a threshold >= 0.",
                ftt,
            ));
        }

        // A build longer than the citability window is born below the
        // parent-depth horizon; warn above a third of it (the derived
        // default sits at a fifth).
        let play_budget = node_conf.casper.deploy_play_budget;
        let max_parent_depth = node_conf.casper.max_parent_depth;
        if !play_budget.is_zero() && max_parent_depth != i32::MAX && max_parent_depth > 0 {
            let citability_window = node_conf
                .casper
                .heartbeat_conf
                .check_interval
                .saturating_mul(max_parent_depth as u32);
            if play_budget > citability_window / 3 {
                warnings.push(format!(
                    "casper.deploy-play-budget ({:?}) exceeds a third of the citability \
                    window (max-parent-depth {} x heartbeat.check-interval {:?} = {:?}): \
                    a carrier built for that long risks being born below the parent-depth \
                    horizon, where its deploys can only expire — and every validator must \
                    REPLAY the block inside the same window, so the binding bound is the \
                    slowest validator's replay, not this proposer's build speed. Lower the \
                    budget or raise max-parent-depth.",
                    play_budget,
                    max_parent_depth,
                    node_conf.casper.heartbeat_conf.check_interval,
                    citability_window,
                ));
            }
        }

        // A dropped delivery freezes the receiver's view until block ingest
        // asks for it again; the recovery that must fit inside the
        // citability window is the re-request ladder up to its slowest
        // interval, not just the first one.
        let recovery_span = std::time::Duration::from_millis(
            casper::rust::blocks::ingest::fetch_scheduler::total_unresolved_rerequest_span_ms(),
        );
        if max_parent_depth != i32::MAX && max_parent_depth > 0 {
            let citability_window = node_conf
                .casper
                .heartbeat_conf
                .check_interval
                .saturating_mul(max_parent_depth as u32);
            if citability_window < recovery_span {
                warnings.push(format!(
                    "the citability window (max-parent-depth {} x heartbeat.check-interval \
                    {:?} = {:?}) is smaller than the full dependency-recovery re-request \
                    span ({:?} until re-requests reach their slowest interval): a lost block delivery \
                    cannot finish recovering before its blocks fall below the parent-depth \
                    horizon, converting a dropped packet into a finality stall. Raise \
                    max-parent-depth or slow the cadence.",
                    max_parent_depth,
                    node_conf.casper.heartbeat_conf.check_interval,
                    citability_window,
                    recovery_span,
                ));
            }
        }

        // Values the node cannot behave correctly under: fail startup rather
        // than run inverted windows or nonsense rules.
        if max_parent_depth <= 0 {
            return Err(eyre::eyre!(
                "casper.max-parent-depth ({}) must be positive (or i32::MAX to disable \
                the depth check): the parent-spread validity rule and the citability \
                horizon are undefined at zero or below",
                max_parent_depth,
            ));
        }
        if node_conf.casper.dag_hot_window_depth <= 0 {
            return Err(eyre::eyre!("casper.dag-hot-window-depth must be positive"));
        }
        if node_conf.casper.deploy_lifespan <= 0 {
            return Err(eyre::eyre!(
                "casper.deploy-lifespan ({}) must be positive: a non-positive validity \
                window inverts the expiry and repeat-deploy rules",
                node_conf.casper.deploy_lifespan,
            ));
        }
        if node_conf.casper.max_phlo_limit <= 0 {
            return Err(eyre::eyre!(
                "casper.max-phlo-limit ({}) must be positive: a non-positive cap admits \
                no deploy",
                node_conf.casper.max_phlo_limit,
            ));
        }
        if node_conf.casper.v6_fallback_distance == 0 {
            return Err(eyre::eyre!(
                "casper.v6-fallback-distance must be at least 1: at zero a node would cite \
                every other validator's record as soon as it is emitted"
            ));
        }
        if node_conf.casper.v6_execution_lag_threshold == 0 {
            return Err(eyre::eyre!(
                "casper.v6-execution-lag-threshold must be at least 1: the execution-lag \
                gate is part of protocol-7 backpressure and cannot be turned off"
            ));
        }
        casper::rust::v6::resource_policy::check_protocol_version(
            node_conf.casper.genesis_block_data.protocol_version,
        )
        .map_err(|e| eyre::eyre!("casper.genesis-block-data.protocol-version: {e}"))?;
        let ceremony = &node_conf.casper.genesis_ceremony;
        let genesis_data = &node_conf.casper.genesis_block_data;
        let creates_genesis = ceremony.ceremony_master_mode || ceremony.genesis_validator_mode;
        if creates_genesis {
            let warning = casper::rust::v6::resource_policy::check_genesis_activation(
                &casper::rust::v6::resource_policy::PROTOCOL_V7_ACTIVATION,
                genesis_data.protocol_version,
                genesis_data.allow_pending_protocol,
            )
            .map_err(|e| eyre::eyre!("casper.genesis-block-data.protocol-version: {e}"))?;
            if let Some(warning) = warning {
                warnings.push(format!(
                    "casper.genesis-block-data.protocol-version: {warning}"
                ));
            }
        }
        if node_conf.casper.genesis_block_data.protocol_version
            == casper::rust::v6::resource_policy::PROTOCOL_V7
            && (ceremony.ceremony_master_mode || ceremony.genesis_validator_mode)
            && casper::rust::genesis::contracts::proof_of_stake::ProofOfStake::fault_tolerance_threshold_to_ppm(
                node_conf.casper.fault_tolerance_threshold,
            ) <= 0
        {
            return Err(eyre::eyre!(
                "casper.fault-tolerance-threshold ({}) must be positive for a protocol 7 \
                genesis: the genesis records it on chain, and at zero or below a protocol 7 \
                shard never advances its finalized state",
                node_conf.casper.fault_tolerance_threshold
            ));
        }
        if node_conf.casper.genesis_block_data.epoch_length <= 0 {
            return Err(eyre::eyre!(
                "casper.genesis-block-data.epoch-length ({}) must be positive: epoch \
                arithmetic (slash activation, closeBlock boundaries) divides by it",
                node_conf.casper.genesis_block_data.epoch_length,
            ));
        }

        // The mpd sentinel's real side effect is easy to miss: with no
        // citability horizon, nothing is ever provably beyond contest.
        if max_parent_depth == i32::MAX {
            warnings.push(
                "casper.max-parent-depth is i32::MAX (depth check disabled): terminal \
                Expired/Failed deploy verdicts are never written — deploys that miss \
                inclusion stay Pending forever by design"
                    .to_string(),
            );
        }

        // The item-2 lesson: every request leg toward an unreachable peer
        // costs up to network-timeout, so a timeout at or above the proposal
        // cadence lets one dead peer tax each round end to end.
        let network_timeout = node_conf.protocol_client.network_timeout;
        let check_interval = node_conf.casper.heartbeat_conf.check_interval;
        if network_timeout > check_interval {
            warnings.push(format!(
                "protocol-client.network-timeout ({:?}) exceeds \
                heartbeat.check-interval ({:?}): one unreachable peer can tax every \
                proposal round by a full timeout",
                network_timeout, check_interval,
            ));
        }

        if !node_conf.casper.enable_mergeable_channel_gc {
            warnings.push(
                "casper.enable-mergeable-channel-gc is false: mergeable-channel data is \
                retained forever and the store grows without bound"
                    .to_string(),
            );
        }

        // I3: the width cap only bounds validity-window burn during a stall
        // if it sits at or below the citability depth. A warning, not an
        // error: the depth this cap runs against is the chain-adopted one,
        // which can legitimately exceed the local value judged here (the
        // authoritative re-judgement runs against the adopted depth).
        let width_cap = node_conf
            .casper
            .heartbeat_conf
            .advanced
            .empty_frontier_max_unfinalized_blocks;
        if max_parent_depth != i32::MAX && width_cap > max_parent_depth as i64 {
            warnings.push(format!(
                "casper.heartbeat.advanced.empty-frontier-max-unfinalized-blocks ({}) \
                exceeds casper.max-parent-depth ({}): unless the chain-adopted depth is \
                higher, a width cap above the citability depth cannot stop \
                validity-window burn during a stall",
                width_cap, max_parent_depth,
            ));
        }
        // I4: a cap at or below the hard finality-lag tier inverts the
        // backpressure ladder — legitimate in tests, surprising in production.
        if width_cap <= FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS {
            warnings.push(format!(
                "casper.heartbeat.advanced.empty-frontier-max-unfinalized-blocks ({}) is \
                at or below the hard finality-lag backpressure tier ({}): the width cap \
                engages before the backpressure ladder that is meant to precede it",
                width_cap, FINALITY_LAG_HARD_BACKPRESSURE_BLOCKS,
            ));
        }
        // I5: the empty-frontier cap's per-validator exemption keys on the
        // stale-recovery interval; at or below the tick, every validator is
        // "idle for a full interval" at every tick and the cap never binds.
        // A hard error: the recovery lane mints through the height constraint,
        // so an unbound cap is unpaced per-tick minting.
        let stale_recovery_min_interval = node_conf
            .casper
            .heartbeat_conf
            .resolved_stale_recovery_min_interval();
        if stale_recovery_min_interval <= check_interval {
            return Err(eyre::eyre!(
                "casper.heartbeat.stale-recovery-min-interval ({:?}) is at or below \
                casper.heartbeat.check-interval ({:?}): the recovery exemption opens \
                every tick and the empty-frontier width cap never binds",
                stale_recovery_min_interval,
                check_interval,
            ));
        }
        // I4 tail: mpd < deploy-lifespan.
        if max_parent_depth != i32::MAX
            && node_conf.casper.deploy_lifespan <= max_parent_depth as i64
        {
            warnings.push(format!(
                "casper.deploy-lifespan ({}) is at or below casper.max-parent-depth ({}): \
                deploys can expire inside the citability window",
                node_conf.casper.deploy_lifespan, max_parent_depth,
            ));
        }

        Ok(warnings)
    }

    /// Resolves the config file path, checking existence exactly once so
    /// the caller never re-checks it. An explicit `--config-file` wins
    /// outright. Otherwise, defaults to `<data-dir>/f1r3fly.conf`, falling
    /// back to the legacy `<data-dir>/rnode.conf` (with a warning) when the
    /// default is absent but the legacy file exists. Returns `None` when
    /// no file was found at the resolved location, in which case the
    /// caller loads embedded defaults only.
    fn resolve_config_file_path(
        data_dir: &std::path::Path,
        explicit_config_file: Option<PathBuf>,
    ) -> (Option<PathBuf>, Vec<String>) {
        if let Some(path) = explicit_config_file {
            if path.exists() {
                return (Some(path), Vec::new());
            }
            // An operator asked for this exact file by name, so its
            // absence is worth a warning even though embedded defaults
            // are not themselves wrong — unlike the "nothing mounted at
            // all" case below, this is never a normal supported startup.
            let warning = format!(
                "Config file {} not found; starting from embedded defaults only.",
                path.display(),
            );
            return (None, vec![warning]);
        }

        let default_path = data_dir.join(DEFAULT_CONFIG_FILE_NAME);
        if default_path.exists() {
            return (Some(default_path), Vec::new());
        }

        let legacy_path = data_dir.join(LEGACY_CONFIG_FILE_NAME);
        if legacy_path.exists() {
            let warning = format!(
                "{} not found; falling back to legacy {}. Rename it to {} — the \
                fallback will be removed once every deployment that still mounts \
                the legacy name has been updated.",
                default_path.display(),
                legacy_path.display(),
                DEFAULT_CONFIG_FILE_NAME,
            );
            return (Some(legacy_path), vec![warning]);
        }

        // Neither name is mounted and nothing was asked for explicitly.
        // Running on embedded defaults alone is a normal, supported mode
        // (a fresh dev run, a container that intentionally ships no
        // config) rather than a sign of misconfiguration, so this stays
        // silent instead of warning on every such start.
        (None, Vec::new())
    }

    /// Check dev mode and adjust configuration accordingly. Returns the
    /// (possibly modified) NodeConf along with any non-fatal warnings.
    fn check_dev_mode(node_conf: NodeConf) -> (NodeConf, Vec<String>) {
        if node_conf.dev_mode {
            (node_conf, Vec::new())
        } else {
            let mut warnings = Vec::new();
            if node_conf.dev.deployer_private_key.is_some() {
                warnings
                    .push("Node is not in dev mode, ignoring --deployer-private-key".to_string());
            }
            let updated = NodeConf {
                dev: model::DevConf {
                    deployer_private_key: None,
                },
                ..node_conf
            };
            (updated, warnings)
        }
    }

    fn docker_profile() -> Profile {
        Profile {
            name: "docker",
            data_dir: (
                PathBuf::from("/var/lib/rnode"),
                "Defaults to /var/lib/rnode",
            ),
        }
    }

    fn default_profile() -> Profile {
        // Resolve $HOME (fallback to current dir if not set)
        let home = env::var_os("HOME")
            .map(PathBuf::from)
            .or_else(|| env::current_dir().ok())
            .unwrap_or_else(|| PathBuf::from("."));

        let path = home.join(".rnode");

        Profile {
            name: "default",
            data_dir: (path, "Defaults to $HOME/.rnode"),
        }
    }

    pub fn profiles() -> HashMap<String, Profile> {
        let mut map = HashMap::new();
        let def = default_profile();
        let dock = docker_profile();
        map.insert(def.name.to_string(), def);
        map.insert(dock.name.to_string(), dock);
        map
    }

    #[cfg(test)]
    mod resolve_config_file_path_tests {
        use super::*;

        /// Every test gets its own UUID-suffixed directory, even the ones
        /// that never create files, so a stale or concurrently-running
        /// checkout (this repo's CI and local runs both land under the
        /// shared system temp dir) can never collide with another run's
        /// leftovers.
        fn fresh_test_dir(label: &str) -> PathBuf {
            std::env::temp_dir()
                .join(label)
                .join(uuid::Uuid::new_v4().to_string())
        }

        #[test]
        fn explicit_path_wins_but_warns_if_absent() {
            let data_dir = fresh_test_dir("f1r3fly-config-path-test-explicit");
            let explicit = data_dir.join("custom.conf");
            let (path, warnings) = resolve_config_file_path(&data_dir, Some(explicit.clone()));
            assert_eq!(path, None);
            assert_eq!(warnings.len(), 1);
            assert!(warnings[0].contains(&explicit.display().to_string()));
        }

        #[test]
        fn explicit_path_present_emits_no_warning() {
            let data_dir = fresh_test_dir("f1r3fly-config-path-test-explicit-present");
            std::fs::create_dir_all(&data_dir).expect("create test data dir");
            let explicit = data_dir.join("custom.conf");
            std::fs::write(&explicit, "").expect("write explicit config file");

            let (path, warnings) = resolve_config_file_path(&data_dir, Some(explicit.clone()));

            assert_eq!(path, Some(explicit));
            assert!(warnings.is_empty());

            std::fs::remove_dir_all(&data_dir).expect("clean up test data dir");
        }

        #[test]
        fn is_silent_when_neither_default_nor_legacy_file_exists() {
            // Embedded-defaults-only is a normal, supported startup (a
            // fresh dev run, a container that ships no config on
            // purpose) rather than a misconfiguration, so this must not
            // warn on every such start.
            let data_dir = fresh_test_dir("f1r3fly-config-path-test-neither");
            let (path, warnings) = resolve_config_file_path(&data_dir, None);
            assert_eq!(path, None);
            assert!(warnings.is_empty());
        }

        #[test]
        fn falls_back_to_legacy_rnode_conf_with_a_warning() {
            let data_dir = fresh_test_dir("f1r3fly-config-path-test-legacy");
            std::fs::create_dir_all(&data_dir).expect("create test data dir");
            let legacy_path = data_dir.join(LEGACY_CONFIG_FILE_NAME);
            std::fs::write(&legacy_path, "").expect("write legacy config file");

            let (path, warnings) = resolve_config_file_path(&data_dir, None);

            assert_eq!(path, Some(legacy_path));
            assert_eq!(warnings.len(), 1);
            assert!(warnings[0].contains(LEGACY_CONFIG_FILE_NAME));
            assert!(warnings[0].contains(DEFAULT_CONFIG_FILE_NAME));

            std::fs::remove_dir_all(&data_dir).expect("clean up test data dir");
        }

        #[test]
        fn prefers_the_default_over_the_legacy_file_when_both_exist() {
            let data_dir = fresh_test_dir("f1r3fly-config-path-test-both");
            std::fs::create_dir_all(&data_dir).expect("create test data dir");
            let default_path = data_dir.join(DEFAULT_CONFIG_FILE_NAME);
            std::fs::write(&default_path, "").expect("write default config file");
            std::fs::write(data_dir.join(LEGACY_CONFIG_FILE_NAME), "")
                .expect("write legacy config file");

            let (path, warnings) = resolve_config_file_path(&data_dir, None);

            assert_eq!(path, Some(default_path));
            assert!(warnings.is_empty());

            std::fs::remove_dir_all(&data_dir).expect("clean up test data dir");
        }
    }
}

// Re-export commonly used types
pub use builder::build;

#[cfg(test)]
mod heartbeat_conf_hocon_tests {
    //! Targeted HOCON deserialization tests for the heartbeat tuning fields.
    //!
    //! Lives here (rather than in `casper::casper_conf`) because the `hocon`
    //! crate is a `node` dependency, not a `casper` dependency. Exercises
    //! the same `serde::Deserialize` path the production binary uses.

    use std::time::Duration;

    use casper::rust::casper_conf::{HeartbeatAdvancedConf, HeartbeatConf};

    fn parse_heartbeat(hocon_text: &str) -> HeartbeatConf {
        try_parse_heartbeat(hocon_text).expect("HOCON should deserialize into HeartbeatConf")
    }

    fn try_parse_heartbeat(hocon_text: &str) -> Result<HeartbeatConf, String> {
        let loader = hocon::HoconLoader::new()
            .load_str(hocon_text)
            .map_err(|e| format!("hocon load: {e}"))?;
        loader.resolve().map_err(|e| format!("hocon resolve: {e}"))
    }

    #[test]
    fn full_block_with_advanced_round_trips() {
        let cfg = parse_heartbeat(
            r#"
            enabled = true
            check-interval = 7 seconds
            max-lfb-age = 8 seconds
            self-propose-cooldown = 9 seconds
            stale-recovery-min-interval = 11 seconds
            finality-progress-timeout = 30 seconds
            deploy-finalization-grace = 22 seconds
            advanced {
              frontier-chase-max-lag = 1
              pending-deploy-max-lag = 33
              deploy-recovery-max-lag = 99
              empty-frontier-max-unfinalized-blocks = 44
            }
            "#,
        );

        assert!(cfg.enabled);
        assert_eq!(cfg.check_interval, Duration::from_secs(7));
        assert_eq!(cfg.max_lfb_age, Duration::from_secs(8));
        assert_eq!(cfg.self_propose_cooldown, Duration::from_secs(9));
        assert_eq!(
            cfg.stale_recovery_min_interval,
            Some(Duration::from_secs(11))
        );
        assert_eq!(
            cfg.resolved_stale_recovery_min_interval(),
            Duration::from_secs(11)
        );
        assert_eq!(cfg.finality_progress_timeout, Duration::from_secs(30));
        assert_eq!(cfg.deploy_finalization_grace, Duration::from_secs(22));
        assert_eq!(cfg.advanced.frontier_chase_max_lag, 1);
        assert_eq!(cfg.advanced.pending_deploy_max_lag, 33);
        assert_eq!(cfg.advanced.deploy_recovery_max_lag, 99);
        assert_eq!(cfg.advanced.empty_frontier_max_unfinalized_blocks, 44);
    }

    #[test]
    fn missing_new_fields_fall_back_to_defaults() {
        // A HOCON config that omits the new keys must still parse and use
        // the defaults declared on HeartbeatConf / HeartbeatAdvancedConf.
        let cfg = parse_heartbeat(
            r#"
            enabled = false
            check-interval = 5 seconds
            max-lfb-age = 5 seconds
            "#,
        );

        assert_eq!(cfg.self_propose_cooldown, Duration::from_secs(3));
        assert_eq!(cfg.stale_recovery_min_interval, None);
        assert_eq!(
            cfg.resolved_stale_recovery_min_interval(),
            Duration::from_millis(7_500)
        );
        assert_eq!(cfg.deploy_finalization_grace, Duration::from_secs(25));
        assert_eq!(cfg.advanced, HeartbeatAdvancedConf::default());
    }

    #[test]
    fn partial_advanced_block_defaults_remaining_fields() {
        // A partial advanced block fills missing fields with defaults
        // rather than failing to parse.
        let cfg = parse_heartbeat(
            r#"
            enabled = false
            check-interval = 5 seconds
            max-lfb-age = 5 seconds
            advanced {
              pending-deploy-max-lag = 7
            }
            "#,
        );

        assert_eq!(cfg.advanced.frontier_chase_max_lag, 20);
        assert_eq!(cfg.advanced.pending_deploy_max_lag, 7);
        assert_eq!(cfg.advanced.deploy_recovery_max_lag, 64);
        assert_eq!(cfg.advanced.empty_frontier_max_unfinalized_blocks, 12);
    }

    #[test]
    fn negative_advanced_lag_values_are_rejected() {
        // Negative caps would silently disable the corresponding code
        // path in the proposer (e.g. `lag <= cap` where cap < 0 is
        // never true). Each advanced field rejects at
        // deserialization time.
        for field in &[
            "frontier-chase-max-lag",
            "pending-deploy-max-lag",
            "deploy-recovery-max-lag",
            "empty-frontier-max-unfinalized-blocks",
        ] {
            let hocon = format!(
                r#"
                enabled = false
                check-interval = 5 seconds
                max-lfb-age = 5 seconds
                advanced {{
                  {field} = -1
                }}
                "#
            );
            let result = try_parse_heartbeat(&hocon);
            assert!(
                result.is_err(),
                "negative {field} should fail HOCON deserialization, got Ok({:?})",
                result.ok()
            );
            let err = result.unwrap_err();
            assert!(
                err.contains("value must be >= 0"),
                "error for {field} should mention non-negative requirement, got: {err}"
            );
        }
    }
}

#[cfg(test)]
mod embedded_defaults_tests {
    use std::time::Duration;

    use shared::rust::token_amount::TokenAmount;
    use shared::rust::tracing_init::{LogFormat, LogRotation, LogSink};

    use super::*;

    #[test]
    fn embedded_defaults_deserialize_into_node_conf() {
        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        assert_eq!(
            cfg.logging.filter,
            "info,tonic=error,hyper=error,tower=error,reqwest=error,heed=error,h2=error,comm::rust::transport::transport_layer=warn,casper::rust::engine::multi_parent_casper::validation_dispatcher=warn,casper::rust::util::rholang::interpreter_util=warn"
        );
        assert!(!cfg.metrics.comm_throughput);
        assert!(matches!(cfg.logging.format, LogFormat::Json));
        assert!(matches!(cfg.logging.sink, LogSink::Stdout));
        assert!(matches!(cfg.logging.file.rotation, LogRotation::Daily));
        assert_eq!(cfg.logging.file.retention, 14);
        assert_eq!(cfg.logging.file.max_file_size_bytes, 104857600);
        assert_eq!(cfg.logging.file.max_total_size_bytes, 2147483648);
        assert_eq!(cfg.api_server.exploratory_deploy_max_concurrent, 0);
        assert_eq!(cfg.api_server.exploratory_deploy_phlo_limit, 5_000_000);
        assert_eq!(
            cfg.api_server.exploratory_deploy_execution_timeout,
            Duration::from_secs(15)
        );
    }

    #[test]
    fn embedded_logging_byte_limits_can_be_overridden() {
        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .unwrap()
            .load_str("logging.file { max-file-size-bytes = 256, max-total-size-bytes = 1024 }")
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(cfg.logging.file.max_file_size_bytes, 256);
        assert_eq!(cfg.logging.file.max_total_size_bytes, 1024);
        assert!(matches!(cfg.logging.file.rotation, LogRotation::Daily));
        assert_eq!(cfg.logging.file.retention, 14);
    }

    #[test]
    fn report_capture_verify_every_outside_its_range_is_rejected() {
        for value in ["-1", "4294967296", "4294967297"] {
            let override_config = format!("api-server.report-capture-verify-every = {value}");
            let result: Result<NodeConf, _> = hocon::HoconLoader::new()
                .load_str(EMBEDDED_DEFAULTS)
                .unwrap()
                .load_str(&override_config)
                .unwrap()
                .resolve();
            assert!(result.is_err(), "{value}");
        }

        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .unwrap()
            .load_str("api-server.report-capture-verify-every = 4294967295")
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(cfg.api_server.report_capture_verify_every, u32::MAX);
    }

    #[test]
    fn report_cache_retention_outside_its_range_is_rejected() {
        for value in ["-1", "4294967296"] {
            let override_config = format!("api-server.report-cache-retention-blocks = {value}");
            let result: Result<NodeConf, _> = hocon::HoconLoader::new()
                .load_str(EMBEDDED_DEFAULTS)
                .unwrap()
                .load_str(&override_config)
                .unwrap()
                .resolve();
            assert!(result.is_err(), "{value}");
        }

        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .unwrap()
            .load_str("api-server.report-cache-retention-blocks = 4294967295")
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(cfg.api_server.report_cache_retention_blocks, u32::MAX);
    }

    #[test]
    fn negative_logging_byte_limits_are_rejected() {
        for field in ["max-file-size-bytes", "max-total-size-bytes"] {
            let override_config = format!("logging.file.{} = -1", field);
            let result: Result<NodeConf, _> = hocon::HoconLoader::new()
                .load_str(EMBEDDED_DEFAULTS)
                .unwrap()
                .load_str(&override_config)
                .unwrap()
                .resolve();
            assert!(result.is_err(), "{field}");
        }
    }

    #[test]
    fn cli_accepts_uint256_bond_and_fee_limits() {
        use clap::Parser;

        use super::commandline::options::{Options, OptionsSubCommand};
        let max = shared::rust::token_amount::MAX_DECIMAL;
        let parsed = Options::try_parse_from([
            "node",
            "run",
            "--bond-maximum",
            max,
            "--min-phlo-price",
            max,
        ])
        .unwrap();
        match parsed.subcommand.unwrap() {
            OptionsSubCommand::Run(run) => {
                assert_eq!(run.bond_maximum, Some(TokenAmount::max()));
                assert_eq!(run.min_phlo_price, Some(TokenAmount::max()));
            }
            _ => panic!("expected run command"),
        }
        for flag in ["--bond-maximum", "--min-phlo-price"] {
            for value in [
                "-1".to_string(),
                (TokenAmount::max().into_bigint() + 1u8).to_string(),
            ] {
                assert!(Options::try_parse_from(["node", "run", flag, &value]).is_err());
            }
        }
    }

    #[test]
    fn token_amount_limits_reject_values_outside_the_token_range() {
        for field in [
            "genesis-block-data.bond-minimum",
            "genesis-block-data.bond-maximum",
            "min-phlo-price",
        ] {
            for value in [
                "-1".to_string(),
                (TokenAmount::max().into_bigint() + 1u8).to_string(),
            ] {
                let override_config = format!("casper.{field} = \"{value}\"");
                let result: Result<NodeConf, _> = hocon::HoconLoader::new()
                    .load_str(EMBEDDED_DEFAULTS)
                    .unwrap()
                    .load_str(&override_config)
                    .unwrap()
                    .resolve();
                assert!(result.is_err(), "{field}={value}");
            }
        }
    }

    fn load(overrides: &str) -> Result<NodeConf, hocon::Error> {
        hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)?
            .load_str(overrides)?
            .resolve()
    }

    #[test]
    fn comm_throughput_can_be_enabled() {
        let cfg = load("metrics.comm-throughput = true").unwrap();
        assert!(cfg.metrics.prometheus && cfg.metrics.comm_throughput);
    }

    #[test]
    fn deploy_pool_limits_default_and_allow_explicit_overrides() {
        use block_storage::rust::deploy::key_value_deploy_storage::DeployPoolLimits;

        let defaults = DeployPoolLimits::default();
        let base = load("").unwrap();
        assert_eq!(base.casper.deploy_admission, defaults);
        assert_eq!(base.api_server.deploy_max_inflight, None);
        let resolved = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .unwrap()
            .hocon()
            .unwrap();
        let hocon::Hocon::Hash(mut missing) = resolved["casper"].clone() else {
            panic!("expected a casper configuration object");
        };
        missing.remove("deploy-admission");
        let parsed: casper::rust::casper_conf::CasperConf =
            hocon::Hocon::Hash(missing).resolve().unwrap();
        assert_eq!(parsed.deploy_admission, defaults);
        let inflight = load("api-server.deploy-max-inflight = 2").unwrap();
        assert_eq!(inflight.casper.deploy_admission, defaults);
        assert_eq!(inflight.api_server.deploy_max_inflight, Some(2));
        let no_inflight = load("api-server.deploy-max-inflight = null").unwrap();
        assert_eq!(no_inflight.api_server.deploy_max_inflight, None);
        let configured =
            load("casper.deploy-admission { max-records = 128, max-bytes = 4096 }").unwrap();
        assert_eq!(configured.casper.deploy_admission, DeployPoolLimits {
            max_records: 128,
            max_bytes: 4096,
        });
        assert_eq!(
            load("casper.deploy-admission.max-records = 128")
                .unwrap()
                .casper
                .deploy_admission,
            DeployPoolLimits {
                max_records: 128,
                ..defaults
            }
        );
        assert!(load("casper.deploy-admission.max-byte = 4096").is_err());
    }

    #[test]
    fn bigint_bond_limits_preserve_defaults_and_explicit_overrides() {
        let base: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(base.casper.genesis_block_data.bond_minimum, 1.into());
        assert_eq!(
            base.casper.genesis_block_data.bond_maximum,
            TokenAmount::max()
        );
        let configured: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .unwrap()
            .load_str(
                "casper.genesis-block-data { bond-minimum = \"100000000000000000000\", bond-maximum = \"1000000000000000000000\" }",
            )
            .unwrap()
            .resolve()
            .unwrap();
        assert_eq!(
            configured
                .casper
                .genesis_block_data
                .bond_minimum
                .to_string(),
            "100000000000000000000"
        );
        assert_eq!(
            configured
                .casper
                .genesis_block_data
                .bond_maximum
                .to_string(),
            "1000000000000000000000"
        );
    }

    /// A negative fault-tolerance threshold weakens "finalized" from a BFT
    /// certificate to bare majority agreement per snapshot — a legitimate
    /// test/dev sentinel, but one an operator must choose with eyes open.
    /// Startup surfaces it as a warning; non-negative thresholds stay silent.
    #[test]
    fn a_negative_fault_tolerance_threshold_warns_at_startup() {
        let mut cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        cfg.casper.fault_tolerance_threshold = -1.0;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("fault-tolerance-threshold") && w.contains("majority")),
            "negative ftt must warn that finalization is majority-agreement, got {warnings:?}"
        );

        cfg.casper.fault_tolerance_threshold = 0.0;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings
                .iter()
                .any(|w| w.contains("fault-tolerance-threshold")),
            "non-negative ftt must not warn, got {warnings:?}"
        );
    }

    /// The play budget exists to keep a proposed block citable: a build longer
    /// than `max-parent-depth` heights of heartbeat cadence is born below the
    /// parent-depth horizon and its deploys can only expire. An operator
    /// override above a third of that window defeats the knob's purpose —
    /// startup surfaces it; the derived default and sane overrides stay silent.
    #[test]
    fn an_oversized_deploy_play_budget_warns_at_startup() {
        let mut cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        // Shipped geometry: mpd 15 x check-interval 5s = 75s window; a 60s
        // budget leaves no citability margin at all.
        cfg.casper.deploy_play_budget = Duration::from_secs(60);
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("deploy-play-budget") && w.contains("max-parent-depth")),
            "a budget above a third of the citability window must warn, got {warnings:?}"
        );

        cfg.casper.deploy_play_budget = Duration::from_secs(10);
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings.iter().any(|w| w.contains("deploy-play-budget")),
            "a budget inside the citability margin must not warn, got {warnings:?}"
        );

        cfg.casper.deploy_play_budget = Duration::ZERO;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings.iter().any(|w| w.contains("deploy-play-budget")),
            "the derived sentinel must not warn, got {warnings:?}"
        );

        // Disabled depth checks mean no citability horizon to violate.
        cfg.casper.deploy_play_budget = Duration::from_secs(3600);
        cfg.casper.max_parent_depth = i32::MAX;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings.iter().any(|w| w.contains("deploy-play-budget")),
            "a disabled parent-depth check must not warn on any budget, got {warnings:?}"
        );
    }

    /// A citability window smaller than the FULL re-request recovery span
    /// warns; shipped geometry and a disabled depth check stay silent. The
    /// span, not the first anchor interval, is what has to fit: recovery is
    /// the whole backoff ladder up to the retry budget.
    #[test]
    fn a_citability_window_under_the_recovery_span_warns_at_startup() {
        let mut cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings.iter().any(|w| w.contains("re-request span")),
            "shipped geometry must not warn, got {warnings:?}"
        );

        // 15 x 1s = 15s window against a ~58s full recovery span.
        cfg.casper.max_parent_depth = 15;
        cfg.casper.heartbeat_conf.check_interval = Duration::from_secs(1);
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("re-request span") && w.contains("max-parent-depth")),
            "a citability window under the recovery span must warn, got {warnings:?}"
        );

        cfg.casper.max_parent_depth = i32::MAX;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings.iter().any(|w| w.contains("re-request span")),
            "a disabled parent-depth check must not warn, got {warnings:?}"
        );
    }

    /// Startup must refuse geometry the validity rules are undefined under;
    /// shipped defaults must pass with none of the new warnings.
    #[test]
    fn invalid_consensus_values_fail_startup() {
        let base: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        let shipped = builder::validate_config(&base).expect("shipped defaults must validate");
        assert!(
            !shipped.iter().any(|w| w.contains("network-timeout")
                || w.contains("mergeable-channel-gc")
                || w.contains("depth check disabled")),
            "shipped geometry must be silent on the new checks, got {shipped:?}"
        );

        let mut cfg = base.clone();
        cfg.casper.max_parent_depth = 0;
        let err = builder::validate_config(&cfg).expect_err("max-parent-depth 0 must fail startup");
        assert!(
            err.to_string().contains("parent-spread"),
            "the mpd check itself must fire (not a later geometry check), got: {err}"
        );

        let mut cfg = base.clone();
        cfg.casper.deploy_lifespan = 0;
        assert!(
            builder::validate_config(&cfg).is_err(),
            "deploy-lifespan 0 must fail startup"
        );

        let mut cfg = base.clone();
        cfg.casper.max_phlo_limit = 0;
        let err = builder::validate_config(&cfg).expect_err("max-phlo-limit 0 must fail startup");
        assert!(
            err.to_string().contains("max-phlo-limit"),
            "the cap check itself must fire, got: {err}"
        );

        let mut cfg = base.clone();
        cfg.casper.v6_execution_lag_threshold = 0;
        let err = builder::validate_config(&cfg)
            .expect_err("v6-execution-lag-threshold 0 must fail startup");
        assert!(err.to_string().contains("v6-execution-lag-threshold"));
        assert_eq!(base.casper.v6_execution_lag_threshold, 32);

        let mut cfg = base.clone();
        cfg.casper.v6_fallback_distance = 0;
        let err =
            builder::validate_config(&cfg).expect_err("v6-fallback-distance 0 must fail startup");
        assert!(err.to_string().contains("v6-fallback-distance"));
        assert_eq!(base.casper.v6_fallback_distance, 8);

        let mut cfg = base.clone();
        cfg.casper.genesis_block_data.protocol_version = 6;
        let err = builder::validate_config(&cfg).expect_err("protocol-version 6 must fail startup");
        assert!(err.to_string().contains("protocol-version"), "{err}");
        assert!(err.to_string().contains("fresh genesis"), "{err}");

        let mut cfg = base.clone();
        cfg.casper.genesis_block_data.protocol_version = 2;
        assert!(
            builder::validate_config(&cfg).is_err(),
            "protocol-version 2 must fail startup"
        );

        for (master, validator) in [(true, false), (false, true)] {
            for threshold in [0.0, -0.5] {
                let mut cfg = base.clone();
                cfg.casper.genesis_block_data.protocol_version = 7;
                cfg.casper.genesis_block_data.allow_pending_protocol = true;
                cfg.casper.genesis_ceremony.ceremony_master_mode = master;
                cfg.casper.genesis_ceremony.genesis_validator_mode = validator;
                cfg.casper.fault_tolerance_threshold = threshold;
                let err = builder::validate_config(&cfg)
                    .expect_err("a protocol 7 genesis with a nonpositive threshold must fail");
                assert!(
                    err.to_string().contains("fault-tolerance-threshold"),
                    "{err}"
                );
            }
        }
        let mut cfg = base.clone();
        cfg.casper.genesis_block_data.protocol_version = 7;
        cfg.casper.genesis_ceremony.ceremony_master_mode = false;
        cfg.casper.genesis_ceremony.genesis_validator_mode = false;
        cfg.casper.fault_tolerance_threshold = 0.0;
        assert!(
            builder::validate_config(&cfg).is_ok(),
            "a joining node takes the threshold from chain state"
        );
        let mut cfg = base.clone();
        cfg.casper.genesis_block_data.protocol_version = 1;
        cfg.casper.genesis_ceremony.ceremony_master_mode = true;
        cfg.casper.fault_tolerance_threshold = 0.0;
        assert!(
            builder::validate_config(&cfg).is_ok(),
            "a protocol 1 genesis keeps a zero threshold"
        );

        assert_eq!(base.casper.genesis_block_data.protocol_version, 7);
        assert_eq!(
            base.casper.genesis_block_data.protocol_version,
            casper::rust::casper::CASPER_PROTOCOL_VERSION
        );
        assert!(!base.casper.genesis_block_data.allow_pending_protocol);
        for (master, validator) in [(true, false), (false, true)] {
            let mut cfg = base.clone();
            cfg.casper.genesis_block_data.protocol_version = 7;
            cfg.casper.genesis_ceremony.ceremony_master_mode = master;
            cfg.casper.genesis_ceremony.genesis_validator_mode = validator;
            let warnings = builder::validate_config(&cfg)
                .expect("the ca build admits a protocol 7 genesis without the opt-in");
            assert!(
                warnings.iter().any(|w| w.contains("awaits FIP approval")),
                "{warnings:?}"
            );
        }
        let mut cfg = base.clone();
        cfg.casper.genesis_block_data.protocol_version = 7;
        cfg.casper.genesis_ceremony.ceremony_master_mode = false;
        cfg.casper.genesis_ceremony.genesis_validator_mode = false;
        let warnings = builder::validate_config(&cfg).expect("a joining node is not gated");
        assert!(!warnings.iter().any(|w| w.contains("awaits FIP approval")));

        let mut cfg = base.clone();
        cfg.casper.genesis_block_data.epoch_length = 0;
        assert!(
            builder::validate_config(&cfg).is_err(),
            "epoch-length 0 must fail startup"
        );

        // disable-lfs = true + enable-block-store-gc = true is unsound:
        // genesis-forward replay walks every finalized block body, but
        // block-store GC removes bodies past the citation horizon. The
        // startup check refuses the combination on this node.
        let mut cfg = base.clone();
        cfg.protocol_client.disable_lfs = true;
        cfg.casper.enable_block_store_gc = true;
        cfg.casper.enable_history_pruning = false;
        let err = builder::validate_config(&cfg)
            .expect_err("disable-lfs + block-store GC must fail startup");
        assert!(
            err.to_string().contains("disable-lfs")
                && err.to_string().contains("enable-block-store-gc"),
            "error must name both flags, got: {err}"
        );

        // disable-lfs = true + enable-history-pruning = true is unsound
        // for the same reason — the pruner sweeps historical trie nodes
        // a genesis-forward replay would reset into.
        let mut cfg = base;
        cfg.protocol_client.disable_lfs = true;
        cfg.casper.enable_block_store_gc = false;
        cfg.casper.enable_history_pruning = true;
        let err = builder::validate_config(&cfg)
            .expect_err("disable-lfs + history-pruning must fail startup");
        assert!(
            err.to_string().contains("disable-lfs")
                && err.to_string().contains("enable-history-pruning"),
            "error must name both flags, got: {err}"
        );
    }

    /// Side-effect configurations warn: the mpd sentinel disables terminal
    /// deploy verdicts, an oversized network timeout taxes every proposal
    /// round, and disabled mergeable-GC grows the store without bound.
    #[test]
    fn side_effect_configurations_warn_at_startup() {
        let base: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        let mut cfg = base.clone();
        cfg.casper.max_parent_depth = i32::MAX;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings.iter().any(|w| w.contains("depth check disabled")),
            "the mpd sentinel must surface its terminal-verdict side effect, got {warnings:?}"
        );

        let mut cfg = base.clone();
        cfg.protocol_client.network_timeout = Duration::from_secs(15);
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings.iter().any(|w| w.contains("network-timeout")),
            "a network timeout above the proposal cadence must warn, got {warnings:?}"
        );

        let mut cfg = base;
        cfg.casper.enable_mergeable_channel_gc = false;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings.iter().any(|w| w.contains("mergeable-channel-gc")),
            "disabled mergeable-GC must warn about unbounded growth, got {warnings:?}"
        );
    }

    /// The shipped default and the serde fallback must agree, or a sparse
    /// operator conf that omits the key silently disables GC (the drift the
    /// heartbeat pinned/fallback test exists to catch, same class).
    #[test]
    fn mergeable_gc_fallback_matches_shipped_default() {
        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");
        assert!(cfg.casper.enable_mergeable_channel_gc, "shipped default");
        assert_eq!(
            cfg.casper.enable_mergeable_channel_gc,
            casper::rust::casper_conf::default_enable_mergeable_channel_gc(),
            "serde fallback must match the shipped default"
        );
    }

    /// Same class as `mergeable_gc_fallback_matches_shipped_default`: a sparse
    /// operator conf omitting the key must land on the shipped default, not
    /// on a quietly different serde fallback.
    #[test]
    fn block_store_gc_fallback_matches_shipped_default() {
        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");
        assert!(cfg.casper.enable_block_store_gc, "shipped default");
        assert_eq!(
            cfg.casper.enable_block_store_gc,
            casper::rust::casper_conf::default_enable_block_store_gc(),
            "serde fallback must match the shipped default"
        );
    }

    #[test]
    fn finalizer_cache_and_rerun_fallbacks_match_shipped_defaults() {
        use casper::rust::casper_conf::{
            default_finalizer_oracle_cache_ancestors,
            default_finalizer_oracle_cache_justifications,
            default_finalizer_oracle_cache_self_justifications, default_finalizer_timeout_reruns,
        };
        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");
        assert_eq!(
            cfg.casper.finalizer_oracle_cache_justifications,
            default_finalizer_oracle_cache_justifications()
        );
        assert_eq!(
            cfg.casper.finalizer_oracle_cache_self_justifications,
            default_finalizer_oracle_cache_self_justifications()
        );
        assert_eq!(
            cfg.casper.finalizer_oracle_cache_ancestors,
            default_finalizer_oracle_cache_ancestors()
        );
        assert_eq!(
            cfg.casper.finalizer_timeout_reruns,
            default_finalizer_timeout_reruns()
        );
        assert_eq!(
            cfg.casper.finalizer_derivation_budget,
            casper::rust::casper_conf::default_finalizer_derivation_budget()
        );
        assert_eq!(
            cfg.casper.finalizer_step_backstop,
            casper::rust::casper_conf::default_finalizer_step_backstop()
        );
        assert_eq!(
            cfg.casper.finalizer_cursor_max_invalidations,
            casper::rust::casper_conf::default_finalizer_cursor_max_invalidations()
        );
        assert_eq!(
            cfg.casper.deploy_pool_blocks_of_backlog,
            casper::rust::casper_conf::default_deploy_pool_blocks_of_backlog()
        );
        assert_eq!(
            cfg.casper.proposal_pacing_floor_distance,
            casper::rust::casper_conf::default_proposal_pacing_floor_distance()
        );
        assert_eq!(cfg.casper.rejection_search_cap_from_height, None);
        assert_eq!(
            cfg.casper.rejection_search_group_branch_cap,
            casper::rust::casper_conf::default_rejection_search_group_branch_cap()
        );
        assert_eq!(
            cfg.casper.v6_retained_records,
            casper::rust::casper_conf::default_v6_retained_records()
        );
        assert_eq!(
            cfg.casper.v6_conservation_audit_interval,
            casper::rust::casper_conf::default_v6_conservation_audit_interval()
        );
        assert_eq!(
            cfg.casper.offer_rejection_log_capacity,
            casper::rust::casper_conf::default_offer_rejection_log_capacity()
        );
        assert_eq!(
            cfg.casper.offer_rejection_reason_bytes,
            casper::rust::casper_conf::default_offer_rejection_reason_bytes()
        );
    }

    /// I5: the stale-recovery interval must exceed the heartbeat tick, or
    /// the empty-frontier cap's per-validator exemption opens every tick.
    #[test]
    fn stale_recovery_interval_must_exceed_the_heartbeat_tick() {
        let base: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        let shipped = builder::validate_config(&base).expect("shipped geometry must validate");
        assert!(
            !shipped
                .iter()
                .any(|w| w.contains("stale-recovery-min-interval")),
            "shipped geometry must be silent on I5, got {shipped:?}"
        );

        // The boundary: interval == tick is the largest rejected value.
        let mut cfg = base.clone();
        cfg.casper.heartbeat_conf.stale_recovery_min_interval =
            Some(cfg.casper.heartbeat_conf.check_interval);
        let err = builder::validate_config(&cfg)
            .expect_err("an interval at the tick leaves the width cap unbound");
        assert!(
            err.to_string().contains("never binds"),
            "the error must name the unbound cap, got {err}"
        );

        let mut cfg = base.clone();
        cfg.casper.heartbeat_conf.stale_recovery_min_interval =
            Some(cfg.casper.heartbeat_conf.check_interval + std::time::Duration::from_millis(1));
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings
                .iter()
                .any(|w| w.contains("stale-recovery-min-interval")),
            "an interval above the tick must pass, got {warnings:?}"
        );

        for tick_ms in [1, 2_000, 5_000, 60_000] {
            let mut cfg = base.clone();
            cfg.casper.heartbeat_conf.check_interval = std::time::Duration::from_millis(tick_ms);
            cfg.casper.heartbeat_conf.stale_recovery_min_interval = None;
            builder::validate_config(&cfg).unwrap_or_else(|e| {
                panic!("the derived interval must satisfy I5 at a {tick_ms}ms tick, got {e}")
            });
        }
    }

    /// I3/I4 width-cap geometry: shipped values pass silently; a cap above
    /// the local max-parent-depth warns (the authoritative judgement runs
    /// against the chain-adopted depth); a cap at or below the hard tier
    /// warns.
    #[test]
    fn width_cap_geometry_is_validated_at_startup() {
        let base: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");

        let shipped = builder::validate_config(&base).expect("shipped geometry must validate");
        assert!(
            !shipped
                .iter()
                .any(|w| w.contains("empty-frontier-max-unfinalized-blocks")
                    || (w.contains("deploy-lifespan") && w.contains("max-parent-depth"))),
            "shipped geometry must be silent on the width-cap checks, got {shipped:?}"
        );

        let mut cfg = base.clone();
        cfg.casper
            .heartbeat_conf
            .advanced
            .empty_frontier_max_unfinalized_blocks = 64;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("empty-frontier-max-unfinalized-blocks")
                    && w.contains("exceeds")),
            "a width cap above the local max-parent-depth must warn, got {warnings:?}"
        );

        // The boundary itself: cap == mpd is the largest silent cap.
        let mut cfg = base.clone();
        cfg.casper
            .heartbeat_conf
            .advanced
            .empty_frontier_max_unfinalized_blocks = cfg.casper.max_parent_depth as i64;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            !warnings.iter().any(|w| w.contains("exceeds")),
            "a width cap equal to max-parent-depth must not warn, got {warnings:?}"
        );
        let mut cfg = base.clone();
        cfg.casper
            .heartbeat_conf
            .advanced
            .empty_frontier_max_unfinalized_blocks = cfg.casper.max_parent_depth as i64 + 1;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings.iter().any(|w| w.contains("exceeds")),
            "a width cap one above max-parent-depth must warn, got {warnings:?}"
        );

        let mut cfg = base.clone();
        cfg.casper.max_parent_depth = i32::MAX;
        cfg.casper
            .heartbeat_conf
            .advanced
            .empty_frontier_max_unfinalized_blocks = 64;
        assert!(
            builder::validate_config(&cfg).is_ok(),
            "a disabled depth check leaves no citability depth for the cap to violate"
        );

        let mut cfg = base.clone();
        cfg.casper
            .heartbeat_conf
            .advanced
            .empty_frontier_max_unfinalized_blocks = 4;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("empty-frontier-max-unfinalized-blocks")
                    && w.contains("backpressure")),
            "a cap at or below the hard backpressure tier must warn, got {warnings:?}"
        );

        let mut cfg = base;
        cfg.casper.deploy_lifespan = 15;
        let warnings = builder::validate_config(&cfg).expect("validate");
        assert!(
            warnings
                .iter()
                .any(|w| w.contains("deploy-lifespan") && w.contains("citability window")),
            "a lifespan at or below max-parent-depth must warn, got {warnings:?}"
        );
    }

    #[test]
    fn shipped_defaults_name_no_bootstrap_peer() {
        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");
        assert_eq!(cfg.protocol_client.bootstrap, "");
    }

    /// The full heartbeat block, pinned twice over: the SHIPPED defaults.conf
    /// values, and the serde fallbacks a sparse operator conf (omitting every
    /// optional heartbeat key) lands on. The two must be identical — a
    /// deployment that copies less of the file must not get different
    /// behavior than every tested one (self-propose-cooldown once shipped 3 s
    /// while the code fallback was 15 s, and frontier-chase-max-lag shipped
    /// 20 against a fallback of 0, the configuration the file itself warns
    /// stops validators contributing under load).
    #[test]
    fn the_heartbeat_block_ships_pinned_values_and_matching_fallbacks() {
        let cfg: NodeConf = hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf");
        let shipped = &cfg.casper.heartbeat_conf;

        assert!(shipped.enabled);
        assert_eq!(shipped.check_interval, Duration::from_secs(3));
        assert_eq!(shipped.max_lfb_age, Duration::from_secs(3));
        assert_eq!(shipped.self_propose_cooldown, Duration::from_secs(3));
        assert_eq!(shipped.stale_recovery_min_interval, None);
        assert_eq!(
            shipped.resolved_stale_recovery_min_interval(),
            Duration::from_millis(4_500)
        );
        assert_eq!(shipped.finality_progress_timeout, Duration::from_secs(30));
        assert_eq!(shipped.deploy_finalization_grace, Duration::from_secs(25));
        assert_eq!(shipped.advanced.frontier_chase_max_lag, 20);
        assert_eq!(shipped.advanced.pending_deploy_max_lag, 20);
        assert_eq!(shipped.advanced.deploy_recovery_max_lag, 64);
        assert_eq!(shipped.advanced.empty_frontier_max_unfinalized_blocks, 12);

        let sparse: casper::rust::casper_conf::HeartbeatConf = hocon::HoconLoader::new()
            .load_str(
                r#"
                enabled = true
                check-interval = 3 seconds
                max-lfb-age = 3 seconds
                "#,
            )
            .expect("load sparse heartbeat conf")
            .resolve()
            .expect("deserialize HeartbeatConf");
        assert_eq!(sparse.self_propose_cooldown, shipped.self_propose_cooldown);
        assert_eq!(
            sparse.stale_recovery_min_interval,
            shipped.stale_recovery_min_interval
        );
        assert_eq!(
            sparse.finality_progress_timeout,
            shipped.finality_progress_timeout
        );
        assert_eq!(
            sparse.deploy_finalization_grace,
            shipped.deploy_finalization_grace
        );
        assert_eq!(sparse.advanced, shipped.advanced);
    }
}
