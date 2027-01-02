use casper::rust::util::rholang::runtime_manager::ExploratoryDeployConfig;
use casper::rust::v6::resource_policy::configured_suite;
use comm::rust::utils::{is_valid_inet_address, is_valid_public_inet_address};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::suite::ids::SuiteId;
use crypto::rust::suite::key_set::read_private_key_set;
use crypto::rust::suite::registry::suite as suite_entry;
use eyre::Result;
use tracing::{error, info};

use crate::rust::configuration::NodeConf;
use crate::rust::effects::console_io::{console_io, decrypt_key_from_file, get_key_set_password};

/// Check api-server settings whose invalid values have no safe interpretation.
///
/// Validation runs through `ExploratoryDeployConfig::resolve` — the same path
/// the runtime uses — so there is one set of rules rather than two that can
/// drift. Running it here surfaces the failure at startup, before any storage is
/// opened.
pub fn check_api_server(conf: &NodeConf) -> Result<()> {
    ExploratoryDeployConfig::resolve(
        conf.api_server.exploratory_deploy_max_concurrent,
        conf.api_server.exploratory_deploy_phlo_limit,
        conf.api_server.exploratory_deploy_execution_timeout,
    )
    .map_err(|err| {
        error!("Invalid api-server configuration: {}", err);
        eyre::eyre!("Invalid api-server configuration: {}", err)
    })?;
    Ok(())
}

/// Check host configuration (equivalent to Scala's checkHost)
pub async fn check_host(conf: &NodeConf) -> Result<()> {
    if let Some(host) = &conf.protocol_server.host {
        let is_valid = if conf.protocol_server.allow_private_addresses {
            is_valid_inet_address(host).await?
        } else {
            is_valid_public_inet_address(host).await?
        };

        if !is_valid {
            error!(
                "Kademlia hostname '{}' is not valid or it does not resolve to a public IP address",
                host
            );
            error!("Hint: Run me with --allow-private-addresses in private networks");
            return Err(eyre::eyre!("Invalid Kademlia hostname"));
        }
    }
    Ok(())
}

/// Check ports configuration (equivalent to Scala's checkPorts)
pub async fn check_ports(conf: &NodeConf) -> Result<NodeConf> {
    let mut updated_conf = conf.clone();

    // Check if ports are available
    let ports_to_check = vec![
        ("http", conf.api_server.port_http),
        ("admin http", conf.api_server.port_admin_http),
        ("grpc server external", conf.api_server.port_grpc_external),
        ("grpc server internal", conf.api_server.port_grpc_internal),
    ];

    let mut unavailable_ports = Vec::new();

    for (name, port) in ports_to_check {
        if !is_local_port_available(port) {
            unavailable_ports.push(name);
        }
    }

    if !unavailable_ports.is_empty() {
        return Err(eyre::eyre!(
            "Required ports are already in use: {}",
            unavailable_ports.join(", ")
        ));
    }

    // Check F1r3fly Protocol port
    if !is_local_port_available(conf.protocol_server.port) {
        if conf.protocol_server.use_random_ports {
            let free_port = get_free_port().await?;
            info!("Using random port {} as F1r3fly Protocol port", free_port);
            updated_conf.protocol_server.port = free_port;
        } else {
            error!("Hint: Run me with --use-random-ports to use a random port for F1r3fly Protocol port");
            return Err(eyre::eyre!("Invalid F1r3fly Protocol port"));
        }
    }

    if !is_local_port_available(conf.peers_discovery.port) {
        if conf.protocol_server.use_random_ports {
            let free_port = get_free_port().await?;
            info!("Using random port {} as Kademlia port", free_port);
            updated_conf.peers_discovery.port = free_port;
        } else {
            error!("Hint: Run me with --use-random-ports to use a random port for Kademlia port");
            return Err(eyre::eyre!("Invalid Kademlia port"));
        }
    }

    Ok(updated_conf)
}

/// Load private key from file
pub async fn load_private_key_from_file(conf: NodeConf) -> Result<NodeConf> {
    single_key_is_permitted(&conf).map_err(|message| eyre::eyre!(message))?;
    if let Some(private_key_path) = &conf.casper.validator_private_key_path {
        let private_key_path = private_key_path.clone();

        let private_key = tokio::task::spawn_blocking(move || {
            let mut console = console_io()?;
            decrypt_key_from_file(&private_key_path, &mut console)
        })
        .await??;

        let private_key_base16 = hex::encode_upper(&private_key.bytes);

        let mut updated_conf = conf;
        updated_conf.casper.validator_private_key = Some(private_key_base16);
        Ok(updated_conf)
    } else {
        Ok(conf)
    }
}

/// Check if a local port is available
fn is_local_port_available(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}

