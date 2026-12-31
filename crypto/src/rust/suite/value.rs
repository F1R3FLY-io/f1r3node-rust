use std::cmp::Ordering;
use std::fmt;
use std::hash::{Hash, Hasher};
use std::ops::Deref;

pub const MAX_DIGEST_LEN: usize = 64;

#[derive(Clone, Copy)]
pub struct DigestValue {
    len: u8,
    bytes: [u8; MAX_DIGEST_LEN],
}

impl DigestValue {
    pub fn from_slice(bytes: &[u8]) -> Option<Self> {
        if bytes.is_empty() || bytes.len() > MAX_DIGEST_LEN {
            return None;
        }
        let mut value = [0u8; MAX_DIGEST_LEN];
        value[..bytes.len()].copy_from_slice(bytes);
        Some(DigestValue {
            len: bytes.len() as u8,
            bytes: value,
        })
    }

    pub fn zero(len: usize) -> Self {
        assert!(
            len > 0 && len <= MAX_DIGEST_LEN,
            "a digest is 1 to {MAX_DIGEST_LEN} bytes, not {len}"
        );
        DigestValue {
            len: len as u8,
            bytes: [0u8; MAX_DIGEST_LEN],
        }
    }

    pub fn as_bytes(&self) -> &[u8] { &self.bytes[..self.len as usize] }

    pub fn as_slice(&self) -> &[u8] { self.as_bytes() }

    pub fn to_vec(&self) -> Vec<u8> { self.as_bytes().to_vec() }
}

impl Deref for DigestValue {
    type Target = [u8];

    fn deref(&self) -> &[u8] { self.as_bytes() }
}

impl AsRef<[u8]> for DigestValue {
    fn as_ref(&self) -> &[u8] { self.as_bytes() }
}

impl PartialEq for DigestValue {
    fn eq(&self, other: &Self) -> bool { self.as_bytes() == other.as_bytes() }
}

impl Eq for DigestValue {}

impl PartialEq<[u8]> for DigestValue {
    fn eq(&self, other: &[u8]) -> bool { self.as_bytes() == other }
}

impl PartialEq<[u8; 32]> for DigestValue {
    fn eq(&self, other: &[u8; 32]) -> bool { self.as_bytes() == other.as_slice() }
}

impl Hash for DigestValue {
    fn hash<H: Hasher>(&self, state: &mut H) { self.as_bytes().hash(state) }
}

impl PartialOrd for DigestValue {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> { Some(self.cmp(other)) }
}

impl Ord for DigestValue {
    fn cmp(&self, other: &Self) -> Ordering { self.as_bytes().cmp(other.as_bytes()) }
}

impl fmt::Debug for DigestValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "DigestValue({})", hex::encode(self.as_bytes()))
    }
}

impl From<[u8; 32]> for DigestValue {
    fn from(bytes: [u8; 32]) -> Self {
        let mut value = [0u8; MAX_DIGEST_LEN];
        value[..32].copy_from_slice(&bytes);
        DigestValue {
            len: 32,
            bytes: value,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_keeps_its_bytes_and_its_length() {
        let value = DigestValue::from_slice(&[7u8; 48]).expect("48 bytes fit");
        assert_eq!(value.len(), 48);
        assert_eq!(value.as_bytes(), &[7u8; 48][..]);
        assert_eq!(value.to_vec(), vec![7u8; 48]);
    }

    #[test]
    fn an_empty_or_too_long_slice_is_not_a_value() {
        assert!(DigestValue::from_slice(&[]).is_none());
        assert!(DigestValue::from_slice(&[0u8; MAX_DIGEST_LEN + 1]).is_none());
        assert!(DigestValue::from_slice(&[0u8; MAX_DIGEST_LEN]).is_some());
    }

    #[test]
    fn values_of_different_lengths_are_different() {
        assert_ne!(DigestValue::zero(32), DigestValue::zero(48));
        assert_eq!(DigestValue::zero(32), DigestValue::from([0u8; 32]));
        assert!(DigestValue::zero(32) < DigestValue::zero(48));
    }

    #[test]
    fn the_order_is_the_order_of_the_bytes() {
        let low = DigestValue::from([1u8; 32]);
        let high = DigestValue::from([2u8; 32]);
        assert!(low < high);
        assert_eq!(low, [1u8; 32]);
    }
}
