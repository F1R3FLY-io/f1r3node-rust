// See casper/src/main/scala/coop/rchain/casper/ValidatorIdentity.scala

use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::registry;
use crypto::rust::suite::scheme::SignedMessageKind;
use models::casper::Signature;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::identifier::ValidatorId;

use super::shard_signer::ShardSigner;
use super::util::proto_util;

#[derive(Clone)]
pub struct ValidatorIdentity {
    pub public_key: PublicKey,
    pub private_key: PrivateKey,
    pub signature_algorithm: String,
    signer: ShardSigner,
    private_keys: Vec<PrivateKey>,
    public_keys: Vec<PublicKey>,
    identifier: ValidatorId,
}

impl ValidatorIdentity {
    pub fn new(private_key: &PrivateKey) -> Self {
        Self::for_shard(ShardSigner::Single, std::slice::from_ref(private_key))
            .expect("a shard without a suite takes one private key")
    }

    pub fn for_shard(signer: ShardSigner, private_keys: &[PrivateKey]) -> Result<Self, String> {
        let public_keys = signer.to_public(private_keys)?;
        let identifier = signer.identifier(&public_keys)?.into();
        let signature_algorithm = match signer.suite() {
            None => registry::default_algorithm().name(),
            Some(suite) => suite.name().to_string(),
        };
        Ok(Self {
            public_key: public_keys[0].clone(),
            private_key: private_keys[0].clone(),
            signature_algorithm,
            signer,
            private_keys: private_keys.to_vec(),
            public_keys,
            identifier,
        })
    }

    pub fn from_parts(
        public_key: PublicKey,
        private_key: PrivateKey,
        signature_algorithm: &str,
    ) -> Self {
        Self {
            identifier: models::rust::identifier::validator_id(&public_key),
            public_keys: vec![public_key.clone()],
            private_keys: vec![private_key.clone()],
            public_key,
            private_key,
            signature_algorithm: signature_algorithm.to_string(),
            signer: ShardSigner::Single,
        }
    }

    pub fn signer(&self) -> &ShardSigner { &self.signer }

    pub fn public_keys(&self) -> &[PublicKey] { &self.public_keys }

    pub fn validator_id(&self) -> ValidatorId { self.identifier.clone() }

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

    fn sign_hashed(&self, mut block: BlockMessage, block_hash: prost::bytes::Bytes) -> BlockMessage {
        let wire = self
            .signer
            .sign(
                &self.private_keys,
                &block.shard_id,
                SignedMessageKind::Block,
                block_hash.as_ref(),
            )
            .expect("the validator keys sign a block hash");
        block.sig = wire.sig;
        block.sig_algorithm = wire.sig_algorithm;
        block.signatures = wire.signatures;
        block.block_hash = block_hash;
        block
    }