/// Get a free port
async fn get_free_port() -> Result<u16> {
    use std::net::TcpListener;

    let listener = TcpListener::bind("127.0.0.1:0")?;
    let addr = listener.local_addr()?;
    Ok(addr.port())
}

const KEY_PATHS: &str = "casper.validator-key-paths";

fn shard_suite(conf: &NodeConf) -> std::result::Result<Option<SuiteId>, String> {
    let genesis = &conf.casper.genesis_block_data;
    configured_suite(genesis.protocol_version, genesis.suite.as_deref())
        .map_err(|message| format!("casper.genesis-block-data: {message}"))
}

fn single_key_is_permitted(conf: &NodeConf) -> std::result::Result<(), String> {
    let Some(suite) = shard_suite(conf)? else {
        return Ok(());
    };
    let given = if conf.casper.validator_private_key.is_some() {
        "casper.validator-private-key"
    } else if conf.casper.validator_private_key_path.is_some() {
        "casper.validator-private-key-path"
    } else {
        return Ok(());
    };
    Err(format!(
        "{given} is not accepted on a shard with suite {}; give {KEY_PATHS}, one key file for \
         each signature scheme",
        suite.name()
    ))
}

pub fn read_validator_key_set(
    conf: &NodeConf,
) -> std::result::Result<Option<Vec<PrivateKey>>, String> {
    validator_key_set(conf, || {
        let mut console = console_io().map_err(|error| error.to_string())?;
        get_key_set_password(&mut console)
    })
}

pub fn validator_key_set(
    conf: &NodeConf,
    password: impl FnOnce() -> std::result::Result<String, String>,
) -> std::result::Result<Option<Vec<PrivateKey>>, String> {
    let paths = &conf.casper.validator_key_paths;
    let Some(suite) = shard_suite(conf)? else {
        if paths.is_empty() {
            return Ok(None);
        }
        return Err(format!(
            "{KEY_PATHS} is accepted only on a shard with a suite; this shard has \
             protocol-version {} and no suite",
            conf.casper.genesis_block_data.protocol_version
        ));
    };
    single_key_is_permitted(conf)?;
    if paths.is_empty() {
        return Ok(None);
    }

    let schemes: Vec<&str> = suite_entry(suite)
        .signatures
        .iter()
        .map(|scheme| scheme.name())
        .collect();
    if paths.len() != schemes.len() {
        return Err(format!(
            "{KEY_PATHS} has {} paths; suite {} needs {}, in this order: {}",
            paths.len(),
            suite.name(),
            schemes.len(),
            schemes.join(", ")
        ));
    }
    if let Some(index) = (1..paths.len()).find(|index| paths[..*index].contains(&paths[*index])) {
        return Err(format!(
            "{KEY_PATHS}: the path at position {index} is given two times"
        ));
    }

    let password = password().map_err(|message| format!("{KEY_PATHS}: {message}"))?;
    if password.is_empty() {
        return Err(format!("{KEY_PATHS}: the password of the key files is empty"));
    }
    let backend = conf
        .tls
        .crypto_backend()
        .map_err(|error| error.to_string())?;
    read_private_key_set(suite, backend, paths, &password)
        .map(Some)
        .map_err(|error| format!("{KEY_PATHS}: {error}"))
}

#[cfg(test)]
mod validator_key_set_tests {
    use std::path::{Path, PathBuf};

    use casper::rust::v6::resource_policy::PROTOCOL_V8;
    use crypto::rust::public_key::PublicKey;
    use crypto::rust::suite::backend::DEFAULT_BACKEND;
    use crypto::rust::suite::context::SuiteCrypto;
    use crypto::rust::suite::key_set::write_private_key_set;

    use super::*;

    const DEFAULTS: &str = include_str!("../../main/resources/defaults.conf");
    const PASSWORD: &str = "pass-phrase-41c9e2";

    fn conf(extra: &str) -> NodeConf {
        hocon::HoconLoader::new()
            .load_str(&format!("{DEFAULTS}\n{extra}\n"))
            .expect("the configuration loads")
            .resolve()
            .expect("the configuration is a node configuration")
    }

    fn suite_conf(suite: SuiteId, paths: &[PathBuf]) -> NodeConf {
        let mut conf = conf("");
        conf.casper.genesis_block_data.protocol_version = PROTOCOL_V8;
        conf.casper.genesis_block_data.suite = Some(suite.name().to_string());
        conf.casper.validator_key_paths = paths.to_vec();
        conf
    }

    fn written(directory: &Path, suite: SuiteId) -> (Vec<PathBuf>, Vec<PublicKey>) {
        let paths: Vec<PathBuf> = suite_entry(suite)
            .signatures
            .iter()
            .map(|scheme| directory.join(format!("validator.{}.key", scheme.name())))
            .collect();
        let public = write_private_key_set(suite, DEFAULT_BACKEND, &paths, PASSWORD)
            .expect("the key set is written");
        (paths, public)
    }

