use std::path::PathBuf;

use casper::rust::util::comm::deploy_runtime::{DeployParams, DeployRuntime};
use casper::rust::util::comm::grpc_deploy_service::GrpcDeployService;
use casper::rust::util::comm::grpc_propose_service::GrpcProposeService;
use clap::error::ErrorKind;
use clap::{CommandFactory, Parser};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use crypto::rust::suite::backend::DEFAULT_BACKEND;
use crypto::rust::suite::key_set::write_private_key_set;
use crypto::rust::suite::registry::suite_by_name;
use crypto::rust::util::key_util::KeyUtil;
use eyre::Result;
use node::rust::configuration::commandline::options::{
    CosignAction, OptionsSubCommand, GRPC_EXTERNAL_PORT, GRPC_INTERNAL_PORT,
};
use node::rust::configuration::config_check::{
    check_api_server, check_host, check_ports, load_private_key_from_file,
};
use node::rust::configuration::{NodeConf, Options, Profile};
use node::rust::effects::console_io::{console_io, decrypt_key_from_file, ConsoleIO};
use node::rust::effects::repl_client::GrpcReplClient;
use node::rust::repl::ReplRuntime;
use node::rust::web::version_info::get_version_info_str;
use tokio::runtime::{Builder, Runtime};
use tracing::{info, warn};

fn main() -> Result<()> {
    // Parse CLI arguments, handling help/version display gracefully
    let options = match Options::try_parse() {
        Ok(opts) => opts,
        Err(e) => {
            // Help and version display are not errors - print and exit cleanly
            if matches!(e.kind(), ErrorKind::DisplayHelp | ErrorKind::DisplayVersion) {
                e.print().expect("Failed to print help/version");
                std::process::exit(0);
            }
            // For actual parsing errors, propagate through eyre
            return Err(e.into());
        }
    };

    // Determine if we should start the node or run CLI commands
    if options
        .subcommand
        .as_ref()
        .is_some_and(|subcommand| matches!(subcommand, OptionsSubCommand::Run(_)))
    {
        // Start the node
        let mut rt_builder = Builder::new_multi_thread();
        rt_builder.enable_all();
        // TOKIO_WORKER_THREADS lets deployments (e.g. k8s pods with a cgroup CPU
        // quota) cap the worker pool explicitly. Without it, tokio defaults to
        // available_parallelism(), which in a container can read the host's
        // core count rather than the pod's actual CPU quota — see
        // https://github.com/F1R3FLY-io/f1r3node-rust/issues/43.
        if let Ok(threads_str) = std::env::var("TOKIO_WORKER_THREADS") {
            match threads_str.parse::<usize>() {
                Ok(n) if n > 0 => {
                    rt_builder.worker_threads(n);
                }
                _ => {
                    // Logging isn't initialized yet at this point (it happens
                    // inside start_node, after the runtime is built).
                    eprintln!(
                        "Ignoring invalid TOKIO_WORKER_THREADS={:?} (expected a positive \
                         integer); using tokio's default worker thread count",
                        threads_str
                    );
                }
            }
        }
        let rt = rt_builder.build()?;
        rt.block_on(async {
            // Execute CLI command
            start_node(options).await?;
            Ok::<_, eyre::Error>(())
        })?;
    } else {
        let mut logging_cfg = shared::rust::tracing_init::LoggingConfig::default();
        apply_log_cli_overrides(&options, &mut logging_cfg);
        let _log_guards = init_logging(&logging_cfg, None)?;
        // we should not bother about blocking calls in this case since we are expecting consecutive execution
        let rt = Builder::new_current_thread().enable_all().build()?;
        run_cli(options, &rt, &mut console_io()?)?;
    }

    Ok(())
}

