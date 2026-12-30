use bincode;
use serde::Serialize;

use super::blake2b256_hash::Blake2b256Hash;

// See rspace/src/main/scala/coop/rchain/rspace/hashing/StableHashProvider.scala
pub fn hash<C: Serialize>(channel: &C) -> Blake2b256Hash {
    let bytes = bincode::serialize(channel).unwrap();
    Blake2b256Hash::new(&bytes)
}

pub fn hash_vec<C: Serialize>(channels: &Vec<C>) -> Vec<Blake2b256Hash> {
    let mut hashes: Vec<Blake2b256Hash> = channels
        .iter()
        .map(|channel| {
            let bytes = bincode::serialize(&channel).unwrap();
            Blake2b256Hash::new(&bytes)
        })
        .collect();
    hashes.sort();
    hashes
}

pub fn hash_from_vec<C: Serialize>(channels: &Vec<C>) -> Blake2b256Hash {
    let hashes = hash_vec(channels);
    hash_from_hashes(&hashes)
}

pub fn hash_from_hashes(channels_hashes: &Vec<Blake2b256Hash>) -> Blake2b256Hash {
    let mut ord_refs: Vec<&Blake2b256Hash> = channels_hashes.iter().collect();
    ord_refs.sort();
    let mut concatenated: Vec<u8> = Vec::with_capacity(ord_refs.len() * 32);
    for h in ord_refs.iter() {
        concatenated.extend(h.0.iter().copied());
    }
    Blake2b256Hash::new(&concatenated)
}

// See rspace/src/main/scala/coop/rchain/rspace/hashing/StableHashProvider.scala
pub fn hash_consume<P: Serialize, K: Serialize>(
    mut encoded_channels: Vec<Vec<u8>>,
    patterns: &[P],
    continuation: &K,
    persist: bool,
) -> Blake2b256Hash {
    let mut encoded_patterns = patterns
        .iter()
        .map(|pattern| bincode::serialize(pattern).unwrap())
        .collect::<Vec<_>>();
    encoded_patterns.sort();

    let encoded_continuation = bincode::serialize(continuation).unwrap();
    let encoded_persist = bincode::serialize(&persist).unwrap();

    encoded_channels.extend(encoded_patterns);
    encoded_channels.push(encoded_continuation);
    encoded_channels.push(encoded_persist);

    Blake2b256Hash::new(&encode_parts(&encoded_channels))
}

pub fn hash_produce<A: Serialize>(
    encoded_channel: Vec<u8>,
    datum: &A,
    persist: bool,
) -> Blake2b256Hash {
    let encoded_datum = bincode::serialize(datum).unwrap();
    let encoded_persist = bincode::serialize(&persist).unwrap();

    let encoded_vec = vec![encoded_channel, encoded_datum, encoded_persist];

    Blake2b256Hash::new(&encode_parts(&encoded_vec))
}

/// The bytes that bincode gives for `parts`, which it would write one by one.
fn encode_parts(parts: &[Vec<u8>]) -> Vec<u8> {
    let size = parts.iter().map(|part| 8 + part.len()).sum::<usize>();
    let mut encoded = Vec::with_capacity(8 + size);
    encoded.extend_from_slice(&(parts.len() as u64).to_le_bytes());
    for part in parts {
        encoded.extend_from_slice(&(part.len() as u64).to_le_bytes());
        encoded.extend_from_slice(part);
    }
    encoded
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    proptest! {
        #[test]
        fn parts_are_encoded_as_bincode_does(
            parts in prop::collection::vec(prop::collection::vec(any::<u8>(), 0..300), 0..6)
        ) {
            prop_assert_eq!(encode_parts(&parts), bincode::serialize(&parts).unwrap());
        }
    }
}
