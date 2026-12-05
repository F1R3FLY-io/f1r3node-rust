use super::secp256k1::Secp256k1;
use super::secp256k1_eth::Secp256k1Eth;
use super::signatures_alg::SignaturesAlg;
#[cfg(feature = "schnorr_secp256k1_experimental")]
use super::{
    frost_secp256k1::{FrostSecp256k1, FROST_SECP256K1_ALGORITHM_NAME},
    schnorr_secp256k1::{SchnorrSecp256k1, SCHNORR_SECP256K1_ALGORITHM_NAME},
};
use crate::rust::hash::blake2b256::Blake2b256;
use crate::rust::hash::keccak256::Keccak256;

pub const SECP256K1: &str = "secp256k1";
pub const SECP256K1_ETH: &str = "secp256k1:eth";
pub const DEFAULT_ALGORITHM: &str = SECP256K1;

pub struct AlgorithmEntry {
    name: &'static str,
    aliases: &'static [&'static str],
    algorithm: &'static dyn SignaturesAlg,
    consensus: bool,
    key_files: bool,
    signing_digest: fn(Vec<u8>) -> Vec<u8>,
}

impl AlgorithmEntry {
    pub fn name(&self) -> &'static str { self.name }

    pub fn aliases(&self) -> &'static [&'static str] { self.aliases }

    pub fn algorithm(&self) -> &'static dyn SignaturesAlg { self.algorithm }

    pub fn boxed(&self) -> Box<dyn SignaturesAlg> { self.algorithm.box_clone() }

    pub fn signs_consensus_messages(&self) -> bool { self.consensus }

    pub fn writes_key_files(&self) -> bool { self.key_files }

    pub fn signing_digest(&self, serialized_data: Vec<u8>) -> Vec<u8> {
        (self.signing_digest)(serialized_data)
    }

    fn answers_to(&self, name: &str) -> bool { self.name == name || self.aliases.contains(&name) }
}

static ENTRIES: &[AlgorithmEntry] = &[
    AlgorithmEntry {
        name: SECP256K1,
        aliases: &[],
        algorithm: &Secp256k1,
        consensus: true,
        key_files: true,
        signing_digest: Blake2b256::hash,
    },
    AlgorithmEntry {
        name: SECP256K1_ETH,
        aliases: &["secp256k1-eth"],
        algorithm: &Secp256k1Eth,
        consensus: false,
        key_files: false,
        signing_digest: eth_signed_message_digest,
    },
    #[cfg(feature = "schnorr_secp256k1_experimental")]
    AlgorithmEntry {
        name: SCHNORR_SECP256K1_ALGORITHM_NAME,
        aliases: &[],
        algorithm: &SchnorrSecp256k1,
        consensus: true,
        key_files: false,
        signing_digest: schnorr_signing_digest,
    },
    #[cfg(feature = "schnorr_secp256k1_experimental")]
    AlgorithmEntry {
        name: FROST_SECP256K1_ALGORITHM_NAME,
        aliases: &[],
        algorithm: &FrostSecp256k1,
        consensus: true,
        key_files: false,
        signing_digest: frost_signing_digest,
    },
];

fn eth_signed_message_digest(serialized_data: Vec<u8>) -> Vec<u8> {
    let mut combined = format!(
        "\u{0019}Ethereum Signed Message:\n{}",
        serialized_data.len()
    )
    .into_bytes();
    combined.extend(serialized_data);
    Keccak256::hash(combined)
}

#[cfg(feature = "schnorr_secp256k1_experimental")]
fn schnorr_signing_digest(serialized_data: Vec<u8>) -> Vec<u8> {
    SchnorrSecp256k1::domain_separated_hash(&serialized_data)
}

#[cfg(feature = "schnorr_secp256k1_experimental")]
fn frost_signing_digest(serialized_data: Vec<u8>) -> Vec<u8> {
    FrostSecp256k1::domain_separated_hash(&serialized_data)
}

pub fn entries() -> &'static [AlgorithmEntry] { ENTRIES }

