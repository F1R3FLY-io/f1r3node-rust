use std::sync::OnceLock;

use super::backend::{backend, DEFAULT_BACKEND};
use super::digest::Digest;
use super::error::SuiteError;
use super::ids::{BackendId, DigestId};
use super::value::DigestValue;

pub const DEFAULT_DIGEST: DigestId = DigestId::Blake2b256;

static ACTIVE_DIGEST: OnceLock<&'static dyn Digest> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ActiveDigestError {
    #[error(transparent)]
    Unavailable(#[from] SuiteError),
    #[error("the digest of this process is already {current}, it cannot change to {requested}")]
    AlreadySet {
        current: DigestId,
        requested: DigestId,
    },
}

fn lookup(id: DigestId, backend_id: BackendId) -> Result<&'static dyn Digest, SuiteError> {
    backend(backend_id)
        .digest(id)
        .ok_or(SuiteError::DigestUnavailable {
            backend: backend_id,
            digest: id,
        })
}

pub fn set_active_digest(id: DigestId, backend_id: BackendId) -> Result<(), ActiveDigestError> {
    let requested = lookup(id, backend_id)?;
    let current = ACTIVE_DIGEST.get_or_init(|| requested);
    if current.id() == id {
        Ok(())
    } else {
        Err(ActiveDigestError::AlreadySet {
            current: current.id(),
            requested: id,
        })
    }
}

pub fn active_digest() -> &'static dyn Digest {
    *ACTIVE_DIGEST.get_or_init(|| {
        lookup(DEFAULT_DIGEST, DEFAULT_BACKEND).expect("every backend provides the default digest")
    })
}

pub fn active_digest_id() -> DigestId { active_digest().id() }

pub fn active_digest_len() -> usize { active_digest().output_len() }

pub fn active_hash(data: &[u8]) -> Vec<u8> { active_digest().hash(data) }

pub fn active_hash_value(data: &[u8]) -> DigestValue { active_digest().hash_value(data) }

pub fn active_value_from_slice(bytes: &[u8]) -> Option<DigestValue> {
    if bytes.len() != active_digest_len() {
        return None;
    }
    DigestValue::from_slice(bytes)
}

pub fn active_zero_value() -> DigestValue { DigestValue::zero(active_digest_len()) }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_digest_is_blake2b_256_with_32_bytes() {
        assert_eq!(DEFAULT_DIGEST, DigestId::Blake2b256);
        assert_eq!(active_digest_id(), DigestId::Blake2b256);
        assert_eq!(active_digest_len(), 32);
        assert_eq!(
            hex::encode(active_hash(b"")),
            "0e5751c026e543b2e8ab2eb06099daa1d1e5df47778f7787faab45cdf12fe3a8"
        );
        assert_eq!(
            active_hash_value(b"abc").as_bytes(),
            active_hash(b"abc").as_slice()
        );
    }

    #[test]
    fn a_value_from_a_slice_must_have_the_length_of_the_digest() {
        assert!(active_value_from_slice(&[1u8; 32]).is_some());
        assert!(active_value_from_slice(&[1u8; 31]).is_none());
        assert!(active_value_from_slice(&[1u8; 48]).is_none());
        assert_eq!(active_zero_value().as_bytes(), &[0u8; 32][..]);
    }

    #[test]
    fn the_same_digest_can_be_set_again() {
        assert_eq!(active_digest_id(), DigestId::Blake2b256);
        assert_eq!(
            set_active_digest(DigestId::Blake2b256, BackendId::AwsLc),
            Ok(())
        );
        assert_eq!(
            set_active_digest(DigestId::Blake2b256, BackendId::RustCrypto),
            Ok(())
        );
    }

    #[test]
    fn a_different_digest_is_refused_after_the_first_use() {
        assert_eq!(active_digest_id(), DigestId::Blake2b256);
        assert_eq!(
            set_active_digest(DigestId::Sha384, BackendId::AwsLc),
            Err(ActiveDigestError::AlreadySet {
                current: DigestId::Blake2b256,
                requested: DigestId::Sha384,
            })
        );
        assert_eq!(active_digest_len(), 32);
    }
}
