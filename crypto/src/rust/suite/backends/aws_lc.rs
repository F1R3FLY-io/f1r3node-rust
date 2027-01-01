use aws_lc_rs::rand::{SecureRandom, SystemRandom};
use aws_lc_rs::signature::{
    KeyPair, PqdsaKeyPair, UnparsedPublicKey, ML_DSA_87, ML_DSA_87_SIGNING,
};

use zeroize::Zeroizing;

use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;
use crate::rust::suite::backends::seed_form::{self, ML_DSA_87_IDENTIFIER};
use crate::rust::suite::digest::Digest;
use crate::rust::suite::error::SuiteError;
use crate::rust::suite::ids::{DigestId, SchemeId};
use crate::rust::suite::key_file::KeyFileError;
use crate::rust::suite::scheme::{Domain, SignatureScheme};

#[derive(Debug)]
pub struct MlDsa87Scheme;

impl MlDsa87Scheme {
    fn key_pair(&self, key: &PrivateKey) -> Result<PqdsaKeyPair, SuiteError> {
        PqdsaKeyPair::from_seed(&ML_DSA_87_SIGNING, &key.bytes).map_err(|error| {
            SuiteError::InvalidKey {
                scheme: SchemeId::MlDsa87,
                reason: error.to_string(),
            }
        })
    }

    fn refused(&self, reason: KeyFileError) -> SuiteError {
        SuiteError::KeyFile {
            scheme: SchemeId::MlDsa87,
            reason,
        }
    }
}

impl SignatureScheme for MlDsa87Scheme {
    fn id(&self) -> SchemeId { SchemeId::MlDsa87 }

    fn public_key_len(&self) -> usize { ML_DSA_87_SIGNING.public_key_len() }

    fn secret_key_len(&self) -> usize { ML_DSA_87_SIGNING.seed_len() }

    fn max_signature_len(&self) -> usize { ML_DSA_87_SIGNING.signature_len() }

    fn preimage(&self, domain: &Domain, message: &[u8]) -> Vec<u8> { domain.prefix(message) }

    fn generate(&self) -> Result<(PrivateKey, PublicKey), SuiteError> {
        let mut seed = vec![0u8; self.secret_key_len()];
        SystemRandom::new()
            .fill(&mut seed)
            .map_err(|error| SuiteError::Random(error.to_string()))?;
        let secret = PrivateKey::from_bytes(&seed);
        let public = self.to_public(&secret)?;
        Ok((secret, public))
    }

    fn to_public(&self, key: &PrivateKey) -> Result<PublicKey, SuiteError> {
        let pair = self.key_pair(key)?;
        Ok(PublicKey::from_bytes(pair.public_key().as_ref()))
    }

    fn sign(&self, key: &PrivateKey, preimage: &[u8]) -> Result<Vec<u8>, SuiteError> {
        let pair = self.key_pair(key)?;
        let mut signature = vec![0u8; self.max_signature_len()];
        let written =
            pair.sign(preimage, &mut signature)
                .map_err(|error| SuiteError::SigningFailed {
                    scheme: SchemeId::MlDsa87,
                    reason: error.to_string(),
                })?;
        signature.truncate(written);
        Ok(signature)
    }

    fn verify(&self, key: &PublicKey, preimage: &[u8], signature: &[u8]) -> bool {
        UnparsedPublicKey::new(&ML_DSA_87, key.bytes.as_ref())
            .verify(preimage, signature)
            .is_ok()
    }

    fn private_key_to_pkcs8(&self, key: &PrivateKey) -> Result<Zeroizing<Vec<u8>>, SuiteError> {
        let pair = self.key_pair(key)?;
        let document = pair
            .to_pkcs8v1()
            .map_err(|error| self.refused(KeyFileError::Library(error.to_string())))?;
        let der = Zeroizing::new(document.as_ref().to_vec());
        let expected = seed_form::encode(&ML_DSA_87_IDENTIFIER, &key.bytes)
            .map_err(|error| self.refused(error))?;
        if der.as_slice() != expected.as_slice() {
            return Err(self.refused(KeyFileError::LibraryMismatch));
        }
        Ok(der)
    }

    fn private_key_from_pkcs8(&self, der: &[u8]) -> Result<PrivateKey, SuiteError> {
        let seed =
            seed_form::decode(&ML_DSA_87_IDENTIFIER, der).map_err(|error| self.refused(error))?;
        let pair = PqdsaKeyPair::from_pkcs8(&ML_DSA_87_SIGNING, der)
            .map_err(|error| self.refused(KeyFileError::Library(error.to_string())))?;
        let key = PrivateKey::from_bytes(&seed);
        let expected = self.to_public(&key)?;
        if pair.public_key().as_ref() != expected.bytes.as_ref() {
            return Err(self.refused(KeyFileError::LibraryMismatch));
        }
        Ok(key)
    }
}

#[derive(Debug)]
pub struct Sha384Digest;

impl Digest for Sha384Digest {
    fn id(&self) -> DigestId { DigestId::Sha384 }

    fn output_len(&self) -> usize { aws_lc_rs::digest::SHA384_OUTPUT_LEN }

