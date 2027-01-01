use k256::ecdsa::SigningKey;
use pkcs8::{DecodePrivateKey, EncodePrivateKey};
use sha2::Digest as _;
use zeroize::Zeroizing;

use crate::rust::hash::blake2b256::Blake2b256;
use crate::rust::private_key::PrivateKey;
use crate::rust::public_key::PublicKey;
use crate::rust::signatures::secp256k1::Secp256k1;
use crate::rust::signatures::signatures_alg::SignaturesAlg;
use crate::rust::suite::digest::Digest;
use crate::rust::suite::error::SuiteError;
use crate::rust::suite::ids::{DigestId, SchemeId};
use crate::rust::suite::key_file::{expect_algorithm, KeyFileError};
use crate::rust::suite::scheme::{Domain, SignatureScheme};

const SECP256K1_PUBLIC_KEY_LEN: usize = 65;
const SECP256K1_SECRET_KEY_LEN: usize = 32;
const SECP256K1_MAX_DER_SIGNATURE_LEN: usize = 72;
const EC_PUBLIC_KEY_IDENTIFIER: [u8; 7] = [0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];

#[derive(Debug)]
pub struct Secp256k1Scheme;

impl Secp256k1Scheme {
    fn checked_secret(&self, key: &PrivateKey) -> Result<(), SuiteError> {
        k256::SecretKey::from_slice(&key.bytes)
            .map(|_| ())
            .map_err(|error| SuiteError::InvalidKey {
                scheme: SchemeId::Secp256k1,
                reason: error.to_string(),
            })
    }

    fn refused(&self, reason: KeyFileError) -> SuiteError {
        SuiteError::KeyFile {
            scheme: SchemeId::Secp256k1,
            reason,
        }
    }
}

impl SignatureScheme for Secp256k1Scheme {
    fn id(&self) -> SchemeId { SchemeId::Secp256k1 }

    fn public_key_len(&self) -> usize { SECP256K1_PUBLIC_KEY_LEN }

    fn secret_key_len(&self) -> usize { SECP256K1_SECRET_KEY_LEN }

    fn max_signature_len(&self) -> usize { SECP256K1_MAX_DER_SIGNATURE_LEN }

    fn preimage(&self, domain: &Domain, message: &[u8]) -> Vec<u8> {
        Blake2b256::hash(domain.prefix(message))
    }

    fn generate(&self) -> Result<(PrivateKey, PublicKey), SuiteError> {
        Ok(Secp256k1.new_key_pair())
    }

    fn to_public(&self, key: &PrivateKey) -> Result<PublicKey, SuiteError> {
        self.checked_secret(key)?;
        Ok(Secp256k1.to_public(key))
    }

    fn sign(&self, key: &PrivateKey, preimage: &[u8]) -> Result<Vec<u8>, SuiteError> {
        self.checked_secret(key)?;
        if preimage.len() != 32 {
            return Err(SuiteError::SigningFailed {
                scheme: SchemeId::Secp256k1,
                reason: format!("preimage must be 32 bytes, got {}", preimage.len()),
            });
        }
        Ok(Secp256k1.sign(preimage, &key.bytes))
    }

    fn verify(&self, key: &PublicKey, preimage: &[u8], signature: &[u8]) -> bool {
        Secp256k1.verify(preimage, signature, &key.bytes)
    }

    fn private_key_to_pkcs8(&self, key: &PrivateKey) -> Result<Zeroizing<Vec<u8>>, SuiteError> {
        let signing_key =
            SigningKey::from_slice(&key.bytes).map_err(|error| SuiteError::InvalidKey {
                scheme: SchemeId::Secp256k1,
                reason: error.to_string(),
            })?;
        let document = signing_key
            .to_pkcs8_der()
            .map_err(|error| self.refused(KeyFileError::Library(error.to_string())))?;
        Ok(Zeroizing::new(document.as_bytes().to_vec()))
    }