pub fn entry(name: &str) -> Option<&'static AlgorithmEntry> {
    ENTRIES.iter().find(|entry| entry.answers_to(name))
}

pub fn algorithm(name: &str) -> Option<&'static dyn SignaturesAlg> {
    entry(name).map(AlgorithmEntry::algorithm)
}

pub fn boxed(name: &str) -> Option<Box<dyn SignaturesAlg>> {
    entry(name).map(AlgorithmEntry::boxed)
}

pub fn consensus_algorithm(name: &str) -> Option<&'static dyn SignaturesAlg> {
    ENTRIES
        .iter()
        .find(|entry| entry.consensus && entry.name == name)
        .map(AlgorithmEntry::algorithm)
}

pub fn signing_digest(name: &str, serialized_data: Vec<u8>) -> Vec<u8> {
    match ENTRIES.iter().find(|entry| entry.name == name) {
        Some(entry) => entry.signing_digest(serialized_data),
        None => Blake2b256::hash(serialized_data),
    }
}

pub fn default_entry() -> &'static AlgorithmEntry { &ENTRIES[0] }

pub fn default_algorithm() -> &'static dyn SignaturesAlg { default_entry().algorithm() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_entry_is_stored_under_the_name_its_algorithm_reports() {
        for entry in entries() {
            assert_eq!(entry.algorithm().name(), entry.name());
            assert_eq!(entry.boxed().name(), entry.name());
        }
    }

    #[test]
    fn names_and_aliases_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for entry in entries() {
            assert!(seen.insert(entry.name()), "{}", entry.name());
            for alias in entry.aliases() {
                assert!(seen.insert(alias), "{alias}");
            }
        }
    }

    #[test]
    fn an_alias_resolves_to_its_entry() {
        assert_eq!(
            entry("secp256k1-eth").map(AlgorithmEntry::name),
            Some(SECP256K1_ETH)
        );
        assert_eq!(
            entry(SECP256K1_ETH).map(AlgorithmEntry::name),
            Some(SECP256K1_ETH)
        );
    }

    #[test]
    fn unknown_names_do_not_resolve() {
        for name in ["", "ed25519", "SECP256K1", "secp256k1 ", "ml-dsa-87"] {
            assert!(entry(name).is_none(), "{name:?}");
            assert!(algorithm(name).is_none(), "{name:?}");
            assert!(boxed(name).is_none(), "{name:?}");
            assert!(consensus_algorithm(name).is_none(), "{name:?}");
        }
    }

    #[test]
    fn the_default_is_secp256k1() {
        assert_eq!(DEFAULT_ALGORITHM, SECP256K1);
        assert_eq!(default_entry().name(), DEFAULT_ALGORITHM);
        assert_eq!(default_algorithm().name(), DEFAULT_ALGORITHM);
        assert!(default_entry().signs_consensus_messages());
        assert!(default_entry().writes_key_files());
    }

    #[test]
    fn the_ethereum_variant_does_not_sign_consensus_messages() {
        assert!(consensus_algorithm(SECP256K1).is_some());
        assert!(consensus_algorithm(SECP256K1_ETH).is_none());
        assert!(consensus_algorithm("secp256k1-eth").is_none());
    }

    #[cfg(feature = "schnorr_secp256k1_experimental")]
    #[test]
    fn the_experimental_algorithms_sign_consensus_messages() {
        for name in [
            SCHNORR_SECP256K1_ALGORITHM_NAME,
            FROST_SECP256K1_ALGORITHM_NAME,
        ] {
            assert!(consensus_algorithm(name).is_some(), "{name}");
            assert!(!entry(name).expect("registered").writes_key_files());
        }
    }

    #[test]
    fn the_signing_digest_follows_the_canonical_name_only() {
        let data = b"payload".to_vec();
        let blake = Blake2b256::hash(data.clone());
        assert_eq!(signing_digest(SECP256K1, data.clone()), blake);
        assert_eq!(signing_digest("no-such-algorithm", data.clone()), blake);
        assert_eq!(signing_digest("secp256k1-eth", data.clone()), blake);
        assert_ne!(signing_digest(SECP256K1_ETH, data), blake);
    }
}