    pub fn sign_block(&self, block: &BlockMessage) -> BlockMessage {
        let mut new_block = block.clone();
        new_block.sig_algorithm = self.signature_algorithm.clone();
        new_block.sender = self.validator_id();
        new_block
            .justifications
            .sort_by(|a, b| a.validator.cmp(&b.validator));

        let block_hash = proto_util::hash_block(&new_block);
        self.sign_hashed(new_block, block_hash)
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
        self.sign_hashed(new_block, block_hash)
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
            signatures: Vec::new(),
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
    fn a_signed_block_is_accepted_through_the_shard_signer() {
        let identity = identity();
        let block = identity.sign_block(&unsigned_block());
        assert!(block.signatures.is_empty());
        assert_eq!(
            Validate::block_signature_of_keys(identity.signer(), identity.public_keys(), &block),
            Ok(())
        );
    }

    #[test]
    fn each_suite_signs_a_block_that_its_key_set_verifies() {
        use crypto::rust::suite::backend::DEFAULT_BACKEND;
        use crypto::rust::suite::context::SuiteCrypto;
        use crypto::rust::suite::registry::suites;
        use models::casper::BlockMessageProto;
        use prost::Message;

        for suite in suites() {
            let name = suite.id.name();
            let crypto = SuiteCrypto::new(suite.id, DEFAULT_BACKEND).unwrap();
            let keys = crypto.generate().unwrap();
            let signer = ShardSigner::Suite(crypto.clone());
            let identity = ValidatorIdentity::for_shard(signer.clone(), &keys.secret).unwrap();
            assert_eq!(identity.public_keys(), keys.public.as_slice(), "{name}");
            assert_eq!(identity.signature_algorithm, name);

            let block = identity.sign_block(&unsigned_block());
            assert_eq!(block.sig_algorithm, name);
            assert!(block.sig.is_empty(), "{name}");
            assert_eq!(block.signatures.len(), suite.signatures.len(), "{name}");
            assert_eq!(block.sender.len(), crypto.digest_len(), "{name}");
            assert_eq!(
                block.sender.as_ref() as &[u8],
                crypto.key_identifier(&keys.public).unwrap().as_slice(),
                "{name}"
            );
            assert_eq!(block.block_hash, proto_util::hash_block(&block), "{name}");
            assert_eq!(
                Validate::block_signature_of_keys(&signer, &keys.public, &block),
                Ok(()),
                "{name}"
            );
            assert!(!Validate::block_signature(&block), "{name}");

            let bytes = block.to_proto().encode_to_vec();
            let read =
                BlockMessage::from_proto(BlockMessageProto::decode(bytes.as_slice()).unwrap())
                    .unwrap();
            assert_eq!(read, block, "{name}");
            assert_eq!(
                Validate::block_signature_of_keys(&signer, &keys.public, &read),
                Ok(()),
                "{name}"
            );

            let fast = identity.sign_block_with_leaves(&unsigned_block(), &[]);
            assert_eq!(fast.block_hash, block.block_hash, "{name}");
            assert_eq!(
                Validate::block_signature_of_keys(&signer, &keys.public, &fast),
                Ok(()),
                "{name}"
            );

            let other = crypto.generate().unwrap();
            assert!(
                Validate::block_signature_of_keys(&signer, &other.public, &block).is_err(),
                "{name}"
            );
            let mut moved = block.clone();
            moved.shard_id = "other".to_string();
            assert!(
                Validate::block_signature_of_keys(&signer, &keys.public, &moved).is_err(),
                "{name}"
            );
            let mut changed = block.clone();
            changed.block_hash = Bytes::from(vec![0x99; block.block_hash.len()]);
            assert!(
                Validate::block_signature_of_keys(&signer, &keys.public, &changed).is_err(),
                "{name}"
            );
        }
    }

    #[test]
    fn a_received_block_is_checked_against_the_key_set_table() {
        use crypto::rust::suite::backend::DEFAULT_BACKEND;
        use crypto::rust::suite::context::SuiteCrypto;
        use crypto::rust::suite::registry::suites;

        use crate::rust::block_status::InvalidBlock;
        use crate::rust::key_set_table::KeySetTable;
        use crate::rust::validate::SenderKeys;

        for suite in suites() {
            let name = suite.id.name();
            let crypto = SuiteCrypto::new(suite.id, DEFAULT_BACKEND).unwrap();
            let keys = crypto.generate().unwrap();
            let signer = ShardSigner::Suite(crypto.clone());
            let identity = ValidatorIdentity::for_shard(signer.clone(), &keys.secret).unwrap();
            let block = identity.sign_block(&unsigned_block());
            let table = KeySetTable::new(signer);

            assert_eq!(
                Validate::block_hash_and_signature_of_table(&table, &block),
                Ok(SenderKeys::Unknown),
                "{name}"
            );
            table.add(&keys.public).unwrap();
            assert_eq!(
                Validate::block_hash_and_signature_of_table(&table, &block),
                Ok(SenderKeys::Verified),
                "{name}"
            );

            let mut changed = block.clone();
            let mut bytes = changed.signatures[0].sig.to_vec();
            bytes[0] ^= 1;
            changed.signatures[0].sig = bytes.into();
            assert_eq!(
                Validate::block_hash_and_signature_of_table(&table, &changed),
                Err(InvalidBlock::InvalidSignature),
                "{name}"
            );

            let mut rehashed = block.clone();
            rehashed.seq_num += 1;
            assert_eq!(
                Validate::block_hash_and_signature_of_table(&table, &rehashed),
                Err(InvalidBlock::InvalidBlockHash),
                "{name}"
            );
        }
    }

    #[test]
    fn a_key_set_of_the_wrong_size_gives_no_identity() {
        use crypto::rust::suite::backend::DEFAULT_BACKEND;
        use crypto::rust::suite::ids::SuiteId;

        let signer = ShardSigner::new(Some(SuiteId::Hybrid1), DEFAULT_BACKEND).unwrap();
        let key = PrivateKey::from_bytes(&hex::decode(SECRET_KEY).unwrap());
        assert!(ValidatorIdentity::for_shard(signer, &[key.clone()]).is_err());
        assert!(ValidatorIdentity::for_shard(ShardSigner::Single, &[key.clone(), key]).is_err());
        assert!(ValidatorIdentity::for_shard(ShardSigner::Single, &[]).is_err());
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
