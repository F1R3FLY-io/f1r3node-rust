macro_rules! named_id {
    ($name:ident { $($variant:ident => $text:literal),+ $(,)? }) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $name {
            $($variant),+
        }

        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];

            pub fn name(self) -> &'static str {
                match self {
                    $($name::$variant => $text),+
                }
            }

            pub fn from_name(name: &str) -> Option<Self> {
                match name {
                    $($text => Some($name::$variant),)+
                    _ => None,
                }
            }
        }

        impl std::fmt::Display for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.name())
            }
        }
    };
}

named_id!(SuiteId {
    Classical1 => "classical-1",
    Pq1 => "pq-1",
    Cnsa2V1 => "cnsa2-1",
    Hybrid1 => "hybrid-1",
});

named_id!(SchemeId {
    Secp256k1 => "secp256k1",
    MlDsa87 => "ml-dsa-87",
});

named_id!(DigestId {
    Blake2b256 => "blake2b-256",
    Sha384 => "sha-384",
});

named_id!(BackendId {
    AwsLc => "aws-lc",
    RustCrypto => "rustcrypto",
});

named_id!(KeyExchangeGroup {
    X25519 => "x25519",
    Secp256r1 => "secp256r1",
    Secp384r1 => "secp384r1",
    X25519MlKem768 => "x25519-ml-kem-768",
    MlKem1024 => "ml-kem-1024",
});

named_id!(CipherSuite {
    Aes256GcmSha384 => "aes-256-gcm-sha384",
    Aes128GcmSha256 => "aes-128-gcm-sha256",
    Chacha20Poly1305Sha256 => "chacha20-poly1305-sha256",
});

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_identifier_round_trips_through_its_name() {
        for id in SuiteId::ALL {
            assert_eq!(SuiteId::from_name(id.name()), Some(*id));
            assert_eq!(id.to_string(), id.name());
        }
        for id in SchemeId::ALL {
            assert_eq!(SchemeId::from_name(id.name()), Some(*id));
        }
        for id in DigestId::ALL {
            assert_eq!(DigestId::from_name(id.name()), Some(*id));
        }
        for id in BackendId::ALL {
            assert_eq!(BackendId::from_name(id.name()), Some(*id));
        }
        for id in KeyExchangeGroup::ALL {
            assert_eq!(KeyExchangeGroup::from_name(id.name()), Some(*id));
        }
        for id in CipherSuite::ALL {
            assert_eq!(CipherSuite::from_name(id.name()), Some(*id));
        }
    }

    #[test]
    fn unknown_names_are_rejected() {
        assert_eq!(SuiteId::from_name("classical"), None);
        assert_eq!(SchemeId::from_name(""), None);
        assert_eq!(DigestId::from_name("sha-256"), None);
        assert_eq!(BackendId::from_name("openssl"), None);
        assert_eq!(KeyExchangeGroup::from_name("ffdhe2048"), None);
        assert_eq!(CipherSuite::from_name("null"), None);
    }

    #[test]
    fn names_are_unique_within_each_identifier() {
        fn unique(names: Vec<&'static str>) -> bool {
            let mut sorted = names.clone();
            sorted.sort_unstable();
            sorted.dedup();
            sorted.len() == names.len()
        }
        assert!(unique(SuiteId::ALL.iter().map(|id| id.name()).collect()));
        assert!(unique(SchemeId::ALL.iter().map(|id| id.name()).collect()));
        assert!(unique(DigestId::ALL.iter().map(|id| id.name()).collect()));
        assert!(unique(BackendId::ALL.iter().map(|id| id.name()).collect()));
        assert!(unique(
            KeyExchangeGroup::ALL.iter().map(|id| id.name()).collect()
        ));
        assert!(unique(
            CipherSuite::ALL.iter().map(|id| id.name()).collect()
        ));
    }
}