/// Starts the F1r3fly node instance
async fn start_node(options: Options) -> Result<()> {
    let log_overrides = (
        options.log_level.clone(),
        options.log_format.clone(),
        options.log_sink.clone(),
    );
    // Defaults are baked into the binary via include_str!; the optional
    // <data-dir>/f1r3fly.conf override and CLI flags layer on top.
    let (mut node_conf, profile, config_file, deferred_warnings) =
        node::rust::configuration::builder::build(options)?;

    apply_log_cli_overrides_raw(log_overrides, &mut node_conf.logging);

    let data_dir = node_conf.storage.data_dir.clone();
    let _log_guards = init_logging(&node_conf.logging, Some(&data_dir))?;

    for w in deferred_warnings {
        warn!("{}", w);
    }

    // Set system property for data directory (equivalent to Scala's System.setProperty)
    // SAFETY: This is called early in node startup before spawning threads that read env vars
    unsafe {
        std::env::set_var(
            "RNODE_DATA_DIR",
            node_conf.storage.data_dir.to_string_lossy().to_string(),
        );
    }

    // Start the node with configuration validation and setup
    check_host(&node_conf).await?;
    check_api_server(&node_conf)?;
    let conf_with_ports = check_ports(&node_conf).await?;
    let conf_with_decrypt = load_private_key_from_file(conf_with_ports).await?;
    info!("{}", get_version_info_str());
    log_configuration(&conf_with_decrypt, &profile, config_file.as_ref()).await?;

    // Create and start node runtime
    start_node_runtime(conf_with_decrypt).await?;

    Ok(())
}

