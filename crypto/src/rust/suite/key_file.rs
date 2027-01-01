use std::path::Path;

use openssl::hash::MessageDigest;
use openssl::symm::Cipher;
use thiserror::Error;
use zeroize::Zeroizing;

use super::backend::backend;
use super::der::{
    dotted, element, small_unsigned, unsigned, DerError, DerReader, TAG_INTEGER, TAG_NULL,
    TAG_OBJECT_IDENTIFIER, TAG_OCTET_STRING, TAG_SEQUENCE,
};
use super::error::SuiteError;
use super::ids::{BackendId, SchemeId};
use super::scheme::SignatureScheme;
use crate::rust::private_key::PrivateKey;

const PEM_LABEL: &str = "ENCRYPTED PRIVATE KEY";

const PBES2: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0d];
const PBKDF2: [u8; 9] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x05, 0x0c];
const HMAC_SHA_256: [u8; 8] = [0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x02, 0x09];
const AES_256_CBC: [u8; 9] = [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x01, 0x2a];

const SALT_LEN: usize = 16;
const ITERATIONS: u32 = 600_000;
const MAX_ITERATIONS: u32 = 10_000_000;
const MAX_SALT_LEN: usize = 1024;
const KEY_LEN: usize = 32;
const BLOCK_LEN: usize = 16;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum KeyFileError {
    #[error("the private key is in the expanded form; only the seed form is accepted")]
    ExpandedKeyForm,
    #[error("the private key holds the seed and the expanded key; only the seed form is accepted")]
    BothForm,
    #[error("the object identifier is {found}, not that of the scheme")]
    WrongAlgorithm { found: String },
    #[error("the seed is {actual} bytes, not {expected}")]
    SeedLength { expected: usize, actual: usize },
    #[error("bytes follow the private key")]
    TrailingBytes,
    #[error("a public key field is present")]
    PublicKeyField,
    #[error("attributes are present")]
    Attributes,
    #[error("algorithm parameters are present")]
    AlgorithmParameters,
    #[error("the version is {0}, not 0")]
    Version(u32),
    #[error("the encoding is not valid: {0}")]
    Malformed(String),
    #[error("the library refused the key: {0}")]
    Library(String),
    #[error("the library gives a different key than the file holds")]
    LibraryMismatch,
    #[error("the PEM text is not valid: {0}")]
    Pem(String),
    #[error("the PEM label is {found}, not ENCRYPTED PRIVATE KEY")]
    Label { found: String },
    #[error("the encryption is not supported: {0}")]
    UnsupportedEncryption(String),
    #[error("the key could not be decrypted; the password is wrong or the file is damaged")]
    Decryption,
    #[error("encryption failed: {0}")]
    Encryption(String),
    #[error("the file could not be read or written: {0}")]
    Io(String),
    #[error("the path is not a regular file")]
    NotRegularFile,
    #[error("the file mode is {mode:04o}; a key file must have no permission for group or other")]
    Permissions { mode: u32 },
    #[error("the file exists and is not replaced")]
    AlreadyExists,
}

fn find(
    backend_id: BackendId,
    scheme: SchemeId,
) -> Result<&'static dyn SignatureScheme, SuiteError> {
    backend(backend_id)
        .scheme(scheme)
        .ok_or(SuiteError::SchemeUnavailable {
            backend: backend_id,
            scheme,
        })
}

fn refused(scheme: SchemeId) -> impl Fn(KeyFileError) -> SuiteError {
    move |reason| SuiteError::KeyFile { scheme, reason }
}

