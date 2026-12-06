use std::sync::OnceLock;

use crypto::rust::suite::backend::{DEFAULT_BACKEND, backend};
use crypto::rust::suite::digest::Digest;
use crypto::rust::suite::error::SuiteError;
use crypto::rust::suite::ids::{BackendId, DigestId};

pub const DEFAULT_STORAGE_DIGEST: DigestId = DigestId::Blake2b256;

static STORAGE_DIGEST: OnceLock<&'static dyn Digest> = OnceLock::new();

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum StorageDigestError {
    #[error(transparent)]
    Unavailable(#[from] SuiteError),
    #[error("the storage digest is already {current}, it cannot change to {requested}")]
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

pub fn set_storage_digest(id: DigestId, backend_id: BackendId) -> Result<(), StorageDigestError> {
    let requested = lookup(id, backend_id)?;
    let current = STORAGE_DIGEST.get_or_init(|| requested);
    if current.id() == id {
        Ok(())
    } else {
        Err(StorageDigestError::AlreadySet {
            current: current.id(),
            requested: id,
        })
    }
}

pub fn storage_digest() -> &'static dyn Digest {
    *STORAGE_DIGEST.get_or_init(|| {
        lookup(DEFAULT_STORAGE_DIGEST, DEFAULT_BACKEND)
            .expect("every backend provides the default storage digest")
    })
}

pub fn storage_digest_id() -> DigestId { storage_digest().id() }

pub fn storage_digest_len() -> usize { storage_digest().output_len() }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_default_storage_digest_is_blake2b_256_with_32_bytes() {
        assert_eq!(DEFAULT_STORAGE_DIGEST, DigestId::Blake2b256);
        assert_eq!(storage_digest_id(), DigestId::Blake2b256);
        assert_eq!(storage_digest_len(), 32);
    }

    #[test]
    fn the_same_digest_can_be_set_again() {
        assert_eq!(storage_digest_id(), DigestId::Blake2b256);
        assert_eq!(set_storage_digest(DigestId::Blake2b256, BackendId::AwsLc), Ok(()));
        assert_eq!(set_storage_digest(DigestId::Blake2b256, BackendId::RustCrypto), Ok(()));
    }

    #[test]
    fn a_different_digest_is_refused_after_the_first_use() {
        assert_eq!(storage_digest_id(), DigestId::Blake2b256);
        assert_eq!(
            set_storage_digest(DigestId::Sha384, BackendId::AwsLc),
            Err(StorageDigestError::AlreadySet {
                current: DigestId::Blake2b256,
                requested: DigestId::Sha384,
            })
        );
        assert_eq!(storage_digest_len(), 32);
    }
}