/// Executes CLI commands
fn run_cli(options: Options, rt: &Runtime, console: &mut impl ConsoleIO) -> Result<()> {
    let (grpc_port, grpc_deploy_port) = if let Some(port) = options.grpc_port {
        (port, port)
    } else {
        (GRPC_INTERNAL_PORT, GRPC_EXTERNAL_PORT)
    };

    let repl_client = || {
        rt.block_on(GrpcReplClient::new(
            options.grpc_host.clone(),
            grpc_port,
            options.grpc_max_recv_message_size as usize,
        ))
        .map_err(|e| eyre::eyre!("Failed to create REPL client: {}", e))
    };
    let deploy_client = || {
        rt.block_on(GrpcDeployService::new(
            &options.grpc_host,
            grpc_deploy_port,
            options.grpc_max_recv_message_size as usize,
        ))
    };
    let propose_client = || {
        rt.block_on(GrpcProposeService::new(
            &options.grpc_host,
            grpc_port,
            options.grpc_max_recv_message_size as usize,
        ))
    };

    match options.subcommand {
        Some(command) => match command {
            OptionsSubCommand::Eval(eval_options) => {
                let repl_client = repl_client()?;

                ReplRuntime::new().eval_program(
                    rt,
                    console,
                    &repl_client,
                    eval_options.file_names,
                    eval_options.print_unmatched_sends_only,
                    eval_options.language,
                )?;

                Ok::<(), eyre::Error>(())
            }
            OptionsSubCommand::Repl => {
                let repl_client = repl_client()?;

                ReplRuntime::new().repl_program(rt, console, &repl_client)?;

                Ok(())
            }
            OptionsSubCommand::Deploy {
                phlo_limit,
                phlo_price,
                valid_after_block,
                private_key,
                private_key_path,
                location,
                shard_id,
            } => {
                let mut deploy_client = deploy_client()?;

                let private_key = get_private_key(private_key, private_key_path, console)?;
                rt.block_on(DeployRuntime::deploy_file_program(
                    &mut deploy_client,
                    phlo_limit,
                    phlo_price,
                    valid_after_block,
                    &private_key,
                    &location,
                    &shard_id,
                ));
                Ok(())
            }
            OptionsSubCommand::Transfer(transfer) => {
                let mut deploy_client = deploy_client()?;

                let private_key =
                    get_private_key(transfer.private_key, transfer.private_key_path, console)?;
                let params = DeployParams {
                    phlo_limit: transfer.phlo_limit,
                    phlo_price: transfer.phlo_price,
                    valid_after_block: transfer.valid_after_block_number,
                    shard_id: transfer.shard_id,
                };
                rt.block_on(DeployRuntime::transfer_program(
                    &mut deploy_client,
                    &transfer.to,
                    transfer.amount,
                    &params,
                    &private_key,
                ));
                Ok(())
            }
            OptionsSubCommand::Cosign(cosign) => match cosign.action {
                CosignAction::Prepare {
                    phlo_limit,
                    phlo_price,
                    valid_after_block_number,
                    private_key,
                    private_key_path,
                    shard_id,
                    cosigners,
                    envelope,
                    location,
                } => {
                    let private_key = get_private_key(private_key, private_key_path, console)?;
                    let cosigners = cosigners
                        .iter()
                        .map(|key| {
                            hex::decode(key)
                                .map(|bytes| PublicKey::from_bytes(&bytes))
                                .map_err(|e| eyre::eyre!("Bad cosigner key {key}: {e}"))
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let params = DeployParams {
                        phlo_limit,
                        phlo_price,
                        valid_after_block: valid_after_block_number,
                        shard_id,
                    };
                    rt.block_on(DeployRuntime::envelope_prepare_program(
                        &location,
                        &envelope,
                        &params,
                        &cosigners,
                        &private_key,
                    ));
                    Ok(())
                }
                CosignAction::Sign {
                    envelope,
                    private_key,
                    private_key_path,
                } => {
                    let private_key = get_private_key(private_key, private_key_path, console)?;
                    rt.block_on(DeployRuntime::envelope_cosign_program(
                        &envelope,
                        &private_key,
                    ));
                    Ok(())
                }
                CosignAction::Submit { envelope } => {
                    let mut deploy_client = deploy_client()?;
                    rt.block_on(DeployRuntime::envelope_submit_program(
                        &mut deploy_client,
                        &envelope,
                    ));
                    Ok(())
                }
            },
            OptionsSubCommand::WalletBalance(query) => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::wallet_balance_program(
                    &mut deploy_client,
                    &query.address,
                    query.block_hash,
                ));
                Ok(())
            }
            OptionsSubCommand::FindDeploy { id } => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::find_deploy(&mut deploy_client, &id));
                Ok(())
            }
            OptionsSubCommand::Propose(propose_options) => {
                let propose_client = propose_client()?;

                rt.block_on(DeployRuntime::propose(
                    propose_client,
                    propose_options.print_unmatched_sends,
                ));
                Ok(())
            }
            OptionsSubCommand::ShowBlock { hash } => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::get_block(&mut deploy_client, hash));
                Ok(())
            }
            OptionsSubCommand::ShowBlocks { depth } => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::get_blocks(&mut deploy_client, depth));
                Ok(())
            }
            OptionsSubCommand::VisualizeDag {
                depth,
                show_justification_lines,
            } => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::visualize_dag(
                    &mut deploy_client,
                    depth,
                    show_justification_lines,
                ));
                Ok(())
            }
            OptionsSubCommand::MachineVerifiableDag => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::machine_verifiable_dag(&mut deploy_client));
                Ok(())
            }
            OptionsSubCommand::Keygen { path, suite, stake } => {
                match suite {
                    Some(suite) => generate_key_set(&path, &suite, stake, console)?,
                    None => generate_key(&path, console)?,
                }
                Ok(())
            }
            OptionsSubCommand::LastFinalizedBlock => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::last_finalized_block(&mut deploy_client));
                Ok(())
            }
            OptionsSubCommand::IsFinalized { hash } => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::is_finalized(&mut deploy_client, hash));
                Ok(())
            }
            OptionsSubCommand::BondStatus { public_key } => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::bond_status(&mut deploy_client, &public_key));
                Ok(())
            }
            OptionsSubCommand::ContAtName { names } => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::listen_for_continuation_at_name(
                    &mut deploy_client,
                    names,
                ));
                Ok(())
            }
            OptionsSubCommand::Status => {
                let mut deploy_client = deploy_client()?;

                rt.block_on(DeployRuntime::status(&mut deploy_client));
                Ok(())
            }
            _ => Ok(()),
        },
        None => {
            Options::command().print_help()?;
            Ok(())
        }
    }?;

    Ok(())
}

pub fn init_logging(
    cfg: &shared::rust::tracing_init::LoggingConfig,
    data_dir: Option<&std::path::Path>,
) -> eyre::Result<shared::rust::tracing_init::TracingGuards> {
    shared::rust::tracing_init::init(cfg, data_dir)
}