    fn private_key_from_pkcs8(&self, der: &[u8]) -> Result<PrivateKey, SuiteError> {
        expect_algorithm(der, &EC_PUBLIC_KEY_IDENTIFIER).map_err(|error| self.refused(error))?;
        let signing_key = SigningKey::from_pkcs8_der(der)
            .map_err(|error| self.refused(KeyFileError::Library(error.to_string())))?;
        let bytes = Zeroizing::new(signing_key.to_bytes().to_vec());
        Ok(PrivateKey::from_bytes(&bytes))
    }
}

#[derive(Debug)]
pub struct Blake2b256Digest;

impl Digest for Blake2b256Digest {
    fn id(&self) -> DigestId { DigestId::Blake2b256 }

    fn output_len(&self) -> usize { 32 }

    fn hash(&self, data: &[u8]) -> Vec<u8> {
        blake2::Blake2b::<blake2::digest::consts::U32>::digest(data).to_vec()
    }
}

#[derive(Debug)]
pub struct Sha384Digest;

impl Digest for Sha384Digest {
    fn id(&self) -> DigestId { DigestId::Sha384 }

    fn output_len(&self) -> usize { 48 }

    fn hash(&self, data: &[u8]) -> Vec<u8> { sha2::Sha384::digest(data).to_vec() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secp256k1_signs_and_verifies_through_the_scheme_interface() {
        let scheme = Secp256k1Scheme;
        let (secret, public) = scheme.generate().unwrap();
        assert_eq!(public.bytes.len(), scheme.public_key_len());
        assert_eq!(secret.bytes.len(), scheme.secret_key_len());
        assert_eq!(scheme.to_public(&secret).unwrap(), public);

        let preimage = scheme.preimage(&Domain::none(), b"payload");
        let signature = scheme.sign(&secret, &preimage).unwrap();
        assert!(signature.len() <= scheme.max_signature_len());
        assert!(scheme.verify(&public, &preimage, &signature));
        assert!(!scheme.verify(
            &public,
            &scheme.preimage(&Domain::none(), b"other"),
            &signature
        ));
    }

    #[test]
    fn the_secp256k1_preimage_without_a_domain_is_the_existing_blake2b_digest() {
        let scheme = Secp256k1Scheme;
        assert_eq!(
            scheme.preimage(&Domain::none(), b"payload"),
            Blake2b256::hash(b"payload".to_vec())
        );
    }

    #[test]
    fn secp256k1_rejects_invalid_secret_keys_and_preimages() {
        let scheme = Secp256k1Scheme;
        let zero = PrivateKey::from_bytes(&[0u8; 32]);
        assert!(matches!(
            scheme.to_public(&zero),
            Err(SuiteError::InvalidKey { .. })
        ));
        assert!(matches!(
            scheme.sign(&zero, &[0u8; 32]),
            Err(SuiteError::InvalidKey { .. })
        ));

        let (secret, _) = scheme.generate().unwrap();
        assert!(matches!(
            scheme.sign(&secret, b"not a digest"),
            Err(SuiteError::SigningFailed { .. })
        ));
    }

    #[test]
    fn digests_report_their_identifier_and_length() {
        let blake = Blake2b256Digest;
        assert_eq!(blake.id(), DigestId::Blake2b256);
        assert_eq!(blake.hash(b"abc").len(), blake.output_len());

        let sha = Sha384Digest;
        assert_eq!(sha.id(), DigestId::Sha384);
        assert_eq!(sha.hash(b"abc").len(), sha.output_len());
    }

    #[test]
    fn sha_384_matches_the_fips_180_test_vector_for_abc() {
        assert_eq!(
            hex::encode(Sha384Digest.hash(b"abc")),
            "cb00753f45a35e8bb5a03d699ac65007272c32ab0eded1631a8b605a43ff5bed\
             8086072ba1e7cc2358baeca134c825a7"
        );
    }
}
