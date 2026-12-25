use byteorder::{ByteOrder, LittleEndian};
use rand::Rng;

use super::blake2b512_block::Blake2b512Block;

/** Blake2b512 based splittable and mergeable random number generator
 * specialized for generating 256-bit unforgeable names.
 * splitByte and splitShort are the interfaces to make the random number
 * generator diverge.
 * Blake2b512.merge uses online tree hashing to merge two random generator
 * states.
 *
 */

// See crypto/src/main/scala/coop/rchain/crypto/hash/Blake2b512Random.scala

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Blake2b512Random {
    pub digest: Blake2b512Block,
    pub last_block: Vec<i8>,
    pub path_view: Vec<u8>,
    pub count_view: Vec<u64>,
    pub hash_array: [i8; 64],
    pub position: i64,
    pub path_position: usize,
}

impl Blake2b512Random {
    fn new(digest: Blake2b512Block, last_block: Vec<i8>) -> Blake2b512Random {
        let count_view = {
            let long_count = last_block.len() / 8;
            let mut long_buffer: Vec<u64> = Vec::with_capacity(long_count);
            for i in 0..long_count {
                let mut word = [0u8; 8];
                for (to, &from) in word.iter_mut().zip(&last_block[i * 8..(i + 1) * 8]) {
                    *to = from as u8;
                }
                long_buffer.push(LittleEndian::read_u64(&word));
            }

            long_buffer
        };
        Blake2b512Random {
            digest,
            last_block,
            path_view: vec![0; 112],
            count_view,
            hash_array: [0; 64],
            position: 0,
            path_position: 0,
        }
    }

    fn create(init: &[u8], offset: usize, length: usize) -> Blake2b512Random {
        let init_i8: Vec<i8> = init.iter().map(|&x| x as i8).collect();
        let mut result = Self::new(Blake2b512Block::new_from_fanout(0), vec![0; 128]);
        let range: Vec<usize> = if length > 127 {
            (offset..(offset + length - 127)).step_by(128).collect()
        } else {
            Vec::new()
        };

        for &base in &range {
            result.digest.update(&init_i8, base);
        }

        let partial_base = if range.is_empty() {
            offset
        } else {
            range.last().unwrap() + 128
        };

        // If there is any remainder:
        if offset + length != partial_base {
            let mut padded = vec![0i8; 128];
            let remainder_length = (offset + length) - partial_base;
            padded[..remainder_length]
                .copy_from_slice(&init_i8[partial_base..(partial_base + remainder_length)]);
            result.digest.update(&padded, 0);
        }

        // result.debug_str();
        result
    }

    pub fn create_from_length(length: i32) -> Blake2b512Random {
        let mut bytes = vec![0u8; length as usize];
        rand::rng().fill(&mut bytes[..]);
        Self::create(&bytes, 0, length as usize)
    }

    pub fn create_from_bytes(init: &[u8]) -> Blake2b512Random { Self::create(init, 0, init.len()) }

    pub fn split_byte(&self, index: u8) -> Blake2b512Random {
        let mut split = self.copy();
        // Deliberate two's-complement reinterpretation, not a lossy narrowing:
        // add_byte takes i8, and indices 128..=255 must land on the same byte
        // pattern Scala produces via `id.toByte`. Do not drop this cast.
        split.add_byte(index as i8);
        split
    }

    pub fn split_short(&self, index: i16) -> Blake2b512Random {
        let mut split = self.copy();
        let packed: [u8; 2] = index.to_le_bytes();
        let packed_signed: [i8; 2] = [packed[0] as i8, packed[1] as i8];
        split.add_byte(packed_signed[0]);
        split.add_byte(packed_signed[1]);
        split
    }

    fn add_byte(&mut self, index: i8) {
        if self.path_position == 112 {
            self.digest.update(&self.last_block, 0);
            self.last_block.fill(0);
            self.path_position = 0;
        }
        if self.path_position < 112 {
            self.path_view[self.path_position] = index as u8;
            self.last_block[self.path_position] = index;
            self.path_position += 1;
        } else {
            self.last_block.copy_within(1..112, 0); // Shift left
            self.last_block[111] = index; // Add new byte at the end
        }
    }

    fn copy(&self) -> Blake2b512Random {
        let mut clone_block = vec![0; 128];
        clone_block.copy_from_slice(&self.last_block);
        // In Rust, there's no need to rewind a Vec, as it doesn't have a position like a ByteBuffer.
        let mut result = Self::new(
            Blake2b512Block::new_from_src(self.digest.clone()),
            clone_block,
        );
        result.path_position = self.path_position;
        // result.debug_str();
        result
    }

    fn hash(&mut self) {
        self.digest
            .peek_final_root(self.last_block.as_slice(), 0, &mut self.hash_array, 0);
        // countView is a LongBuffer view of lastBlock starting at offset 112.
        // Scala: countView = lastBlock.duplicate().position(112).slice().asLongBuffer()
        // So countView.get(0) reads the long at lastBlock[112..120].
        // Rust: count_view[14] maps to last_block[112..120] (14 * 8 = 112).
        let low = self.count_view[14];
        if low == u64::MAX {
            let high = self.count_view[15];
            self.count_view[14] = 0;
            self.count_view[15] = high + 1;
        } else {
            self.count_view[14] = low + 1;
        }
        // Sync last_block[112..120] with count_view[14] (full 8-byte little-endian write)
        let bytes = self.count_view[14].to_le_bytes();
        for i in 0..8 {
            self.last_block[112 + i] = bytes[i] as i8;
        }
        // Sync last_block[120..128] with count_view[15] for overflow case
        let bytes_high = self.count_view[15].to_le_bytes();
        for i in 0..8 {
            self.last_block[120 + i] = bytes_high[i] as i8;
        }
    }

    pub fn next(&mut self) -> Vec<i8> {
        if self.position == 0 {
            self.hash();
            self.position = 32;
            self.hash_array[0..32].to_vec()
        } else {
            self.position = 0;
            self.hash_array[32..64].to_vec()
        }
    }

    pub fn merge(mut children: Vec<Blake2b512Random>) -> Blake2b512Random {
        assert!(
            children.len() >= 2,
            "Blake2b512Random should have at least 2 inputs to merge."
        );

        let mut squashed_builder = Vec::new();
        let mut chain_block = vec![0i8; 128];

        while children.len() > 1 {
            let chunks = children.chunks_mut(255).collect::<Vec<_>>();

            for slice in chunks {
                let mut result =
                    Self::new(Blake2b512Block::new_from_fanout(slice.len() as u8), vec![
                        0;
                        128
                    ]);
                for quad in slice.chunks_mut(4) {
                    for (i, child) in quad.iter_mut().enumerate() {
                        child.digest.finalize_internal(
                            child.last_block.as_slice(),
                            0,
                            &mut chain_block,
                            i * 32,
                        );
                    }
                    if quad.len() != 4 {
                        let blank_length = (4 - quad.len()) * 32;
                        if blank_length > 0 {
                            let mut blank = Blake2b512Random::BLANK_BLOCK;
                            for (to, &from) in blank
                                .get_mut(..blank_length)
                                .unwrap()
                                .iter_mut()
                                .zip(&chain_block[quad.len() * 32..])
                            {
                                *to = from as u8;
                            }
                        }
                    }
                    result.digest.update(&chain_block, 0);
                }
                squashed_builder.push(result);
            }
            children = squashed_builder;
            squashed_builder = Vec::new();
        }

        children.remove(0)
    }

    const BLANK_BLOCK: [u8; 128] = [0; 128];

