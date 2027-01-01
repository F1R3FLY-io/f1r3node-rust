// See casper/src/main/scala/coop/rchain/casper/ValidatorIdentity.scala

use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::registry;
use models::casper::Signature;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::identifier::{self, ValidatorId};

use super::util::proto_util;

#[derive(Clone)]
pub struct ValidatorIdentity {
    pub public_key: PublicKey,
    pub private_key: PrivateKey,
    pub signature_algorithm: String,
}

impl ValidatorIdentity {
    pub fn new(private_key: &PrivateKey) -> Self {
        let algorithm = registry::default_algorithm();
        let public_key = algorithm.to_public(private_key);

        Self {
            public_key,
            private_key: private_key.clone(),
            signature_algorithm: algorithm.name(),
        }
    }

    pub fn validator_id(&self) -> ValidatorId { identifier::validator_id(&self.public_key) }

    pub fn signature(&self, data: &[u8]) -> Signature {
        let signature = registry::algorithm(&self.signature_algorithm)
            .expect("Failed to apply signature algorithm")
            .sign_with_private_key(data, &self.private_key);

        Signature {
            signatures: Vec::new(),
            public_key: self.public_key.bytes.clone(),
            algorithm: self.signature_algorithm.clone(),
            sig: signature.into(),
        }
    }

    pub fn sign_block(&self, block: &BlockMessage) -> BlockMessage {
        let mut new_block = block.clone();
        new_block.sig_algorithm = self.signature_algorithm.clone();
        new_block.sender = self.validator_id();
        new_block
            .justifications
            .sort_by(|a, b| a.validator.cmp(&b.validator));

        let block_hash = proto_util::hash_block(&new_block);
        let sig = self.signature(block_hash.as_ref());

        new_block.sig = sig.sig;
        new_block.block_hash = block_hash;

        new_block
    }

    /// Fast-path variant of `sign_block` that reuses per-deploy Merkle
    /// leaves computed earlier on the propose path.  Correct iff the
    /// provided `leaves` match `block.body.deploys` + `block.body.system_deploys`
    /// in commit order — the caller is responsible for threading them
    /// through unchanged.  Saves one `deploys_root_leaves` recomputation
    /// at sign time.
    pub fn sign_block_with_leaves(
        &self,
        block: &BlockMessage,
        leaves: &[crypto::rust::suite::value::DigestValue],
    ) -> BlockMessage {
        let mut new_block = block.clone();
        new_block.sig_algorithm = self.signature_algorithm.clone();
        new_block.sender = self.validator_id();
        new_block
            .justifications
            .sort_by(|a, b| a.validator.cmp(&b.validator));

        let block_hash = proto_util::hash_block_with_leaves(&new_block, leaves);
        let sig = self.signature(block_hash.as_ref());

        new_block.sig = sig.sig;
        new_block.block_hash = block_hash;

        new_block
    }

    pub fn from_private_key_with_logging(priv_key: Option<&str>) -> Option<Self> {
        match priv_key {
            Some(priv_key) => Self::from_hex(priv_key),
            None => {
                tracing::warn!("No private key detected, cannot create validator identification.");
                None
            }
        }
    }

    fn from_hex(priv_key_hex: &str) -> Option<Self> {
        let decoded = hex::decode(priv_key_hex).unwrap();
        let private_key = PrivateKey::from_bytes(&decoded);

        Some(Self::new(&private_key))
    }
}

#[cfg(test)]
mod golden_vectors {
    use models::rust::casper::protocol::casper_message::{
        Body, Bond, F1r3flyState, Header, Justification,
    };
    use prost::bytes::Bytes;

    use super::*;
    use crate::rust::validate::Validate;

    const SECRET_KEY: &str = "a68a6e6cca30f81bd24a719f3145d20e8424bd7b396309b0708a16c7d8000b76";
    const PUBLIC_KEY: &str = "04f700a417754b775d95421973bdbdadb2d23c8a5af46f1829b1431f5c136e549e8a0d61aa0c793f1a614f8e437711c7758473c6ceb0859ac7e9e07911ca66b5c4";

    const BLOCK_HASH: &str = "493c7afe9c1aa50328b3168797168a6f15b1664ab1a537de58ce97261dc26ca7";
    const BLOCK_SIGNATURE: &str = "3044022076f1c54bda880bd9e1de8b4fe36534f2793bb19e17522ba5b2ce4c2b4845659102207c1af6094e2aae8ac24cb202b29ad03cdfd6e8adb8b4c3ea878c4a076a9ec6dc";
    const DATA_SIGNATURE: &str = "3045022100cafc304591e45a9e917811c5cbfb8994977093b68e9d800b6991865085dd479b02201919e9a1b2999daa216d1851e986c1248a9e6978b4f14daf735e7e36b65e022b";

