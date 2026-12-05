use super::backend::{backend, Backend};
use super::digest::Digest;
use super::error::SuiteError;
use super::ids::{BackendId, SchemeId, SuiteId};
use super::registry::{suite, Suite};
use super::scheme::{Domain, SignatureScheme};
use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;

const IDENTIFIER_TAG: &[u8] = b"f1r3node-id-v1";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemeSignature {
    pub scheme: SchemeId,
    pub bytes: Vec<u8>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SuiteKeyPair {
    pub secret: Vec<PrivateKey>,
    pub public: Vec<PublicKey>,
}

#[derive(Debug, Clone)]
pub struct SuiteCrypto {
    suite: &'static Suite,
    backend: BackendId,
    schemes: Vec<&'static dyn SignatureScheme>,
    digest: &'static dyn Digest,
}

impl SuiteCrypto {
    pub fn new(suite_id: SuiteId, backend_id: BackendId) -> Result<Self, SuiteError> {
        let suite = suite(suite_id);
        let provider: &'static dyn Backend = backend(backend_id);
        let schemes = suite
            .signatures
            .iter()
            .map(|scheme| {
                provider
                    .scheme(*scheme)
                    .ok_or(SuiteError::SchemeUnavailable {
                        backend: backend_id,
                        scheme: *scheme,
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let digest = provider
            .digest(suite.digest)
            .ok_or(SuiteError::DigestUnavailable {
                backend: backend_id,
                digest: suite.digest,
            })?;
        Ok(SuiteCrypto {
            suite,
            backend: backend_id,
            schemes,
            digest,
        })
    }

    pub fn suite(&self) -> &'static Suite { self.suite }

    pub fn backend(&self) -> BackendId { self.backend }

    pub fn schemes(&self) -> &[&'static dyn SignatureScheme] { &self.schemes }

    pub fn digest_len(&self) -> usize { self.digest.output_len() }

    pub fn digest(&self, data: &[u8]) -> Vec<u8> { self.digest.hash(data) }

    pub fn identifier(&self, scheme: SchemeId, material: &[u8]) -> Vec<u8> {
        let name = scheme.name().as_bytes();
        let mut bytes =
            Vec::with_capacity(IDENTIFIER_TAG.len() + 1 + name.len() + 1 + material.len());
        bytes.extend_from_slice(IDENTIFIER_TAG);
        bytes.push(0);
        bytes.extend_from_slice(name);
        bytes.push(0);
        bytes.extend_from_slice(material);
        self.digest.hash(&bytes)
    }

    pub fn key_identifier(&self, keys: &[PublicKey]) -> Result<Vec<u8>, SuiteError> {
        self.check_count(keys.len())?;
        let mut bytes = Vec::new();
        for (scheme, key) in self.schemes.iter().zip(keys) {
            bytes.extend_from_slice(&self.identifier(scheme.id(), &key.bytes));
        }
        if self.schemes.len() == 1 {
            Ok(bytes)
        } else {
            Ok(self.digest.hash(&bytes))
        }
    }

    pub fn generate(&self) -> Result<SuiteKeyPair, SuiteError> {
        let mut secret = Vec::with_capacity(self.schemes.len());
        let mut public = Vec::with_capacity(self.schemes.len());
        for scheme in &self.schemes {
            let (secret_key, public_key) = scheme.generate()?;
            secret.push(secret_key);
            public.push(public_key);
        }
        Ok(SuiteKeyPair { secret, public })
    }

    pub fn to_public(&self, keys: &[PrivateKey]) -> Result<Vec<PublicKey>, SuiteError> {
        self.check_count(keys.len())?;
        self.schemes
            .iter()
            .zip(keys)
            .map(|(scheme, key)| scheme.to_public(key))
            .collect()
    }

    pub fn sign(
        &self,
        keys: &[PrivateKey],
        domain: &Domain,
        message: &[u8],
    ) -> Result<Vec<SchemeSignature>, SuiteError> {
        self.check_count(keys.len())?;
        self.schemes
            .iter()
            .zip(keys)
            .map(|(scheme, key)| {
                let preimage = scheme.preimage(domain, message);
                scheme.sign(key, &preimage).map(|bytes| SchemeSignature {
                    scheme: scheme.id(),
                    bytes,
                })
            })
            .collect()
    }

    pub fn verify(
        &self,
        keys: &[PublicKey],
        domain: &Domain,
        message: &[u8],
        signatures: &[SchemeSignature],
    ) -> bool {
        if keys.len() != self.schemes.len() || signatures.len() != self.schemes.len() {
            return false;
        }
        self.schemes
            .iter()
            .zip(keys)
            .zip(signatures)
            .all(|((scheme, key), signature)| {
                signature.scheme == scheme.id()
                    && key.bytes.len() == scheme.public_key_len()
                    && signature.bytes.len() <= scheme.max_signature_len()
                    && scheme.verify(key, &scheme.preimage(domain, message), &signature.bytes)
            })
    }

    fn check_count(&self, actual: usize) -> Result<(), SuiteError> {
        if actual == self.schemes.len() {
            Ok(())
        } else {
            Err(SuiteError::KeyCount {
                suite: self.suite.id,
                expected: self.schemes.len(),
                actual,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust::suite::ids::DigestId;
    use crate::rust::suite::scheme::SignedMessageKind;

    fn domain() -> Domain { Domain::new("root", SignedMessageKind::Deploy) }

    #[test]
    fn every_suite_signs_and_verifies_on_the_default_backend() {
        for id in SuiteId::ALL {
            let crypto = SuiteCrypto::new(*id, BackendId::AwsLc).unwrap();
            assert_eq!(crypto.suite().id, *id);
            assert_eq!(crypto.backend(), BackendId::AwsLc);
            assert_eq!(crypto.schemes().len(), crypto.suite().signatures.len());

            let keys = crypto.generate().unwrap();
            assert_eq!(crypto.to_public(&keys.secret).unwrap(), keys.public);

            let signatures = crypto.sign(&keys.secret, &domain(), b"payload").unwrap();
            assert_eq!(signatures.len(), crypto.suite().signatures.len());
            for (signature, scheme) in signatures.iter().zip(crypto.suite().signatures) {
                assert_eq!(signature.scheme, *scheme);
            }
            assert!(crypto.verify(&keys.public, &domain(), b"payload", &signatures));
            assert!(!crypto.verify(&keys.public, &domain(), b"other", &signatures));
            assert!(!crypto.verify(
                &keys.public,
                &Domain::new("other", SignedMessageKind::Deploy),
                b"payload",
                &signatures
            ));
        }
    }

    #[test]
    fn the_digest_length_follows_the_suite() {
        for id in SuiteId::ALL {
            let crypto = SuiteCrypto::new(*id, BackendId::AwsLc).unwrap();
            let expected = match crypto.suite().digest {
                DigestId::Blake2b256 => 32,
                DigestId::Sha384 => 48,
            };
            assert_eq!(crypto.digest_len(), expected);
            assert_eq!(crypto.digest(b"payload").len(), expected);
        }
    }

    #[test]
    fn a_hybrid_signature_needs_every_component() {
        let crypto = SuiteCrypto::new(SuiteId::Hybrid1, BackendId::AwsLc).unwrap();
        let keys = crypto.generate().unwrap();
        let signatures = crypto.sign(&keys.secret, &domain(), b"payload").unwrap();
        assert_eq!(signatures.len(), 2);

        assert!(!crypto.verify(&keys.public, &domain(), b"payload", &signatures[..1]));
        assert!(!crypto.verify(&keys.public, &domain(), b"payload", &signatures[1..]));

        let mut swapped = signatures.clone();
        swapped.swap(0, 1);
        assert!(!crypto.verify(&keys.public, &domain(), b"payload", &swapped));

        let mut broken_classical = signatures.clone();
        broken_classical[0].bytes = crypto
            .sign(&crypto.generate().unwrap().secret, &domain(), b"payload")
            .unwrap()
            .remove(0)
            .bytes;
        assert!(!crypto.verify(&keys.public, &domain(), b"payload", &broken_classical));

        let mut broken_post_quantum = signatures.clone();
        broken_post_quantum[1].bytes[0] ^= 1;
        assert!(!crypto.verify(&keys.public, &domain(), b"payload", &broken_post_quantum));

        let mut mislabelled = signatures;
        mislabelled[0].scheme = SchemeId::MlDsa87;
        assert!(!crypto.verify(&keys.public, &domain(), b"payload", &mislabelled));
    }

    #[test]
    fn key_and_signature_counts_are_checked() {
        let crypto = SuiteCrypto::new(SuiteId::Hybrid1, BackendId::AwsLc).unwrap();
        let keys = crypto.generate().unwrap();
        let expected = SuiteError::KeyCount {
            suite: SuiteId::Hybrid1,
            expected: 2,
            actual: 1,
        };
        assert_eq!(crypto.to_public(&keys.secret[..1]).unwrap_err(), expected);
        assert_eq!(
            crypto.sign(&keys.secret[..1], &domain(), b"m").unwrap_err(),
            expected
        );
        assert_eq!(
            crypto.key_identifier(&keys.public[..1]).unwrap_err(),
            expected
        );

        let signatures = crypto.sign(&keys.secret, &domain(), b"m").unwrap();
        assert!(!crypto.verify(&keys.public[..1], &domain(), b"m", &signatures));
    }

    #[test]
    fn verification_rejects_keys_and_signatures_of_the_wrong_size() {
        let crypto = SuiteCrypto::new(SuiteId::Pq1, BackendId::AwsLc).unwrap();
        let keys = crypto.generate().unwrap();
        let signatures = crypto.sign(&keys.secret, &domain(), b"m").unwrap();

        let short_key = vec![PublicKey::from_bytes(&keys.public[0].bytes[..100])];
        assert!(!crypto.verify(&short_key, &domain(), b"m", &signatures));

        let mut long_signature = signatures;
        long_signature[0].bytes.push(0);
        assert!(!crypto.verify(&keys.public, &domain(), b"m", &long_signature));
    }

    #[test]
    fn identifiers_have_the_digest_length_and_separate_schemes() {
        for id in SuiteId::ALL {
            let crypto = SuiteCrypto::new(*id, BackendId::AwsLc).unwrap();
            let keys = crypto.generate().unwrap();
            let identifier = crypto.key_identifier(&keys.public).unwrap();
            assert_eq!(identifier.len(), crypto.digest_len());
            assert_eq!(identifier, crypto.key_identifier(&keys.public).unwrap());
            assert_ne!(
                identifier,
                crypto
                    .key_identifier(&crypto.generate().unwrap().public)
                    .unwrap()
            );
        }

        let crypto = SuiteCrypto::new(SuiteId::Classical1, BackendId::AwsLc).unwrap();
        assert_ne!(
            crypto.identifier(SchemeId::Secp256k1, b"material"),
            crypto.identifier(SchemeId::MlDsa87, b"material")
        );
    }

    #[test]
    fn a_suite_is_refused_on_a_backend_that_lacks_one_of_its_schemes() {
        assert_eq!(
            SuiteCrypto::new(SuiteId::Pq1, BackendId::RustCrypto).unwrap_err(),
            SuiteError::SchemeUnavailable {
                backend: BackendId::RustCrypto,
                scheme: SchemeId::MlDsa87,
            }
        );
        assert!(SuiteCrypto::new(SuiteId::Classical1, BackendId::RustCrypto).is_ok());
    }

    #[test]
    fn the_classical_suite_agrees_across_backends() {
        let left = SuiteCrypto::new(SuiteId::Classical1, BackendId::AwsLc).unwrap();
        let right = SuiteCrypto::new(SuiteId::Classical1, BackendId::RustCrypto).unwrap();
        let keys = left.generate().unwrap();
        let signatures = left.sign(&keys.secret, &domain(), b"payload").unwrap();
        assert!(right.verify(&keys.public, &domain(), b"payload", &signatures));
        assert_eq!(left.digest(b"payload"), right.digest(b"payload"));
        assert_eq!(
            left.key_identifier(&keys.public).unwrap(),
            right.key_identifier(&keys.public).unwrap()
        );
    }
}