    pub fn debug_str(&self) {
        let rot_position = ((self.position - 1) & 0x3f) + 1;
        self.digest.debug_str();
        println!("last_block: {:?}", self.last_block);
        println!("path_position: {:?}", self.path_position);
        println!("position: {}", self.position);
        println!("rot_position: {}", rot_position);
        println!(
            "remainder: {:?}",
            &self.hash_array[rot_position as usize..64]
        );
        println!("hash_array: {:?}", &self.hash_array);
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(
            80 + 4
                + self.last_block.len()
                + 4
                + self.path_view.len()
                + 4
                + self.count_view.len() * 8
                + 64
                + 8
                + 4,
        );

        // Serialize the digest
        self.digest.write_bytes(&mut bytes);

        // Serialize last_block
        bytes.extend_from_slice(&(self.last_block.len() as u32).to_le_bytes());
        for &value in &self.last_block {
            bytes.push(value as u8);
        }

        // Serialize path_view
        bytes.extend_from_slice(&(self.path_view.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&self.path_view);

        // Serialize count_view
        bytes.extend_from_slice(&(self.count_view.len() as u32).to_le_bytes());
        for &value in &self.count_view {
            bytes.extend_from_slice(&value.to_le_bytes());
        }

        // Serialize hash_array
        for &value in &self.hash_array {
            bytes.push(value as u8);
        }

        // Serialize position
        bytes.extend_from_slice(&self.position.to_le_bytes());

        // Serialize path_position
        bytes.extend_from_slice(&(self.path_position as u32).to_le_bytes());

        bytes
    }

    pub fn from_bytes(bytes: &[u8]) -> Blake2b512Random {
        // If bytes are empty or too short, return a default Blake2b512Random
        // This can happen during error recovery when data is incomplete
        if bytes.is_empty() {
            return Blake2b512Random::create_from_bytes(&[]);
        }

        let mut offset = 0;

        // Helper function to check if we have enough bytes remaining
        // Returns true if we have enough bytes, false otherwise
        fn check_bounds(bytes: &[u8], offset: usize, required: usize) -> bool {
            offset + required <= bytes.len()
        }

        // Deserialize the digest
        if !check_bounds(bytes, offset, 80) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let digest = Blake2b512Block::from_bytes(&bytes[offset..offset + 80]);
        offset += 80;

        // Deserialize last_block
        if !check_bounds(bytes, offset, 4) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let last_block_len =
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        offset += 4;
        if !check_bounds(bytes, offset, last_block_len) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let last_block = bytes[offset..offset + last_block_len]
            .iter()
            .map(|&x| x as i8)
            .collect();
        offset += last_block_len;

        // Deserialize path_view
        if !check_bounds(bytes, offset, 4) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let path_view_len =
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        offset += 4;
        if !check_bounds(bytes, offset, path_view_len) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let path_view = bytes[offset..offset + path_view_len].to_vec();
        offset += path_view_len;

        // Deserialize count_view
        if !check_bounds(bytes, offset, 4) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let count_view_len =
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
        offset += 4;
        if !check_bounds(bytes, offset, count_view_len * 8) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let mut count_view = Vec::with_capacity(count_view_len);
        for _ in 0..count_view_len {
            let value = u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
            count_view.push(value);
            offset += 8;
        }

        // Deserialize hash_array
        if !check_bounds(bytes, offset, 64) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let hash_array = bytes[offset..offset + 64]
            .iter()
            .map(|&x| x as i8)
            .collect::<Vec<i8>>()
            .try_into()
            .unwrap();
        offset += 64;

        // Deserialize position
        if !check_bounds(bytes, offset, 8) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let position = i64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
        offset += 8;

        // Deserialize path_position
        if !check_bounds(bytes, offset, 4) {
            return Blake2b512Random::create_from_bytes(&[]);
        }
        let path_position =
            u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;

        Blake2b512Random {
            digest,
            last_block,
            path_view,
            count_view,
            hash_array,
            position,
            path_position,
        }
    }
}

// Serde implementation to match Scala JsonEncoder behavior
// Blake2b512Random is encoded/decoded as unit (like Scala's FIXME comment)
impl serde::Serialize for Blake2b512Random {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where S: serde::Serializer {
        // Serialize as unit (like Scala's encodeBlake2b512Random)
        serializer.serialize_unit()
    }
}

impl<'de> serde::Deserialize<'de> for Blake2b512Random {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where D: serde::Deserializer<'de> {
        // Deserialize unit and return default Blake2b512Random (like Scala's decodeDummyBlake2b512Random)
        let _: () = <()>::deserialize(deserializer)?;
        Ok(Blake2b512Random::create_from_bytes(&[1]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blake2b512_random_should_correctly_create_from_string() {
        let rand = Blake2b512Random::create_from_bytes("testing".as_bytes());
        assert_eq!(rand.digest.chain_value, [
            -8360952207520771867,
            7767624583803025097,
            -5596376288506801394,
            -2188126373757815809,
            -4217540961114877052,
            6292414413621190116,
            1078587327606774112,
            3428071545592311926
        ])
    }

    #[test]
    fn blake2b512_random_should_handle_split_short() {
        let rand = Blake2b512Random::create_from_bytes(&[]);
        let mut split = rand.split_short(0x6487);
        // split.debug_str();

        let res1 = split.next();
        let res2 = split.next();

        assert_eq!(res1, [
            116, 92, -32, -11, -102, -89, -21, -83, -61, 28, 9, 113, 38, -84, -123, -121, 12, 51,
            100, -75, 97, -47, -40, 25, 53, -21, 1, -17, 89, 104, -44, -77
        ]);
        assert_eq!(res2, [
            45, 123, -46, 25, -28, -50, 30, 24, -29, -116, 6, -18, -51, -15, 112, -104, -19, 73,
            -42, 104, -112, 8, 109, 25, 84, 58, -124, -2, -120, -40, 13, 103
        ]);
    }

    #[test]
    fn blake2b512_random_split_byte_covers_full_unsigned_range() {
        use std::collections::BTreeSet;

        let base = Blake2b512Random::create_from_bytes(&[]);
        let mut seen = BTreeSet::new();
        for index in 0u8..=255 {
            let mut split = base.split_byte(index);
            assert!(
                seen.insert(split.next()),
                "duplicate stream for index {index}"
            );
        }
        assert_eq!(seen.len(), 256);

        // Indices 128..=255 previously panicked on the i8 conversion. They now
        // hash as the two's-complement byte pattern of the index (200 -> -56),
        // the same value the historical i8 path fed to add_byte. This golden
        // vector locks that encoding against future refactors of split_byte.
        assert_eq!(base.split_byte(200).next(), [
            63, 124, 112, -114, 99, -48, -30, -57, -63, -102, 36, -21, 75, -46, 41, 42, -52, 116,
            -105, 24, -31, 0, 85, 3, 111, 107, 14, -128, 75, 81, 73, -116
        ]);
    }

    #[test]
    fn blake2b512_random_should_handle_merge() {
        let b2random_base = Blake2b512Random::create_from_bytes(&[]);
        let b2random_0 = b2random_base.split_byte(0);
        // b2random_0.debug_str();
        let b2random_1 = b2random_base.split_byte(1);
        // b2random_1.debug_str();
        let mut single_merge_random = Blake2b512Random::merge(vec![b2random_0, b2random_1]);
        // single_merge_random.debug_str();

        let res1 = single_merge_random.next();
        let res2 = single_merge_random.next();

        assert_eq!(res1, [
            -50, 25, 15, 66, -125, -44, -79, 22, 83, -53, 120, -18, -113, -68, 104, -91, -72, -53,
            98, 81, 26, 31, 46, -45, -24, 54, 64, 14, 98, 20, 79, -87
        ]);
        assert_eq!(res2, [
            70, 14, -111, 63, -74, -14, 37, 15, -79, -82, 44, -42, -50, -21, 85, 1, -80, -40, 59,
            41, -85, -43, 56, -45, 80, -114, -58, -124, 89, 4, 52, 45
        ]);
    }

    #[test]
    fn blake2b512_random_should_correctly_implement_wraparound() {
        let mut rand = Blake2b512Random::create_from_bytes(&[]);
        let res1 = rand.next();
        // rand.debug_str();
        assert_eq!(res1, [
            82, -120, 78, -100, -6, -9, 56, 112, -99, 39, 30, -100, 2, 104, -16, 89, 100, 57, 86,
            120, -39, -52, -42, 27, 24, 125, 103, 34, 74, 70, 66, 48
        ]);

        let res2 = rand.next();
        // rand.debug_str();
        assert_eq!(res2, [
            -49, -94, -21, -71, 17, -123, -23, 118, 74, 90, -17, 108, 127, 90, 103, 86, -49, -32,
            -12, -118, 51, -59, -65, -85, -1, -38, -54, -59, 93, 50, -14, 74
        ]);

        let res3 = rand.next();
        assert_eq!(res3, [
            -92, 36, -34, 33, 10, 100, -106, 105, -1, -111, -105, 111, -35, -127, -27, 89, -77,
            -75, -64, -38, 118, -116, -68, -68, 48, -46, 94, -24, 110, 62, 7, -77
        ]);

        let res4 = rand.next();
        assert_eq!(res4, [
            12, 5, -2, -6, 45, 30, -53, -102, -12, 120, -73, 79, 94, -103, 112, 60, 66, -64, 124,
            -75, 89, -90, -96, -114, 24, -2, 77, -7, -120, -24, -108, 96
        ]);
    }

    #[test]
    fn blake2b512_random_should_create_from_length() {
        let mut rand = Blake2b512Random::create_from_length(32);
        let res1 = rand.next();
        let res2 = rand.next();
        assert_eq!(res1.len(), 32);
        assert_eq!(res2.len(), 32);
        assert_ne!(res1, res2);
    }

    #[test]
    fn blake2b512_random_create_should_handle_multi_block_input() {
        let long_input: Vec<u8> = (0..300u16).map(|i| (i % 251) as u8).collect();
        let mut a = Blake2b512Random::create_from_bytes(&long_input);
        let mut b = Blake2b512Random::create_from_bytes(&long_input);
        assert_eq!(a.next(), b.next());

        let mut truncated = Blake2b512Random::create_from_bytes(&long_input[..299]);
        let mut full = Blake2b512Random::create_from_bytes(&long_input);
        assert_ne!(full.next(), truncated.next());
    }

    #[test]
    fn blake2b512_random_create_should_handle_exact_block_multiple() {
        let input = vec![7u8; 256];
        let mut a = Blake2b512Random::create_from_bytes(&input);
        let mut b = Blake2b512Random::create_from_bytes(&input);
        assert_eq!(a.next(), b.next());
    }

    #[test]
    fn blake2b512_random_split_bytes_should_diverge_by_index() {
        let base = Blake2b512Random::create_from_bytes(b"seed");
        let mut split0 = base.split_byte(0);
        let mut split1 = base.split_byte(1);
        let mut split0_again = base.split_byte(0);

        let res0 = split0.next();
        assert_ne!(res0, split1.next());
        assert_eq!(res0, split0_again.next());
    }

    #[test]
    fn blake2b512_random_deep_split_chain_should_be_deterministic() {
        fn chain() -> Blake2b512Random {
            let mut rand = Blake2b512Random::create_from_bytes(b"deep");
            for i in 0..130 {
                rand = rand.split_byte((i % 127) as u8);
            }
            rand
        }
        let mut a = chain();
        let mut b = chain();
        assert_eq!(a.next(), b.next());

        let mut shallower = Blake2b512Random::create_from_bytes(b"deep").split_byte(0);
        assert_ne!(chain().next(), shallower.next());
    }

    #[test]
    fn blake2b512_random_merge_should_handle_three_children() {
        let base = Blake2b512Random::create_from_bytes(&[]);
        let children = || vec![base.split_byte(0), base.split_byte(1), base.split_byte(2)];
        let mut merged_a = Blake2b512Random::merge(children());
        let mut merged_b = Blake2b512Random::merge(children());
        assert_eq!(merged_a.next(), merged_b.next());

        let mut merged_two = Blake2b512Random::merge(vec![base.split_byte(0), base.split_byte(1)]);
        let mut merged_three = Blake2b512Random::merge(children());
        assert_ne!(merged_three.next(), merged_two.next());
    }

    #[test]
    #[should_panic(expected = "at least 2 inputs")]
    fn blake2b512_random_merge_should_reject_single_child() {
        Blake2b512Random::merge(vec![Blake2b512Random::create_from_bytes(&[])]);
    }

    #[test]
    fn blake2b512_random_from_bytes_should_fall_back_to_default_on_truncated_input() {
        let full_bytes = Blake2b512Random::create_from_bytes(b"round trip").to_bytes();
        let default = Blake2b512Random::create_from_bytes(&[]);

        assert_eq!(Blake2b512Random::from_bytes(&[]), default);
        for truncate_at in [1, 79, 82, 90, 220, 300, full_bytes.len() - 1] {
            let truncated = &full_bytes[..truncate_at.min(full_bytes.len() - 1)];
            assert_eq!(Blake2b512Random::from_bytes(truncated), default);
        }

        assert_eq!(
            Blake2b512Random::from_bytes(&full_bytes),
            Blake2b512Random::create_from_bytes(b"round trip")
        );
    }

    #[test]
    fn blake2b512_random_serde_should_encode_as_unit_and_decode_as_default() {
        let rand = Blake2b512Random::create_from_bytes(b"whatever");
        let encoded = bincode::serialize(&rand).unwrap();
        assert!(encoded.is_empty());

        let decoded: Blake2b512Random = bincode::deserialize(&encoded).unwrap();
        assert_eq!(decoded, Blake2b512Random::create_from_bytes(&[1]));
    }

    #[test]
    fn blake2b512_random_should_be_able_to_go_into_and_out_of_bytes() {
        let mut split_rand_result = Blake2b512Random::create_from_bytes(&[]).split_byte(3);
        split_rand_result.next();
        let merge_rand = Blake2b512Random::merge(vec![
            split_rand_result.split_byte(1),
            split_rand_result.split_byte(0),
        ]);
        // merge_rand.debug_str();

        let bytes = merge_rand.to_bytes();
        let from_bytes = Blake2b512Random::from_bytes(&bytes);
        // from_bytes.debug_str();

        assert_eq!(merge_rand, from_bytes);
    }
}

#[cfg(test)]
mod reference_tests {
    use std::cell::Cell;
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};
    use std::panic::{catch_unwind, AssertUnwindSafe};
    use std::sync::Once;

    use proptest::prelude::*;

    use self::old_block::Blake2b512Block as OldBlock;
    use self::old_random::Blake2b512Random as Old;
    use super::super::blake2b512_block::Blake2b512Block as NewBlock;
    use super::Blake2b512Random as New;

    #[rustfmt::skip]
    #[allow(dead_code, clippy::all)]
    mod old_block {
        /* See crypto/src/main/scala/coop/rchain/crypto/hash/Blake2b512Block.scala */

        /**
        Block oriented Blake2b512 class.

        We're using some of the tree hashing parameters to achieve online tree hashing,
        where the structure of the tree is provided by the application. This precludes
        using the depth counters. Also, because we are online, we can't know before-hand
        that a node is the last in a level, or is offset. When we hash the root, we know
        that it is the root, but since we are only publishing the root hash, and not the
        sub-tree, this is sufficient protection against extension.

        I've (not spreston8, old dev) checked that we should be fine against the criteria here.
        See: "Sufficient conditions for sound tree and sequential hashing modes" by
        Guido Bertoni, Joan Daemen, Michaël Peeters, and Gilles Van Assche

        We also have data at every level, so we're using the fanout parameter to
        distinguish child-hashes from data. To make it convenient for block-orientation,
        we will null-pad an odd number of child hashes. This means that the fanout varies per-node
        rather than being set for the whole instance. Where applicable, we are setting
        the other tree-parameters accordingly. Namely, max-depth to 255 (unlimited) and
        inner hash length to 64.

        This class is an abbreviated version of Blake2bDigest.java from BouncyCastle
        https://github.com/bcgit/bc-java/blob/master/core/src/main/java/org/bouncycastle/crypto/digests/Blake2bDigest.java
          */

        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct Blake2b512Block {
            pub chain_value: Vec<i64>,
            pub t0: i64,
            pub t1: i64,
        }

        impl Blake2b512Block {
            pub fn new_from_fanout(fanout: u8) -> Blake2b512Block {
                let param0_with_fanout: i64 = Self::PARAM_VALUE_0 | ((fanout as i64 & 0xff) << 16);

                let mut result = Blake2b512Block {
                    chain_value: vec![0; Self::CHAIN_VALUE_LENGTH],
                    t0: 0,
                    t1: 0,
                };

                result
                    .chain_value
                    .copy_from_slice(&Self::IV[0..Self::CHAIN_VALUE_LENGTH]);
                result.chain_value[0] ^= param0_with_fanout;
                result.chain_value[2] ^= Self::PARAM_VALUE_2;
                // result.debug_str();
                result
            }

            pub fn new_from_src(src: Blake2b512Block) -> Blake2b512Block {
                let mut result = Blake2b512Block {
                    chain_value: vec![0; Self::CHAIN_VALUE_LENGTH],
                    t0: 0,
                    t1: 0,
                };

                result
                    .chain_value
                    .copy_from_slice(&src.chain_value[0..Self::CHAIN_VALUE_LENGTH]);
                result.t0 = src.t0;
                result.t1 = src.t1;
                result
            }

            // block must be 128 bytes long
            pub fn update(&mut self, block: &[i8], offset: usize) {
                let cv = &mut self.chain_value.clone();
                self.compress(block, offset, cv, false, false, false);
            }

            // gives the output as if block were the last block processed, but does not
            // invalidate or modify internal state
            pub fn peek_final_root(
                &mut self,
                block: &[i8],
                in_offset: usize,
                output: &mut [i8],
                out_offset: usize,
            ) {
                let mut temp_chain_value = vec![0i64; 8];
                self.compress(block, in_offset, &mut temp_chain_value, true, true, true);
                self.long_vec_to_little_endian(&temp_chain_value, output, out_offset);
            }

            pub fn finalize_internal(
                &mut self,
                block: &[i8],
                in_offset: usize,
                output: &mut [i8],
                out_offset: usize,
            ) {
                let mut temp_chain_value = vec![0i64; 8];
                self.compress(block, in_offset, &mut temp_chain_value, true, true, false);
                for i in 0..4 {
                    self.long_to_little_endian(temp_chain_value[i], output, out_offset + i * 8);
                }
            }

            fn long_to_little_endian(&self, value: i64, output: &mut [i8], offset: usize) {
                for i in 0..8 {
                    output[offset + i] = (value >> (i * 8)) as i8;
                }
            }

            fn long_vec_to_little_endian(&self, values: &[i64], output: &mut [i8], offset: usize) {
                for (i, &value) in values.iter().enumerate() {
                    self.long_to_little_endian(value, output, offset + i * 8);
                }
            }

            pub fn compress(
                &mut self,
                msg: &[i8],
                offset: usize,
                new_chain_value: &mut Vec<i64>,
                peek: bool,
                finalize: bool,
                root_finalize: bool,
            ) {
                let mut internal_state = [0i64; 16];
                let new_t0 = self.t0 + Self::BLOCK_LENGTH_BYTES;
                let new_t1 = if new_t0 == 0 { self.t1 + 1 } else { self.t1 };

                // Initialize internal state
                internal_state[..8].copy_from_slice(&self.chain_value);
                internal_state[8..16].copy_from_slice(&Self::IV); // Adjusted to copy the full IV

                let f0 = if finalize {
                    0xFFFFFFFFFFFFFFFFu64 as i64
                } else {
                    0
                };
                let f1 = if root_finalize {
                    0xFFFFFFFFFFFFFFFFu64 as i64
                } else {
                    0
                };

                internal_state[12] = new_t0 ^ Self::IV[4];
                internal_state[13] = new_t1 ^ Self::IV[5];
                internal_state[14] = f0 ^ Self::IV[6];
                internal_state[15] = f1 ^ Self::IV[7];

                let mut m = [0i64; 16];

                for i in 0..Self::BLOCK_LENGTH_LONGS {
                    if offset + i * 8 + 8 <= msg.len() {
                        m[i] = i64::from_le_bytes(
                            msg[offset + i * 8..offset + (i + 1) * 8]
                                .iter()
                                .map(|&b| b as u8)
                                .collect::<Vec<u8>>()
                                .as_slice()
                                .try_into()
                                .unwrap(),
                        );
                    } else {
                        m[i] = 0; // Ensure uninitialized values are set to 0
                    }
                }

                for round in 0..Self::ROUNDS {
                    // Columns
                    self.g(
                        m[Self::SIGMA[round][0]],
                        m[Self::SIGMA[round][1]],
                        0,
                        4,
                        8,
                        12,
                        &mut internal_state,
                    );
                    self.g(
                        m[Self::SIGMA[round][2]],
                        m[Self::SIGMA[round][3]],
                        1,
                        5,
                        9,
                        13,
                        &mut internal_state,
                    );
                    self.g(
                        m[Self::SIGMA[round][4]],
                        m[Self::SIGMA[round][5]],
                        2,
                        6,
                        10,
                        14,
                        &mut internal_state,
                    );
                    self.g(
                        m[Self::SIGMA[round][6]],
                        m[Self::SIGMA[round][7]],
                        3,
                        7,
                        11,
                        15,
                        &mut internal_state,
                    );

                    // Diagonals
                    self.g(
                        m[Self::SIGMA[round][8]],
                        m[Self::SIGMA[round][9]],
                        0,
                        5,
                        10,
                        15,
                        &mut internal_state,
                    );
                    self.g(
                        m[Self::SIGMA[round][10]],
                        m[Self::SIGMA[round][11]],
                        1,
                        6,
                        11,
                        12,
                        &mut internal_state,
                    );
                    self.g(
                        m[Self::SIGMA[round][12]],
                        m[Self::SIGMA[round][13]],
                        2,
                        7,
                        8,
                        13,
                        &mut internal_state,
                    );
                    self.g(
                        m[Self::SIGMA[round][14]],
                        m[Self::SIGMA[round][15]],
                        3,
                        4,
                        9,
                        14,
                        &mut internal_state,
                    );
                }

                if !peek {
                    self.t0 = new_t0;
                    self.t1 = new_t1;

                    for i in 0..Self::CHAIN_VALUE_LENGTH {
                        self.chain_value[i] =
                            self.chain_value[i] ^ internal_state[i] ^ internal_state[i + 8];
                    }
                } else {
                    for i in 0..Self::CHAIN_VALUE_LENGTH {
                        new_chain_value[i] =
                            self.chain_value[i] ^ internal_state[i] ^ internal_state[i + 8];
                    }
                }
            }

            fn g(
                &self,
                m1: i64,
                m2: i64,
                pos_a: usize,
                pos_b: usize,
                pos_c: usize,
                pos_d: usize,
                internal_state: &mut [i64; 16],
            ) {
                let rotr64 = |x: i64, rot: u32| x.rotate_right(rot);

                internal_state[pos_a] = internal_state[pos_a]
                    .wrapping_add(internal_state[pos_b])
                    .wrapping_add(m1);

                internal_state[pos_d] = rotr64(internal_state[pos_d] ^ internal_state[pos_a], 32);
                internal_state[pos_c] = internal_state[pos_c].wrapping_add(internal_state[pos_d]);
                internal_state[pos_b] = rotr64(internal_state[pos_b] ^ internal_state[pos_c], 24);

                internal_state[pos_a] = internal_state[pos_a]
                    .wrapping_add(internal_state[pos_b])
                    .wrapping_add(m2);

                internal_state[pos_d] = rotr64(internal_state[pos_d] ^ internal_state[pos_a], 16);
                internal_state[pos_c] = internal_state[pos_c].wrapping_add(internal_state[pos_d]);
                internal_state[pos_b] = rotr64(internal_state[pos_b] ^ internal_state[pos_c], 63);
            }

            // Produced from the square root of primes 2, 3, 5, 7, 11, 13, 17, 19.
            // The same as SHA-512 IV.
            const IV: [i64; 8] = [
                0x6A09E667F3BCC908u64 as i64,
                0xBB67AE8584CAA73Bu64 as i64,
                0x3C6EF372FE94F82Bu64 as i64,
                0xA54FF53A5F1D36F1u64 as i64,
                0x510E527FADE682D1u64 as i64,
                0x9B05688C2B3E6C1Fu64 as i64,
                0x1F83D9ABFB41BD6Bu64 as i64,
                0x5BE0CD19137E2179u64 as i64,
            ];

            // Message word permutations:
            pub const SIGMA: [[usize; 16]; 12] = [
                [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
                [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
                [11, 8, 12, 0, 5, 2, 15, 13, 10, 14, 3, 6, 7, 1, 9, 4],
                [7, 9, 3, 1, 13, 12, 11, 14, 2, 6, 5, 10, 4, 0, 15, 8],
                [9, 0, 5, 7, 2, 4, 10, 15, 14, 1, 11, 12, 6, 8, 3, 13],
                [2, 12, 6, 10, 0, 11, 8, 3, 4, 13, 7, 5, 15, 14, 1, 9],
                [12, 5, 1, 15, 14, 13, 4, 10, 0, 7, 6, 3, 9, 2, 8, 11],
                [13, 11, 7, 14, 12, 1, 3, 9, 5, 0, 15, 4, 8, 6, 2, 10],
                [6, 15, 14, 9, 11, 3, 0, 8, 12, 2, 13, 7, 1, 4, 10, 5],
                [10, 2, 8, 4, 7, 6, 1, 5, 15, 11, 9, 14, 3, 12, 13, 0],
                [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15],
                [14, 10, 4, 8, 9, 15, 13, 6, 1, 12, 0, 2, 11, 7, 5, 3],
            ];

            const ROUNDS: usize = 12;
            const CHAIN_VALUE_LENGTH: usize = 8;
            const BLOCK_LENGTH_BYTES: i64 = 128;
            const BLOCK_LENGTH_LONGS: usize = 16;
            // Depth = 255, Fanout = ??, Keylength = 0, Digest length = 64 bytes
            const PARAM_VALUE_0: i64 = 0xFF000040;
            // Inner length = 32 bytes
            const PARAM_VALUE_2: i64 = 0x2000;

            pub fn debug_str(&self) {
                println!(
                    "Blake2b512Block {{\n  chain_value: {:?},\n  t0: {},\n  t1: {}\n}}",
                    self.chain_value, self.t0, self.t1
                );
            }

            pub fn to_bytes(&self) -> Vec<u8> {
                let mut bytes = Vec::with_capacity(8 * 8 + 2 * 8); // 8 i64 for chain_value, 2 i64 for t0 and t1
                for &value in &self.chain_value {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }
                bytes.extend_from_slice(&self.t0.to_le_bytes());
                bytes.extend_from_slice(&self.t1.to_le_bytes());
                bytes
            }

            pub fn from_bytes(bytes: &[u8]) -> Blake2b512Block {
                assert!(
                    bytes.len() == 8 * 8 + 2 * 8,
                    "Invalid byte length for Blake2b512Block"
                );

                let mut chain_value = Vec::with_capacity(8);
                for i in 0..8 {
                    let start = i * 8;
                    let end = start + 8;
                    let value = i64::from_le_bytes(bytes[start..end].try_into().unwrap());
                    chain_value.push(value);
                }

                let t0 = i64::from_le_bytes(bytes[64..72].try_into().unwrap());
                let t1 = i64::from_le_bytes(bytes[72..80].try_into().unwrap());

                Blake2b512Block {
                    chain_value,
                    t0,
                    t1,
                }
            }
        }
    }

    #[rustfmt::skip]
    #[allow(dead_code, clippy::all)]
    mod old_random {
        use byteorder::{ByteOrder, LittleEndian};
        use rand::Rng;

        use super::old_block::Blake2b512Block;

        /** Blake2b512 based splittable and mergeable random number generator
         * specialized for generating 256-bit unforgeable names.
         * splitByte and splitShort are the interfaces to make the random number
         * generator diverge.
         * Blake2b512.merge uses online tree hashing to merge two random generator
         * states.
         *
         */

        // See crypto/src/main/scala/coop/rchain/crypto/hash/Blake2b512Random.scala

        #[derive(Clone, Debug, PartialEq, Eq, Hash)]
        pub struct Blake2b512Random {
            pub digest: Blake2b512Block,
            pub last_block: Vec<i8>,
            pub path_view: Vec<u8>,
            pub count_view: Vec<u64>,
            pub hash_array: [i8; 64],
            pub position: i64,
            pub path_position: usize,
        }

        impl Blake2b512Random {
            fn new(digest: Blake2b512Block, last_block: Vec<i8>) -> Blake2b512Random {
                Blake2b512Random {
                    digest,
                    last_block: last_block.clone(),
                    path_view: vec![0; 112],
                    count_view: {
                        let len = last_block.len();
                        let slice = &last_block[0..len];
                        let long_count = slice.len() / 8;
                        let mut long_buffer: Vec<u64> = Vec::with_capacity(long_count);
                        for i in 0..long_count {
                            let u8_slice: &[u8] = &slice[i * 8..(i + 1) * 8]
                                .iter()
                                .map(|&x| x as u8)
                                .collect::<Vec<u8>>();
                            long_buffer.push(LittleEndian::read_u64(u8_slice));
                        }

                        long_buffer
                    },
                    hash_array: [0; 64],
                    position: 0,
                    path_position: 0,
                }
            }

            fn create(init: &[u8], offset: usize, length: usize) -> Blake2b512Random {
                let init_i8: Vec<i8> = init.iter().map(|&x| x as i8).collect();
                let mut result = Self::new(Blake2b512Block::new_from_fanout(0), vec![0; 128]);
                let range: Vec<usize> = if length > 127 {
                    (offset..(offset + length - 127)).step_by(128).collect()
                } else {
                    Vec::new()
                };

                for &base in &range {
                    result.digest.update(&init_i8, base);
                }

                let partial_base = if range.is_empty() {
                    offset
                } else {
                    range.last().unwrap() + 128
                };

                // If there is any remainder:
                if offset + length != partial_base {
                    let mut padded = vec![0i8; 128];
                    let remainder_length = (offset + length) - partial_base;
                    padded[..remainder_length]
                        .copy_from_slice(&init_i8[partial_base..(partial_base + remainder_length)]);
                    result.digest.update(&padded, 0);
                }

                // result.debug_str();
                result
            }

            pub fn create_from_length(length: i32) -> Blake2b512Random {
                let mut bytes = vec![0u8; length as usize];
                rand::rng().fill(&mut bytes[..]);
                Self::create(&bytes, 0, length as usize)
            }

            pub fn create_from_bytes(init: &[u8]) -> Blake2b512Random { Self::create(init, 0, init.len()) }

            pub fn split_byte(&self, index: u8) -> Blake2b512Random {
                let mut split = self.copy();
                // Deliberate two's-complement reinterpretation, not a lossy narrowing:
                // add_byte takes i8, and indices 128..=255 must land on the same byte
                // pattern Scala produces via `id.toByte`. Do not drop this cast.
                split.add_byte(index as i8);
                split
            }

            pub fn split_short(&self, index: i16) -> Blake2b512Random {
                let mut split = self.copy();
                let packed: [u8; 2] = index.to_le_bytes();
                let packed_signed: [i8; 2] = [packed[0] as i8, packed[1] as i8];
                split.add_byte(packed_signed[0]);
                split.add_byte(packed_signed[1]);
                split
            }

            fn add_byte(&mut self, index: i8) {
                if self.path_position == 112 {
                    self.digest.update(&self.last_block, 0);
                    self.last_block.fill(0);
                    self.path_position = 0;
                }
                if self.path_position < 112 {
                    self.path_view[self.path_position] = index as u8;
                    self.last_block[self.path_position] = index;
                    self.path_position += 1;
                } else {
                    self.last_block.copy_within(1..112, 0); // Shift left
                    self.last_block[111] = index; // Add new byte at the end
                }
            }

            fn copy(&self) -> Blake2b512Random {
                let mut clone_block = vec![0; 128];
                clone_block.copy_from_slice(&self.last_block);
                // In Rust, there's no need to rewind a Vec, as it doesn't have a position like a ByteBuffer.
                let mut result = Self::new(
                    Blake2b512Block::new_from_src(self.digest.clone()),
                    clone_block,
                );
                result.path_position = self.path_position;
                // result.debug_str();
                result
            }

            fn hash(&mut self) {
                self.digest
                    .peek_final_root(self.last_block.as_slice(), 0, &mut self.hash_array, 0);
                // countView is a LongBuffer view of lastBlock starting at offset 112.
                // Scala: countView = lastBlock.duplicate().position(112).slice().asLongBuffer()
                // So countView.get(0) reads the long at lastBlock[112..120].
                // Rust: count_view[14] maps to last_block[112..120] (14 * 8 = 112).
                let low = self.count_view[14];
                if low == u64::MAX {
                    let high = self.count_view[15];
                    self.count_view[14] = 0;
                    self.count_view[15] = high + 1;
                } else {
                    self.count_view[14] = low + 1;
                }
                // Sync last_block[112..120] with count_view[14] (full 8-byte little-endian write)
                let bytes = self.count_view[14].to_le_bytes();
                for i in 0..8 {
                    self.last_block[112 + i] = bytes[i] as i8;
                }
                // Sync last_block[120..128] with count_view[15] for overflow case
                let bytes_high = self.count_view[15].to_le_bytes();
                for i in 0..8 {
                    self.last_block[120 + i] = bytes_high[i] as i8;
                }
            }

            pub fn next(&mut self) -> Vec<i8> {
                if self.position == 0 {
                    self.hash();
                    self.position = 32;
                    self.hash_array[0..32].to_vec()
                } else {
                    self.position = 0;
                    self.hash_array[32..64].to_vec()
                }
            }

            pub fn merge(mut children: Vec<Blake2b512Random>) -> Blake2b512Random {
                assert!(
                    children.len() >= 2,
                    "Blake2b512Random should have at least 2 inputs to merge."
                );

                let mut squashed_builder = Vec::new();
                let mut chain_block = vec![0i8; 128];

                while children.len() > 1 {
                    let chunks = children.chunks_mut(255).collect::<Vec<_>>();

                    for slice in chunks {
                        let mut result =
                            Self::new(Blake2b512Block::new_from_fanout(slice.len() as u8), vec![
                                0;
                                128
                            ]);
                        for quad in slice.chunks_mut(4) {
                            for (i, child) in quad.iter_mut().enumerate() {
                                child.digest.finalize_internal(
                                    child.last_block.as_slice(),
                                    0,
                                    &mut chain_block,
                                    i * 32,
                                );
                            }
                            if quad.len() != 4 {
                                let blank_length = (4 - quad.len()) * 32;
                                if blank_length > 0 {
                                    let mut blank = Blake2b512Random::BLANK_BLOCK;
                                    let chain_block_i8: Vec<i8> = chain_block.to_vec();
                                    let chain_block_u8: Vec<u8> =
                                        chain_block_i8.iter().map(|&b| b as u8).collect();
                                    blank
                                        .get_mut(..blank_length)
                                        .unwrap()
                                        .copy_from_slice(&chain_block_u8[quad.len() * 32..]);
                                }
                            }
                            let chain_block_i8: Vec<i8> = chain_block.to_vec();
                            result.digest.update(&chain_block_i8, 0);
                        }
                        squashed_builder.push(result.clone());
                    }
                    children = squashed_builder;
                    squashed_builder = Vec::new();
                }

                children.remove(0)
            }

            const BLANK_BLOCK: [u8; 128] = [0; 128];

            pub fn debug_str(&self) {
                let rot_position = ((self.position - 1) & 0x3f) + 1;
                self.digest.debug_str();
                println!("last_block: {:?}", self.last_block);
                println!("path_position: {:?}", self.path_position);
                println!("position: {}", self.position);
                println!("rot_position: {}", rot_position);
                println!(
                    "remainder: {:?}",
                    &self.hash_array[rot_position as usize..64]
                );
                println!("hash_array: {:?}", &self.hash_array);
            }

            pub fn to_bytes(&self) -> Vec<u8> {
                let mut bytes = Vec::new();

                // Serialize the digest
                bytes.extend_from_slice(&self.digest.to_bytes());

                // Serialize last_block
                bytes.extend_from_slice(&(self.last_block.len() as u32).to_le_bytes());
                for &value in &self.last_block {
                    bytes.push(value as u8);
                }

                // Serialize path_view
                bytes.extend_from_slice(&(self.path_view.len() as u32).to_le_bytes());
                bytes.extend_from_slice(&self.path_view);

                // Serialize count_view
                bytes.extend_from_slice(&(self.count_view.len() as u32).to_le_bytes());
                for &value in &self.count_view {
                    bytes.extend_from_slice(&value.to_le_bytes());
                }

                // Serialize hash_array
                bytes.extend_from_slice(
                    &self
                        .hash_array
                        .iter()
                        .map(|&x| x as u8)
                        .collect::<Vec<u8>>(),
                );

                // Serialize position
                bytes.extend_from_slice(&self.position.to_le_bytes());

                // Serialize path_position
                bytes.extend_from_slice(&(self.path_position as u32).to_le_bytes());

                bytes
            }

            pub fn from_bytes(bytes: &[u8]) -> Blake2b512Random {
                // If bytes are empty or too short, return a default Blake2b512Random
                // This can happen during error recovery when data is incomplete
                if bytes.is_empty() {
                    return Blake2b512Random::create_from_bytes(&[]);
                }

                let mut offset = 0;

                // Helper function to check if we have enough bytes remaining
                // Returns true if we have enough bytes, false otherwise
                fn check_bounds(bytes: &[u8], offset: usize, required: usize) -> bool {
                    offset + required <= bytes.len()
                }

                // Deserialize the digest
                if !check_bounds(bytes, offset, 80) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let digest = Blake2b512Block::from_bytes(&bytes[offset..offset + 80]);
                offset += 80;

                // Deserialize last_block
                if !check_bounds(bytes, offset, 4) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let last_block_len =
                    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
                offset += 4;
                if !check_bounds(bytes, offset, last_block_len) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let last_block = bytes[offset..offset + last_block_len]
                    .iter()
                    .map(|&x| x as i8)
                    .collect();
                offset += last_block_len;

                // Deserialize path_view
                if !check_bounds(bytes, offset, 4) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let path_view_len =
                    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
                offset += 4;
                if !check_bounds(bytes, offset, path_view_len) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let path_view = bytes[offset..offset + path_view_len].to_vec();
                offset += path_view_len;

                // Deserialize count_view
                if !check_bounds(bytes, offset, 4) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let count_view_len =
                    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;
                offset += 4;
                if !check_bounds(bytes, offset, count_view_len * 8) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let mut count_view = Vec::with_capacity(count_view_len);
                for _ in 0..count_view_len {
                    let value = u64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
                    count_view.push(value);
                    offset += 8;
                }

                // Deserialize hash_array
                if !check_bounds(bytes, offset, 64) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let hash_array = bytes[offset..offset + 64]
                    .iter()
                    .map(|&x| x as i8)
                    .collect::<Vec<i8>>()
                    .try_into()
                    .unwrap();
                offset += 64;

                // Deserialize position
                if !check_bounds(bytes, offset, 8) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let position = i64::from_le_bytes(bytes[offset..offset + 8].try_into().unwrap());
                offset += 8;

                // Deserialize path_position
                if !check_bounds(bytes, offset, 4) {
                    return Blake2b512Random::create_from_bytes(&[]);
                }
                let path_position =
                    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap()) as usize;

                Blake2b512Random {
                    digest,
                    last_block,
                    path_view,
                    count_view,
                    hash_array,
                    position,
                    path_position,
                }
            }
        }
    }

    thread_local! {
        static QUIET: Cell<bool> = const { Cell::new(false) };
    }

    fn attempt<T>(run: impl FnOnce() -> T) -> Option<T> {
        static HOOK: Once = Once::new();
        HOOK.call_once(|| {
            let before = std::panic::take_hook();
            std::panic::set_hook(Box::new(move |info| {
                if !QUIET.with(|quiet| quiet.get()) {
                    before(info);
                }
            }));
        });
        QUIET.with(|quiet| quiet.set(true));
        let out = catch_unwind(AssertUnwindSafe(run)).ok();
        QUIET.with(|quiet| quiet.set(false));
        out
    }

    fn hash_of<T: Hash>(value: &T) -> u64 {
        let mut hasher = DefaultHasher::new();
        value.hash(&mut hasher);
        hasher.finish()
    }

    fn same_block(new: &NewBlock, old: &OldBlock) -> Result<(), TestCaseError> {
        prop_assert_eq!(&new.chain_value, &old.chain_value);
        prop_assert_eq!(new.t0, old.t0);
        prop_assert_eq!(new.t1, old.t1);
        prop_assert_eq!(format!("{:?}", new), format!("{:?}", old));
        prop_assert_eq!(hash_of(new), hash_of(old));
        prop_assert_eq!(attempt(|| new.to_bytes()), attempt(|| old.to_bytes()));
        Ok(())
    }

    fn same(new: &New, old: &Old) -> Result<(), TestCaseError> {
        same_block(&new.digest, &old.digest)?;
        prop_assert_eq!(&new.last_block, &old.last_block);
        prop_assert_eq!(&new.path_view, &old.path_view);
        prop_assert_eq!(&new.count_view, &old.count_view);
        prop_assert_eq!(new.hash_array, old.hash_array);
        prop_assert_eq!(new.position, old.position);
        prop_assert_eq!(new.path_position, old.path_position);
        prop_assert_eq!(format!("{:?}", new), format!("{:?}", old));
        prop_assert_eq!(hash_of(new), hash_of(old));
        let new_bytes = new.to_bytes();
        let old_bytes = old.to_bytes();
        prop_assert_eq!(&new_bytes, &old_bytes);
        let crossed_new = attempt(|| New::from_bytes(&old_bytes));
        let crossed_old = attempt(|| Old::from_bytes(&new_bytes));
        prop_assert_eq!(crossed_new.is_some(), crossed_old.is_some());
        if let (Some(crossed_new), Some(crossed_old)) = (crossed_new, crossed_old) {
            prop_assert_eq!(crossed_new.to_bytes(), crossed_old.to_bytes());
            prop_assert_eq!(format!("{:?}", crossed_new), format!("{:?}", crossed_old));
            prop_assert_eq!(&crossed_new == new, &crossed_old == old);
        }
        Ok(())
    }

    #[derive(Clone, Debug)]
    enum Mangle {
        Truncate(usize),
        Set(usize, u8),
        Lengths(usize, usize, usize),
    }

    fn mangle(bytes: &[u8], how: &Mangle) -> Vec<u8> {
        match how {
            Mangle::Truncate(keep) => bytes[..keep % (bytes.len() + 1)].to_vec(),
            Mangle::Set(at, value) => {
                let mut out = bytes.to_vec();
                if !out.is_empty() {
                    let at = at % out.len();
                    out[at] = *value;
                }
                out
            }
            Mangle::Lengths(last_block, path_view, count_view) => {
                let mut out = bytes[..80.min(bytes.len())].to_vec();
                out.resize(80, 7);
                out.extend_from_slice(&(*last_block as u32).to_le_bytes());
                out.extend((0..*last_block).map(|i| (i * 31 + 5) as u8));
                out.extend_from_slice(&(*path_view as u32).to_le_bytes());
                out.extend((0..*path_view).map(|i| (i * 17 + 3) as u8));
                out.extend_from_slice(&(*count_view as u32).to_le_bytes());
                out.extend((0..*count_view * 8).map(|i| (i * 13 + 1) as u8));
                out.extend((0..64).map(|i| (i * 11 + 9) as u8));
                out.extend_from_slice(&((*last_block as i64) % 3 * 32).to_le_bytes());
                out.extend_from_slice(&((*path_view as u32) % 113).to_le_bytes());
                out
            }
        }
    }

    #[derive(Clone, Debug)]
    enum Step {
        Create(Vec<u8>),
        FromBytes(Vec<u8>),
        Mangled(usize, Mangle),
        Next(usize),
        SplitByte(usize, u8),
        SplitShort(usize, i16),
        SplitMany(usize, Vec<u8>),
        Merge(Vec<usize>),
        Clone(usize),
    }

    fn mangling() -> impl Strategy<Value = Mangle> {
        prop_oneof![
            (0usize..400).prop_map(Mangle::Truncate),
            ((0usize..400), any::<u8>()).prop_map(|(at, value)| Mangle::Set(at, value)),
            (
                prop_oneof![Just(128usize), 0usize..200],
                prop_oneof![Just(112usize), 0usize..200],
                prop_oneof![Just(16usize), 0usize..24],
            )
                .prop_map(|(a, b, c)| Mangle::Lengths(a, b, c)),
        ]
    }

    fn step() -> impl Strategy<Value = Step> {
        prop_oneof![
            2 => prop::collection::vec(any::<u8>(), 0..300).prop_map(Step::Create),
            1 => prop::collection::vec(any::<u8>(), 0..260).prop_map(Step::FromBytes),
            2 => ((0usize..64), mangling()).prop_map(|(at, how)| Step::Mangled(at, how)),
            6 => (0usize..64).prop_map(Step::Next),
            5 => ((0usize..64), any::<u8>()).prop_map(|(at, index)| Step::SplitByte(at, index)),
            5 => ((0usize..64), any::<i16>()).prop_map(|(at, index)| Step::SplitShort(at, index)),
            1 => ((0usize..64), prop::collection::vec(any::<u8>(), 100..260))
                .prop_map(|(at, path)| Step::SplitMany(at, path)),
            4 => prop::collection::vec(0usize..64, 2..11).prop_map(Step::Merge),
            1 => (0usize..64).prop_map(Step::Clone),
        ]
    }

    fn made(
        news: &mut Vec<New>,
        olds: &mut Vec<Old>,
        new: Option<New>,
        old: Option<Old>,
    ) -> Result<(), TestCaseError> {
        prop_assert_eq!(new.is_some(), old.is_some());
        if let (Some(new), Some(old)) = (new, old) {
            same(&new, &old)?;
            for (kept_new, kept_old) in news.iter().zip(olds.iter()) {
                prop_assert_eq!(kept_new == &new, kept_old == &old);
            }
            news.push(new);
            olds.push(old);
        }
        Ok(())
    }

    proptest! {
        #![proptest_config(ProptestConfig {
            cases: 384,
            failure_persistence: None,
            ..ProptestConfig::default()
        })]

