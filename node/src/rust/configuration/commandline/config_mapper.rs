//! Configuration mapper for merging CLI options to with configuration
//!
//! This module provides functionality to map command-line options into a configuration

use super::options::Options;
use crate::rust::configuration::commandline::options::OptionsSubCommand;
use crate::rust::configuration::NodeConf;

/// Configuration mapper for converting CLI options to configuration
pub trait ConfigMapper<T> {
    fn override_config_values(&mut self, options: Options);
    fn try_override_value<V>(config_value: &mut V, value: Option<V>);
    fn try_override_option<V>(config_value: &mut Option<V>, value: Option<V>);
    fn try_override_bool(config_value: &mut bool, value: bool);
}

impl ConfigMapper<Options> for NodeConf {
    /// Override config values with CLI provided options
    fn override_config_values(&mut self, options: Options) {
        if let Some(OptionsSubCommand::Run(run)) = options.subcommand {
            Self::try_override_option(&mut self.soak_observer, run.soak_observer);
            Self::try_override_bool(&mut self.standalone, run.standalone);
            Self::try_override_bool(&mut self.autopropose, run.autopropose);
            Self::try_override_bool(&mut self.dev_mode, run.dev_mode);
            // Protocol server fields
            Self::try_override_bool(&mut self.protocol_server.dynamic_ip, run.dynamic_ip);
            Self::try_override_bool(&mut self.protocol_server.no_upnp, run.no_upnp);
            Self::try_override_bool(
                &mut self.protocol_server.allow_private_addresses,
                run.allow_private_addresses,
            );
            Self::try_override_bool(
                &mut self.protocol_server.disable_state_exporter,
                run.disable_state_exporter,
            );
            // `--network-id` must override BOTH protocol_server.network_id
            // (what this node accepts) and protocol_client.network_id (what
            // it sends on outbound messages). HOCON uses a substitution
            // `protocol-client.network-id = ${protocol-server.network-id}`
            // to keep them in sync at load time, but by this point the
            // substitution has already resolved, so overriding only
            // protocol_server leaves the client stuck on the HOCON default.
            Self::try_override_value(&mut self.protocol_server.network_id, run.network_id.clone());
            Self::try_override_value(&mut self.protocol_client.network_id, run.network_id);
            Self::try_override_option(&mut self.protocol_server.host, run.host);
            Self::try_override_bool(
                &mut self.protocol_server.use_random_ports,
                run.use_random_ports,
            );
            Self::try_override_value(&mut self.protocol_server.port, run.protocol_port);
            Self::try_override_value(
                &mut self.protocol_server.grpc_max_recv_message_size,
                run.protocol_grpc_max_recv_message_size,
            );
            Self::try_override_value(
                &mut self.protocol_server.grpc_max_recv_stream_message_size,
                run.protocol_grpc_max_recv_stream_message_size,
            );
            Self::try_override_value(
                &mut self.protocol_server.max_message_consumers,
                run.protocol_max_message_consumers,
            );

            // Protocol client fields
            Self::try_override_bool(&mut self.protocol_client.disable_lfs, run.disable_lfs);
            Self::try_override_value(&mut self.protocol_client.bootstrap, run.bootstrap);
            Self::try_override_value(
                &mut self.protocol_client.network_timeout,
                run.network_timeout,
            );
            Self::try_override_value(
                &mut self.protocol_client.batch_max_connections,
                run.protocol_max_connections,
            );
            Self::try_override_value(
                &mut self.protocol_client.grpc_max_recv_message_size,
                run.protocol_grpc_max_recv_message_size,
            );
            Self::try_override_value(
                &mut self.protocol_client.grpc_stream_chunk_size,
                run.protocol_grpc_stream_chunk_size,
            );

            // Peers discovery fields
            Self::try_override_value(&mut self.peers_discovery.port, run.discovery_port);
            Self::try_override_value(
                &mut self.peers_discovery.lookup_interval,
                run.discovery_lookup_interval,
            );
            Self::try_override_value(
                &mut self.peers_discovery.cleanup_interval,
                run.discovery_cleanup_interval,
            );
            Self::try_override_value(
                &mut self.peers_discovery.heartbeat_batch_size,
                run.discovery_heartbeat_batch_size,
            );
            Self::try_override_value(
                &mut self.peers_discovery.heartbeat_failure_threshold,
                run.discovery_heartbeat_failure_threshold,
            );
            Self::try_override_value(
                &mut self.peers_discovery.init_wait_loop_interval,
                run.discovery_init_wait_loop_interval,
            );

            // API server fields
            Self::try_override_bool(
                &mut self.api_server.enable_reporting,
                run.api_enable_reporting,
            );
            Self::try_override_value(
                &mut self.api_server.port_grpc_external,
                run.api_port_grpc_external,
            );
            Self::try_override_value(
                &mut self.api_server.port_grpc_internal,
                run.api_port_grpc_internal,
            );
            Self::try_override_value(&mut self.api_server.port_http, run.api_port_http);
            Self::try_override_value(
                &mut self.api_server.port_admin_http,
                run.api_port_admin_http,
            );
            Self::try_override_option(
                &mut self.api_server.mempool_admin_socket,
                run.api_mempool_admin_socket,
            );
            Self::try_override_value(&mut self.api_server.host, run.api_host);
            Self::try_override_value(
                &mut self.api_server.grpc_max_recv_message_size,
                run.api_grpc_max_recv_message_size,
            );
            Self::try_override_value(
                &mut self.api_server.max_blocks_limit,
                run.api_max_blocks_limit,
            );
            Self::try_override_value(
                &mut self.api_server.exploratory_deploy_max_concurrent,
                run.api_exploratory_deploy_max_concurrent,
            );
            Self::try_override_value(
                &mut self.api_server.exploratory_deploy_phlo_limit,
                run.api_exploratory_deploy_phlo_limit,
            );
            Self::try_override_value(
                &mut self.api_server.exploratory_deploy_execution_timeout,
                run.api_exploratory_deploy_execution_timeout,
            );
            Self::try_override_value(
                &mut self.api_server.keep_alive_time,
                run.api_keep_alive_time,
            );
            Self::try_override_value(
                &mut self.api_server.keep_alive_timeout,
                run.api_keep_alive_timeout,
            );
            Self::try_override_value(
                &mut self.api_server.tcp_keepalive_time,
                run.api_tcp_keepalive_time,
            );
            Self::try_override_value(
                &mut self.api_server.request_timeout,
                run.api_request_timeout,
            );
            Self::try_override_value(
                &mut self.api_server.max_connection_age,
                run.api_max_connection_age,
            );
            Self::try_override_value(
                &mut self.api_server.max_connection_age_grace,
                run.api_max_connection_age_grace,
            );

            // Storage fields
            Self::try_override_value(&mut self.storage.data_dir, run.data_dir);

            // TLS fields
            Self::try_override_value(&mut self.tls.key_path, run.tls_key_path);
            Self::try_override_value(&mut self.tls.certificate_path, run.tls_certificate_path);

            // Metrics fields
            Self::try_override_bool(&mut self.metrics.prometheus, run.prometheus);
            Self::try_override_bool(&mut self.metrics.influxdb, run.influxdb);
            Self::try_override_bool(&mut self.metrics.influxdb_udp, run.influxdb_udp);
            Self::try_override_bool(&mut self.metrics.zipkin, run.zipkin);
            Self::try_override_bool(&mut self.metrics.sigar, run.sigar);

            // Dev fields
            Self::try_override_option(&mut self.dev.deployer_private_key, run.deployer_private_key);

            // Casper configuration fields
            Self::try_override_value(&mut self.casper.shard_name, run.shard_name);
            Self::try_override_value(
                &mut self.casper.fault_tolerance_threshold,
                run.fault_tolerance_threshold,
            );
            Self::try_override_value(&mut self.casper.finalization_rate, run.finalization_rate);
            Self::try_override_value(
                &mut self.casper.max_number_of_parents,
                run.max_number_of_parents,
            );
            Self::try_override_value(&mut self.casper.max_parent_depth, run.max_parent_depth);
            Self::try_override_value(&mut self.casper.deploy_lifespan, run.deploy_lifespan);
            Self::try_override_value(
                &mut self.casper.synchrony_constraint_threshold,
                run.synchrony_constraint_threshold,
            );
            Self::try_override_value(
                &mut self.casper.synchrony_finalized_baseline_enabled,
                run.synchrony_finalized_baseline_enabled,
            );
            Self::try_override_value(
                &mut self.casper.synchrony_finalized_baseline_max_distance,
                run.synchrony_finalized_baseline_max_distance,
            );
            Self::try_override_value(
                &mut self.casper.height_constraint_threshold,
                run.height_constraint_threshold,
            );
            Self::try_override_value(
                &mut self.casper.max_user_deploys_per_block,
                run.max_user_deploys_per_block,
            );
            Self::try_override_option(
                &mut self.casper.validator_public_key,
                run.validator_public_key,
            );
            Self::try_override_option(
                &mut self.casper.validator_private_key,
                run.validator_private_key,
            );
            Self::try_override_option(
                &mut self.casper.validator_private_key_path,
                run.validator_private_key_path,
            );
            Self::try_override_option(
                &mut self.casper.signing_record_path,
                run.signing_record_path,
            );
            Self::try_override_value(
                &mut self.casper.casper_loop_interval,
                run.casper_loop_interval,
            );
            Self::try_override_value(
                &mut self.casper.fork_choice_stale_threshold,
                run.fork_choice_stale_threshold,
            );
            Self::try_override_value(
                &mut self.casper.fork_choice_check_if_stale_interval,
                run.fork_choice_check_if_stale_interval,
            );
            Self::try_override_value(
                &mut self.casper.round_robin_dispatcher.max_peer_queue_size,
                run.frrd_max_peer_queue_size,
            );
            Self::try_override_value(
                &mut self.casper.round_robin_dispatcher.give_up_after_skipped,
                run.frrd_give_up_after_skipped,
            );
            Self::try_override_value(
                &mut self.casper.round_robin_dispatcher.drop_peer_after_retries,
                run.frrd_drop_peer_after_retries,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.bonds_file,
                run.bonds_file,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.wallets_file,
                run.wallets_file,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.bond_minimum,
                run.bond_minimum,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.bond_maximum,
                run.bond_maximum,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.epoch_length,
                run.epoch_length,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.quarantine_length,
                run.quarantine_length,
            );
            let genesis = &mut self.casper.genesis_block_data;
            Self::try_override_value(
                &mut genesis.leaky_bucket_reward_rate_ppm,
                run.leaky_bucket_reward_rate_ppm,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_lambda_base_ppm,
                run.leaky_bucket_lambda_base_ppm,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_theta_eject_ppm,
                run.leaky_bucket_theta_eject_ppm,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_eject_observation_blocks,
                run.leaky_bucket_eject_observation_blocks,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_breadth_exponent,
                run.leaky_bucket_breadth_exponent,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_recency_reference_ppm,
                run.leaky_bucket_recency_reference_ppm,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_vote_list_bound,
                run.leaky_bucket_vote_list_bound,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_max_overflow_claim_minimum_bonds,
                run.leaky_bucket_max_overflow_claim_minimum_bonds,
            );
            Self::try_override_value(
                &mut genesis.leaky_bucket_failed_claim_fee_ppm,
                run.leaky_bucket_failed_claim_fee_ppm,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.number_of_active_validators,
                run.number_of_active_validators,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.native_token_name,
                run.native_token_name,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.native_token_symbol,
                run.native_token_symbol,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.native_token_decimals,
                run.native_token_decimals,
            );
            Self::try_override_value(
                &mut self.casper.genesis_block_data.genesis_block_number,
                run.genesis_block_number,
            );

            Self::try_override_value(
                &mut self.casper.genesis_ceremony.required_signatures,
                run.required_signatures,
            );
            Self::try_override_value(
                &mut self.casper.genesis_ceremony.approve_interval,
                run.approve_interval,
            );
            Self::try_override_value(
                &mut self.casper.genesis_ceremony.approve_duration,
                run.approve_duration,
            );
            Self::try_override_value(
                &mut self.casper.genesis_ceremony.autogen_shard_size,
                run.autogen_shard_size,
            );
            tracing::info!(
                "genesis_ceremony genesis_validator_mode: {:?}",
                self.casper.genesis_ceremony.genesis_validator_mode
            );
            tracing::info!(
                "genesis_ceremony ceremony_master_mode: {:?}",
                self.casper.genesis_ceremony.ceremony_master_mode
            );
            Self::try_override_bool(
                &mut self.casper.genesis_ceremony.genesis_validator_mode,
                run.genesis_validator,
            );
            Self::try_override_bool(
                &mut self.casper.genesis_ceremony.ceremony_master_mode,
                run.standalone,
            );
            if run.ceremony_master_mode {
                self.casper.genesis_ceremony.ceremony_master_mode = true;
            }
            Self::try_override_value(&mut self.casper.min_phlo_price, run.min_phlo_price);
            Self::try_override_value(&mut self.casper.max_phlo_limit, run.max_phlo_limit);

            // Mergeable channel GC overrides
            if run.disable_mergeable_channel_gc {
                self.casper.enable_mergeable_channel_gc = false;
            } else if run.enable_mergeable_channel_gc {
                self.casper.enable_mergeable_channel_gc = true;
            }

            // Block-store GC overrides
            if run.disable_block_store_gc {
                self.casper.enable_block_store_gc = false;
            } else if run.enable_block_store_gc {
                self.casper.enable_block_store_gc = true;
            }
            Self::try_override_value(
                &mut self.casper.mergeable_channels_gc_interval,
                run.mergeable_channels_gc_interval,
            );

            // Heartbeat configuration overrides
            // Keep backward compatibility with --heartbeat-disabled while preserving
            // explicit enable behavior.
            if run.heartbeat_disabled {
                self.casper.heartbeat_conf.enabled = false;
            } else if run.heartbeat_enabled {
                self.casper.heartbeat_conf.enabled = true;
            }
            // --heartbeat-disabled is a dedicated flag that explicitly sets enabled=false.
            // It takes precedence over --heartbeat-enabled if both are somehow provided.
            if run.heartbeat_disabled {
                self.casper.heartbeat_conf.enabled = false;
            }
            Self::try_override_value(
                &mut self.casper.heartbeat_conf.check_interval,
                run.heartbeat_check_interval,
            );
            Self::try_override_value(
                &mut self.casper.heartbeat_conf.max_lfb_age,
                run.heartbeat_max_lfb_age,
            );
            Self::try_override_value(
                &mut self.casper.heartbeat_conf.self_propose_cooldown,
                run.heartbeat_self_propose_cooldown,
            );
            Self::try_override_option(
                &mut self.casper.heartbeat_conf.stale_recovery_min_interval,
                run.heartbeat_stale_recovery_min_interval,
            );
            Self::try_override_value(
                &mut self.casper.heartbeat_conf.deploy_finalization_grace,
                run.heartbeat_deploy_finalization_grace,
            );
            Self::try_override_value(
                &mut self.casper.heartbeat_conf.advanced.frontier_chase_max_lag,
                run.heartbeat_advanced_frontier_chase_max_lag,
            );
            Self::try_override_value(
                &mut self.casper.heartbeat_conf.advanced.pending_deploy_max_lag,
                run.heartbeat_advanced_pending_deploy_max_lag,
            );
            Self::try_override_value(
                &mut self.casper.heartbeat_conf.advanced.deploy_recovery_max_lag,
                run.heartbeat_advanced_deploy_recovery_max_lag,
            );
            Self::try_override_value(
                &mut self
                    .casper
                    .heartbeat_conf
                    .advanced
                    .empty_frontier_max_unfinalized_blocks,
                run.heartbeat_advanced_empty_frontier_max_unfinalized_blocks,
            );

            // File I/O FIP static-provisioning CLI vecs.  Move the
            // parsed `Vec<CliStatic{File,Dir}Arg>` off `RunOptions`
            // into `Storage` so `setup_node_program` can thread them
            // into `merge_and_validate` without reaching back into
            // the clap options struct.  Replace semantics: a CLI
            // invocation always sets the slot (empty vec included),
            // mirroring the "last run wins" posture of the other
            // overrides.
            self.storage.cli_oracle_static_files = run.oracle_static_files;
            self.storage.cli_oracle_static_dirs = run.oracle_static_dirs;
            self.storage.cli_consensus_static_files = run.consensus_static_files;
            self.storage.cli_consensus_static_dirs = run.consensus_static_dirs;
        }
    }