fn apply_log_cli_overrides(options: &Options, cfg: &mut shared::rust::tracing_init::LoggingConfig) {
    apply_log_cli_overrides_raw(
        (
            options.log_level.clone(),
            options.log_format.clone(),
            options.log_sink.clone(),
        ),
        cfg,
    );
}

fn apply_log_cli_overrides_raw(
    overrides: (Option<String>, Option<String>, Option<String>),
    cfg: &mut shared::rust::tracing_init::LoggingConfig,
) {
    use shared::rust::tracing_init::{LogFormat, LogSink};
    let (level, format, sink) = overrides;
    if let Some(l) = level {
        cfg.filter = l;
    }
    if let Some(f) = format {
        cfg.format = match f.to_lowercase().as_str() {
            "pretty" => LogFormat::Pretty,
            _ => LogFormat::Json,
        };
    }
    if let Some(s) = sink {
        cfg.sink = match s.to_lowercase().as_str() {
            "file" => LogSink::File,
            "both" => LogSink::Both,
            _ => LogSink::Stdout,
        };
    }
}

/// Generate a new key pair and save to file (equivalent to generateKey)
fn generate_key(
    path: &PathBuf,
    console_io: &mut impl node::rust::effects::console_io::ConsoleIO,
) -> Result<()> {
    let password = console_io.read_password("Enter password for keyfile: ")?;
    let password_repeat = console_io.read_password("Repeat password: ")?;

    if password != password_repeat {
        console_io.println_str("Passwords do not match. Try again:")?;
        return generate_key(path, console_io);
    }

    if password.is_empty() {
        console_io.println_str("Password is empty. Try again:")?;
        return generate_key(path, console_io);
    }

    let secp256k1 = Secp256k1;
    let (private_key, public_key) = <Secp256k1 as SignaturesAlg>::new_key_pair(&secp256k1);

    let private_pem_key_path = path.join("f1r3fly.key");
    let public_pem_key_path = path.join("f1r3fly.pub.pem");
    let public_key_hex_file = path.join("f1r3fly.pub.hex");

    KeyUtil::write_keys(
        &private_key,
        &public_key,
        Box::new(Secp256k1),
        &password,
        &private_pem_key_path,
        &public_pem_key_path,
        &public_key_hex_file,
    )?;

    console_io.println_str(&format!(
        "\nSuccess!\n\
         Private key file (encrypted PEM format):  {}\n\
         Public  key file (PEM format):            {}\n\
         Public  key file (HEX format):            {}",
        private_pem_key_path.canonicalize()?.display(),
        public_pem_key_path.canonicalize()?.display(),
        public_key_hex_file.canonicalize()?.display()
    ))?;

    Ok(())
}

/// Get private key from either direct key or file path (equivalent to Scala's getPrivateKey)
fn get_private_key(
    maybe_private_key: Option<PrivateKey>,
    maybe_private_key_path: Option<PathBuf>,
    console_io: &mut impl node::rust::effects::console_io::ConsoleIO,
) -> Result<PrivateKey> {
    match maybe_private_key {
        Some(key) => Ok(key),
        None => match maybe_private_key_path {
            Some(path) => decrypt_key_from_file(&path, console_io),
            None => Err(eyre::eyre!("Private key is missing")),
        },
    }
}

/// Start node runtime (equivalent to Scala's NodeRuntime.start)
async fn start_node_runtime(conf: NodeConf) -> Result<()> {
    // --- Observability Setup ---
    let prometheus_reporter = node::rust::diagnostics::initialize_diagnostics(&conf)?;
    let _prometheus_upkeep = prometheus_reporter
        .as_ref()
        .map(|reporter| reporter.start_upkeep())
        .transpose()?;

    node::rust::runtime::node_runtime::start(conf).await
}

/// Log configuration (equivalent to Scala's logConfiguration)
async fn log_configuration(
    conf: &NodeConf,
    profile: &Profile,
    config_file: Option<&PathBuf>,
) -> Result<()> {
    info!("Starting with profile {}", profile.name);

    if let Some(config_file) = config_file {
        info!(
            "Using configuration file: {}",
            config_file.canonicalize()?.display()
        );
    } else {
        warn!("No configuration file found, using defaults");
    }

    info!("Running on network: {}", conf.protocol_server.network_id);

    Ok(())
}