        #[test]
        fn the_splitter_agrees_with_the_old_implementation(
            seed in prop::collection::vec(any::<u8>(), 0..200),
            steps in prop::collection::vec(step(), 0..48)
        ) {
            let mut news = vec![New::create_from_bytes(&seed)];
            let mut olds = vec![Old::create_from_bytes(&seed)];
            same(&news[0], &olds[0])?;
            for step in steps {
                let size = news.len();
                match step {
                    Step::Create(init) => {
                        let new = attempt(|| New::create_from_bytes(&init));
                        let old = attempt(|| Old::create_from_bytes(&init));
                        made(&mut news, &mut olds, new, old)?;
                    }
                    Step::FromBytes(bytes) => {
                        let new = attempt(|| New::from_bytes(&bytes));
                        let old = attempt(|| Old::from_bytes(&bytes));
                        made(&mut news, &mut olds, new, old)?;
                    }
                    Step::Mangled(at, how) => {
                        let bytes = mangle(&olds[at % size].to_bytes(), &how);
                        let new = attempt(|| New::from_bytes(&bytes));
                        let old = attempt(|| Old::from_bytes(&bytes));
                        made(&mut news, &mut olds, new, old)?;
                    }
                    Step::Next(at) => {
                        let at = at % size;
                        let (kept_new, kept_old) = (news[at].clone(), olds[at].clone());
                        let new = attempt(|| news[at].next());
                        let old = attempt(|| olds[at].next());
                        prop_assert_eq!(&new, &old);
                        if new.is_none() {
                            news[at] = kept_new;
                            olds[at] = kept_old;
                        }
                        same(&news[at], &olds[at])?;
                    }
                    Step::SplitByte(at, index) => {
                        let new = attempt(|| news[at % size].split_byte(index));
                        let old = attempt(|| olds[at % size].split_byte(index));
                        made(&mut news, &mut olds, new, old)?;
                        same(&news[at % size], &olds[at % size])?;
                    }
                    Step::SplitShort(at, index) => {
                        let new = attempt(|| news[at % size].split_short(index));
                        let old = attempt(|| olds[at % size].split_short(index));
                        made(&mut news, &mut olds, new, old)?;
                        same(&news[at % size], &olds[at % size])?;
                    }
                    Step::SplitMany(at, path) => {
                        let new = attempt(|| {
                            path.iter().fold(news[at % size].clone(), |g, &b| g.split_byte(b))
                        });
                        let old = attempt(|| {
                            path.iter().fold(olds[at % size].clone(), |g, &b| g.split_byte(b))
                        });
                        made(&mut news, &mut olds, new, old)?;
                    }
                    Step::Merge(picks) => {
                        let new_children: Vec<New> =
                            picks.iter().map(|at| news[at % size].clone()).collect();
                        let old_children: Vec<Old> =
                            picks.iter().map(|at| olds[at % size].clone()).collect();
                        let new = attempt(|| New::merge(new_children));
                        let old = attempt(|| Old::merge(old_children));
                        made(&mut news, &mut olds, new, old)?;
                    }
                    Step::Clone(at) => {
                        let new = news[at % size].clone();
                        let old = olds[at % size].clone();
                        prop_assert!(new == news[at % size] && old == olds[at % size]);
                        made(&mut news, &mut olds, Some(new), Some(old))?;
                    }
                }
            }
        }