    fn hash(&self, data: &[u8]) -> Vec<u8> {
        aws_lc_rs::digest::digest(&aws_lc_rs::digest::SHA384, data)
            .as_ref()
            .to_vec()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ml_dsa_87_reports_the_fips_204_sizes() {
        let scheme = MlDsa87Scheme;
        assert_eq!(scheme.id(), SchemeId::MlDsa87);
        assert_eq!(scheme.public_key_len(), 2592);
        assert_eq!(scheme.secret_key_len(), 32);
        assert_eq!(scheme.max_signature_len(), 4627);
    }

    #[test]
    fn ml_dsa_87_signs_and_verifies() {
        let scheme = MlDsa87Scheme;
        let (secret, public) = scheme.generate().unwrap();
        assert_eq!(public.bytes.len(), scheme.public_key_len());
        assert_eq!(secret.bytes.len(), scheme.secret_key_len());

        let domain = Domain::none();
        let preimage = scheme.preimage(&domain, b"payload");
        assert_eq!(preimage, b"payload".to_vec());
        let signature = scheme.sign(&secret, &preimage).unwrap();
        assert_eq!(signature.len(), scheme.max_signature_len());
        assert!(scheme.verify(&public, &preimage, &signature));
    }

    #[test]
    fn ml_dsa_87_rejects_a_changed_message_signature_or_key() {
        let scheme = MlDsa87Scheme;
        let (secret, public) = scheme.generate().unwrap();
        let (_, other_public) = scheme.generate().unwrap();
        let signature = scheme.sign(&secret, b"payload").unwrap();

        assert!(!scheme.verify(&public, b"payloae", &signature));
        assert!(!scheme.verify(&other_public, b"payload", &signature));

        let mut changed = signature.clone();
        changed[0] ^= 1;
        assert!(!scheme.verify(&public, b"payload", &changed));
        assert!(!scheme.verify(&public, b"payload", &signature[..signature.len() - 1]));
        assert!(!scheme.verify(&PublicKey::from_bytes(&[4u8; 65]), b"payload", &signature));
    }

    #[test]
    fn ml_dsa_87_derives_the_same_public_key_from_the_same_seed() {
        let scheme = MlDsa87Scheme;
        let seed = PrivateKey::from_bytes(&[7u8; 32]);
        assert_eq!(
            scheme.to_public(&seed).unwrap(),
            scheme.to_public(&seed).unwrap()
        );
        assert_ne!(
            scheme.to_public(&seed).unwrap(),
            scheme
                .to_public(&PrivateKey::from_bytes(&[8u8; 32]))
                .unwrap()
        );
    }

    #[test]
    fn ml_dsa_87_key_generation_matches_the_nist_acvp_vectors() {
        use sha2::Digest as _;

        let vectors = include_str!("testdata/ml_dsa_87_acvp_keygen.txt");
        let scheme = MlDsa87Scheme;
        let mut checked = 0;
        for line in vectors.lines() {
            let fields: Vec<&str> = line.split_whitespace().collect();
            assert_eq!(fields.len(), 3, "malformed vector line: {line}");
            let seed = PrivateKey::from_bytes(&hex::decode(fields[1]).unwrap());
            let public = scheme.to_public(&seed).unwrap();
            assert_eq!(
                hex::encode(sha2::Sha256::digest(&public.bytes)),
                fields[2],
                "ACVP test case {}",
                fields[0]
            );
            checked += 1;
        }
        assert_eq!(checked, 25);
    }

    #[test]
    fn ml_dsa_87_rejects_seeds_of_the_wrong_length() {
        let scheme = MlDsa87Scheme;
        for length in [0usize, 31, 33, 64] {
            let key = PrivateKey::from_bytes(&vec![1u8; length]);
            assert!(matches!(
                scheme.to_public(&key),
                Err(SuiteError::InvalidKey { .. })
            ));
            assert!(matches!(
                scheme.sign(&key, b"payload"),
                Err(SuiteError::InvalidKey { .. })
            ));
        }
    }

    #[test]
    fn a_domain_changes_what_ml_dsa_87_signs() {
        use crate::rust::suite::scheme::SignedMessageKind;

        let scheme = MlDsa87Scheme;
        let (secret, public) = scheme.generate().unwrap();
        let deploy = scheme.preimage(&Domain::new("root", SignedMessageKind::Deploy), b"payload");
        let block = scheme.preimage(&Domain::new("root", SignedMessageKind::Block), b"payload");
        let signature = scheme.sign(&secret, &deploy).unwrap();
        assert!(scheme.verify(&public, &deploy, &signature));
        assert!(!scheme.verify(&public, &block, &signature));
    }

    #[test]
    fn sha_384_matches_the_fips_180_test_vector_for_abc() {
        let digest = Sha384Digest;
        assert_eq!(digest.id(), DigestId::Sha384);
        assert_eq!(digest.output_len(), 48);
        assert_eq!(
            hex::encode(digest.hash(b"abc")),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
             8086072ba1e7cc2358baeca134c825a7"
        );
    }
}
