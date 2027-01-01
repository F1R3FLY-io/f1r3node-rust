// See node/src/main/scala/coop/rchain/node/NodeEnvironment.scala

use std::path::Path;

use casper::rust::v6::resource_policy::{activate_suite, configured_suite};
use comm::rust::peer_node::NodeIdentifier;
use comm::rust::transport::{generate_certificate_if_absent, tls_provider};
use crypto::rust::util::certificate_helper::CertificateHelper;
use tokio::{fs, io};
use tracing::{error, info};

use crate::rust::configuration::model::{NodeConf, TlsConf};

/// Create a NodeIdentifier from the given configuration
///
/// This function performs the following operations:
/// 1. Validates the data directory exists and is accessible
/// 2. Generates a certificate if absent
/// 3. Validates certificate and key files exist
/// 4. Extracts the node name from the certificate
pub async fn create(conf: &NodeConf) -> eyre::Result<NodeIdentifier> {
    let data_dir = &conf.storage.data_dir;

    can_create_data_dir(data_dir)?;
    have_access_to_data_dir(data_dir).await?;
    info!("Using data dir: {}", data_dir.display());

    apply_transport_settings(&conf.tls)?;
    apply_suite_settings(conf)?;

    generate_certificate_if_absent::create(&conf.tls.clone().into()).await?;

    has_certificate(&conf.tls)?;
    has_key(&conf.tls)?;

    let name = name(conf)?;
    NodeIdentifier::new(&name)
        .map_err(|e| eyre::eyre!("Certificate does not yield a valid node ID: {}", e))
}

pub fn apply_transport_settings(tls: &TlsConf) -> eyre::Result<()> {
    let (profile, backend) = tls.transport_settings()?;
    tls_provider::set_node_transport_profile(profile);
    info!(
        "Transport profile: {}; crypto backend: {}",
        profile.name,
        backend.name()
    );
    Ok(())
}

pub fn apply_suite_settings(conf: &NodeConf) -> eyre::Result<()> {
    let genesis = &conf.casper.genesis_block_data;
    let suite = configured_suite(genesis.protocol_version, genesis.suite.as_deref())
        .map_err(|message| eyre::eyre!("casper.genesis-block-data: {message}"))?;
    activate_suite(suite, conf.tls.crypto_backend()?)
        .map_err(|message| eyre::eyre!("casper.genesis-block-data: {message}"))?;
    if let Some(suite) = suite {
        info!("Suite: {}", suite.name());
    }
    Ok(())
}

fn is_valid(pred: bool, msg: &str) -> eyre::Result<()> {
    if pred {
        Err(eyre::eyre!(msg.to_string()))
    } else {
        Ok(())
    }
}

fn name(conf: &NodeConf) -> eyre::Result<String> {
    let certificate = CertificateHelper::from_file(&conf.tls.certificate_path.to_string_lossy())
        .map_err(|e| eyre::eyre!(format!("Failed to read the X.509 certificate: {}", e)))?;

    let name = certificate_public_key_to_node_name(certificate.public_key_data().to_vec())?;

    Ok(name)
}

fn certificate_public_key_to_node_name(public_key: Vec<u8>) -> eyre::Result<String> {
    let normalized = CertificateHelper::normalize_public_key_coordinates(public_key)?;
    let res = CertificateHelper::public_address_from_bytes(&normalized);
    Ok(hex::encode(res))
}

fn can_create_data_dir(data_dir: &Path) -> eyre::Result<()> {
    if !data_dir.exists() {
        std::fs::create_dir_all(data_dir)
            .map_err(|e| eyre::eyre!(format!(
                "The data dir must be a directory and have read and write permissions:\n{}\nError: {}",
                data_dir.display(), e
            )))?;
    }
    Ok(())
}

async fn have_access_to_data_dir(data_dir: &Path) -> eyre::Result<()> {
    is_valid(
        !dir_is_readable_and_writable(data_dir).await,
        &format!(
            "The data dir must be a directory and have read and write permissions:\n{}",
            data_dir.display()
        ),
    )
}

pub async fn dir_is_readable_and_writable(path: &Path) -> bool {
    // Check if path exists and is a directory
    match fs::metadata(path).await {
        Ok(meta) if meta.is_dir() => {}
        _ => return false,
    }

    if fs::read_dir(path).await.is_err() {
        return false;
    }

    let test_file = path.join(".perm_test");
    match fs::File::create(&test_file).await {
        Ok(_) => {
            let _ = fs::remove_file(&test_file).await;
            true
        }
        Err(err) => {
            if err.kind() == io::ErrorKind::PermissionDenied {
                error!("Write permission denied: {}", err);
            } else {
                error!("Failed to create test file: {}", err);
            }
            false
        }
    }
}

fn has_certificate(tls: &TlsConf) -> eyre::Result<()> {
    is_valid(
        !tls.certificate_path.exists(),
        &format!(
            "Certificate file {} not found",
            tls.certificate_path.display()
        ),
    )
}

fn has_key(tls: &TlsConf) -> eyre::Result<()> {
    is_valid(
        !tls.key_path.exists(),
        &format!("Secret key file {} not found", tls.key_path.display()),
    )
}

#[cfg(test)]
mod suite_settings_tests {
    use super::*;

    const DEFAULTS: &str = include_str!("../main/resources/defaults.conf");

    fn conf(extra: &str) -> NodeConf {
        hocon::HoconLoader::new()
            .load_str(&format!("{DEFAULTS}\n{extra}\n"))
            .expect("the configuration loads")
            .resolve()
            .expect("the configuration is a node configuration")
    }

    #[test]
    fn the_defaults_name_no_suite_and_start() {
        let conf = conf("");
        assert_eq!(conf.casper.genesis_block_data.suite, None);
        apply_suite_settings(&conf).expect("a shard without a suite starts");
    }

    #[test]
    fn a_suite_is_read_from_the_genesis_block_data() {
        let conf = conf(
            "casper.genesis-block-data.protocol-version = 8\n\
             casper.genesis-block-data.suite = \"classical-1\"",
        );
        assert_eq!(conf.casper.genesis_block_data.protocol_version, 8);
        assert_eq!(
            conf.casper.genesis_block_data.suite.as_deref(),
            Some("classical-1")
        );
        apply_suite_settings(&conf).expect("a suite with the default digest starts");
    }

    #[test]
    fn protocol_8_without_a_suite_is_refused() {
        let conf = conf("casper.genesis-block-data.protocol-version = 8");
        let message = apply_suite_settings(&conf)
            .expect_err("refused")
            .to_string();
        assert_eq!(
            message,
            "casper.genesis-block-data: protocol-version 8 needs a suite"
        );
    }

    #[test]
    fn a_suite_on_another_protocol_version_is_refused() {
        let conf = conf("casper.genesis-block-data.suite = \"pq-1\"");
        let message = apply_suite_settings(&conf)
            .expect_err("refused")
            .to_string();
        assert_eq!(
            message,
            "casper.genesis-block-data: suite pq-1 needs protocol-version 8, not 1"
        );
    }

    #[test]
    fn an_unknown_suite_is_refused() {
        let conf = conf(
            "casper.genesis-block-data.protocol-version = 8\n\
             casper.genesis-block-data.suite = \"pq-9\"",
        );
        let message = apply_suite_settings(&conf)
            .expect_err("refused")
            .to_string();
        assert!(message.contains("unknown suite pq-9"), "{message}");
    }
}
