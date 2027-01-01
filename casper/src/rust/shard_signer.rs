use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::registry;
use crypto::rust::suite::context::SuiteCrypto;
use crypto::rust::suite::ids::{BackendId, SuiteId};
use crypto::rust::suite::scheme::{Domain, SignedMessageKind};
use models::casper::SchemeSignatureProto;
use models::rust::casper::protocol::signature_envelope::{SignatureEnvelope, WireSignatures};
use prost::bytes::Bytes;

#[derive(Debug, Clone)]
pub enum ShardSigner {
    Single,
    Suite(SuiteCrypto),
}

impl ShardSigner {
    pub fn new(suite: Option<SuiteId>, backend: BackendId) -> Result<Self, String> {
        match suite {
            None => Ok(ShardSigner::Single),
            Some(suite) => SuiteCrypto::new(suite, backend)
                .map(ShardSigner::Suite)
                .map_err(|error| error.to_string()),
        }
    }

    pub fn suite(&self) -> Option<SuiteId> {
        match self {
            ShardSigner::Single => None,
            ShardSigner::Suite(crypto) => Some(crypto.suite().id),
        }
    }

    pub fn key_count(&self) -> usize {
        match self {
            ShardSigner::Single => 1,
            ShardSigner::Suite(crypto) => crypto.schemes().len(),
        }
    }

    pub fn to_public(&self, keys: &[PrivateKey]) -> Result<Vec<PublicKey>, String> {
        match self {
            ShardSigner::Single => {
                let key = single(keys)?;
                Ok(vec![registry::default_algorithm().to_public(key)])
            }
            ShardSigner::Suite(crypto) => {
                crypto.to_public(keys).map_err(|error| error.to_string())
            }
        }
    }

    pub fn identifier(&self, keys: &[PublicKey]) -> Result<Bytes, String> {
        match self {
            ShardSigner::Single => Ok(single(keys)?.bytes.clone()),
            ShardSigner::Suite(crypto) => {
                let identifier = crypto
                    .key_identifier(keys)
                    .map_err(|error| error.to_string())?;
                for (scheme, key) in crypto.schemes().iter().zip(keys) {
                    if key.bytes.len() != scheme.public_key_len() {
                        return Err(format!(
                            "a public key of {} has {} bytes, not {}",
                            scheme.id().name(),
                            scheme.public_key_len(),
                            key.bytes.len()
                        ));
                    }
                }
                Ok(Bytes::from(identifier))
            }
        }
    }

    pub fn sign(
        &self,
        keys: &[PrivateKey],
        shard_id: &str,
        kind: SignedMessageKind,
        message: &[u8],
    ) -> Result<WireSignatures, String> {
        match self {
            ShardSigner::Single => {
                let algorithm = registry::default_algorithm();
                let sig = algorithm.sign_with_private_key(message, single(keys)?);
                Ok(WireSignatures {
                    sig_algorithm: algorithm.name(),
                    sig: sig.into(),
                    signatures: Vec::new(),
                })
            }
            ShardSigner::Suite(crypto) => {
                let signatures = crypto
                    .sign(keys, &Domain::new(shard_id, kind), message)
                    .map_err(|error| error.to_string())?;
                SignatureEnvelope::new(crypto.suite().id, signatures)
                    .map(|envelope| envelope.to_wire())
            }
        }
    }

    pub fn verify(
        &self,
        keys: &[PublicKey],
        shard_id: &str,
        kind: SignedMessageKind,
        message: &[u8],
        sig_algorithm: &str,
        sig: &[u8],
        signatures: &[SchemeSignatureProto],
    ) -> Result<(), String> {
        match self {
            ShardSigner::Single => {
                let key = single(keys)?;
                let algorithm = registry::consensus_algorithm(sig_algorithm)
                    .ok_or_else(|| format!("{sig_algorithm} does not sign consensus messages"))?;
                if algorithm.verify(message, sig, &key.bytes) {
                    Ok(())
                } else {
                    Err("the signature is not valid".to_string())
                }
            }
            ShardSigner::Suite(crypto) => {
                let envelope =
                    SignatureEnvelope::from_wire(crypto.suite().id, sig_algorithm, sig, signatures)?;
                if crypto.verify(
                    keys,
                    &Domain::new(shard_id, kind),
                    message,
                    envelope.signatures(),
                ) {
                    Ok(())
                } else {
                    Err("the signatures are not valid".to_string())
                }
            }
        }
    }
}

