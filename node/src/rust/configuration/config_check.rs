use casper::rust::util::rholang::runtime_manager::ExploratoryDeployConfig;
use comm::rust::utils::{is_valid_inet_address, is_valid_public_inet_address};
use eyre::Result;
use tracing::{error, info};

use crate::rust::configuration::NodeConf;
use crate::rust::effects::console_io::{console_io, decrypt_key_from_file};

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

/// A node that signs blocks must keep a record of what it signed: without one,
/// a node that loses or rolls back its data volume can sign a sequence number
/// again and be slashed for it.
pub fn check_signing_record(conf: &NodeConf) -> Result<()> {
    if conf.casper.validator_private_key.is_some() && conf.casper.signing_record_path.is_none() {
        error!(
            "A validator key is configured without a signing record. Set signing-record-path \
             (--signing-record-path) to a file on a different volume from the data directory."
        );
        return Err(eyre::eyre!(
            "signing-record-path is required when a validator key is configured"
        ));
    }
    Ok(())
}

/// The genesis block hash `genesis-block-hash` pins this node to, if set.
pub fn genesis_block_hash(conf: &NodeConf) -> Result<Option<Vec<u8>>> {
    let Some(hex_hash) = &conf.casper.genesis_block_hash else {
        return Ok(None);
    };
    let hash =
        hex::decode(hex_hash).map_err(|e| eyre::eyre!("genesis-block-hash is not hex: {e}"))?;
    if hash.len() != 32 {
        return Err(eyre::eyre!(
            "genesis-block-hash is {} bytes, not the 32 of a block hash",
            hash.len()
        ));
    }
    Ok(Some(hash))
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

#[cfg(test)]
mod signing_record_check_tests {
    use std::path::PathBuf;

    use super::*;
    use crate::rust::configuration::EMBEDDED_DEFAULTS;

    fn defaults() -> NodeConf {
        hocon::HoconLoader::new()
            .load_str(EMBEDDED_DEFAULTS)
            .expect("load defaults.conf")
            .resolve()
            .expect("deserialize NodeConf")
    }

    #[test]
    fn a_validator_key_without_a_signing_record_refuses_to_start() {
        let mut conf = defaults();
        assert!(
            check_signing_record(&conf).is_ok(),
            "a node without a key signs nothing"
        );

        conf.casper.validator_private_key = Some("11".repeat(32));
        assert!(check_signing_record(&conf).is_err());

        conf.casper.signing_record_path = Some(PathBuf::from("/var/lib/rnode-signing/record"));
        assert!(check_signing_record(&conf).is_ok());
    }

    #[test]
    fn a_genesis_pin_must_be_a_hex_block_hash() {
        let mut conf = defaults();
        assert_eq!(genesis_block_hash(&conf).unwrap(), None);

        conf.casper.genesis_block_hash = Some("ab".repeat(32));
        assert_eq!(genesis_block_hash(&conf).unwrap(), Some(vec![0xab; 32]));

        for wrong in ["ab".repeat(31), "zz".repeat(32)] {
            conf.casper.genesis_block_hash = Some(wrong);
            assert!(genesis_block_hash(&conf).is_err());
        }
    }
}
