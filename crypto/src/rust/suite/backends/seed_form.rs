use zeroize::Zeroizing;

use crate::rust::suite::der::{
    dotted, element, small_unsigned, unsigned, DerError, DerReader, TAG_INTEGER,
    TAG_OBJECT_IDENTIFIER, TAG_OCTET_STRING, TAG_SEQUENCE,
};
use crate::rust::suite::key_file::KeyFileError;

pub(crate) const ML_DSA_87_IDENTIFIER: [u8; 9] =
    [0x60, 0x86, 0x48, 0x01, 0x65, 0x03, 0x04, 0x03, 0x13];
pub(crate) const SEED_LEN: usize = 32;

const TAG_SEED: u8 = 0x80;
const TAG_ATTRIBUTES: u8 = 0xa0;
const TAG_PUBLIC_KEY: u8 = 0x81;
const TAG_PUBLIC_KEY_CONSTRUCTED: u8 = 0xa1;

fn malformed(error: DerError) -> KeyFileError { KeyFileError::Malformed(error.to_string()) }

pub(crate) fn encode(identifier: &[u8], seed: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyFileError> {
    if seed.len() != SEED_LEN {
        return Err(KeyFileError::SeedLength {
            expected: SEED_LEN,
            actual: seed.len(),
        });
    }
    let private_key = Zeroizing::new(element(TAG_SEED, seed));
    let mut body = Zeroizing::new(unsigned(0));
    body.extend_from_slice(&element(
        TAG_SEQUENCE,
        &element(TAG_OBJECT_IDENTIFIER, identifier),
    ));
    let wrapped = Zeroizing::new(element(TAG_OCTET_STRING, &private_key));
    body.extend_from_slice(&wrapped);
    Ok(Zeroizing::new(element(TAG_SEQUENCE, &body)))
}

pub(crate) fn decode(identifier: &[u8], bytes: &[u8]) -> Result<Zeroizing<Vec<u8>>, KeyFileError> {
    let mut outer = DerReader::new(bytes);
    let body = outer.read_tag(TAG_SEQUENCE).map_err(malformed)?;
    if !outer.is_empty() {
        return Err(KeyFileError::TrailingBytes);
    }

    let mut fields = DerReader::new(body);
    let version =
        small_unsigned(fields.read_tag(TAG_INTEGER).map_err(malformed)?).map_err(malformed)?;

    let mut algorithm = DerReader::new(fields.read_tag(TAG_SEQUENCE).map_err(malformed)?);
    let found = algorithm
        .read_tag(TAG_OBJECT_IDENTIFIER)
        .map_err(malformed)?;
    if found != identifier {
        return Err(KeyFileError::WrongAlgorithm {
            found: dotted(found),
        });
    }
    if !algorithm.is_empty() {
        return Err(KeyFileError::AlgorithmParameters);
    }

    let private_key = fields.read_tag(TAG_OCTET_STRING).map_err(malformed)?;
    match fields.peek_tag() {
        None => {}
        Some(TAG_ATTRIBUTES) => return Err(KeyFileError::Attributes),
        Some(TAG_PUBLIC_KEY) | Some(TAG_PUBLIC_KEY_CONSTRUCTED) => {
            return Err(KeyFileError::PublicKeyField)
        }
        Some(tag) => {
            return Err(KeyFileError::Malformed(format!(
                "an element with tag {tag:#04x} follows the private key"
            )))
        }
    }
    if version != 0 {
        return Err(KeyFileError::Version(version));
    }

    let mut key = DerReader::new(private_key);
    match key.peek_tag() {
        Some(TAG_SEED) => {}
        Some(TAG_OCTET_STRING) => return Err(KeyFileError::ExpandedKeyForm),
        Some(TAG_SEQUENCE) => return Err(KeyFileError::BothForm),
        Some(tag) => {
            return Err(KeyFileError::Malformed(format!(
                "the private key has tag {tag:#04x}"
            )))
        }
        None => {
            return Err(KeyFileError::Malformed(
                "the private key is empty".to_string(),
            ))
        }
    }
    let seed = key.read_tag(TAG_SEED).map_err(malformed)?;
    if seed.len() != SEED_LEN {
        return Err(KeyFileError::SeedLength {
            expected: SEED_LEN,
            actual: seed.len(),
        });
    }
    if !key.is_empty() {
        return Err(KeyFileError::TrailingBytes);
    }
    Ok(Zeroizing::new(seed.to_vec()))
}
