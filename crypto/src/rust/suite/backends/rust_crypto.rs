use ml_dsa::pkcs8::{DecodePrivateKey, EncodePrivateKey};
use ml_dsa::{
    EncodedSignature, EncodedVerifyingKey, MlDsa87, Seed, Signature, SigningKey, VerifyingKey, B32,
};
use zeroize::Zeroizing;

use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;
use crate::rust::suite::backends::seed_form::{self, ML_DSA_87_IDENTIFIER};
use crate::rust::suite::error::SuiteError;
use crate::rust::suite::ids::SchemeId;
use crate::rust::suite::key_file::KeyFileError;
use crate::rust::suite::scheme::{Domain, SignatureScheme};

const SEED_LEN: usize = 32;
const PUBLIC_KEY_LEN: usize = 2592;
const SIGNATURE_LEN: usize = 4627;
const EMPTY_CONTEXT_HEADER: [u8; 2] = [0, 0];

#[derive(Debug)]
pub struct MlDsa87Scheme;

impl MlDsa87Scheme {
    fn signing_key(&self, key: &PrivateKey) -> Result<SigningKey<MlDsa87>, SuiteError> {
        let seed = Zeroizing::new(Seed::try_from(key.bytes.as_ref()).map_err(|_| {
            SuiteError::InvalidKey {
                scheme: SchemeId::MlDsa87,
                reason: format!("a seed is {SEED_LEN} bytes, not {}", key.bytes.len()),
            }
        })?);
        Ok(SigningKey::<MlDsa87>::from_seed(&seed))
    }

    fn refused(&self, reason: KeyFileError) -> SuiteError {
        SuiteError::KeyFile {
            scheme: SchemeId::MlDsa87,
            reason,
        }
    }
}

fn fill_random(bytes: &mut [u8]) -> Result<(), SuiteError> {
    getrandom::getrandom(bytes).map_err(|error| SuiteError::Random(error.to_string()))
}

impl SignatureScheme for MlDsa87Scheme {
    fn id(&self) -> SchemeId { SchemeId::MlDsa87 }

    fn public_key_len(&self) -> usize { PUBLIC_KEY_LEN }

    fn secret_key_len(&self) -> usize { SEED_LEN }

    fn max_signature_len(&self) -> usize { SIGNATURE_LEN }

    fn preimage(&self, domain: &Domain, message: &[u8]) -> Vec<u8> { domain.prefix(message) }

    fn generate(&self) -> Result<(PrivateKey, PublicKey), SuiteError> {
        let mut seed = Zeroizing::new(vec![0u8; SEED_LEN]);
        fill_random(&mut seed)?;
        let secret = PrivateKey::from_bytes(&seed);
        let public = self.to_public(&secret)?;
        Ok((secret, public))
    }

    fn to_public(&self, key: &PrivateKey) -> Result<PublicKey, SuiteError> {
        let signing_key = self.signing_key(key)?;
        let verifying_key: &VerifyingKey<MlDsa87> = signing_key.as_ref();
        Ok(PublicKey::from_bytes(verifying_key.encode().as_slice()))
    }

    fn sign(&self, key: &PrivateKey, preimage: &[u8]) -> Result<Vec<u8>, SuiteError> {
        let signing_key = self.signing_key(key)?;
        let mut randomness = Zeroizing::new(B32::default());
        fill_random(randomness.as_mut_slice())?;
        let signature = signing_key
            .expanded_key()
            .sign_internal(&[&EMPTY_CONTEXT_HEADER, preimage], &randomness);
        Ok(signature.encode().to_vec())
    }

    fn verify(&self, key: &PublicKey, preimage: &[u8], signature: &[u8]) -> bool {
        let Ok(encoded_key) = EncodedVerifyingKey::<MlDsa87>::try_from(key.bytes.as_ref()) else {
            return false;
        };
        let Ok(encoded_signature) = EncodedSignature::<MlDsa87>::try_from(signature) else {
            return false;
        };
        let Some(signature) = Signature::<MlDsa87>::decode(&encoded_signature) else {
            return false;
        };
        VerifyingKey::<MlDsa87>::decode(&encoded_key).verify_with_context(preimage, &[], &signature)
    }

