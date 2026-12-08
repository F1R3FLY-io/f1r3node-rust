use crypto::rust::suite::active::{
    ActiveDigestError, DEFAULT_DIGEST, active_digest, active_digest_id, active_digest_len,
    set_active_digest,
};
use crypto::rust::suite::digest::Digest;
use crypto::rust::suite::ids::{BackendId, DigestId};

pub const DEFAULT_STORAGE_DIGEST: DigestId = DEFAULT_DIGEST;

pub type StorageDigestError = ActiveDigestError;

pub fn set_storage_digest(id: DigestId, backend_id: BackendId) -> Result<(), StorageDigestError> {
    set_active_digest(id, backend_id)
}

pub fn storage_digest() -> &'static dyn Digest { active_digest() }

pub fn storage_digest_id() -> DigestId { active_digest_id() }

pub fn storage_digest_len() -> usize { active_digest_len() }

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
