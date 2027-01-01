use thiserror::Error;

use super::ids::{BackendId, DigestId, SchemeId, SuiteId};
use super::key_file::KeyFileError;
use super::key_set::KeySetError;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum SuiteError {
    #[error("unknown suite: {0}")]
    UnknownSuite(String),
    #[error("unknown backend: {0}")]
    UnknownBackend(String),
    #[error("backend {backend} does not provide signature scheme {scheme}")]
    SchemeUnavailable {
        backend: BackendId,
        scheme: SchemeId,
    },
    #[error("backend {backend} does not provide digest {digest}")]
    DigestUnavailable {
        backend: BackendId,
        digest: DigestId,
    },
    #[error("suite {suite} needs {expected} keys, got {actual}")]
    KeyCount {
        suite: SuiteId,
        expected: usize,
        actual: usize,
    },
    #[error("invalid {scheme} key: {reason}")]
    InvalidKey { scheme: SchemeId, reason: String },
    #[error("{scheme} signing failed: {reason}")]
    SigningFailed { scheme: SchemeId, reason: String },
    #[error("invalid {scheme} key file: {reason}")]
    KeyFile {
        scheme: SchemeId,
        reason: KeyFileError,
    },
    #[error("invalid key set: {reason}")]
    KeySet { reason: KeySetError },
    #[error("random number generation failed: {0}")]
    Random(String),
}
