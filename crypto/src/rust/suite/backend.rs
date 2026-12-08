use super::backends::{aws_lc, native, rust_crypto};
use super::digest::Digest;
use super::error::SuiteError;
use super::ids::{BackendId, DigestId, SchemeId};
use super::scheme::SignatureScheme;

pub trait Backend: std::fmt::Debug + Send + Sync {
    fn id(&self) -> BackendId;

    fn scheme(&self, id: SchemeId) -> Option<&'static dyn SignatureScheme>;

    fn digest(&self, id: DigestId) -> Option<&'static dyn Digest>;
}

static SECP256K1: native::Secp256k1Scheme = native::Secp256k1Scheme;
static BLAKE2B_256: native::Blake2b256Digest = native::Blake2b256Digest;
static SHA_384_NATIVE: native::Sha384Digest = native::Sha384Digest;
static ML_DSA_87_AWS_LC: aws_lc::MlDsa87Scheme = aws_lc::MlDsa87Scheme;
static ML_DSA_87_RUST_CRYPTO: rust_crypto::MlDsa87Scheme = rust_crypto::MlDsa87Scheme;
static SHA_384_AWS_LC: aws_lc::Sha384Digest = aws_lc::Sha384Digest;

#[derive(Debug)]
pub struct AwsLcBackend;

impl Backend for AwsLcBackend {
    fn id(&self) -> BackendId { BackendId::AwsLc }

    fn scheme(&self, id: SchemeId) -> Option<&'static dyn SignatureScheme> {
        match id {
            SchemeId::Secp256k1 => Some(&SECP256K1),
            SchemeId::MlDsa87 => Some(&ML_DSA_87_AWS_LC),
        }
    }

    fn digest(&self, id: DigestId) -> Option<&'static dyn Digest> {
        match id {
            DigestId::Blake2b256 => Some(&BLAKE2B_256),
            DigestId::Sha384 => Some(&SHA_384_AWS_LC),
        }
    }
}

#[derive(Debug)]
pub struct RustCryptoBackend;

impl Backend for RustCryptoBackend {
    fn id(&self) -> BackendId { BackendId::RustCrypto }

    fn scheme(&self, id: SchemeId) -> Option<&'static dyn SignatureScheme> {
        match id {
            SchemeId::Secp256k1 => Some(&SECP256K1),
            SchemeId::MlDsa87 => Some(&ML_DSA_87_RUST_CRYPTO),
        }
    }

    fn digest(&self, id: DigestId) -> Option<&'static dyn Digest> {
        match id {
            DigestId::Blake2b256 => Some(&BLAKE2B_256),
            DigestId::Sha384 => Some(&SHA_384_NATIVE),
        }
    }
}

static AWS_LC: AwsLcBackend = AwsLcBackend;
static RUST_CRYPTO: RustCryptoBackend = RustCryptoBackend;

pub const DEFAULT_BACKEND: BackendId = BackendId::AwsLc;

pub fn backend(id: BackendId) -> &'static dyn Backend {
    match id {
        BackendId::AwsLc => &AWS_LC,
        BackendId::RustCrypto => &RUST_CRYPTO,
    }
}

pub fn backend_by_name(name: &str) -> Result<&'static dyn Backend, SuiteError> {
    BackendId::from_name(name)
        .map(backend)
        .ok_or_else(|| SuiteError::UnknownBackend(name.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_backend_is_reachable_by_identifier_and_name() {
        for id in BackendId::ALL {
            assert_eq!(backend(*id).id(), *id);
            assert_eq!(backend_by_name(id.name()).unwrap().id(), *id);
        }
        assert_eq!(
            backend_by_name("openssl").unwrap_err(),
            SuiteError::UnknownBackend("openssl".to_string())
        );
        assert_eq!(backend(DEFAULT_BACKEND).id(), BackendId::AwsLc);
    }

    #[test]
    fn a_backend_returns_the_scheme_and_digest_it_was_asked_for() {
        for id in BackendId::ALL {
            let backend = backend(*id);
            for scheme in SchemeId::ALL {
                if let Some(found) = backend.scheme(*scheme) {
                    assert_eq!(found.id(), *scheme);
                }
            }
            for digest in DigestId::ALL {
                let found = backend
                    .digest(*digest)
                    .expect("every backend provides every digest");
                assert_eq!(found.id(), *digest);
            }
        }
    }

    #[test]
    fn both_backends_compute_the_same_digests() {
        let inputs: [&[u8]; 4] = [b"", b"abc", &[0u8; 200], &[0xffu8; 4097]];
        for digest in DigestId::ALL {
            let left = backend(BackendId::AwsLc).digest(*digest).unwrap();
            let right = backend(BackendId::RustCrypto).digest(*digest).unwrap();
            assert_eq!(left.output_len(), right.output_len());
            for input in inputs {
                assert_eq!(left.hash(input), right.hash(input));
                assert_eq!(left.hash(input).len(), left.output_len());
            }
        }
    }

    #[test]
    fn every_backend_provides_every_scheme() {
        for id in [BackendId::AwsLc, BackendId::RustCrypto] {
            for scheme in [SchemeId::Secp256k1, SchemeId::MlDsa87] {
                let found = backend(id)
                    .scheme(scheme)
                    .expect("every backend provides every scheme");
                assert_eq!(found.id(), scheme);
            }
        }
    }
}