    fn private_key_to_pkcs8(&self, key: &PrivateKey) -> Result<Zeroizing<Vec<u8>>, SuiteError> {
        let signing_key = self.signing_key(key)?;
        let document = signing_key
            .to_pkcs8_der()
            .map_err(|error| self.refused(KeyFileError::Library(error.to_string())))?;
        let der = Zeroizing::new(document.as_bytes().to_vec());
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
        let signing_key = SigningKey::<MlDsa87>::from_pkcs8_der(der)
            .map_err(|error| self.refused(KeyFileError::Library(error.to_string())))?;
        let read = Zeroizing::new(signing_key.to_seed());
        if read.as_slice() != seed.as_slice() {
            return Err(self.refused(KeyFileError::LibraryMismatch));
        }
        Ok(PrivateKey::from_bytes(&seed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust::suite::backends::aws_lc;

    fn seed(fill: u8) -> PrivateKey { PrivateKey::from_bytes(&[fill; SEED_LEN]) }

    #[test]
    fn ml_dsa_87_reports_the_fips_204_sizes() {
        let scheme = MlDsa87Scheme;
        let other = aws_lc::MlDsa87Scheme;
        assert_eq!(scheme.id(), SchemeId::MlDsa87);
        assert_eq!(scheme.public_key_len(), other.public_key_len());
        assert_eq!(scheme.secret_key_len(), other.secret_key_len());
        assert_eq!(scheme.max_signature_len(), other.max_signature_len());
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
    fn both_implementations_derive_the_same_public_key() {
        for fill in [0u8, 1, 7, 0xff] {
            assert_eq!(
                MlDsa87Scheme.to_public(&seed(fill)).unwrap(),
                aws_lc::MlDsa87Scheme.to_public(&seed(fill)).unwrap()
            );
        }
    }

    #[test]
    fn each_implementation_verifies_the_signatures_of_the_other() {
        let ours = MlDsa87Scheme;
        let theirs = aws_lc::MlDsa87Scheme;
        let messages: [&[u8]; 4] = [b"", b"abc", &[0u8; 200], &[0xffu8; 4097]];
        for fill in [3u8, 9] {
            let secret = seed(fill);
            let public = ours.to_public(&secret).unwrap();
            for message in messages {
                let from_ours = ours.sign(&secret, message).unwrap();
                let from_theirs = theirs.sign(&secret, message).unwrap();
                assert_eq!(from_ours.len(), SIGNATURE_LEN);
                assert!(ours.verify(&public, message, &from_ours));
                assert!(theirs.verify(&public, message, &from_ours));
                assert!(ours.verify(&public, message, &from_theirs));
                assert!(!ours.verify(&public, b"another message", &from_theirs));
                assert!(!theirs.verify(&public, b"another message", &from_ours));
            }
        }
    }

    #[test]
    fn signing_is_hedged() {
        let scheme = MlDsa87Scheme;
        let secret = seed(5);
        assert_ne!(
            scheme.sign(&secret, b"message").unwrap(),
            scheme.sign(&secret, b"message").unwrap()
        );
    }

    #[test]
    fn ml_dsa_87_rejects_a_changed_message_signature_or_key() {
        let scheme = MlDsa87Scheme;
        let secret = seed(4);
        let public = scheme.to_public(&secret).unwrap();
        let signature = scheme.sign(&secret, b"message").unwrap();
        assert!(scheme.verify(&public, b"message", &signature));
        assert!(!scheme.verify(&public, b"messagf", &signature));
        let mut changed = signature.clone();
        changed[100] ^= 1;
        assert!(!scheme.verify(&public, b"message", &changed));
        assert!(!scheme.verify(&public, b"message", &signature[..SIGNATURE_LEN - 1]));
        assert!(!scheme.verify(&public, b"message", &[]));
        let other = scheme.to_public(&seed(6)).unwrap();
        assert!(!scheme.verify(&other, b"message", &signature));
        assert!(!scheme.verify(&PublicKey::from_bytes(&[0u8; 65]), b"message", &signature));
    }

    #[test]
    fn ml_dsa_87_rejects_seeds_of_the_wrong_length() {
        let scheme = MlDsa87Scheme;
        for length in [0usize, 31, 33, 64] {
            let key = PrivateKey::from_bytes(&vec![1u8; length]);
            assert!(matches!(
                scheme.to_public(&key),
                Err(SuiteError::InvalidKey {
                    scheme: SchemeId::MlDsa87,
                    ..
                })
            ));
            assert!(scheme.sign(&key, b"message").is_err());
        }
    }

    #[test]
    fn a_generated_key_pair_signs_and_verifies() {
        let scheme = MlDsa87Scheme;
        let (secret, public) = scheme.generate().unwrap();
        assert_eq!(secret.bytes.len(), SEED_LEN);
        assert_eq!(public.bytes.len(), PUBLIC_KEY_LEN);
        let signature = scheme.sign(&secret, b"message").unwrap();
        assert!(scheme.verify(&public, b"message", &signature));
        assert!(aws_lc::MlDsa87Scheme.verify(&public, b"message", &signature));
    }
}
