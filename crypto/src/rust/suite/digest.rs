use super::ids::DigestId;

pub trait Digest: std::fmt::Debug + Send + Sync {
    fn id(&self) -> DigestId;

    fn output_len(&self) -> usize;

    fn hash(&self, data: &[u8]) -> Vec<u8>;
}