        #[test]
        fn the_block_agrees_with_the_old_implementation(
            fanout in any::<u8>(),
            steps in prop::collection::vec(
                (
                    0u8..8,
                    prop::collection::vec(any::<i8>(), 0..300),
                    0usize..200,
                    0usize..140,
                    0usize..80,
                    any::<[bool; 3]>(),
                    0usize..12,
                ),
                0..24,
            )
        ) {
            let mut new = NewBlock::new_from_fanout(fanout);
            let mut old = OldBlock::new_from_fanout(fanout);
            same_block(&new, &old)?;
            for (kind, msg, offset, out_len, out_offset, flags, length) in steps {
                let (kept_new, kept_old) = (new.clone(), old.clone());
                let mut new_out = vec![0i8; out_len];
                let mut old_out = vec![0i8; out_len];
                let mut new_chain = vec![0i64; length];
                let mut old_chain = vec![0i64; length];
                let (new_done, old_done) = match kind {
                    0 => (
                        attempt(|| new.update(&msg, offset)),
                        attempt(|| old.update(&msg, offset)),
                    ),
                    1 => (
                        attempt(|| new.peek_final_root(&msg, offset, &mut new_out, out_offset)),
                        attempt(|| old.peek_final_root(&msg, offset, &mut old_out, out_offset)),
                    ),
                    2 => (
                        attempt(|| new.finalize_internal(&msg, offset, &mut new_out, out_offset)),
                        attempt(|| old.finalize_internal(&msg, offset, &mut old_out, out_offset)),
                    ),
                    3 => (
                        attempt(|| {
                            new.compress(&msg, offset, &mut new_chain, flags[0], flags[1], flags[2])
                        }),
                        attempt(|| {
                            old.compress(&msg, offset, &mut old_chain, flags[0], flags[1], flags[2])
                        }),
                    ),
                    4 => {
                        let bytes: Vec<u8> = msg.iter().map(|&b| b as u8).collect();
                        let cut = if flags[0] { bytes.len() } else { 80.min(bytes.len()) };
                        let bytes = &bytes[..cut];
                        let made_new = attempt(|| NewBlock::from_bytes(bytes));
                        let made_old = attempt(|| OldBlock::from_bytes(bytes));
                        prop_assert_eq!(made_new.is_some(), made_old.is_some());
                        if let (Some(made_new), Some(made_old)) = (made_new, made_old) {
                            new = made_new;
                            old = made_old;
                        }
                        (Some(()), Some(()))
                    }
                    5 => {
                        new.chain_value.resize(length, 3);
                        old.chain_value.resize(length, 3);
                        (Some(()), Some(()))
                    }
                    6 => {
                        let made_new = attempt(|| NewBlock::new_from_src(new.clone()));
                        let made_old = attempt(|| OldBlock::new_from_src(old.clone()));
                        prop_assert_eq!(made_new.is_some(), made_old.is_some());
                        if let (Some(made_new), Some(made_old)) = (made_new, made_old) {
                            new = made_new;
                            old = made_old;
                        }
                        (Some(()), Some(()))
                    }
                    _ => {
                        new = NewBlock::new_from_fanout(out_len as u8);
                        old = OldBlock::new_from_fanout(out_len as u8);
                        (Some(()), Some(()))
                    }
                };
                prop_assert_eq!(new_done, old_done);
                prop_assert_eq!(&new_out, &old_out);
                prop_assert_eq!(&new_chain, &old_chain);
                if new_done.is_none() {
                    new = kept_new;
                    old = kept_old;
                }
                same_block(&new, &old)?;
            }
        }
    }

