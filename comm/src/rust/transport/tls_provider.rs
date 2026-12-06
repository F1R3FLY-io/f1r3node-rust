use std::sync::RwLock;

use crypto::rust::suite::ids::{BackendId, CipherSuite, KeyExchangeGroup};
use crypto::rust::suite::transport::TransportProfile;
use rustls::crypto::aws_lc_rs::{cipher_suite, default_provider, kx_group};
use rustls::crypto::{CryptoProvider, SupportedKxGroup, WebPkiSupportedAlgorithms};
use rustls::SupportedCipherSuite;

static NODE_PROFILE: RwLock<TransportProfile> = RwLock::new(TransportProfile::TRANSITIONAL);

pub fn node_transport_profile() -> TransportProfile {
    *NODE_PROFILE
        .read()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
}

pub fn set_node_transport_profile(profile: TransportProfile) {
    *NODE_PROFILE
        .write()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = profile;
}

fn supported_group(group: KeyExchangeGroup) -> &'static dyn SupportedKxGroup {
    match group {
        KeyExchangeGroup::X25519 => kx_group::X25519,
        KeyExchangeGroup::Secp256r1 => kx_group::SECP256R1,
        KeyExchangeGroup::Secp384r1 => kx_group::SECP384R1,
        KeyExchangeGroup::X25519MlKem768 => kx_group::X25519MLKEM768,
        KeyExchangeGroup::MlKem1024 => kx_group::MLKEM1024,
    }
}

fn supported_cipher(cipher: CipherSuite) -> SupportedCipherSuite {
    match cipher {
        CipherSuite::Aes256GcmSha384 => cipher_suite::TLS13_AES_256_GCM_SHA384,
        CipherSuite::Aes128GcmSha256 => cipher_suite::TLS13_AES_128_GCM_SHA256,
        CipherSuite::Chacha20Poly1305Sha256 => cipher_suite::TLS13_CHACHA20_POLY1305_SHA256,
    }
}

pub fn crypto_provider(profile: &TransportProfile) -> CryptoProvider {
    CryptoProvider {
        cipher_suites: profile
            .ciphers
            .iter()
            .copied()
            .map(supported_cipher)
            .collect(),
        kx_groups: profile
            .groups
            .iter()
            .copied()
            .map(supported_group)
            .collect(),
        ..default_provider()
    }
}

pub fn has_transport_provider(backend: BackendId) -> bool { backend == BackendId::AwsLc }

pub fn signature_verification_algorithms() -> WebPkiSupportedAlgorithms {
    default_provider().signature_verification_algorithms
}

#[cfg(test)]
mod tests {
    use rustls::NamedGroup;

    use super::*;

    #[test]
    fn a_provider_offers_exactly_the_groups_and_ciphers_of_its_profile_in_order() {
        for profile in TransportProfile::ALL {
            let provider = crypto_provider(profile);
            assert_eq!(provider.kx_groups.len(), profile.groups.len());
            assert_eq!(provider.cipher_suites.len(), profile.ciphers.len());
            for (offered, expected) in provider.kx_groups.iter().zip(profile.groups) {
                assert_eq!(offered.name(), supported_group(*expected).name());
            }
            for (offered, expected) in provider.cipher_suites.iter().zip(profile.ciphers) {
                assert_eq!(offered.suite(), supported_cipher(*expected).suite());
            }
        }
    }

    #[test]
    fn every_group_identifier_maps_to_the_matching_tls_group() {
        assert_eq!(
            supported_group(KeyExchangeGroup::X25519).name(),
            NamedGroup::X25519
        );
        assert_eq!(
            supported_group(KeyExchangeGroup::Secp256r1).name(),
            NamedGroup::secp256r1
        );
        assert_eq!(
            supported_group(KeyExchangeGroup::Secp384r1).name(),
            NamedGroup::secp384r1
        );
        assert_eq!(
            supported_group(KeyExchangeGroup::X25519MlKem768).name(),
            NamedGroup::X25519MLKEM768
        );
        assert_eq!(
            supported_group(KeyExchangeGroup::MlKem1024).name(),
            NamedGroup::MLKEM1024
        );
    }

    #[test]
    fn the_strict_profiles_offer_no_classical_group() {
        for profile in [TransportProfile::POST_QUANTUM, TransportProfile::CNSA2] {
            let provider = crypto_provider(&profile);
            assert!(provider
                .kx_groups
                .iter()
                .all(|group| group.name() == NamedGroup::MLKEM1024));
        }
    }

    #[test]
    fn the_node_profile_defaults_to_transitional_and_can_be_replaced() {
        assert_eq!(node_transport_profile(), TransportProfile::TRANSITIONAL);
        set_node_transport_profile(TransportProfile::TRANSITIONAL);
        assert_eq!(node_transport_profile(), TransportProfile::TRANSITIONAL);
    }

    #[test]
    fn only_aws_lc_has_a_transport_provider() {
        assert!(has_transport_provider(BackendId::AwsLc));
        assert!(!has_transport_provider(BackendId::RustCrypto));
    }

    #[test]
    fn the_classical_profile_offers_what_a_node_before_the_profiles_offered() {
        let classical = crypto_provider(&TransportProfile::CLASSICAL);
        let groups: Vec<NamedGroup> = classical
            .kx_groups
            .iter()
            .map(|group| group.name())
            .collect();
        assert_eq!(groups, vec![
            NamedGroup::X25519,
            NamedGroup::secp256r1,
            NamedGroup::secp384r1
        ]);
        let suites: Vec<rustls::CipherSuite> = classical
            .cipher_suites
            .iter()
            .map(|suite| suite.suite())
            .collect();
        assert_eq!(suites, vec![
            rustls::CipherSuite::TLS13_AES_256_GCM_SHA384,
            rustls::CipherSuite::TLS13_AES_128_GCM_SHA256,
            rustls::CipherSuite::TLS13_CHACHA20_POLY1305_SHA256
        ]);
    }
}