fn generate_key_set(
    path: &PathBuf,
    suite_name: &str,
    stake: Option<u64>,
    console_io: &mut impl node::rust::effects::console_io::ConsoleIO,
) -> Result<()> {
    let suite = suite_by_name(suite_name)?;
    if stake == Some(0) {
        return Err(eyre::eyre!("The stake must be a positive number."));
    }

    let names: Vec<&str> = suite
        .signatures
        .iter()
        .map(|scheme| scheme.name())
        .collect();
    let key_paths: Vec<PathBuf> = names
        .iter()
        .map(|name| path.join(format!("f1r3fly.{name}.key")))
        .collect();
    let public_key_paths: Vec<PathBuf> = names
        .iter()
        .map(|name| path.join(format!("f1r3fly.{name}.pub.hex")))
        .collect();
    let bond_path = path.join("f1r3fly.bond");

    let public_files = public_key_paths.iter().chain(std::iter::once(&bond_path));
    if let Some(present) = key_paths
        .iter()
        .chain(public_files)
        .find(|file| file.symlink_metadata().is_ok())
    {
        return Err(eyre::eyre!(
            "The file {} exists and is not replaced. No file was written.",
            present.display()
        ));
    }

    let password = read_new_password(console_io)?;
    let public_keys = write_private_key_set(suite.id, DEFAULT_BACKEND, &key_paths, &password)?;

    let public_key_text: Vec<String> = public_keys
        .iter()
        .map(|key| hex::encode_upper(&key.bytes))
        .collect();
    let stake_text = stake.map_or_else(|| "<stake>".to_string(), |stake| stake.to_string());
    let bond_line = format!("{} {}\n", public_key_text.join(":"), stake_text);

    let mut contents: Vec<(&PathBuf, String)> = public_key_paths
        .iter()
        .zip(&public_key_text)
        .map(|(file, text)| (file, format!("{text}\n")))
        .collect();
    contents.push((&bond_path, bond_line));
    for (index, (file, text)) in contents.iter().enumerate() {
        if let Err(error) = write_new_file(file, text) {
            for written in key_paths
                .iter()
                .chain(contents[..index].iter().map(|entry| entry.0))
            {
                let _ = std::fs::remove_file(written);
            }
            return Err(eyre::eyre!(
                "The file {} was not written: {error}. No file was kept.",
                file.display()
            ));
        }
    }

    let mut report = String::from("\nSuccess!\n");
    for (name, file) in names.iter().zip(&key_paths) {
        report.push_str(&format!(
            "Private key file, {name} (encrypted PEM format): {}\n",
            file.canonicalize()?.display()
        ));
    }
    for (name, file) in names.iter().zip(&public_key_paths) {
        report.push_str(&format!(
            "Public  key file, {name} (HEX format): {}\n",
            file.canonicalize()?.display()
        ));
    }
    report.push_str(&format!(
        "Bonds line file: {}\n",
        bond_path.canonicalize()?.display()
    ));
    let listed = key_paths
        .iter()
        .map(|file| {
            file.canonicalize()
                .map(|full| format!("\"{}\"", full.display()))
        })
        .collect::<std::io::Result<Vec<String>>>()?;
    report.push_str(&format!("validator-key-paths = [{}]", listed.join(", ")));
    console_io.println_str(&report)?;

    Ok(())
}

fn read_new_password(
    console_io: &mut impl node::rust::effects::console_io::ConsoleIO,
) -> Result<String> {
    loop {
        let password = console_io.read_password("Enter password for keyfile: ")?;
        let password_repeat = console_io.read_password("Repeat password: ")?;
        if password != password_repeat {
            console_io.println_str("Passwords do not match. Try again:")?;
        } else if password.is_empty() {
            console_io.println_str("Password is empty. Try again:")?;
        } else {
            return Ok(password);
        }
    }
}

fn write_new_file(path: &PathBuf, text: &str) -> std::io::Result<()> {
    use std::io::Write;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(path)?;
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

#[cfg(test)]
mod keygen_test;
