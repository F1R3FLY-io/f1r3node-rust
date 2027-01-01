use zeroize::Zeroizing;

use super::error::SuiteError;
use super::ids::SchemeId;
use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;

const DOMAIN_TAG: &[u8] = b"f1r3node-sig-v1";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignedMessageKind {
    Deploy,
    Block,
    Handshake,
}

impl SignedMessageKind {
    fn code(self) -> u8 {
        match self {
            SignedMessageKind::Deploy => 1,
            SignedMessageKind::Block => 2,
            SignedMessageKind::Handshake => 3,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Domain(Vec<u8>);

impl Domain {
    pub fn none() -> Self { Domain(Vec::new()) }

    pub fn new(shard_id: &str, kind: SignedMessageKind) -> Self {
        let shard = shard_id.as_bytes();
        let mut bytes = Vec::with_capacity(DOMAIN_TAG.len() + 4 + shard.len() + 1);
        bytes.extend_from_slice(DOMAIN_TAG);
        bytes.extend_from_slice(&(shard.len() as u32).to_be_bytes());
        bytes.extend_from_slice(shard);
        bytes.push(kind.code());
        Domain(bytes)
    }

    pub fn as_bytes(&self) -> &[u8] { &self.0 }

    pub fn prefix(&self, message: &[u8]) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(self.0.len() + message.len());
        bytes.extend_from_slice(&self.0);
        bytes.extend_from_slice(message);
        bytes
    }
}

pub trait SignatureScheme: std::fmt::Debug + Send + Sync {
    fn id(&self) -> SchemeId;

    fn public_key_len(&self) -> usize;

    fn secret_key_len(&self) -> usize;

    fn max_signature_len(&self) -> usize;

    fn preimage(&self, domain: &Domain, message: &[u8]) -> Vec<u8>;

    fn generate(&self) -> Result<(PrivateKey, PublicKey), SuiteError>;

    fn to_public(&self, key: &PrivateKey) -> Result<PublicKey, SuiteError>;

    fn sign(&self, key: &PrivateKey, preimage: &[u8]) -> Result<Vec<u8>, SuiteError>;

    fn verify(&self, key: &PublicKey, preimage: &[u8], signature: &[u8]) -> bool;

    fn private_key_to_pkcs8(&self, key: &PrivateKey) -> Result<Zeroizing<Vec<u8>>, SuiteError>;

    fn private_key_from_pkcs8(&self, der: &[u8]) -> Result<PrivateKey, SuiteError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_empty_domain_leaves_the_message_unchanged() {
        assert_eq!(Domain::none().prefix(b"message"), b"message".to_vec());
        assert!(Domain::none().as_bytes().is_empty());
        assert_eq!(Domain::default(), Domain::none());
    }

    #[test]
    fn a_domain_separates_shards_and_message_kinds() {
        let deploy_a = Domain::new("a", SignedMessageKind::Deploy);
        let deploy_b = Domain::new("b", SignedMessageKind::Deploy);
        let block_a = Domain::new("a", SignedMessageKind::Block);
        let handshake_a = Domain::new("a", SignedMessageKind::Handshake);
        assert_ne!(deploy_a, deploy_b);
        assert_ne!(deploy_a, block_a);
        assert_ne!(block_a, handshake_a);
        assert!(deploy_a.as_bytes().starts_with(DOMAIN_TAG));
    }

    #[test]
    fn the_shard_length_prefix_prevents_ambiguous_concatenation() {
        let left = Domain::new("ab", SignedMessageKind::Deploy).prefix(b"c");
        let right = Domain::new("a", SignedMessageKind::Deploy).prefix(b"bc");
        assert_ne!(left, right);
    }
}