    fn the_password() -> std::result::Result<String, String> { Ok(PASSWORD.to_string()) }

    fn not_asked() -> std::result::Result<String, String> {
        panic!("the password is asked for before the configuration is accepted")
    }

    fn refusal(
        conf: &NodeConf,
        password: impl FnOnce() -> std::result::Result<String, String>,
    ) -> String {
        match validator_key_set(conf, password) {
            Err(message) => {
                assert!(!message.contains(PASSWORD), "{message}");
                message
            }
            Ok(keys) => panic!("expected a refusal, got {:?} keys", keys.map(|keys| keys.len())),
        }
    }

    #[cfg(unix)]
    fn set_mode(path: &Path, mode: u32) {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
            .expect("the mode is set");
    }

    #[test]
    fn the_defaults_have_no_key_set_and_the_password_is_not_asked_for() {
        let conf = conf("");
        assert!(conf.casper.validator_key_paths.is_empty());
        assert_eq!(validator_key_set(&conf, not_asked).map(|keys| keys.is_none()), Ok(true));
    }

    #[test]
    fn the_configuration_key_is_a_list_of_paths() {
        let conf = conf(r#"casper.validator-key-paths = ["/keys/first.key", "/keys/second.key"]"#);
        assert_eq!(conf.casper.validator_key_paths, vec![
            PathBuf::from("/keys/first.key"),
            PathBuf::from("/keys/second.key"),
        ]);
    }

    #[test]
    fn a_suite_with_no_key_paths_gives_no_key_set() {
        let conf = suite_conf(SuiteId::Hybrid1, &[]);
        assert_eq!(validator_key_set(&conf, not_asked).map(|keys| keys.is_none()), Ok(true));
    }

    #[test]
    fn a_hybrid_set_is_read_in_suite_order() {
        for suite in SuiteId::ALL {
            let directory = tempfile::tempdir().expect("the directory is made");
            let (paths, public) = written(directory.path(), *suite);
            let conf = suite_conf(*suite, &paths);

            let keys = validator_key_set(&conf, the_password)
                .expect("the key set is accepted")
                .expect("the node has a key set");

            assert_eq!(keys.len(), suite_entry(*suite).signatures.len());
            let derived = SuiteCrypto::new(*suite, DEFAULT_BACKEND)
                .expect("the suite is available")
                .to_public(&keys)
                .expect("the public keys are derived");
            assert_eq!(derived, public, "{suite}");
        }
    }

    #[test]
    fn key_paths_on_a_shard_without_a_suite_are_refused() {
        let mut conf = conf("");
        conf.casper.validator_key_paths = vec![PathBuf::from("/keys/first.key")];
        let message = refusal(&conf, not_asked);
        assert!(message.contains("accepted only on a shard with a suite"), "{message}");
    }

    #[test]
    fn a_single_key_on_a_shard_with_a_suite_is_refused() {
        let directory = tempfile::tempdir().expect("the directory is made");
        let (paths, _) = written(directory.path(), SuiteId::Hybrid1);

        let mut with_text = suite_conf(SuiteId::Hybrid1, &paths);
        with_text.casper.validator_private_key = Some("11".repeat(32));
        let message = refusal(&with_text, not_asked);
        assert!(
            message.starts_with(
                "casper.validator-private-key is not accepted on a shard with suite hybrid-1"
            ),
            "{message}"
        );
        assert!(!message.contains(&"11".repeat(32)));

        let mut with_path = suite_conf(SuiteId::Hybrid1, &[]);
        with_path.casper.validator_private_key_path = Some(PathBuf::from("/keys/f1r3fly.key"));
        let message = refusal(&with_path, not_asked);
        assert!(
            message.starts_with(
                "casper.validator-private-key-path is not accepted on a shard with suite hybrid-1"
            ),
            "{message}"
        );

        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the runtime is made");
        for conf in [with_text, with_path] {
            let result = runtime.block_on(load_private_key_from_file(conf));
            let message = result.expect_err("the single key is refused").to_string();
            assert!(message.contains("is not accepted on a shard with suite hybrid-1"));
        }
    }

    #[test]
    fn a_single_key_on_a_shard_without_a_suite_is_accepted_as_before() {
        let mut conf = conf("");
        conf.casper.validator_private_key = Some("11".repeat(32));
        assert_eq!(validator_key_set(&conf, not_asked).map(|keys| keys.is_none()), Ok(true));
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("the runtime is made");
        let loaded = runtime
            .block_on(load_private_key_from_file(conf))
            .expect("the single key is accepted");
        assert_eq!(loaded.casper.validator_private_key, Some("11".repeat(32)));
    }

    #[test]
    fn a_count_of_paths_that_does_not_match_the_suite_is_refused() {
        let one = vec![PathBuf::from("/keys/first.key")];
        let three = vec![
            PathBuf::from("/keys/first.key"),
            PathBuf::from("/keys/second.key"),
            PathBuf::from("/keys/third.key"),
        ];
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &one), not_asked);
        assert_eq!(
            message,
            "casper.validator-key-paths has 1 paths; suite hybrid-1 needs 2, in this order: \
             secp256k1, ml-dsa-87"
        );
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &three), not_asked);
        assert!(message.starts_with("casper.validator-key-paths has 3 paths"), "{message}");
        let message = refusal(&suite_conf(SuiteId::Pq1, &three), not_asked);
        assert!(message.contains("suite pq-1 needs 1"), "{message}");
    }

    #[test]
    fn one_path_given_two_times_is_refused() {
        let twice = vec![PathBuf::from("/keys/first.key"), PathBuf::from("/keys/first.key")];
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &twice), not_asked);
        assert_eq!(
            message,
            "casper.validator-key-paths: the path at position 1 is given two times"
        );
    }

    #[test]
    fn a_missing_or_empty_password_is_refused() {
        let directory = tempfile::tempdir().expect("the directory is made");
        let (paths, _) = written(directory.path(), SuiteId::Hybrid1);
        let conf = suite_conf(SuiteId::Hybrid1, &paths);

        let missing = refusal(&conf, || Err("the password is not set".to_string()));
        assert_eq!(missing, "casper.validator-key-paths: the password is not set");
        let empty = refusal(&conf, || Ok(String::new()));
        assert_eq!(
            empty,
            "casper.validator-key-paths: the password of the key files is empty"
        );
        let wrong = refusal(&conf, || Ok(format!("{PASSWORD}x")));
        assert!(wrong.contains("position 0"), "{wrong}");
        assert!(wrong.contains("the password is wrong or the file is damaged"), "{wrong}");
    }

    #[test]
    fn a_file_that_cannot_be_used_is_refused_with_its_position_and_path() {
        let directory = tempfile::tempdir().expect("the directory is made");
        let (paths, _) = written(directory.path(), SuiteId::Hybrid1);

        let wrong_order = vec![paths[1].clone(), paths[0].clone()];
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &wrong_order), the_password);
        assert!(message.contains("the secp256k1 key file at position 0"), "{message}");
        assert!(message.contains(&paths[1].display().to_string()), "{message}");
        assert!(message.contains("the object identifier is 2.16.840.1.101.3.4.3.19"), "{message}");

        let missing = vec![paths[0].clone(), directory.path().join("missing.key")];
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &missing), the_password);
        assert!(message.contains("the ml-dsa-87 key file at position 1"), "{message}");
        assert!(message.contains("could not be read"), "{message}");

        let not_a_file = vec![paths[0].clone(), directory.path().to_path_buf()];
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &not_a_file), the_password);
        assert!(message.contains("the path is not a regular file"), "{message}");

        let text = directory.path().join("text.key");
        std::fs::write(&text, "this is not a key file").expect("the file is written");
        #[cfg(unix)]
        set_mode(&text, 0o600);
        let not_a_key = vec![paths[0].clone(), text];
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &not_a_key), the_password);
        assert!(message.contains("the PEM text is not valid"), "{message}");
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_that_is_not_owner_only_is_refused() {
        let directory = tempfile::tempdir().expect("the directory is made");
        let (paths, _) = written(directory.path(), SuiteId::Hybrid1);
        set_mode(&paths[1], 0o640);
        let message = refusal(&suite_conf(SuiteId::Hybrid1, &paths), the_password);
        assert!(message.contains("the ml-dsa-87 key file at position 1"), "{message}");
        assert!(message.contains("the file mode is 0640"), "{message}");

        set_mode(&paths[1], 0o600);
        assert!(validator_key_set(&suite_conf(SuiteId::Hybrid1, &paths), the_password).is_ok());
    }

    #[test]
    fn a_suite_that_does_not_agree_with_the_protocol_version_is_refused() {
        let mut conf = conf("");
        conf.casper.genesis_block_data.suite = Some("hybrid-1".to_string());
        let message = refusal(&conf, not_asked);
        assert!(message.starts_with("casper.genesis-block-data: "), "{message}");

        let mut conf = suite_conf(SuiteId::Hybrid1, &[]);
        conf.casper.genesis_block_data.suite = Some("pq-2".to_string());
        let message = refusal(&conf, not_asked);
        assert!(message.contains("unknown suite pq-2"), "{message}");
    }
}
