use super::ids::DigestId;
use super::value::DigestValue;

pub trait Digest: std::fmt::Debug + Send + Sync {
    fn id(&self) -> DigestId;

    fn output_len(&self) -> usize;

    fn hash(&self, data: &[u8]) -> Vec<u8>;

    fn hash_value(&self, data: &[u8]) -> DigestValue {
        DigestValue::from_slice(&self.hash(data)).expect("a digest is 1 to 64 bytes")
    }
}