pub(crate) fn algorithm_identifier(der: &[u8]) -> Result<&[u8], KeyFileError> {
    let mut outer = DerReader::new(der);
    let mut fields = DerReader::new(outer.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    fields.read_tag(TAG_INTEGER).map_err(malformed)?;
    let mut algorithm = DerReader::new(fields.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    algorithm.read_tag(TAG_OBJECT_IDENTIFIER).map_err(malformed)
}

pub(crate) fn expect_algorithm(der: &[u8], expected: &[u8]) -> Result<(), KeyFileError> {
    let found = algorithm_identifier(der)?;
    if found == expected {
        Ok(())
    } else {
        Err(KeyFileError::WrongAlgorithm {
            found: dotted(found),
        })
    }
}

fn malformed(error: DerError) -> KeyFileError { KeyFileError::Malformed(error.to_string()) }

fn unsupported(text: &str) -> KeyFileError { KeyFileError::UnsupportedEncryption(text.to_string()) }

pub fn private_key_to_der(
    backend_id: BackendId,
    scheme: SchemeId,
    key: &PrivateKey,
) -> Result<Zeroizing<Vec<u8>>, SuiteError> {
    find(backend_id, scheme)?.private_key_to_pkcs8(key)
}

pub fn private_key_from_der(
    backend_id: BackendId,
    scheme: SchemeId,
    der: &[u8],
) -> Result<PrivateKey, SuiteError> {
    find(backend_id, scheme)?.private_key_from_pkcs8(der)
}

pub fn private_key_to_encrypted_pem(
    backend_id: BackendId,
    scheme: SchemeId,
    key: &PrivateKey,
    password: &str,
) -> Result<String, SuiteError> {
    let der = private_key_to_der(backend_id, scheme, key)?;
    let container = encrypt(&der, password.as_bytes()).map_err(refused(scheme))?;
    Ok(to_pem(&container))
}

pub fn private_key_from_encrypted_pem(
    backend_id: BackendId,
    scheme: SchemeId,
    text: &str,
    password: &str,
) -> Result<PrivateKey, SuiteError> {
    let found = find(backend_id, scheme)?;
    let container = from_pem(text).map_err(refused(scheme))?;
    let der = decrypt(&container, password.as_bytes()).map_err(refused(scheme))?;
    found.private_key_from_pkcs8(&der)
}

pub fn write_private_key_file<P: AsRef<Path>>(
    path: P,
    backend_id: BackendId,
    scheme: SchemeId,
    key: &PrivateKey,
    password: &str,
) -> Result<(), SuiteError> {
    let text = private_key_to_encrypted_pem(backend_id, scheme, key, password)?;
    write_owner_only(path.as_ref(), text.as_bytes())
        .map_err(|error| KeyFileError::Io(error.to_string()))
        .map_err(refused(scheme))
}

#[cfg(unix)]
fn write_owner_only(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

    const OWNER_ONLY: u32 = 0o600;

    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(OWNER_ONLY)
        .open(path)?;
    file.set_permissions(std::fs::Permissions::from_mode(OWNER_ONLY))?;
    file.write_all(contents)?;
    file.sync_all()
}

#[cfg(not(unix))]
fn write_owner_only(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    std::fs::write(path, contents)
}

pub fn create_private_key_file<P: AsRef<Path>>(
    path: P,
    backend_id: BackendId,
    scheme: SchemeId,
    key: &PrivateKey,
    password: &str,
) -> Result<(), SuiteError> {
    let text = private_key_to_encrypted_pem(backend_id, scheme, key, password)?;
    create_owner_only(path.as_ref(), text.as_bytes())
        .map_err(|error| match error.kind() {
            std::io::ErrorKind::AlreadyExists => KeyFileError::AlreadyExists,
            _ => KeyFileError::Io(error.to_string()),
        })
        .map_err(refused(scheme))
}

fn create_owner_only(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    use std::io::Write;

    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(path)?;
    file.write_all(contents)?;
    file.sync_all()
}

pub fn read_private_key_file<P: AsRef<Path>>(
    path: P,
    backend_id: BackendId,
    scheme: SchemeId,
    password: &str,
) -> Result<PrivateKey, SuiteError> {
    let text = read_owner_only(path.as_ref()).map_err(refused(scheme))?;
    private_key_from_encrypted_pem(backend_id, scheme, &text, password)
}

fn read_owner_only(path: &Path) -> Result<String, KeyFileError> {
    use std::io::Read;

    let io = |error: std::io::Error| KeyFileError::Io(error.to_string());
    if !std::fs::metadata(path).map_err(io)?.is_file() {
        return Err(KeyFileError::NotRegularFile);
    }
    let mut file = std::fs::File::open(path).map_err(io)?;
    let metadata = file.metadata().map_err(io)?;
    if !metadata.is_file() {
        return Err(KeyFileError::NotRegularFile);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = metadata.permissions().mode() & 0o7777;
        if mode & 0o077 != 0 {
            return Err(KeyFileError::Permissions { mode });
        }
    }
    let mut text = String::new();
    file.read_to_string(&mut text).map_err(io)?;
    Ok(text)
}

fn to_pem(container: &[u8]) -> String {
    pem::encode_config(
        &pem::Pem::new(PEM_LABEL, container),
        pem::EncodeConfig::new().set_line_ending(pem::LineEnding::LF),
    )
}

fn from_pem(text: &str) -> Result<Vec<u8>, KeyFileError> {
    let parsed = pem::parse(text).map_err(|error| KeyFileError::Pem(error.to_string()))?;
    if parsed.tag() != PEM_LABEL {
        return Err(KeyFileError::Label {
            found: parsed.tag().to_string(),
        });
    }
    Ok(parsed.into_contents())
}

fn derive_key(
    password: &[u8],
    salt: &[u8],
    iterations: u32,
) -> Result<Zeroizing<[u8; KEY_LEN]>, String> {
    let mut key = Zeroizing::new([0u8; KEY_LEN]);
    openssl::pkcs5::pbkdf2_hmac(
        password,
        salt,
        iterations as usize,
        MessageDigest::sha256(),
        key.as_mut(),
    )
    .map_err(|error| error.to_string())?;
    Ok(key)
}

fn encrypt(der: &[u8], password: &[u8]) -> Result<Vec<u8>, KeyFileError> {
    let mut salt = [0u8; SALT_LEN];
    let mut iv = [0u8; BLOCK_LEN];
    openssl::rand::rand_bytes(&mut salt)
        .and_then(|_| openssl::rand::rand_bytes(&mut iv))
        .map_err(|error| KeyFileError::Encryption(error.to_string()))?;
    encrypt_with(der, password, &salt, &iv)
}

fn encrypt_with(
    der: &[u8],
    password: &[u8],
    salt: &[u8],
    iv: &[u8; BLOCK_LEN],
) -> Result<Vec<u8>, KeyFileError> {
    let key = derive_key(password, salt, ITERATIONS).map_err(KeyFileError::Encryption)?;
    let encrypted = openssl::symm::encrypt(Cipher::aes_256_cbc(), key.as_ref(), Some(iv), der)
        .map_err(|error| KeyFileError::Encryption(error.to_string()))?;

    let mut function = element(TAG_OBJECT_IDENTIFIER, &HMAC_SHA_256);
    function.extend_from_slice(&element(TAG_NULL, &[]));
    let mut derivation_parameters = element(TAG_OCTET_STRING, salt);
    derivation_parameters.extend_from_slice(&unsigned(ITERATIONS));
    derivation_parameters.extend_from_slice(&element(TAG_SEQUENCE, &function));
    let mut derivation = element(TAG_OBJECT_IDENTIFIER, &PBKDF2);
    derivation.extend_from_slice(&element(TAG_SEQUENCE, &derivation_parameters));
    let mut cipher = element(TAG_OBJECT_IDENTIFIER, &AES_256_CBC);
    cipher.extend_from_slice(&element(TAG_OCTET_STRING, iv));
    let mut parameters = element(TAG_SEQUENCE, &derivation);
    parameters.extend_from_slice(&element(TAG_SEQUENCE, &cipher));
    let mut algorithm = element(TAG_OBJECT_IDENTIFIER, &PBES2);
    algorithm.extend_from_slice(&element(TAG_SEQUENCE, &parameters));
    let mut body = element(TAG_SEQUENCE, &algorithm);
    body.extend_from_slice(&element(TAG_OCTET_STRING, &encrypted));
    Ok(element(TAG_SEQUENCE, &body))
}

fn expect_identifier(reader: &mut DerReader<'_>, expected: &[u8]) -> Result<(), KeyFileError> {
    let found = reader.read_tag(TAG_OBJECT_IDENTIFIER).map_err(malformed)?;
    if found == expected {
        Ok(())
    } else {
        Err(KeyFileError::UnsupportedEncryption(format!(
            "object identifier {}",
            dotted(found)
        )))
    }
}

fn decrypt(container: &[u8], password: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyFileError> {
    let mut outer = DerReader::new(container);
    let mut body = DerReader::new(outer.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    outer.finish().map_err(malformed)?;
    let mut algorithm = DerReader::new(body.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    let encrypted = body.read_tag(TAG_OCTET_STRING).map_err(malformed)?;
    body.finish().map_err(malformed)?;

    expect_identifier(&mut algorithm, &PBES2)?;
    let mut parameters = DerReader::new(algorithm.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    algorithm.finish().map_err(malformed)?;
    let mut derivation = DerReader::new(parameters.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    let mut cipher = DerReader::new(parameters.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    parameters.finish().map_err(malformed)?;

    expect_identifier(&mut derivation, &PBKDF2)?;
    let mut derivation_parameters =
        DerReader::new(derivation.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    derivation.finish().map_err(malformed)?;
    let salt = derivation_parameters
        .read_tag(TAG_OCTET_STRING)
        .map_err(malformed)?;
    let iterations = small_unsigned(
        derivation_parameters
            .read_tag(TAG_INTEGER)
            .map_err(malformed)?,
    )
    .map_err(malformed)?;
    if derivation_parameters.peek_tag() == Some(TAG_INTEGER) {
        let key_length = small_unsigned(
            derivation_parameters
                .read_tag(TAG_INTEGER)
                .map_err(malformed)?,
        )
        .map_err(malformed)?;
        if key_length as usize != KEY_LEN {
            return Err(unsupported("a key length that is not 32 bytes"));
        }
    }
    if derivation_parameters.is_empty() {
        return Err(unsupported("the default pseudorandom function"));
    }
    let mut function = DerReader::new(
        derivation_parameters
            .read_tag(TAG_SEQUENCE)
            .map_err(malformed)?,
    );
    derivation_parameters.finish().map_err(malformed)?;
    expect_identifier(&mut function, &HMAC_SHA_256)?;
    if !function.is_empty() {
        let null = function.read_tag(TAG_NULL).map_err(malformed)?;
        if !null.is_empty() {
            return Err(KeyFileError::Malformed(
                "a null element has content".to_string(),
            ));
        }
    }
    function.finish().map_err(malformed)?;

    expect_identifier(&mut cipher, &AES_256_CBC)?;
    let iv = cipher.read_tag(TAG_OCTET_STRING).map_err(malformed)?;
    cipher.finish().map_err(malformed)?;

    if salt.is_empty() || salt.len() > MAX_SALT_LEN {
        return Err(unsupported("a salt length outside 1 to 1024 bytes"));
    }
    if iterations == 0 || iterations > MAX_ITERATIONS {
        return Err(unsupported("an iteration count outside 1 to 10000000"));
    }
    if iv.len() != BLOCK_LEN {
        return Err(unsupported("an initialization vector that is not 16 bytes"));
    }
    if encrypted.is_empty() || encrypted.len() % BLOCK_LEN != 0 {
        return Err(KeyFileError::Malformed(
            "the encrypted data is not a whole number of blocks".to_string(),
        ));
    }

    let key = derive_key(password, salt, iterations).map_err(|_| KeyFileError::Decryption)?;
    openssl::symm::decrypt(Cipher::aes_256_cbc(), key.as_ref(), Some(iv), encrypted)
        .map(Zeroizing::new)
        .map_err(|_| KeyFileError::Decryption)
}

#[cfg(test)]
mod tests {
    use k256::ecdsa::SigningKey;
    use pkcs8::EncodePrivateKey;

    use super::*;
    use crate::rust::signatures::secp256k1::Secp256k1;
    use crate::rust::signatures::signatures_alg::SignaturesAlg;
    use crate::rust::suite::backends::seed_form;
    use crate::rust::util::key_util::KeyUtil;

    const RFC_9881_SEED_EXAMPLE: &str =
        "3034020100300b06096086480165030403130422802000010203040506\
                                         0708090a0b0c0d0e0f101112131415161718191a1b1c1d1e1f";
    const RFC_9881_PUBLIC_KEY_START: &str = "9792bcec2f243068";
    const RFC_9881_PUBLIC_KEY_END: &str =
        "e885f786fa86e55be062222f8ba90a974073326b31212aece0a34a60";
    const FIXED_SEED_FILE: &str = "3034020100300b0609608648016503040313042280205a5a5a5a5a5a5a\
                                   5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a5a";
    const SECP256K1_FIXED_KEY_FILE: &str =
        "308184020100301006072a8648ce3d020106052b8104000a046d306b02010104200102030405060708090a0b0c\
         0d0e0f101112131415161718191a1b1c1d1e1f20a1440342000484bf7562262bbd6940085748f3be6afa52ae31\
         7155181ece31b66351ccffa4b08cc43d63b2859d469fee15f31c9edb5324266e6fd0407e87382d60fc4511acd8";
    const FIXED_CONTAINER: &str =
        "3081a4306006092a864886f70d01050d3053303206092a864886f70d01050c302504100101010101010101010101\
         010101010102030927c0300c06082a864886f70d02090500301d060960864801650304012a041002020202020202\
         0202020202020202020440797c1fad1d2ca773b073fe37a317c57cc04bda2f1b432eb5ef8abb68b2b2b4c39dbe0e\
         59c44204b09cc60e2f1ce04ea30484c9571e69cff3320cb6b43ce14a5e";
    const ML_DSA_65_IDENTIFIER: [u8; 9] = [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03, 0x12];
    const EXPANDED_KEY_LEN: usize = 4896;
    const SEED_SCHEME: SchemeId = SchemeId::MlDsa87;

    fn rfc_seed() -> PrivateKey { PrivateKey::from_bytes(&(0u8..32).collect::<Vec<u8>>()) }

    fn rfc_example() -> Vec<u8> { hex::decode(RFC_9881_SEED_EXAMPLE).unwrap() }

    fn secp256k1_fixed_key() -> PrivateKey {
        PrivateKey::from_bytes(&(1u8..=32).collect::<Vec<u8>>())
    }

    fn reason(result: Result<PrivateKey, SuiteError>) -> KeyFileError {
        match result {
            Err(SuiteError::KeyFile { scheme, reason }) => {
                assert_eq!(scheme, SEED_SCHEME);
                reason
            }
            other => panic!("expected a key file refusal, got {other:?}"),
        }
    }

    fn refusal(der: &[u8]) -> KeyFileError {
        let mut reasons: Vec<KeyFileError> = BackendId::ALL
            .iter()
            .map(|id| reason(private_key_from_der(*id, SEED_SCHEME, der)))
            .collect();
        reasons.dedup();
        assert_eq!(
            reasons.len(),
            1,
            "the backends give different reasons: {reasons:?}"
        );
        reasons.remove(0)
    }

    fn private_key_info(identifier: &[u8], private_key: &[u8], tail: &[u8]) -> Vec<u8> {
        let mut body = unsigned(0);
        body.extend_from_slice(&element(
            TAG_SEQUENCE,
            &element(TAG_OBJECT_IDENTIFIER, identifier),
        ));
        body.extend_from_slice(&element(TAG_OCTET_STRING, private_key));
        body.extend_from_slice(tail);
        element(TAG_SEQUENCE, &body)
    }

    fn seed_element(seed: &[u8]) -> Vec<u8> { element(0x80, seed) }

    #[test]
    fn every_backend_reads_and_writes_the_rfc_9881_seed_example() {
        let example = rfc_example();
        assert_eq!(example.len(), 54);
        for id in BackendId::ALL {
            let read = private_key_from_der(*id, SEED_SCHEME, &example).unwrap();
            assert_eq!(read, rfc_seed(), "{id}");
            let written = private_key_to_der(*id, SEED_SCHEME, &rfc_seed()).unwrap();
            assert_eq!(
                hex::encode(written.as_slice()),
                RFC_9881_SEED_EXAMPLE,
                "{id}"
            );
        }
    }

    #[test]
    fn every_backend_derives_the_rfc_9881_public_key_from_the_example() {
        for id in BackendId::ALL {
            let key = private_key_from_der(*id, SEED_SCHEME, &rfc_example()).unwrap();
            let public = find(*id, SEED_SCHEME).unwrap().to_public(&key).unwrap();
            let text = hex::encode(&public.bytes);
            assert_eq!(public.bytes.len(), 2592, "{id}");
            assert!(text.starts_with(RFC_9881_PUBLIC_KEY_START), "{id}");
            assert!(text.ends_with(RFC_9881_PUBLIC_KEY_END), "{id}");
        }
    }

    #[test]
    fn a_fixed_seed_gives_a_pinned_file_on_every_backend() {
        let key = PrivateKey::from_bytes(&[0x5a; 32]);
        for id in BackendId::ALL {
            let written = private_key_to_der(*id, SEED_SCHEME, &key).unwrap();
            assert_eq!(hex::encode(written.as_slice()), FIXED_SEED_FILE, "{id}");
            assert_eq!(
                private_key_from_der(*id, SEED_SCHEME, &written).unwrap(),
                key
            );
        }
    }

    #[test]
    fn a_key_file_written_by_each_backend_is_read_by_the_other() {
        let directory = tempfile::tempdir().unwrap();
        for scheme in SchemeId::ALL {
            for writer in BackendId::ALL {
                let (key, public) = find(*writer, *scheme).unwrap().generate().unwrap();
                let path = directory.path().join(format!("{scheme}-{writer}.key"));
                write_private_key_file(&path, *writer, *scheme, &key, "password").unwrap();
                let text = std::fs::read_to_string(&path).unwrap();
                assert!(text.starts_with("-----BEGIN ENCRYPTED PRIVATE KEY-----\n"));
                assert!(text.ends_with("-----END ENCRYPTED PRIVATE KEY-----\n"));
                for reader in BackendId::ALL {
                    let read = read_private_key_file(&path, *reader, *scheme, "password").unwrap();
                    assert_eq!(read, key, "{scheme}: {writer} to {reader}");
                    assert_eq!(
                        find(*reader, *scheme).unwrap().to_public(&read).unwrap(),
                        public,
                        "{scheme}: {writer} to {reader}"
                    );
                }
            }
        }
    }

    #[test]
    fn every_backend_writes_the_same_unencrypted_bytes() {
        for scheme in SchemeId::ALL {
            let (key, _) = find(BackendId::ALL[0], *scheme)
                .unwrap()
                .generate()
                .unwrap();
            let mut written: Vec<Vec<u8>> = BackendId::ALL
                .iter()
                .map(|id| private_key_to_der(*id, *scheme, &key).unwrap().to_vec())
                .collect();
            written.dedup();
            assert_eq!(written.len(), 1, "{scheme}");
        }
    }

    #[test]
    fn the_expanded_key_form_is_refused() {
        let expanded = element(TAG_OCTET_STRING, &[0x11; EXPANDED_KEY_LEN]);
        let der = private_key_info(&seed_form::ML_DSA_87_IDENTIFIER, &expanded, &[]);
        assert_eq!(refusal(&der), KeyFileError::ExpandedKeyForm);
    }

    #[test]
    fn the_form_with_seed_and_expanded_key_is_refused() {
        let mut both = element(TAG_OCTET_STRING, &rfc_seed().bytes);
        both.extend_from_slice(&element(TAG_OCTET_STRING, &[0x11; EXPANDED_KEY_LEN]));
        let der = private_key_info(
            &seed_form::ML_DSA_87_IDENTIFIER,
            &element(TAG_SEQUENCE, &both),
            &[],
        );
        assert_eq!(refusal(&der), KeyFileError::BothForm);
    }

    #[test]
    fn a_wrong_object_identifier_is_refused() {
        let seed = seed_element(&rfc_seed().bytes);
        let der = private_key_info(&ML_DSA_65_IDENTIFIER, &seed, &[]);
        assert_eq!(refusal(&der), KeyFileError::WrongAlgorithm {
            found: "2.16.840.1.101.3.4.3.18".to_string()
        });
        let other = hex::decode(SECP256K1_FIXED_KEY_FILE).unwrap();
        assert_eq!(refusal(&other), KeyFileError::WrongAlgorithm {
            found: "1.2.840.10045.2.1".to_string()
        });
    }

    #[test]
    fn a_wrong_seed_length_is_refused() {
        for length in [0usize, 31, 33, 64] {
            let seed = seed_element(&vec![0x22; length]);
            let der = private_key_info(&seed_form::ML_DSA_87_IDENTIFIER, &seed, &[]);
            assert_eq!(refusal(&der), KeyFileError::SeedLength {
                expected: 32,
                actual: length
            });
        }
    }

    #[test]
    fn trailing_bytes_are_refused() {
        let mut after_the_file = rfc_example();
        after_the_file.push(0);
        assert_eq!(refusal(&after_the_file), KeyFileError::TrailingBytes);

        let mut after_the_seed = seed_element(&rfc_seed().bytes);
        after_the_seed.extend_from_slice(&[0x05, 0x00]);
        let der = private_key_info(&seed_form::ML_DSA_87_IDENTIFIER, &after_the_seed, &[]);
        assert_eq!(refusal(&der), KeyFileError::TrailingBytes);

        let mut twice = rfc_example();
        twice.extend_from_slice(&rfc_example());
        assert_eq!(refusal(&twice), KeyFileError::TrailingBytes);
    }

    #[test]
    fn a_public_key_field_attributes_and_parameters_are_refused() {
        let seed = seed_element(&rfc_seed().bytes);
        let public_key = element(0x81, &[0x00, 0x33, 0x33]);
        let der = private_key_info(&seed_form::ML_DSA_87_IDENTIFIER, &seed, &public_key);
        assert_eq!(refusal(&der), KeyFileError::PublicKeyField);

        let attributes = element(0xa0, &[]);
        let der = private_key_info(&seed_form::ML_DSA_87_IDENTIFIER, &seed, &attributes);
        assert_eq!(refusal(&der), KeyFileError::Attributes);

        let mut algorithm = element(TAG_OBJECT_IDENTIFIER, &seed_form::ML_DSA_87_IDENTIFIER);
        algorithm.extend_from_slice(&element(TAG_NULL, &[]));
        let mut body = unsigned(0);
        body.extend_from_slice(&element(TAG_SEQUENCE, &algorithm));
        body.extend_from_slice(&element(TAG_OCTET_STRING, &seed));
        assert_eq!(
            refusal(&element(TAG_SEQUENCE, &body)),
            KeyFileError::AlgorithmParameters
        );

        let mut body = unsigned(1);
        body.extend_from_slice(&element(
            TAG_SEQUENCE,
            &element(TAG_OBJECT_IDENTIFIER, &seed_form::ML_DSA_87_IDENTIFIER),
        ));
        body.extend_from_slice(&element(TAG_OCTET_STRING, &seed));
        assert_eq!(
            refusal(&element(TAG_SEQUENCE, &body)),
            KeyFileError::Version(1)
        );
    }

    #[test]
    fn an_encoding_that_is_not_valid_is_refused() {
        let example = rfc_example();
        let mut long_form_length = vec![0x30, 0x81, 0x34];
        long_form_length.extend_from_slice(&example[2..]);
        let cases: Vec<Vec<u8>> = vec![
            Vec::new(),
            example[..53].to_vec(),
            example[..20].to_vec(),
            long_form_length,
            vec![0x04, 0x00],
        ];
        for case in cases {
            assert!(
                matches!(refusal(&case), KeyFileError::Malformed(_)),
                "{}",
                hex::encode(&case)
            );
        }
    }

    #[test]
    fn a_seed_of_the_wrong_length_is_not_written() {
        for id in BackendId::ALL {
            let key = PrivateKey::from_bytes(&[1u8; 31]);
            assert!(private_key_to_der(*id, SEED_SCHEME, &key).is_err(), "{id}");
            assert!(private_key_to_encrypted_pem(*id, SEED_SCHEME, &key, "password").is_err());
        }
    }

    #[test]
    fn the_secp256k1_scheme_writes_the_bytes_that_the_key_tool_encrypts() {
        let key = secp256k1_fixed_key();
        let direct = SigningKey::from_slice(&key.bytes)
            .unwrap()
            .to_pkcs8_der()
            .unwrap();
        assert_eq!(hex::encode(direct.as_bytes()), SECP256K1_FIXED_KEY_FILE);
        for id in BackendId::ALL {
            let written = private_key_to_der(*id, SchemeId::Secp256k1, &key).unwrap();
            assert_eq!(
                hex::encode(written.as_slice()),
                SECP256K1_FIXED_KEY_FILE,
                "{id}"
            );
            assert_eq!(
                private_key_from_der(*id, SchemeId::Secp256k1, &written).unwrap(),
                key
            );
        }
    }

    #[test]
    fn the_key_tool_and_this_module_read_the_secp256k1_files_of_each_other() {
        let directory = tempfile::tempdir().unwrap();
        let key = secp256k1_fixed_key();
        let public = Secp256k1.to_public(&key);

        let ours = directory.path().join("ours.key");
        write_private_key_file(
            &ours,
            BackendId::AwsLc,
            SchemeId::Secp256k1,
            &key,
            "password",
        )
        .unwrap();
        assert_eq!(Secp256k1::parse_pem_file(&ours, "password").unwrap(), key);
        assert!(Secp256k1::parse_pem_file(&ours, "another").is_err());

        let theirs = directory.path().join("theirs.key");
        KeyUtil::write_keys(
            &key,
            &public,
            Box::new(Secp256k1),
            "password",
            theirs.clone(),
            directory.path().join("theirs.pub.pem"),
            directory.path().join("theirs.pub.hex"),
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&theirs, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        for id in BackendId::ALL {
            assert_eq!(
                read_private_key_file(&theirs, *id, SchemeId::Secp256k1, "password").unwrap(),
                key,
                "{id}"
            );
        }
    }

    #[test]
    fn a_fixed_salt_and_vector_give_a_pinned_container() {
        let container = encrypt_with(
            &rfc_example(),
            b"password",
            &[0x01; SALT_LEN],
            &[0x02; BLOCK_LEN],
        )
        .unwrap();
        assert_eq!(hex::encode(&container), FIXED_CONTAINER);
        assert_eq!(
            decrypt(&container, b"password").unwrap().as_slice(),
            rfc_example()
        );
        assert_eq!(
            decrypt(&container, b"passwore"),
            Err(KeyFileError::Decryption)
        );
    }

    #[test]
    fn a_container_with_other_parameters_is_read_or_refused_with_a_reason() {
        let container = hex::decode(FIXED_CONTAINER).unwrap();
        let replace = |from: &str, to: &str| {
            let text = FIXED_CONTAINER.replacen(from, to, 1);
            assert_ne!(text, FIXED_CONTAINER);
            hex::decode(text).unwrap()
        };

        let another_function = replace("2a864886f70d0209", "2a864886f70d0207");
        assert_eq!(
            decrypt(&another_function, b"password"),
            Err(KeyFileError::UnsupportedEncryption(
                "object identifier 1.2.840.113549.2.7".to_string()
            ))
        );
        let another_cipher = replace("60864801650304012a", "608648016503040102");
        assert_eq!(
            decrypt(&another_cipher, b"password"),
            Err(KeyFileError::UnsupportedEncryption(
                "object identifier 2.16.840.1.101.3.4.1.2".to_string()
            ))
        );
        let another_scheme = replace("2a864886f70d01050d", "2a864886f70d010503");
        assert!(matches!(
            decrypt(&another_scheme, b"password"),
            Err(KeyFileError::UnsupportedEncryption(_))
        ));
        let no_iterations = replace("02030927c0", "0203000000");
        assert!(matches!(
            decrypt(&no_iterations, b"password"),
            Err(KeyFileError::Malformed(_))
        ));
        let mut trailing = container.clone();
        trailing.push(0);
        assert!(matches!(
            decrypt(&trailing, b"password"),
            Err(KeyFileError::Malformed(_))
        ));
        let mut changed = container.clone();
        let last = changed.len() - 1;
        changed[last] ^= 1;
        assert!(decrypt(&changed, b"password").is_err());
        assert!(matches!(
            decrypt(&container[..container.len() - 1], b"password"),
            Err(KeyFileError::Malformed(_))
        ));
        assert!(matches!(
            decrypt(&[], b"password"),
            Err(KeyFileError::Malformed(_))
        ));
    }

    #[test]
    fn iteration_counts_and_salts_outside_the_limits_are_refused() {
        let build = |salt: &[u8], iterations: u32| {
            let mut function = element(TAG_OBJECT_IDENTIFIER, &HMAC_SHA_256);
            function.extend_from_slice(&element(TAG_NULL, &[]));
            let mut derivation_parameters = element(TAG_OCTET_STRING, salt);
            derivation_parameters.extend_from_slice(&unsigned(iterations));
            derivation_parameters.extend_from_slice(&element(TAG_SEQUENCE, &function));
            let mut derivation = element(TAG_OBJECT_IDENTIFIER, &PBKDF2);
            derivation.extend_from_slice(&element(TAG_SEQUENCE, &derivation_parameters));
            let mut cipher = element(TAG_OBJECT_IDENTIFIER, &AES_256_CBC);
            cipher.extend_from_slice(&element(TAG_OCTET_STRING, &[0u8; BLOCK_LEN]));
            let mut parameters = element(TAG_SEQUENCE, &derivation);
            parameters.extend_from_slice(&element(TAG_SEQUENCE, &cipher));
            let mut algorithm = element(TAG_OBJECT_IDENTIFIER, &PBES2);
            algorithm.extend_from_slice(&element(TAG_SEQUENCE, &parameters));
            let mut body = element(TAG_SEQUENCE, &algorithm);
            body.extend_from_slice(&element(TAG_OCTET_STRING, &[0u8; BLOCK_LEN]));
            element(TAG_SEQUENCE, &body)
        };
        for (salt, iterations) in [
            (vec![1u8; 8], 0u32),
            (vec![1u8; 8], MAX_ITERATIONS + 1),
            (vec![1u8; 8], u32::MAX),
            (Vec::new(), 2048),
            (vec![1u8; MAX_SALT_LEN + 1], 2048),
        ] {
            assert!(
                matches!(
                    decrypt(&build(&salt, iterations), b"password"),
                    Err(KeyFileError::UnsupportedEncryption(_))
                ),
                "salt {} iterations {iterations}",
                salt.len()
            );
        }
        assert_eq!(
            decrypt(&build(&[1u8; 16], 4096), b"password"),
            Err(KeyFileError::Decryption)
        );
    }

    fn written_parameters(text: &str) -> (usize, u32) {
        let container = from_pem(text).unwrap();
        let mut outer = DerReader::new(&container);
        let mut body = DerReader::new(outer.read_tag(TAG_SEQUENCE).unwrap());
        let mut algorithm = DerReader::new(body.read_tag(TAG_SEQUENCE).unwrap());
        expect_identifier(&mut algorithm, &PBES2).unwrap();
        let mut parameters = DerReader::new(algorithm.read_tag(TAG_SEQUENCE).unwrap());
        let mut derivation = DerReader::new(parameters.read_tag(TAG_SEQUENCE).unwrap());
        let mut cipher = DerReader::new(parameters.read_tag(TAG_SEQUENCE).unwrap());
        expect_identifier(&mut derivation, &PBKDF2).unwrap();
        let mut derivation_parameters = DerReader::new(derivation.read_tag(TAG_SEQUENCE).unwrap());
        let salt = derivation_parameters.read_tag(TAG_OCTET_STRING).unwrap();
        let iterations =
            small_unsigned(derivation_parameters.read_tag(TAG_INTEGER).unwrap()).unwrap();
        let mut function = DerReader::new(derivation_parameters.read_tag(TAG_SEQUENCE).unwrap());
        expect_identifier(&mut function, &HMAC_SHA_256).unwrap();
        expect_identifier(&mut cipher, &AES_256_CBC).unwrap();
        assert_eq!(cipher.read_tag(TAG_OCTET_STRING).unwrap().len(), 16);
        (salt.len(), iterations)
    }

    #[test]
    fn a_written_file_holds_the_iteration_count_and_the_salt_length_of_the_writer() {
        for scheme in SchemeId::ALL {
            for id in BackendId::ALL {
                let (key, _) = find(*id, *scheme).unwrap().generate().unwrap();
                let text = private_key_to_encrypted_pem(*id, *scheme, &key, "password").unwrap();
                assert_eq!(written_parameters(&text), (16, 600_000), "{scheme} {id}");
            }
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_is_written_with_owner_only_permission() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o7777;

        let created = directory.path().join("created.key");
        write_private_key_file(
            &created,
            BackendId::AwsLc,
            SEED_SCHEME,
            &rfc_seed(),
            "password",
        )
        .unwrap();
        assert_eq!(mode(&created), 0o600);

        let replaced = directory.path().join("replaced.key");
        std::fs::write(&replaced, b"earlier content that is longer than nothing").unwrap();
        std::fs::set_permissions(&replaced, std::fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(mode(&replaced), 0o644);
        write_private_key_file(
            &replaced,
            BackendId::AwsLc,
            SEED_SCHEME,
            &rfc_seed(),
            "password",
        )
        .unwrap();
        assert_eq!(mode(&replaced), 0o600);
        assert_eq!(
            read_private_key_file(&replaced, BackendId::AwsLc, SEED_SCHEME, "password").unwrap(),
            rfc_seed()
        );
    }

    #[test]
    fn a_wrong_password_and_a_wrong_label_are_refused() {
        let key = rfc_seed();
        for id in BackendId::ALL {
            let text = private_key_to_encrypted_pem(*id, SEED_SCHEME, &key, "password").unwrap();
            assert_eq!(
                private_key_from_encrypted_pem(*id, SEED_SCHEME, &text, "password").unwrap(),
                key
            );
            assert!(private_key_from_encrypted_pem(*id, SEED_SCHEME, &text, "passwore").is_err());
            assert!(private_key_from_encrypted_pem(*id, SEED_SCHEME, &text, "").is_err());

            let plain = pem::encode(&pem::Pem::new("PRIVATE KEY", rfc_example()));
            assert_eq!(
                reason(private_key_from_encrypted_pem(
                    *id,
                    SEED_SCHEME,
                    &plain,
                    "password"
                )),
                KeyFileError::Label {
                    found: "PRIVATE KEY".to_string()
                }
            );
            assert!(matches!(
                reason(private_key_from_encrypted_pem(
                    *id,
                    SEED_SCHEME,
                    "text",
                    "password"
                )),
                KeyFileError::Pem(_)
            ));
        }
    }

    #[test]
    fn two_files_for_one_key_are_different() {
        let key = rfc_seed();
        let first =
            private_key_to_encrypted_pem(BackendId::AwsLc, SEED_SCHEME, &key, "password").unwrap();
        let second =
            private_key_to_encrypted_pem(BackendId::AwsLc, SEED_SCHEME, &key, "password").unwrap();
        assert_ne!(first, second);
    }

    #[cfg(unix)]
    #[test]
    fn a_key_file_with_permission_for_group_or_other_is_not_read() {
        use std::os::unix::fs::PermissionsExt;

        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("validator.key");
        write_private_key_file(
            &path,
            BackendId::AwsLc,
            SEED_SCHEME,
            &rfc_seed(),
            "password",
        )
        .unwrap();
        for mode in [0o640u32, 0o604, 0o644, 0o660, 0o606, 0o610, 0o601, 0o777] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(
                reason(read_private_key_file(
                    &path,
                    BackendId::AwsLc,
                    SEED_SCHEME,
                    "password"
                )),
                KeyFileError::Permissions { mode },
                "{mode:o}"
            );
        }
        for mode in [0o600u32, 0o400] {
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
            assert_eq!(
                read_private_key_file(&path, BackendId::AwsLc, SEED_SCHEME, "password").unwrap(),
                rfc_seed(),
                "{mode:o}"
            );
        }
        assert_eq!(
            KeyFileError::Permissions { mode: 0o644 }.to_string(),
            "the file mode is 0644; a key file must have no permission for group or other"
        );
    }

    #[test]
    fn a_path_that_is_not_a_regular_file_is_not_read() {
        let directory = tempfile::tempdir().unwrap();
        assert_eq!(
            reason(read_private_key_file(
                directory.path(),
                BackendId::AwsLc,
                SEED_SCHEME,
                "password"
            )),
            KeyFileError::NotRegularFile
        );
    }

    #[test]
    fn the_writer_that_does_not_replace_refuses_a_file_that_exists() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("validator.key");
        create_private_key_file(
            &path,
            BackendId::AwsLc,
            SEED_SCHEME,
            &rfc_seed(),
            "password",
        )
        .unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o7777;
            assert_eq!(mode, 0o600);
        }
        let before = std::fs::read(&path).unwrap();
        let other = PrivateKey::from_bytes(&[0x5a; 32]);
        let second =
            create_private_key_file(&path, BackendId::AwsLc, SEED_SCHEME, &other, "password");
        assert_eq!(
            second,
            Err(SuiteError::KeyFile {
                scheme: SEED_SCHEME,
                reason: KeyFileError::AlreadyExists
            })
        );
        assert_eq!(std::fs::read(&path).unwrap(), before);
        assert_eq!(
            read_private_key_file(&path, BackendId::AwsLc, SEED_SCHEME, "password").unwrap(),
            rfc_seed()
        );
    }

    #[test]
    fn a_key_of_another_scheme_is_refused_with_its_object_identifier() {
        let other = private_key_to_der(BackendId::AwsLc, SEED_SCHEME, &rfc_seed()).unwrap();
        for id in BackendId::ALL {
            assert_eq!(
                private_key_from_der(*id, SchemeId::Secp256k1, &other),
                Err(SuiteError::KeyFile {
                    scheme: SchemeId::Secp256k1,
                    reason: KeyFileError::WrongAlgorithm {
                        found: "2.16.840.1.101.3.4.3.19".to_string()
                    }
                }),
                "{id}"
            );
        }
    }

    #[test]
    fn a_missing_file_gives_an_error() {
        let result = read_private_key_file(
            "/nonexistent/key",
            BackendId::AwsLc,
            SEED_SCHEME,
            "password",
        );
        assert!(matches!(reason(result), KeyFileError::Io(_)));
    }
}