fn single<T>(keys: &[T]) -> Result<&T, String> {
    match keys {
        [key] => Ok(key),
        _ => Err(format!(
            "a shard without a suite needs 1 key, not {}",
            keys.len()
        )),
    }
}

#[cfg(test)]
mod tests {
    use crypto::rust::suite::backend::DEFAULT_BACKEND;
    use crypto::rust::suite::registry::suites;

    use super::*;
    use crate::rust::validator_identity::ValidatorIdentity;

    const SHARD: &str = "root";
    const SECRET_KEY: &str = "a68a6e6cca30f81bd24a719f3145d20e8424bd7b396309b0708a16c7d8000b76";
    const MESSAGE: [u8; 32] = [0x5a; 32];

    fn single_key() -> PrivateKey { PrivateKey::from_bytes(&hex::decode(SECRET_KEY).unwrap()) }

    fn suite_signer(suite: SuiteId) -> (ShardSigner, Vec<PrivateKey>, Vec<PublicKey>) {
        let crypto = SuiteCrypto::new(suite, DEFAULT_BACKEND).unwrap();
        let pair = crypto.generate().unwrap();
        (ShardSigner::Suite(crypto), pair.secret, pair.public)
    }

    fn check(
        signer: &ShardSigner,
        keys: &[PublicKey],
        shard: &str,
        kind: SignedMessageKind,
        message: &[u8],
        wire: &WireSignatures,
    ) -> Result<(), String> {
        signer.verify(
            keys,
            shard,
            kind,
            message,
            &wire.sig_algorithm,
            &wire.sig,
            &wire.signatures,
        )
    }

    #[test]
    fn a_shard_without_a_suite_signs_the_bytes_that_the_validator_identity_signs() {
        let signer = ShardSigner::new(None, DEFAULT_BACKEND).unwrap();
        let key = single_key();
        let identity = ValidatorIdentity::new(&key);
        let expected = identity.signature(&MESSAGE);

        let wire = signer
            .sign(&[key.clone()], SHARD, SignedMessageKind::Block, &MESSAGE)
            .unwrap();
        assert_eq!(wire.sig, expected.sig);
        assert_eq!(wire.sig_algorithm, expected.algorithm);
        assert!(wire.signatures.is_empty());

        let public = signer.to_public(&[key]).unwrap();
        assert_eq!(public, vec![identity.public_key.clone()]);
        assert_eq!(
            signer.identifier(&public).unwrap(),
            identity.validator_id().as_ref()
        );
        assert_eq!(
            check(&signer, &public, SHARD, SignedMessageKind::Block, &MESSAGE, &wire),
            Ok(())
        );
        assert_eq!(signer.suite(), None);
        assert_eq!(signer.key_count(), 1);
    }

    #[test]
    fn a_shard_without_a_suite_refuses_a_wrong_signature_and_a_wrong_key_count() {
        let signer = ShardSigner::new(None, DEFAULT_BACKEND).unwrap();
        let key = single_key();
        let public = signer.to_public(&[key.clone()]).unwrap();
        let wire = signer
            .sign(&[key.clone()], SHARD, SignedMessageKind::Block, &MESSAGE)
            .unwrap();

        let other = [0xa5u8; 32];
        assert!(check(&signer, &public, SHARD, SignedMessageKind::Block, &other, &wire).is_err());
        assert!(signer
            .sign(&[key.clone(), key], SHARD, SignedMessageKind::Block, &MESSAGE)
            .is_err());
        assert!(check(&signer, &[], SHARD, SignedMessageKind::Block, &MESSAGE, &wire).is_err());

        let mut named = wire.clone();
        named.sig_algorithm = "no-such-algorithm".to_string();
        assert!(check(&signer, &public, SHARD, SignedMessageKind::Block, &MESSAGE, &named).is_err());
    }