    fn try_override_value<V>(config_value: &mut V, value: Option<V>) {
        if let Some(value) = value {
            *config_value = value;
        }
    }

    fn try_override_bool(config_value: &mut bool, value: bool) {
        if value {
            *config_value = value;
        }
    }

    fn try_override_option<V>(config_value: &mut Option<V>, value: Option<V>) {
        if let Some(value) = value {
            *config_value = Some(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::time::Duration;

    use clap::Parser;

    use super::*;
    use crate::rust::configuration::commandline::options::{OptionsSubCommand, RunOptions};

    #[test]
    fn test_parse_args() {
        let argv = vec![
        "rnode",
        "run",
        "--standalone",
        "--dev-mode",
        "--host=localhost",
        "--bootstrap=rnode://de6eed5d00cf080fc587eeb412cb31a75fd10358@52.119.8.109?protocol=40400&discovery=40404",
        "--network-id=testnet",
        "--no-upnp",
        "--dynamic-ip",
        "--autogen-shard-size=111111",
        "--use-random-ports",
        "--allow-private-addresses",
        "--network-timeout=111111seconds",
        "--discovery-port=11111",
        "--discovery-lookup-interval=111111seconds",
        "--discovery-cleanup-interval=111111seconds",
        "--discovery-heartbeat-batch-size=111111",
        "--discovery-init-wait-loop-interval=111111seconds",
        "--protocol-port=11111",
        "--protocol-grpc-max-recv-message-size=111111",
        "--protocol-grpc-max-recv-stream-message-size=111111",
        "--protocol-grpc-stream-chunk-size=111111",
        "--protocol-max-connections=111111",
        "--protocol-max-message-consumers=111111",
        "--disable-state-exporter",
        "--tls-certificate-path=/var/lib/rnode/node.certificate.pem",
        "--tls-key-path=/var/lib/rnode/node.key.pem",
        "--api-host=localhost",
        "--api-port-grpc-external=11111",
        "--api-port-grpc-internal=11111",
        "--api-port-http=11111",
        "--api-port-admin-http=11111",
        "--api-mempool-admin-socket=/run/node/mempool.sock",
        "--api-grpc-max-recv-message-size=111111",
        "--api-max-blocks-limit=111111",
        "--api-enable-reporting",
        "--api-exploratory-deploy-max-concurrent=111111",
        "--api-exploratory-deploy-phlo-limit=111111",
        "--api-exploratory-deploy-execution-timeout=111111seconds",
        "--api-keep-alive-time=111111seconds",
        "--api-keep-alive-timeout=111111seconds",
        "--api-tcp-keepalive-time=111111seconds",
        "--api-request-timeout=111111seconds",
        "--api-max-connection-age=111111seconds",
        "--api-max-connection-age-grace=111111seconds",
        "--data-dir=/var/lib/rnode",
        "--shard-name=root",
        "--fault-tolerance-threshold=111111",
        "--validator-public-key=111111",
        "--validator-private-key=111111",
        "--validator-private-key-path=/var/lib/rnode/pem.key",
        "--signing-record-path=/var/lib/rnode-signing/record",
        "--casper-loop-interval=111111seconds",
        "--finalization-rate=111111",
        "--max-number-of-parents=111111",
        "--max-parent-depth=111111",
        "--deploy-lifespan=111111",
        "--fork-choice-stale-threshold=111111seconds",
        "--fork-choice-check-if-stale-interval=111111seconds",
        "--mergeable-channels-gc-interval=111111seconds",
        "--synchrony-constraint-threshold=111111",
        "--height-constraint-threshold=111111",
        "--max-user-deploys-per-block=777777",
        "--max-phlo-limit=888888",
        "--frrd-max-peer-queue-size=111111",
        "--frrd-give-up-after-skipped=111111",
        "--frrd-drop-peer-after-retries=111111",
        "--bonds-file=/var/lib/rnode/genesis/bonds1.txt",
        "--wallets-file=/var/lib/rnode/genesis/wallets1.txt",
        "--bond-minimum=111111",
        "--bond-maximum=111111",
        "--epoch-length=111111",
        "--quarantine-length=111111",
        "--leaky-bucket-reward-rate-ppm=50000",
        "--leaky-bucket-lambda-base-ppm=5000",
        "--leaky-bucket-theta-eject-ppm=800000",
        "--leaky-bucket-eject-observation-blocks=10",
        "--leaky-bucket-breadth-exponent=3",
        "--leaky-bucket-recency-reference-ppm=900000",
        "--leaky-bucket-vote-list-bound=7",
        "--leaky-bucket-max-overflow-claim-minimum-bonds=4",
        "--leaky-bucket-failed-claim-fee-ppm=2500",
        "--genesis-block-number=222",
        "--number-of-active-validators=111111",
        "--deploy-timestamp=111111",
        "--required-signatures=111111",
        "--approve-interval=111111seconds",
        "--approve-duration=111111seconds",
        "--genesis-validator",
        "--disable-lfs",
        "--prometheus",
        "--influxdb",
        "--influxdb-udp",
        "--zipkin",
        "--sigar",
        "--heartbeat-enabled",
        "--heartbeat-disabled",
        "--heartbeat-check-interval=111111seconds",
        "--heartbeat-max-lfb-age=222222seconds",
        "--heartbeat-self-propose-cooldown=555555seconds",
        "--heartbeat-stale-recovery-min-interval=333333seconds",
        "--heartbeat-deploy-finalization-grace=444444seconds",
        "--heartbeat-advanced-frontier-chase-max-lag=111",
        "--heartbeat-advanced-pending-deploy-max-lag=222",
        "--heartbeat-advanced-deploy-recovery-max-lag=333",
        "--heartbeat-advanced-empty-frontier-max-unfinalized-blocks=444",
        "--synchrony-finalized-baseline-enabled=false",
        "--synchrony-finalized-baseline-max-distance=666666"
        ];

        let res = Options::try_parse_from(argv);
        assert!(res.is_ok());
    }

    #[test]
    fn test_parse_args_heartbeat_disabled() {
        let argv = vec!["rnode", "run", "--heartbeat-disabled"];

        let res = Options::try_parse_from(argv);
        assert!(res.is_ok());

        if let Some(OptionsSubCommand::Run(run)) = res.unwrap().subcommand {
            assert!(run.heartbeat_disabled);
            assert!(!run.heartbeat_enabled);
        } else {
            panic!("Expected run subcommand");
        }
    }

    #[test]
    fn test_parse_args_conflicting_heartbeat_flags_prefer_disabled() {
        let argv = vec![
            "rnode",
            "run",
            "--heartbeat-enabled",
            "--heartbeat-disabled",
        ];

        let res = Options::try_parse_from(argv);
        assert!(res.is_ok());

        if let Some(OptionsSubCommand::Run(run)) = res.unwrap().subcommand {
            assert!(run.heartbeat_disabled);
            assert!(run.heartbeat_enabled);
        } else {
            panic!("Expected run subcommand");
        }
    }

    #[test]
    fn test_parse_args_negative_advanced_lag_rejected() {
        // The advanced lag-cap flags use a value_parser that
        // rejects negative integers; a negative cap would silently
        // disable the corresponding code path in the proposer.
        for flag in &[
            "--heartbeat-advanced-frontier-chase-max-lag",
            "--heartbeat-advanced-pending-deploy-max-lag",
            "--heartbeat-advanced-deploy-recovery-max-lag",
            "--heartbeat-advanced-empty-frontier-max-unfinalized-blocks",
        ] {
            let arg = format!("{flag}=-1");
            let argv = vec!["rnode", "run", &arg];
            match Options::try_parse_from(&argv) {
                Ok(_) => panic!("{flag}=-1 should fail clap parse, got Ok"),
                Err(e) => {
                    let err = e.to_string();
                    assert!(
                        err.contains("value must be >= 0"),
                        "clap error for {flag} should mention non-negative requirement, got: {err}"
                    );
                }
            }
        }
    }

    #[test]
    fn test_parse_args_non_positive_max_phlo_limit_rejected() {
        for value in ["0", "-1"] {
            let arg = format!("--max-phlo-limit={value}");
            let err = Options::try_parse_from(["rnode", "run", &arg])
                .err()
                .expect("a non-positive --max-phlo-limit must fail clap parse")
                .to_string();
            assert!(err.contains(&format!("{value} is not in 1..")), "{err}");
        }
    }

    #[test]
    fn run_preserves_the_configured_mempool_socket_without_a_cli_override() {
        let defaults = crate::rust::configuration::EMBEDDED_DEFAULTS;
        let load = |custom: &str| -> NodeConf {
            hocon::HoconLoader::new()
                .load_str(defaults)
                .unwrap()
                .load_str(custom)
                .unwrap()
                .resolve()
                .unwrap()
        };
        assert!(load("").api_server.mempool_admin_socket.is_none());
        let mut config = load(r#"api-server.mempool-admin-socket = "/run/node/config.sock""#);
        config.override_config_values(Options::try_parse_from(["rnode", "run"]).unwrap());
        assert_eq!(
            config.api_server.mempool_admin_socket,
            Some(PathBuf::from("/run/node/config.sock"))
        );
    }

    #[test]
    fn run_port_flags_override_config_only_when_supplied() {
        let defaults = crate::rust::configuration::EMBEDDED_DEFAULTS;
        let custom = r#"
            protocol-server.port = 20400
            peers-discovery.port = 20404
            api-server {
                port-grpc-external = 20401
                port-grpc-internal = 20402
                port-http = 20403
                port-admin-http = 20405
            }
        "#;
        let load = |custom: &str| -> NodeConf {
            hocon::HoconLoader::new()
                .load_str(defaults)
                .unwrap()
                .load_str(custom)
                .unwrap()
                .resolve()
                .unwrap()
        };
        let ports = |config: &NodeConf| {
            (
                config.protocol_server.port,
                config.peers_discovery.port,
                config.api_server.port_grpc_external,
                config.api_server.port_grpc_internal,
                config.api_server.port_http,
                config.api_server.port_admin_http,
            )
        };

        let mut configured = load(custom);
        configured.override_config_values(Options::try_parse_from(["rnode", "run"]).unwrap());
        assert_eq!(
            ports(&configured),
            (20400, 20404, 20401, 20402, 20403, 20405)
        );

        let mut defaulted = load("");
        defaulted.override_config_values(Options::try_parse_from(["rnode", "run"]).unwrap());
        assert_eq!(
            ports(&defaulted),
            (40400, 40404, 40401, 40402, 40403, 40405)
        );

        let mut overridden = load(custom);
        overridden.override_config_values(
            Options::try_parse_from([
                "rnode",
                "run",
                "--protocol-port=30400",
                "--discovery-port=30404",
                "--api-port-grpc-external=30401",
                "--api-port-grpc-internal=30402",
                "--api-port-http=30403",
                "--api-port-admin-http=30405",
            ])
            .unwrap(),
        );
        assert_eq!(
            ports(&overridden),
            (30400, 30404, 30401, 30402, 30403, 30405)
        );
    }

    #[test]
    fn test_cli_options_override_defaults() {
        // Create CLI options that mirror the Scala test
        let options = Options {
            grpc_host: "localhost".to_string(),
            grpc_port: Some(40401),
            grpc_max_recv_message_size: 16777216,
            profile: Some("docker".to_string()),
            log_level: None,
            log_format: None,
            log_sink: None,
            subcommand: Some(OptionsSubCommand::Run(RunOptions {
                soak_observer: None,
                config_file: None,
                thread_pool_size: None,
                standalone: true,
                bootstrap: Some("rnode://de6eed5d00cf080fc587eeb412cb31a75fd10358@52.119.8.109?protocol=40400&discovery=40404".to_string()),
                network_id: Some("testnet".to_string()),
                autopropose: false,
                no_upnp: true,
                dynamic_ip: true,
                autogen_shard_size: Some(111111),
                disable_lfs: true,
                host: Some("localhost".to_string()),
                use_random_ports: true,
                allow_private_addresses: true,
                disable_state_exporter: true,
                network_timeout: Some(Duration::from_secs(111111)),
                discovery_port: Some(11111),
                discovery_lookup_interval: Some(Duration::from_secs(111111)),
                discovery_cleanup_interval: Some(Duration::from_secs(111111)),
                discovery_heartbeat_batch_size: Some(111111),
                discovery_heartbeat_failure_threshold: Some(111111),
                discovery_init_wait_loop_interval: Some(Duration::from_secs(111111)),
                protocol_port: Some(11111),
                protocol_grpc_max_recv_message_size: Some(111111),
                protocol_grpc_max_recv_stream_message_size: Some(111111),
                protocol_grpc_stream_chunk_size: Some(111111),
                protocol_max_connections: Some(111111),
                protocol_max_message_consumers: Some(111111),
                tls_key_path: Some(PathBuf::from("/var/lib/rnode/node.key.pem")),
                tls_certificate_path: Some(PathBuf::from("/var/lib/rnode/node.certificate.pem")),
                api_host: Some("localhost".to_string()),
                api_port_grpc_external: Some(11111),
                api_port_grpc_internal: Some(11111),
                api_grpc_max_recv_message_size: Some(111111),
                api_port_http: Some(11111),
                api_port_admin_http: Some(11111),
                api_mempool_admin_socket: Some(PathBuf::from("/run/node/mempool.sock")),
                api_max_blocks_limit: Some(111111),
                api_enable_reporting: true,
                api_exploratory_deploy_max_concurrent: Some(111111),
                api_exploratory_deploy_phlo_limit: Some(111111),
                api_exploratory_deploy_execution_timeout: Some(Duration::from_secs(111111)),
                api_keep_alive_time: Some(Duration::from_secs(111111)),
                api_keep_alive_timeout: Some(Duration::from_secs(111111)),
                api_tcp_keepalive_time: Some(Duration::from_secs(111111)),
                api_request_timeout: Some(Duration::from_secs(111111)),
                api_max_connection_age: Some(Duration::from_secs(111111)),
                api_max_connection_age_grace: Some(Duration::from_secs(111111)),
                data_dir: Some(PathBuf::from("/var/lib/rnode")),
                shard_name: Some("root".to_string()),
                fault_tolerance_threshold: Some(111111.0),
                validator_public_key: Some("111111".to_string()),
                validator_private_key: Some("111111".to_string()),
                validator_private_key_path: Some(PathBuf::from("/var/lib/rnode/pem.key")),
                signing_record_path: Some(PathBuf::from("/var/lib/rnode-signing/record")),
                casper_loop_interval: Some(Duration::from_secs(111111)),
                finalization_rate: Some(111111),
                max_number_of_parents: Some(111111),
                max_parent_depth: Some(111111),
                deploy_lifespan: Some(111111),
                fork_choice_stale_threshold: Some(Duration::from_secs(111111)),
                fork_choice_check_if_stale_interval: Some(Duration::from_secs(111111)),
                synchrony_constraint_threshold: Some(111111.0),
                height_constraint_threshold: Some(111111),
                max_user_deploys_per_block: Some(777777),
                frrd_max_peer_queue_size: Some(111111),
                frrd_give_up_after_skipped: Some(111111),
                frrd_drop_peer_after_retries: Some(111111),
                bonds_file: Some("/var/lib/rnode/genesis/bonds1.txt".to_string()),
                wallets_file: Some("/var/lib/rnode/genesis/wallets1.txt".to_string()),
                bond_minimum: Some(111111.into()),
                genesis_block_number: Some(222),
                bond_maximum: Some(111111.into()),
                epoch_length: Some(111111),
                quarantine_length: Some(111111),
                leaky_bucket_reward_rate_ppm: Some(50_000),
                leaky_bucket_lambda_base_ppm: Some(5_000),
                leaky_bucket_theta_eject_ppm: Some(800_000),
                leaky_bucket_eject_observation_blocks: Some(10),
                leaky_bucket_breadth_exponent: Some(3),
                leaky_bucket_recency_reference_ppm: Some(900_000),
                leaky_bucket_vote_list_bound: Some(7),
                leaky_bucket_max_overflow_claim_minimum_bonds: Some(4),
                leaky_bucket_failed_claim_fee_ppm: Some(2_500),
                number_of_active_validators: Some(111111),
                native_token_name: Some("F1R3CAP".to_string()),
                native_token_symbol: Some("F1R3".to_string()),
                native_token_decimals: Some(8),
                required_signatures: Some(111111),
                approve_interval: Some(Duration::from_secs(111111)),
                approve_duration: Some(Duration::from_secs(111111)),
                genesis_validator: true,
                prometheus: true,
                influxdb: true,
                influxdb_udp: true,
                zipkin: true,
                sigar: true,
                deploy_timestamp: Some(111111),
                dev_mode: true,
                deployer_private_key: Some("test-key".to_string()),
                min_phlo_price: Some((1).into()),
                max_phlo_limit: Some(888888),
                ceremony_master_mode: false,
                enable_mergeable_channel_gc: false,
                disable_mergeable_channel_gc: false,
                enable_block_store_gc: false,
                disable_block_store_gc: false,
                mergeable_channels_gc_interval: Some(Duration::from_secs(111111)),
                heartbeat_enabled: true,
                heartbeat_disabled: true,
                heartbeat_check_interval: Some(Duration::from_secs(111111)),
                heartbeat_max_lfb_age: Some(Duration::from_secs(222222)),
                heartbeat_self_propose_cooldown: Some(Duration::from_secs(555555)),
                heartbeat_stale_recovery_min_interval: Some(Duration::from_secs(333333)),
                heartbeat_deploy_finalization_grace: Some(Duration::from_secs(444444)),
                heartbeat_advanced_frontier_chase_max_lag: Some(111),
                heartbeat_advanced_pending_deploy_max_lag: Some(222),
                heartbeat_advanced_deploy_recovery_max_lag: Some(333),
                heartbeat_advanced_empty_frontier_max_unfinalized_blocks: Some(444),
                synchrony_finalized_baseline_enabled: Some(false),
                synchrony_finalized_baseline_max_distance: Some(666666),
                oracle_static_files: Vec::new(),
                oracle_static_dirs: Vec::new(),
                consensus_static_files: Vec::new(),
                consensus_static_dirs: Vec::new(),
            })),
        };

        // Create a default configuration (similar to loading from defaults.conf)
        let mut default_config = NodeConf {
            soak_observer: None,
            standalone: false,
            autopropose: false,
            protocol_server: crate::rust::configuration::model::ProtocolServer {
                network_id: "default-network".to_string(),
                host: None,
                allow_private_addresses: false,
                use_random_ports: false,
                dynamic_ip: false,
                no_upnp: false,
                port: 40404,
                grpc_max_recv_message_size: 16777216,
                grpc_max_recv_stream_message_size: 16777216,
                max_message_consumers: 4,
                disable_state_exporter: false,
            },
            protocol_client: crate::rust::configuration::model::ProtocolClient {
                network_id: "default-network".to_string(),
                bootstrap: "".to_string(),
                disable_lfs: false,
                batch_max_connections: 4,
                network_timeout: Duration::from_secs(30),
                grpc_max_recv_message_size: 16777216,
                grpc_stream_chunk_size: 16777216,
            },
            peers_discovery: crate::rust::configuration::model::PeersDiscovery {
                host: None,
                port: 40400,
                lookup_interval: Duration::from_secs(30),
                cleanup_interval: Duration::from_secs(30),
                heartbeat_batch_size: 4,
                heartbeat_failure_threshold: 3,
                init_wait_loop_interval: Duration::from_secs(30),
                pinned_bootstrap_backoff_cap: Duration::from_secs(600),
            },
            api_server: crate::rust::configuration::model::ApiServer {
                host: "0.0.0.0".to_string(),
                port_grpc_external: 40401,
                port_grpc_internal: 40402,
                grpc_max_recv_message_size: 16777216,
                port_http: 40403,
                port_admin_http: 40405,
                mempool_admin_socket: Some(PathBuf::from("/run/node/from-config.sock")),
                http_max_body_bytes: 16777216,
                deploy_max_inflight: None,
                max_blocks_limit: 100,
                enable_reporting: false,
                report_cache_retention_blocks: 0,
                report_capture_in_validation: false,
                report_capture_verify_every: 0,
                exploratory_deploy_max_concurrent: 1,
                exploratory_deploy_phlo_limit: 5_000_000,
                exploratory_deploy_execution_timeout: Duration::from_secs(15),
                keep_alive_time: Duration::from_secs(2),
                keep_alive_timeout: Duration::from_secs(20),
                tcp_keepalive_time: Duration::from_secs(5),
                request_timeout: Duration::from_secs(300),
                max_connection_age: Duration::from_secs(3600),
                max_connection_age_grace: Duration::from_secs(5),
            },
            storage: crate::rust::configuration::model::Storage {
                data_dir: PathBuf::from("/var/lib/rnode"),
                cold_store_compression: false,
                file_io_provisioning: Default::default(),
                cli_oracle_static_files: Vec::new(),
                cli_oracle_static_dirs: Vec::new(),
                cli_consensus_static_files: Vec::new(),
                cli_consensus_static_dirs: Vec::new(),
            },
            tls: crate::rust::configuration::model::TlsConf {
                certificate_path: PathBuf::from("/var/lib/rnode/node.certificate.pem"),
                key_path: PathBuf::from("/var/lib/rnode/node.key.pem"),
                custom_certificate_location: false,
                custom_key_location: false,
            },
            casper: casper::rust::casper_conf::CasperConf {
                fault_tolerance_threshold: 0.1,
                validator_public_key: None,
                validator_private_key: None,
                validator_private_key_path: None,
                signing_record_path: None,
                shard_name: "".to_string(),
                genesis_block_hash: None,
                parent_shard_id: "/".to_string(),
                casper_loop_interval: Duration::from_secs(1),
                finalization_rate: 1,
                max_number_of_parents: 1,
                max_parent_depth: 1,
                dag_hot_window_depth: 1024,
                deploy_lifespan: 50,
                deploy_admission: Default::default(),
                deploy_play_budget: Duration::ZERO,
                fork_choice_stale_threshold: Duration::from_secs(30),
                fork_choice_check_if_stale_interval: Duration::from_secs(30),
                synchrony_constraint_threshold: 0.0,
                height_constraint_threshold: 1,
                round_robin_dispatcher: casper::rust::casper_conf::RoundRobinDispatcher {
                    max_peer_queue_size: 4,
                    give_up_after_skipped: 4,
                    drop_peer_after_retries: 4,
                },
                genesis_block_data: casper::rust::casper_conf::GenesisBlockData {
                    genesis_data_dir: "/var/lib/rnode/genesis".to_string(),
                    bonds_file: "".to_string(),
                    wallets_file: "".to_string(),
                    bond_minimum: 1.into(),
                    bond_maximum: 1000000000.into(),
                    epoch_length: 10000,
                    quarantine_length: 10000,
                    number_of_active_validators: 5,
                    leaky_bucket_reward_rate_ppm: 630,
                    leaky_bucket_lambda_base_ppm: 140,
                    leaky_bucket_theta_eject_ppm: 900_000,
                    leaky_bucket_eject_observation_blocks: 60,
                    leaky_bucket_breadth_exponent: 2,
                    leaky_bucket_recency_reference_ppm: 1_000_000,
                    leaky_bucket_vote_list_bound: 32,
                    leaky_bucket_max_overflow_claim_minimum_bonds: 10,
                    leaky_bucket_failed_claim_fee_ppm: 1_000,
                    genesis_block_number: 0,
                    pos_multi_sig_public_keys: vec![],
                    pos_multi_sig_quorum: 0,
                    deploy_timestamp: None,
                    native_token_name: "F1R3CAP".to_string(),
                    native_token_symbol: "F1R3".to_string(),
                    native_token_decimals: 8,
                },
                genesis_ceremony: casper::rust::casper_conf::GenesisCeremony {
                    required_signatures: 0,
                    approve_interval: Duration::from_secs(30),
                    approve_duration: Duration::from_secs(30),
                    autogen_shard_size: 5,
                    genesis_validator_mode: false,
                    ceremony_master_mode: false,
                },
                min_phlo_price: (1).into(),
                max_phlo_limit: 20_000_000,
                heartbeat_conf: casper::rust::casper_conf::HeartbeatConf {
                    enabled: false,
                    check_interval: Duration::from_secs(30),
                    max_lfb_age: Duration::from_secs(60),
                    self_propose_cooldown: Duration::from_secs(15),
                    ..casper::rust::casper_conf::HeartbeatConf::default()
                },
                enable_mergeable_channel_gc: false,
                mergeable_channels_gc_interval: Duration::from_secs(5 * 60),
                mergeable_channels_gc_depth_buffer: 10,
                enable_block_store_gc: false,
                enable_history_pruning: false,
                enable_cold_gc_sweep: false,
                synchrony_recovery_stall_window: Duration::from_secs(60),
                synchrony_recovery_cooldown: Duration::from_secs(20),
                synchrony_recovery_max_bypasses: 2,
                synchrony_finalized_baseline_enabled: true,
                synchrony_finalized_baseline_max_distance: 2048,
                max_user_deploys_per_block: 128,
            },
            metrics: crate::rust::configuration::model::Metrics {
                comm_throughput: false,
                prometheus: false,
                influxdb: false,
                influxdb_udp: false,
                zipkin: false,
                sigar: false,
                tick_interval: std::time::Duration::from_secs(10),
                influxdb_endpoint: crate::rust::configuration::model::InfluxDbEndpoint::default(),
            },
            logging: Default::default(),
            dev_mode: false,
            dev: crate::rust::configuration::model::DevConf {
                deployer_private_key: None,
            },
            openai: Default::default(),
        };

        // Apply CLI options to the configuration
        default_config.override_config_values(options);

        // Verify that CLI options have overridden the default values
        assert!(default_config.standalone);
        assert!(!default_config.autopropose);
        assert!(default_config.dev_mode);

        // Protocol server fields
        assert_eq!(
            default_config.protocol_server.network_id,
            "testnet".to_string()
        );
        assert_eq!(
            default_config.protocol_server.host,
            Some("localhost".to_string())
        );
        assert!(default_config.protocol_server.allow_private_addresses);
        assert!(default_config.protocol_server.use_random_ports);
        assert!(default_config.protocol_server.dynamic_ip);
        assert!(default_config.protocol_server.no_upnp);
        assert_eq!(default_config.protocol_server.port, 11111);
        assert_eq!(
            default_config.protocol_server.grpc_max_recv_message_size,
            111111
        );
        assert_eq!(
            default_config
                .protocol_server
                .grpc_max_recv_stream_message_size,
            111111
        );
        assert_eq!(default_config.protocol_server.max_message_consumers, 111111);
        assert!(default_config.protocol_server.disable_state_exporter);

        // Protocol client fields
        assert!(default_config.protocol_client.disable_lfs);
        assert_eq!(default_config.protocol_client.bootstrap, "rnode://de6eed5d00cf080fc587eeb412cb31a75fd10358@52.119.8.109?protocol=40400&discovery=40404".to_string());
        assert_eq!(
            default_config.protocol_client.network_timeout,
            Duration::from_secs(111111)
        );
        assert_eq!(default_config.protocol_client.batch_max_connections, 111111);
        assert_eq!(
            default_config.protocol_client.grpc_max_recv_message_size,
            111111
        );
        assert_eq!(
            default_config.protocol_client.grpc_stream_chunk_size,
            111111
        );

        // Peers discovery fields
        assert_eq!(default_config.peers_discovery.port, 11111);
        assert_eq!(
            default_config.peers_discovery.lookup_interval,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.peers_discovery.cleanup_interval,
            Duration::from_secs(111111)
        );
        assert_eq!(default_config.peers_discovery.heartbeat_batch_size, 111111);
        assert_eq!(
            default_config.peers_discovery.init_wait_loop_interval,
            Duration::from_secs(111111)
        );

        // API server fields
        assert!(default_config.api_server.enable_reporting);
        assert_eq!(default_config.api_server.port_grpc_external, 11111);
        assert_eq!(default_config.api_server.port_grpc_internal, 11111);
        assert_eq!(default_config.api_server.port_http, 11111);
        assert_eq!(default_config.api_server.port_admin_http, 11111);
        assert_eq!(
            default_config.api_server.mempool_admin_socket,
            Some(PathBuf::from("/run/node/mempool.sock"))
        );
        assert_eq!(default_config.api_server.host, "localhost".to_string());
        assert_eq!(default_config.api_server.grpc_max_recv_message_size, 111111);
        assert_eq!(default_config.api_server.max_blocks_limit, 111111);
        assert_eq!(
            default_config.api_server.exploratory_deploy_max_concurrent,
            111111
        );
        assert_eq!(
            default_config.api_server.exploratory_deploy_phlo_limit,
            111111
        );
        assert_eq!(
            default_config
                .api_server
                .exploratory_deploy_execution_timeout,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.api_server.keep_alive_time,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.api_server.keep_alive_timeout,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.api_server.tcp_keepalive_time,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.api_server.request_timeout,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.api_server.max_connection_age,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.api_server.max_connection_age_grace,
            Duration::from_secs(111111)
        );

        // Storage fields
        assert_eq!(
            default_config.storage.data_dir,
            PathBuf::from("/var/lib/rnode")
        );

        // TLS fields
        assert_eq!(
            default_config.tls.key_path,
            PathBuf::from("/var/lib/rnode/node.key.pem")
        );
        assert_eq!(
            default_config.tls.certificate_path,
            PathBuf::from("/var/lib/rnode/node.certificate.pem")
        );

        // Metrics fields
        assert!(default_config.metrics.prometheus);
        assert!(default_config.metrics.influxdb);
        assert!(default_config.metrics.influxdb_udp);
        assert!(default_config.metrics.zipkin);
        assert!(default_config.metrics.sigar);

        // Dev fields
        assert_eq!(
            default_config.dev.deployer_private_key,
            Some("test-key".to_string())
        );

        // Casper configuration fields
        assert_eq!(default_config.casper.shard_name, "root".to_string());
        assert_eq!(default_config.casper.fault_tolerance_threshold, 111111.0);
        assert_eq!(
            default_config.casper.validator_public_key,
            Some("111111".to_string())
        );
        assert_eq!(
            default_config.casper.validator_private_key,
            Some("111111".to_string())
        );
        assert_eq!(
            default_config.casper.validator_private_key_path,
            Some(PathBuf::from("/var/lib/rnode/pem.key"))
        );
        assert_eq!(
            default_config.casper.signing_record_path,
            Some(PathBuf::from("/var/lib/rnode-signing/record"))
        );
        assert_eq!(
            default_config.casper.casper_loop_interval,
            Duration::from_secs(111111)
        );
        assert_eq!(default_config.casper.finalization_rate, 111111);
        assert_eq!(default_config.casper.max_number_of_parents, 111111);
        assert_eq!(default_config.casper.max_parent_depth, 111111);
        assert_eq!(default_config.casper.deploy_lifespan, 111111);
        assert_eq!(
            default_config.casper.fork_choice_stale_threshold,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.casper.fork_choice_check_if_stale_interval,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.casper.mergeable_channels_gc_interval,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.casper.synchrony_constraint_threshold,
            111111.0
        );
        assert!(!default_config.casper.synchrony_finalized_baseline_enabled);
        assert_eq!(
            default_config
                .casper
                .synchrony_finalized_baseline_max_distance,
            666666
        );
        assert_eq!(default_config.casper.height_constraint_threshold, 111111);
        assert_eq!(default_config.casper.max_user_deploys_per_block, 777777);
        assert_eq!(default_config.casper.min_phlo_price, 1.into());
        assert_eq!(default_config.casper.max_phlo_limit, 888888);

        // Heartbeat configuration
        // --heartbeat-disabled takes precedence over --heartbeat-enabled (both set in test options)
        assert!(!default_config.casper.heartbeat_conf.enabled);
        assert_eq!(
            default_config.casper.heartbeat_conf.check_interval,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.casper.heartbeat_conf.max_lfb_age,
            Duration::from_secs(222222)
        );
        assert_eq!(
            default_config.casper.heartbeat_conf.self_propose_cooldown,
            Duration::from_secs(555555)
        );
        assert_eq!(
            default_config
                .casper
                .heartbeat_conf
                .stale_recovery_min_interval,
            Some(Duration::from_secs(333333))
        );
        assert_eq!(
            default_config
                .casper
                .heartbeat_conf
                .deploy_finalization_grace,
            Duration::from_secs(444444)
        );
        assert_eq!(
            default_config
                .casper
                .heartbeat_conf
                .advanced
                .frontier_chase_max_lag,
            111
        );
        assert_eq!(
            default_config
                .casper
                .heartbeat_conf
                .advanced
                .pending_deploy_max_lag,
            222
        );
        assert_eq!(
            default_config
                .casper
                .heartbeat_conf
                .advanced
                .deploy_recovery_max_lag,
            333
        );
        assert_eq!(
            default_config
                .casper
                .heartbeat_conf
                .advanced
                .empty_frontier_max_unfinalized_blocks,
            444
        );

        // Round robin dispatcher fields
        assert_eq!(
            default_config
                .casper
                .round_robin_dispatcher
                .max_peer_queue_size,
            111111
        );
        assert_eq!(
            default_config
                .casper
                .round_robin_dispatcher
                .give_up_after_skipped,
            111111
        );
        assert_eq!(
            default_config
                .casper
                .round_robin_dispatcher
                .drop_peer_after_retries,
            111111
        );

        // Genesis block data fields
        assert_eq!(
            default_config.casper.genesis_block_data.bonds_file,
            "/var/lib/rnode/genesis/bonds1.txt".to_string()
        );
        assert_eq!(
            default_config.casper.genesis_block_data.wallets_file,
            "/var/lib/rnode/genesis/wallets1.txt".to_string()
        );
        assert_eq!(
            default_config.casper.genesis_block_data.bond_minimum,
            111111.into()
        );
        assert_eq!(
            default_config.casper.genesis_block_data.bond_maximum,
            111111.into()
        );
        assert_eq!(
            default_config.casper.genesis_block_data.epoch_length,
            111111
        );
        assert_eq!(
            default_config.casper.genesis_block_data.quarantine_length,
            111111
        );
        assert_eq!(
            default_config.casper.genesis_block_data.leaky_bucket(),
            casper::rust::genesis::contracts::proof_of_stake::LeakyBucketGenesis {
                reward_rate_ppm: 50_000,
                lambda_base_ppm: 5_000,
                theta_eject_ppm: 800_000,
                eject_observation_blocks: 10,
                breadth_exponent: 3,
                recency_reference_ppm: 900_000,
                vote_list_bound: 7,
                max_overflow_claim_minimum_bonds: 4,
                failed_claim_fee_ppm: 2_500,
            }
        );
        assert_eq!(
            default_config
                .casper
                .genesis_block_data
                .number_of_active_validators,
            111111
        );
        assert_eq!(
            default_config
                .casper
                .genesis_block_data
                .genesis_block_number,
            222
        );

        // Genesis ceremony fields
        assert_eq!(
            default_config.casper.genesis_ceremony.required_signatures,
            111111
        );
        assert_eq!(
            default_config.casper.genesis_ceremony.approve_interval,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.casper.genesis_ceremony.approve_duration,
            Duration::from_secs(111111)
        );
        assert_eq!(
            default_config.casper.genesis_ceremony.autogen_shard_size,
            111111
        );
        assert!(
            default_config
                .casper
                .genesis_ceremony
                .genesis_validator_mode
        );
    }

    /// `--*-static-{file,dir}` CLI vecs flow from `RunOptions` into
    /// `Storage.cli_*` so `setup_node_program` can thread them into
    /// `merge_and_validate` alongside the HOCON entries.  Without
    /// this wire-up the four `Vec<CliStatic{File,Dir}Arg>` would
    /// be dropped on the floor at config-mapping time and the
    /// `--consensus-static-file` / `--oracle-static-dir` CLI
    /// surface would silently no-op.
    ///
    /// Drives the production boot path (`builder::build`) which runs
    /// HOCON load + `override_config_values` + validation — same
    /// pipeline `setup_node_program` consumes.
    #[test]
    fn test_cli_static_provisioning_vecs_flow_into_storage() {
        use crate::rust::configuration::commandline::cli_static_provisioning::{
            CliStaticDirArg, CliStaticFileArg,
        };
        use crate::rust::configuration::file_io_provisioning::{StaticDirEntry, StaticFileEntry};

        let argv = vec![
            "rnode",
            "run",
            "--oracle-static-file",
            r#"cfg={"path":"/etc/cfg","mode":"r"}"#,
            "--oracle-static-dir",
            r#"share={"path":"/srv/share","mode":"r+"}"#,
            "--consensus-static-file",
            r#"state={"path":"/var/state","mode":"r+"}"#,
            "--consensus-static-dir",
            r#"work={"path":"/var/work","mode":"r+"}"#,
        ];
        let options = Options::try_parse_from(argv).expect("clap parse");
        let (cfg, _profile, _config_file, _warnings) =
            crate::rust::configuration::builder::build(options).expect("builder::build");

        assert_eq!(
            cfg.storage.cli_oracle_static_files,
            vec![CliStaticFileArg {
                logical_name: "cfg".into(),
                entry: StaticFileEntry {
                    path: PathBuf::from("/etc/cfg"),
                    mode: "r".into(),
                },
            }],
            "oracle_static_files must land in storage.cli_oracle_static_files",
        );
        assert_eq!(cfg.storage.cli_oracle_static_dirs, vec![CliStaticDirArg {
            logical_name: "share".into(),
            entry: StaticDirEntry {
                path: PathBuf::from("/srv/share"),
                mode: "r+".into(),
            },
        }],);
        assert_eq!(cfg.storage.cli_consensus_static_files, vec![
            CliStaticFileArg {
                logical_name: "state".into(),
                entry: StaticFileEntry {
                    path: PathBuf::from("/var/state"),
                    mode: "r+".into(),
                },
            }
        ],);
        assert_eq!(cfg.storage.cli_consensus_static_dirs, vec![
            CliStaticDirArg {
                logical_name: "work".into(),
                entry: StaticDirEntry {
                    path: PathBuf::from("/var/work"),
                    mode: "r+".into(),
                },
            }
        ],);
    }
}