    #[test]
    fn a_merge_of_many_children_agrees_with_the_old_implementation() {
        for count in [2usize, 3, 4, 5, 7, 8, 9, 254, 255, 256, 257, 300, 511, 600] {
            let new_root = New::create_from_bytes(b"many");
            let old_root = Old::create_from_bytes(b"many");
            let mut new_children = Vec::new();
            let mut old_children = Vec::new();
            for i in 0..count {
                let mut new = new_root.split_short(i as i16);
                let mut old = old_root.split_short(i as i16);
                if i % 3 == 0 {
                    assert_eq!(new.next(), old.next());
                }
                new_children.push(new);
                old_children.push(old);
            }
            let mut new = New::merge(new_children);
            let mut old = Old::merge(old_children);
            assert_eq!(new.to_bytes(), old.to_bytes(), "merge of {count}");
            assert_eq!(format!("{:?}", new), format!("{:?}", old), "merge of {count}");
            for _ in 0..5 {
                assert_eq!(new.next(), old.next(), "merge of {count}");
            }
            assert_eq!(new.to_bytes(), old.to_bytes(), "merge of {count}");
        }
    }

    #[test]
    fn a_long_path_agrees_with_the_old_implementation() {
        let mut new = New::create_from_bytes(b"path");
        let mut old = Old::create_from_bytes(b"path");
        for i in 0..700usize {
            new = if i % 5 == 0 { new.split_short(i as i16 * 37) } else { new.split_byte(i as u8) };
            old = if i % 5 == 0 { old.split_short(i as i16 * 37) } else { old.split_byte(i as u8) };
            if i % 7 == 0 {
                assert_eq!(new.next(), old.next(), "step {i}");
            }
            assert_eq!(new.to_bytes(), old.to_bytes(), "step {i}");
            assert_eq!(format!("{:?}", new), format!("{:?}", old), "step {i}");
        }
    }
}