    fn identity() -> ValidatorIdentity {
        ValidatorIdentity::from_hex(SECRET_KEY).expect("the secret key is valid")
    }

    fn unsigned_block() -> BlockMessage {
        BlockMessage {
            block_hash: Bytes::new(),
            header: Header {
                parents_hash_list: vec![Bytes::from(vec![0x11; 32])],
                timestamp: 1_700_000_000_000,
                version: 1,
                extra_bytes: Bytes::new(),
                chain_id: Bytes::new(),
            },
            body: Body {
                state: F1r3flyState {
                    pre_state_hash: Bytes::from(vec![0x22; 32]),
                    post_state_hash: Bytes::from(vec![0x33; 32]),
                    bonds: vec![Bond {
                        validator: Bytes::from(vec![0x44; 65]).into(),
                        stake: 100.into(),
                    }],
                    block_number: 9,
                },
                deploys: vec![],
                rejected_deploys: vec![],
                system_deploys: vec![],
                extra_bytes: Bytes::new(),
                applied_from_scope: vec![],
                merge_base: Bytes::new(),
                v6: None,
            },
            justifications: vec![
                Justification {
                    validator: Bytes::from(vec![0x66; 65]).into(),
                    latest_block_hash: Bytes::from(vec![0x77; 32]),
                },
                Justification {
                    validator: Bytes::from(vec![0x44; 65]).into(),
                    latest_block_hash: Bytes::from(vec![0x55; 32]),
                },
            ],
            sender: Bytes::new().into(),
            seq_num: 3,
            sig: Bytes::new(),
            sig_algorithm: String::new(),
            shard_id: "root".to_string(),
            extra_bytes: Bytes::new(),
        }
    }

    #[test]
    fn the_identity_is_unchanged() {
        let identity = identity();
        assert_eq!(hex::encode(&identity.public_key.bytes), PUBLIC_KEY);
        assert_eq!(identity.signature_algorithm, "secp256k1");
    }

    #[test]
    fn a_signed_block_is_unchanged() {
        let block = identity().sign_block(&unsigned_block());
        assert_eq!(block.sig_algorithm, "secp256k1");
        assert_eq!(hex::encode(&block.sender), PUBLIC_KEY);
        assert_eq!(hex::encode(&block.block_hash), BLOCK_HASH);
        assert_eq!(hex::encode(&block.sig), BLOCK_SIGNATURE);
        assert!(Validate::block_signature(&block));
        assert!(Validate::block_hash_and_signature(&block).is_ok());
    }

    #[test]
    fn the_fast_path_signs_the_same_block() {
        let block = identity().sign_block_with_leaves(&unsigned_block(), &[]);
        assert_eq!(hex::encode(&block.block_hash), BLOCK_HASH);
        assert_eq!(hex::encode(&block.sig), BLOCK_SIGNATURE);
    }

    #[test]
    fn a_data_signature_is_unchanged() {
        let data = [0x5au8; 32];
        let signature = identity().signature(&data);
        assert_eq!(signature.algorithm, "secp256k1");
        assert_eq!(hex::encode(&signature.public_key), PUBLIC_KEY);
        assert_eq!(hex::encode(&signature.sig), DATA_SIGNATURE);
        assert!(Validate::signature(&data.to_vec(), &signature));
    }

    #[test]
    fn a_block_with_an_altered_signature_is_rejected() {
        let mut block = identity().sign_block(&unsigned_block());
        let mut sig = block.sig.to_vec();
        let last = sig.len() - 1;
        sig[last] ^= 1;
        block.sig = Bytes::from(sig);
        assert!(!Validate::block_signature(&block));
    }

    #[test]
    fn block_signatures_accept_only_the_consensus_algorithms() {
        let signed = identity().sign_block(&unsigned_block());
        for name in ["secp256k1:eth", "secp256k1-eth", "ed25519", "", "SECP256K1"] {
            let mut block = signed.clone();
            block.sig_algorithm = name.to_string();
            assert!(!Validate::block_signature(&block), "{name:?}");
            assert!(
                Validate::block_hash_and_signature(&block).is_err(),
                "{name:?}"
            );
        }
    }

    #[test]
    fn data_signatures_accept_only_the_consensus_algorithms() {
        let data = [0x5au8; 32];
        for name in ["secp256k1:eth", "secp256k1-eth", "ed25519", ""] {
            let mut signature = identity().signature(&data);
            signature.algorithm = name.to_string();
            assert!(!Validate::signature(&data.to_vec(), &signature), "{name:?}");
        }
    }
}