    #[test]
    fn each_suite_signs_and_verifies_with_its_key_set() {
        for suite in suites() {
            let (signer, secret, public) = suite_signer(suite.id);
            assert_eq!(signer.suite(), Some(suite.id));
            assert_eq!(signer.key_count(), suite.signatures.len());
            assert_eq!(signer.to_public(&secret).unwrap(), public);

            let wire = signer
                .sign(&secret, SHARD, SignedMessageKind::Block, &MESSAGE)
                .unwrap();
            assert_eq!(wire.sig_algorithm, suite.id.name());
            assert!(wire.sig.is_empty());
            assert_eq!(wire.signatures.len(), suite.signatures.len());
            assert_eq!(
                check(&signer, &public, SHARD, SignedMessageKind::Block, &MESSAGE, &wire),
                Ok(()),
                "{}",
                suite.id.name()
            );
        }
    }

    #[test]
    fn each_suite_refuses_another_shard_kind_message_and_key_set() {
        for suite in suites() {
            let name = suite.id.name();
            let (signer, secret, public) = suite_signer(suite.id);
            let (_, _, other_public) = suite_signer(suite.id);
            let wire = signer
                .sign(&secret, SHARD, SignedMessageKind::Block, &MESSAGE)
                .unwrap();

            let block = SignedMessageKind::Block;
            assert!(check(&signer, &public, "other", block, &MESSAGE, &wire).is_err(), "{name}");
            assert!(
                check(&signer, &public, SHARD, SignedMessageKind::Deploy, &MESSAGE, &wire).is_err(),
                "{name}"
            );
            assert!(check(&signer, &public, SHARD, block, &[0xa5; 32], &wire).is_err(), "{name}");
            assert!(check(&signer, &other_public, SHARD, block, &MESSAGE, &wire).is_err(), "{name}");
            assert!(check(&signer, &[], SHARD, block, &MESSAGE, &wire).is_err(), "{name}");

            let mut changed = wire.clone();
            let last = changed.signatures.len() - 1;
            let mut bytes = changed.signatures[last].sig.to_vec();
            bytes[0] ^= 1;
            changed.signatures[last].sig = bytes.into();
            assert!(check(&signer, &public, SHARD, block, &MESSAGE, &changed).is_err(), "{name}");
        }
    }

    #[test]
    fn a_message_of_one_kind_of_shard_is_refused_by_the_other_kind() {
        let single = ShardSigner::new(None, DEFAULT_BACKEND).unwrap();
        let key = single_key();
        let single_public = single.to_public(&[key.clone()]).unwrap();
        let single_wire = single
            .sign(&[key], SHARD, SignedMessageKind::Block, &MESSAGE)
            .unwrap();

        for suite in suites() {
            let name = suite.id.name();
            let (signer, secret, public) = suite_signer(suite.id);
            let wire = signer
                .sign(&secret, SHARD, SignedMessageKind::Block, &MESSAGE)
                .unwrap();
            let block = SignedMessageKind::Block;

            assert!(check(&signer, &public, SHARD, block, &MESSAGE, &single_wire).is_err(), "{name}");
            assert!(
                check(&single, &single_public, SHARD, block, &MESSAGE, &wire).is_err(),
                "{name}"
            );

            for other in suites().iter().filter(|other| other.id != suite.id) {
                let (other_signer, _, other_public) = suite_signer(other.id);
                assert!(
                    check(&other_signer, &other_public, SHARD, block, &MESSAGE, &wire).is_err(),
                    "{name} read as {}",
                    other.id.name()
                );
            }
        }
    }

    #[test]
    fn the_identifier_of_a_suite_key_set_has_the_digest_length_of_the_suite() {
        for suite in suites() {
            let (signer, _, public) = suite_signer(suite.id);
            let crypto = SuiteCrypto::new(suite.id, DEFAULT_BACKEND).unwrap();
            let identifier = signer.identifier(&public).unwrap();
            assert_eq!(identifier.len(), crypto.digest_len(), "{}", suite.id.name());
            assert_eq!(identifier, signer.identifier(&public).unwrap());
            let (_, _, other_public) = suite_signer(suite.id);
            assert_ne!(identifier, signer.identifier(&other_public).unwrap());
            assert!(signer.identifier(&[]).is_err());

            let mut short = public.clone();
            let bytes = short[0].bytes.slice(1..);
            short[0] = PublicKey::from_bytes(&bytes);
            assert!(signer.identifier(&short).is_err(), "{}", suite.id.name());
        }
    }
}
