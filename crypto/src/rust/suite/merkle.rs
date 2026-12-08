use super::digest::Digest;
use super::value::DigestValue;
pub use crate::rust::hash::merkle::MerkleParams;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MerkleProof {
    pub index: u32,
    pub siblings: Vec<(DigestValue, bool)>,
}

pub fn empty_root(digest: &dyn Digest) -> DigestValue { DigestValue::zero(digest.output_len()) }

pub fn hash_leaf_tagged(digest: &dyn Digest, leaf_domain: u8, bytes: &[u8]) -> DigestValue {
    let mut input = Vec::with_capacity(1 + bytes.len());
    input.push(leaf_domain);
    input.extend_from_slice(bytes);
    digest.hash_value(&input)
}

pub fn hash_interior(
    digest: &dyn Digest,
    params: &MerkleParams,
    left: &DigestValue,
    right: &DigestValue,
) -> DigestValue {
    let mut input = Vec::with_capacity(1 + left.len() + right.len());
    input.push(params.interior_domain);
    input.extend_from_slice(left);
    input.extend_from_slice(right);
    digest.hash_value(&input)
}

fn next_level(
    digest: &dyn Digest,
    params: &MerkleParams,
    level: &[DigestValue],
) -> Vec<DigestValue> {
    let mut next = Vec::with_capacity(level.len().div_ceil(2));
    let mut i = 0;
    while i + 1 < level.len() {
        next.push(hash_interior(digest, params, &level[i], &level[i + 1]));
        i += 2;
    }
    if i < level.len() {
        next.push(level[i]);
    }
    next
}

pub fn merkle_root(
    digest: &dyn Digest,
    params: &MerkleParams,
    leaves: &[DigestValue],
) -> DigestValue {
    if leaves.is_empty() {
        return empty_root(digest);
    }
    let mut level: Vec<DigestValue> = leaves.to_vec();
    while level.len() > 1 {
        level = next_level(digest, params, &level);
    }
    level[0]
}

pub fn build_proof(
    digest: &dyn Digest,
    params: &MerkleParams,
    leaves: &[DigestValue],
    index: u32,
) -> Option<MerkleProof> {
    let index_usize = usize::try_from(index).ok()?;
    if leaves.is_empty() || index_usize >= leaves.len() {
        return None;
    }
    let mut siblings = Vec::new();
    let mut level: Vec<DigestValue> = leaves.to_vec();
    let mut idx = index_usize;
    while level.len() > 1 {
        let is_idx_left = idx % 2 == 0;
        let sib_idx = if is_idx_left { idx + 1 } else { idx - 1 };
        if sib_idx < level.len() {
            siblings.push((level[sib_idx], is_idx_left));
        }
        level = next_level(digest, params, &level);
        idx /= 2;
    }
    Some(MerkleProof { index, siblings })
}

pub fn verify_proof(
    digest: &dyn Digest,
    params: &MerkleParams,
    root: &DigestValue,
    leaf_hash: &DigestValue,
    proof: &MerkleProof,
) -> bool {
    let mut current = *leaf_hash;
    for (sibling, sibling_is_right) in &proof.siblings {
        current = if *sibling_is_right {
            hash_interior(digest, params, &current, sibling)
        } else {
            hash_interior(digest, params, sibling, &current)
        };
    }
    current == *root
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rust::hash::merkle as fixed;
    use crate::rust::suite::backend::{backend, DEFAULT_BACKEND};
    use crate::rust::suite::ids::DigestId;

    const PARAMS: MerkleParams = MerkleParams::new(0x01);

    fn digest(id: DigestId) -> &'static dyn Digest {
        backend(DEFAULT_BACKEND)
            .digest(id)
            .expect("the default backend provides the digest")
    }

    #[test]
    fn blake2b_256_gives_the_bytes_of_the_fixed_length_tree() {
        let d = digest(DigestId::Blake2b256);
        assert_eq!(empty_root(d), fixed::EMPTY_ROOT);
        assert_eq!(merkle_root(d, &PARAMS, &[]), fixed::EMPTY_ROOT);
        for count in 1u8..=9 {
            let old: Vec<[u8; 32]> = (0..count)
                .map(|i| fixed::hash_leaf_tagged(0x10, &[i, count]))
                .collect();
            let new: Vec<DigestValue> = (0..count)
                .map(|i| hash_leaf_tagged(d, 0x10, &[i, count]))
                .collect();
            for (o, n) in old.iter().zip(&new) {
                assert_eq!(n, o);
            }
            assert_eq!(
                merkle_root(d, &PARAMS, &new),
                fixed::merkle_root(&PARAMS, &old)
            );
            for index in 0..u32::from(count) {
                let old_proof = fixed::build_proof(&PARAMS, &old, index).expect("in range");
                let new_proof = build_proof(d, &PARAMS, &new, index).expect("in range");
                assert_eq!(new_proof.siblings.len(), old_proof.siblings.len());
                for ((n, n_right), (o, o_right)) in
                    new_proof.siblings.iter().zip(&old_proof.siblings)
                {
                    assert_eq!(n, o);
                    assert_eq!(n_right, o_right);
                }
            }
        }
    }

    #[test]
    fn a_tree_over_sha_384_has_48_byte_nodes_and_its_proofs_verify() {
        let d = digest(DigestId::Sha384);
        assert_eq!(empty_root(d).len(), 48);
        let leaves: Vec<DigestValue> = (0u8..7).map(|i| hash_leaf_tagged(d, 0x10, &[i])).collect();
        let root = merkle_root(d, &PARAMS, &leaves);
        assert_eq!(root.len(), 48);
        let l01 = hash_interior(d, &PARAMS, &leaves[0], &leaves[1]);
        let l23 = hash_interior(d, &PARAMS, &leaves[2], &leaves[3]);
        let l45 = hash_interior(d, &PARAMS, &leaves[4], &leaves[5]);
        let left = hash_interior(d, &PARAMS, &l01, &l23);
        let right = hash_interior(d, &PARAMS, &l45, &leaves[6]);
        assert_eq!(root, hash_interior(d, &PARAMS, &left, &right));
        for index in 0u32..7 {
            let proof = build_proof(d, &PARAMS, &leaves, index).expect("in range");
            assert!(verify_proof(
                d,
                &PARAMS,
                &root,
                &leaves[index as usize],
                &proof
            ));
            assert!(!verify_proof(
                d,
                &PARAMS,
                &root,
                &leaves[(index as usize + 1) % 7],
                &proof
            ));
        }
        assert!(build_proof(d, &PARAMS, &leaves, 7).is_none());
    }

    #[test]
    fn a_single_leaf_is_its_own_root() {
        let d = digest(DigestId::Sha384);
        let only = hash_leaf_tagged(d, 0x00, &[0xAA]);
        assert_eq!(merkle_root(d, &PARAMS, &[only]), only);
    }
}
