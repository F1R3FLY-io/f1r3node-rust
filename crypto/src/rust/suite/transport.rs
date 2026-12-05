use super::ids::{CipherSuite, KeyExchangeGroup};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TransportProfile {
    pub name: &'static str,
    pub groups: &'static [KeyExchangeGroup],
    pub ciphers: &'static [CipherSuite],
}

impl TransportProfile {
    pub const CLASSICAL: TransportProfile = TransportProfile {
        name: "classical",
        groups: &[
            KeyExchangeGroup::X25519,
            KeyExchangeGroup::Secp256r1,
            KeyExchangeGroup::Secp384r1,
        ],
        ciphers: &[
            CipherSuite::Aes256GcmSha384,
            CipherSuite::Aes128GcmSha256,
            CipherSuite::Chacha20Poly1305Sha256,
        ],
    };

    pub const TRANSITIONAL: TransportProfile = TransportProfile {
        name: "transitional",
        groups: &[
            KeyExchangeGroup::MlKem1024,
            KeyExchangeGroup::X25519MlKem768,
            KeyExchangeGroup::X25519,
            KeyExchangeGroup::Secp256r1,
            KeyExchangeGroup::Secp384r1,
        ],
        ciphers: &[
            CipherSuite::Aes256GcmSha384,
            CipherSuite::Aes128GcmSha256,
            CipherSuite::Chacha20Poly1305Sha256,
        ],
    };

    pub const POST_QUANTUM: TransportProfile = TransportProfile {
        name: "post-quantum",
        groups: &[KeyExchangeGroup::MlKem1024],
        ciphers: &[
            CipherSuite::Aes256GcmSha384,
            CipherSuite::Chacha20Poly1305Sha256,
        ],
    };

    pub const CNSA2: TransportProfile = TransportProfile {
        name: "cnsa2",
        groups: &[KeyExchangeGroup::MlKem1024],
        ciphers: &[CipherSuite::Aes256GcmSha384],
    };

    pub const HYBRID: TransportProfile = TransportProfile {
        name: "hybrid",
        groups: &[KeyExchangeGroup::X25519MlKem768],
        ciphers: &[
            CipherSuite::Aes256GcmSha384,
            CipherSuite::Chacha20Poly1305Sha256,
        ],
    };

    pub const ALL: &'static [TransportProfile] = &[
        TransportProfile::CLASSICAL,
        TransportProfile::TRANSITIONAL,
        TransportProfile::POST_QUANTUM,
        TransportProfile::CNSA2,
        TransportProfile::HYBRID,
    ];

    pub fn from_name(name: &str) -> Option<TransportProfile> {
        TransportProfile::ALL
            .iter()
            .copied()
            .find(|profile| profile.name == name)
    }

    pub fn is_post_quantum_only(&self) -> bool {
        self.groups.iter().all(|group| {
            matches!(
                group,
                KeyExchangeGroup::MlKem1024 | KeyExchangeGroup::X25519MlKem768
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_profile_is_found_by_its_name() {
        for profile in TransportProfile::ALL {
            assert_eq!(TransportProfile::from_name(profile.name), Some(*profile));
            assert!(!profile.groups.is_empty());
            assert!(!profile.ciphers.is_empty());
        }
        assert_eq!(TransportProfile::from_name("none"), None);
    }

    #[test]
    fn the_transitional_profile_keeps_every_classical_group() {
        for group in TransportProfile::CLASSICAL.groups {
            assert!(TransportProfile::TRANSITIONAL.groups.contains(group));
        }
        assert_eq!(
            TransportProfile::TRANSITIONAL.groups[0],
            KeyExchangeGroup::MlKem1024
        );
    }

    #[test]
    fn only_the_strict_profiles_exclude_classical_key_exchange() {
        assert!(!TransportProfile::CLASSICAL.is_post_quantum_only());
        assert!(!TransportProfile::TRANSITIONAL.is_post_quantum_only());
        assert!(TransportProfile::POST_QUANTUM.is_post_quantum_only());
        assert!(TransportProfile::CNSA2.is_post_quantum_only());
        assert!(TransportProfile::HYBRID.is_post_quantum_only());
    }

    #[test]
    fn the_cnsa2_profile_admits_only_aes_256() {
        assert_eq!(TransportProfile::CNSA2.ciphers, &[
            CipherSuite::Aes256GcmSha384
        ]);
    }
}
