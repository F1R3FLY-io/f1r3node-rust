use std::collections::HashMap;
use std::sync::Mutex;

use models::casper::BlockMessageProto;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use prost::Message;

/// An unsolicited block from a known sender is admitted only below this share
/// of each limit; the rest is reserved for blocks the node asked for.
pub const LOW_WATER_PERCENT: usize = 90;

/// An unsolicited block from an unknown sender is admitted only below this
/// share of the block and byte limits, so new sender keys cannot take the room
/// known senders use.
pub const UNKNOWN_SENDER_PERCENT: usize = 80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PendingBlockLimits {
    pub max_blocks: usize,
    pub max_bytes: usize,
    pub max_per_sender: usize,
}

impl PendingBlockLimits {
    pub fn low_water(limit: usize) -> usize {
        (limit as u128 * LOW_WATER_PERCENT as u128 / 100) as usize
    }

    pub fn unknown_sender_mark(limit: usize) -> usize {
        (limit as u128 * UNKNOWN_SENDER_PERCENT as u128 / 100) as usize
    }
}

impl Default for PendingBlockLimits {
    fn default() -> Self {
        Self {
            max_blocks: 8_192,
            max_bytes: 256 * 1024 * 1024,
            max_per_sender: 2_048,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PendingInsert {
    Accepted,
    SenderLimitReached,
    AreaFull,
    TooLarge,
}

/// Which share of the area a block may use: an unsolicited block from an
/// unknown sender the least, a block the node asked for all of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum PendingClass {
    Unsolicited,
    KnownSender,
    Solicited,
}

/// What the area holds against its limits: blocks, encoded bytes, and blocks
/// per sender (only senders with a block in the area), each counting the room
/// reserved for blocks not yet inserted.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PendingUsage {
    pub limits: PendingBlockLimits,
    pub blocks: usize,
    pub bytes: usize,
    pub by_sender: HashMap<Validator, usize>,
}

struct Entry {
    encoded: Bytes,
    sender: Validator,
}

struct Reservation {
    sender: Validator,
    bytes: usize,
}

fn decode(encoded: &Bytes) -> BlockMessage {
    let proto = BlockMessageProto::decode(encoded.as_ref())
        .expect("the pending area holds only the encoding of a BlockMessage");
    BlockMessage::from_proto(proto)
        .expect("the pending area holds only the encoding of a BlockMessage")
}

struct Inner {
    limits: PendingBlockLimits,
    entries: HashMap<BlockHash, Entry>,
    per_sender: HashMap<Validator, usize>,
    bytes: usize,
    reservations: HashMap<BlockHash, Reservation>,
    reserved_bytes: usize,
}

impl Inner {
    /// Room the area has promised to blocks other than `hash`: blocks, bytes,
    /// and blocks of `sender`.
    fn reserved_for_others(&self, hash: &BlockHash, sender: &Validator) -> (usize, usize, usize) {
        let own = self.reservations.get(hash);
        let blocks = self.reservations.len() - usize::from(own.is_some());
        let bytes = self.reserved_bytes - own.map_or(0, |r| r.bytes);
        let of_sender = self
            .reservations
            .iter()
            .filter(|(reserved, r)| *reserved != hash && r.sender == *sender)
            .count();
        (blocks, bytes, of_sender)
    }

    fn release(&mut self, hash: &BlockHash) -> bool {
        match self.reservations.remove(hash) {
            Some(reservation) => {
                self.reserved_bytes -= reservation.bytes;
                true
            }
            None => false,
        }
    }

    fn remove(&mut self, hash: &BlockHash) -> Option<Entry> {
        let entry = self.entries.remove(hash)?;
        self.bytes -= entry.encoded.len();
        let count = self
            .per_sender
            .get_mut(&entry.sender)
            .expect("every entry is counted under its sender");
        *count -= 1;
        if *count == 0 {
            self.per_sender.remove(&entry.sender);
        }
        Some(entry)
    }
}

/// Blocks held in memory until their sender's authorization is known: bounded
/// storage whose admission depends on the block's class. A block the node
/// asked for is refused only at the hard limits; an unsolicited block from a
/// known sender once the area, or its sender's share, is above the low-water
/// mark; one from an unknown sender once the area is above the unknown-sender
/// mark. Room reserved for a block counts as taken for every other block. The
/// area never evicts: block ingest decides what leaves and what is reserved.
pub struct PendingBlocks {
    inner: Mutex<Inner>,
    #[cfg(test)]
    locks: std::sync::atomic::AtomicUsize,
}

impl PendingBlocks {
    pub fn new(limits: PendingBlockLimits) -> Self {
        Self {
            inner: Mutex::new(Inner {
                limits,
                entries: HashMap::new(),
                per_sender: HashMap::new(),
                bytes: 0,
                reservations: HashMap::new(),
                reserved_bytes: 0,
            }),
            #[cfg(test)]
            locks: std::sync::atomic::AtomicUsize::new(0),
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        #[cfg(test)]
        self.locks.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn limits(&self) -> PendingBlockLimits { self.lock().limits }

    /// New limits apply to later inserts; blocks already held stay.
    pub fn set_limits(&self, limits: PendingBlockLimits) { self.lock().limits = limits; }

    /// Hold `encoded`, the encoding of `block`; the area counts and keeps
    /// exactly these bytes.
    pub fn insert(
        &self,
        block: &BlockMessage,
        encoded: Bytes,
        class: PendingClass,
    ) -> PendingInsert {
        let bytes = encoded.len();
        let mut inner = self.lock();
        let limits = inner.limits;

        if inner.entries.contains_key(&block.block_hash) {
            return PendingInsert::Accepted;
        }
        if bytes > limits.max_bytes {
            return PendingInsert::TooLarge;
        }
        let (max_blocks, max_bytes, max_per_sender) = match class {
            PendingClass::Solicited => (limits.max_blocks, limits.max_bytes, limits.max_per_sender),
            PendingClass::KnownSender => (
                PendingBlockLimits::low_water(limits.max_blocks),
                PendingBlockLimits::low_water(limits.max_bytes),
                PendingBlockLimits::low_water(limits.max_per_sender),
            ),
            PendingClass::Unsolicited => (
                PendingBlockLimits::unknown_sender_mark(limits.max_blocks),
                PendingBlockLimits::unknown_sender_mark(limits.max_bytes),
                PendingBlockLimits::low_water(limits.max_per_sender),
            ),
        };
        let (reserved_blocks, reserved_bytes, reserved_of_sender) =
            inner.reserved_for_others(&block.block_hash, &block.sender);
        // A sender absent from the count holds no block in the area.
        let sender_blocks = inner.per_sender.get(&block.sender).copied().unwrap_or(0);
        if sender_blocks + reserved_of_sender + 1 > max_per_sender {
            return PendingInsert::SenderLimitReached;
        }
        if inner.entries.len() + reserved_blocks + 1 > max_blocks
            || inner.bytes + reserved_bytes + bytes > max_bytes
        {
            return PendingInsert::AreaFull;
        }

        inner.release(&block.block_hash);
        *inner.per_sender.entry(block.sender.clone()).or_insert(0) += 1;
        inner.bytes += bytes;
        inner.entries.insert(block.block_hash.clone(), Entry {
            encoded,
            sender: block.sender.clone(),
        });
        PendingInsert::Accepted
    }

    pub fn get(&self, hash: &BlockHash) -> Option<BlockMessage> {
        Some(decode(&self.get_encoded(hash)?))
    }

    pub fn get_encoded(&self, hash: &BlockHash) -> Option<Bytes> {
        Some(self.lock().entries.get(hash)?.encoded.clone())
    }

    pub fn contains(&self, hash: &BlockHash) -> bool { self.lock().entries.contains_key(hash) }

    /// Keep room for `hash`, a block of `sender` encoding to `bytes`, until it
    /// is inserted or the reservation is released. Every other insert counts
    /// the room as taken.
    pub fn reserve(&self, hash: &BlockHash, sender: &Validator, bytes: usize) {
        let mut inner = self.lock();
        if inner.entries.contains_key(hash) {
            return;
        }
        inner.release(hash);
        inner.reserved_bytes += bytes;
        inner.reservations.insert(hash.clone(), Reservation {
            sender: sender.clone(),
            bytes,
        });
    }

    /// Give up the room kept for `hash`; false when none was kept.
    pub fn release(&self, hash: &BlockHash) -> bool { self.lock().release(hash) }

    pub fn remove(&self, hash: &BlockHash) -> bool { self.lock().remove(hash).is_some() }

    pub fn remove_if(&self, hash: &BlockHash, expected: &BlockMessage) -> bool {
        let mut inner = self.lock();
        let matches = inner
            .entries
            .get(hash)
            .is_some_and(|entry| decode(&entry.encoded) == *expected);
        matches && inner.remove(hash).is_some()
    }

    pub fn len(&self) -> usize { self.lock().entries.len() }

    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub fn bytes(&self) -> usize { self.lock().bytes }

    pub fn usage(&self) -> PendingUsage {
        let inner = self.lock();
        let mut by_sender = inner.per_sender.clone();
        for reservation in inner.reservations.values() {
            *by_sender.entry(reservation.sender.clone()).or_insert(0) += 1;
        }
        PendingUsage {
            limits: inner.limits,
            blocks: inner.entries.len() + inner.reservations.len(),
            bytes: inner.bytes + inner.reserved_bytes,
            by_sender,
        }
    }
}

#[cfg(test)]
mod tests {
    use models::rust::block_implicits::get_random_block_default;

    use super::*;

    fn base() -> &'static BlockMessage {
        static BASE: std::sync::OnceLock<BlockMessage> = std::sync::OnceLock::new();
        BASE.get_or_init(get_random_block_default)
    }

    fn block(hash: u8, sender: u8) -> BlockMessage {
        let mut b = base().clone();
        b.block_hash = Bytes::from(vec![hash; 32]);
        b.sender = Bytes::from(vec![sender; 65]).into();
        b
    }

    fn size() -> usize { block(1, 1).to_proto().encoded_len() }

    fn encode(b: &BlockMessage) -> Bytes { Bytes::from(b.to_proto().encode_to_vec()) }

    fn insert(area: &PendingBlocks, b: &BlockMessage, class: PendingClass) -> PendingInsert {
        area.insert(b, encode(b), class)
    }

    fn limits(max_blocks: usize, max_bytes: usize, max_per_sender: usize) -> PendingBlockLimits {
        PendingBlockLimits {
            max_blocks,
            max_bytes,
            max_per_sender,
        }
    }

    #[test]
    fn remove_if_keeps_a_different_body_held_under_the_same_hash() {
        let area = PendingBlocks::new(PendingBlockLimits::default());
        let held = block(1, 1);
        let mut expected = held.clone();
        expected.seq_num += 1;
        insert(&area, &held, PendingClass::Unsolicited);
        assert!(
            !area.remove_if(&held.block_hash, &expected),
            "a body that differs from the expected one stays"
        );
        assert_eq!(area.get(&held.block_hash), Some(held.clone()));
        assert!(area.remove_if(&held.block_hash, &held));
        assert!(area.is_empty());
        assert_eq!(area.bytes(), 0);
    }

    fn locks_taken_by(
        area: &PendingBlocks,
        call: impl FnOnce(&PendingBlocks) -> bool,
    ) -> (bool, usize) {
        let before = area.locks.load(std::sync::atomic::Ordering::SeqCst);
        let removed = call(area);
        (
            removed,
            area.locks.load(std::sync::atomic::Ordering::SeqCst) - before,
        )
    }

    #[test]
    fn remove_if_compares_and_removes_under_one_lock() {
        let held = block(1, 1);
        let mut other = held.clone();
        other.seq_num += 1;

        let area = PendingBlocks::new(PendingBlockLimits::default());
        insert(&area, &held, PendingClass::Unsolicited);
        let (removed, locks) = locks_taken_by(&area, |a| a.remove_if(&held.block_hash, &held));
        assert!(removed && area.is_empty());
        assert_eq!(
            locks, 1,
            "a matching body is compared and removed under one lock"
        );

        let area = PendingBlocks::new(PendingBlockLimits::default());
        insert(&area, &held, PendingClass::Unsolicited);
        let (removed, locks) = locks_taken_by(&area, |a| a.remove_if(&held.block_hash, &other));
        assert!(!removed);
        assert_eq!(area.get(&held.block_hash), Some(held.clone()));
        assert_eq!(
            locks, 1,
            "a different body is compared under one lock and stays"
        );
    }

    #[test]
    fn inserted_block_is_readable_and_removable() {
        let area = PendingBlocks::new(PendingBlockLimits::default());
        let b = block(1, 1);
        assert_eq!(
            insert(&area, &b, PendingClass::Unsolicited),
            PendingInsert::Accepted
        );
        assert_eq!(area.get(&b.block_hash), Some(b.clone()));
        assert_eq!(area.len(), 1);
        assert!(area.bytes() > 0);
        assert!(area.remove(&b.block_hash));
        assert!(area.is_empty());
        assert_eq!(area.bytes(), 0);
        assert_eq!(area.usage(), PendingUsage::default());
    }

    #[test]
    fn each_class_is_refused_at_its_own_share_of_the_area() {
        let area = PendingBlocks::new(limits(10, usize::MAX, 100));
        for i in 0..8 {
            assert_eq!(
                insert(&area, &block(i, i), PendingClass::Unsolicited),
                PendingInsert::Accepted
            );
        }
        assert_eq!(
            insert(&area, &block(8, 8), PendingClass::Unsolicited),
            PendingInsert::AreaFull
        );
        assert_eq!(
            insert(&area, &block(8, 8), PendingClass::KnownSender),
            PendingInsert::Accepted
        );
        assert_eq!(
            insert(&area, &block(9, 9), PendingClass::KnownSender),
            PendingInsert::AreaFull
        );
        assert_eq!(
            insert(&area, &block(9, 9), PendingClass::Solicited),
            PendingInsert::Accepted
        );
        assert_eq!(
            insert(&area, &block(10, 10), PendingClass::Solicited),
            PendingInsert::AreaFull
        );
        assert_eq!(area.len(), 10, "the area never evicts");
    }

    #[test]
    fn the_byte_marks_reserve_room_for_known_senders_and_requested_blocks() {
        let area = PendingBlocks::new(limits(100, size() * 10, 100));
        for i in 0..8 {
            assert_eq!(
                insert(&area, &block(i, i), PendingClass::Unsolicited),
                PendingInsert::Accepted
            );
        }
        assert_eq!(
            insert(&area, &block(8, 8), PendingClass::Unsolicited),
            PendingInsert::AreaFull
        );
        assert_eq!(
            insert(&area, &block(8, 8), PendingClass::KnownSender),
            PendingInsert::Accepted
        );
        assert_eq!(
            insert(&area, &block(9, 9), PendingClass::Solicited),
            PendingInsert::Accepted
        );
        assert!(area.bytes() <= size() * 10);
    }

    #[test]
    fn a_flood_from_unknown_senders_never_evicts_a_known_sender_block() {
        let area = PendingBlocks::new(limits(20, usize::MAX, 10));
        let known = block(200, 200);
        assert_eq!(
            insert(&area, &known, PendingClass::KnownSender),
            PendingInsert::Accepted
        );
        for i in 0..=150u8 {
            insert(&area, &block(i, i), PendingClass::Unsolicited);
        }
        assert!(area.contains(&known.block_hash));
        assert_eq!(area.len(), PendingBlockLimits::unknown_sender_mark(20));
    }

    #[test]
    fn a_known_sender_block_is_admitted_while_unknown_senders_fill_their_share() {
        let area = PendingBlocks::new(limits(20, usize::MAX, 10));
        for i in 0..=150u8 {
            insert(&area, &block(i, i), PendingClass::Unsolicited);
        }
        assert_eq!(
            insert(&area, &block(200, 200), PendingClass::Unsolicited),
            PendingInsert::AreaFull
        );
        assert_eq!(
            insert(&area, &block(200, 200), PendingClass::KnownSender),
            PendingInsert::Accepted
        );
    }

    #[test]
    fn an_unknown_sender_cannot_displace_known_sender_blocks() {
        let area = PendingBlocks::new(limits(10, usize::MAX, 100));
        for i in 0..9 {
            assert_eq!(
                insert(&area, &block(i, i), PendingClass::KnownSender),
                PendingInsert::Accepted
            );
        }
        assert_eq!(
            insert(&area, &block(9, 9), PendingClass::Unsolicited),
            PendingInsert::AreaFull
        );
        assert!((0..9).all(|i| area.contains(&block(i, i).block_hash)));
    }

    #[test]
    fn a_sender_above_its_low_water_mark_is_refused_unsolicited_blocks_only() {
        let area = PendingBlocks::new(limits(100, usize::MAX, 10));
        for i in 0..9 {
            assert_eq!(
                insert(&area, &block(i, 7), PendingClass::KnownSender),
                PendingInsert::Accepted
            );
        }
        assert_eq!(
            insert(&area, &block(9, 7), PendingClass::KnownSender),
            PendingInsert::SenderLimitReached
        );
        assert_eq!(
            insert(&area, &block(9, 7), PendingClass::Unsolicited),
            PendingInsert::SenderLimitReached
        );
        assert_eq!(
            insert(&area, &block(9, 8), PendingClass::Unsolicited),
            PendingInsert::Accepted
        );
        assert_eq!(
            insert(&area, &block(10, 7), PendingClass::Solicited),
            PendingInsert::Accepted
        );
        assert_eq!(
            insert(&area, &block(11, 7), PendingClass::Solicited),
            PendingInsert::SenderLimitReached
        );
        assert_eq!(area.usage().by_sender.get(&block(0, 7).sender), Some(&10));
    }

    #[test]
    fn a_block_larger_than_the_area_is_too_large() {
        assert_eq!(
            insert(
                &PendingBlocks::new(limits(100, size() - 1, 100)),
                &block(1, 1),
                PendingClass::Solicited
            ),
            PendingInsert::TooLarge
        );
    }

    #[test]
    fn shrinking_the_limits_keeps_held_blocks_and_refuses_new_ones() {
        let area = PendingBlocks::new(limits(10, usize::MAX, 10));
        insert(&area, &block(1, 1), PendingClass::Solicited);
        insert(&area, &block(2, 2), PendingClass::Unsolicited);
        area.set_limits(limits(1, usize::MAX, 10));
        assert_eq!(area.len(), 2);
        assert_eq!(
            insert(&area, &block(3, 3), PendingClass::Solicited),
            PendingInsert::AreaFull
        );
        assert_eq!(area.limits().max_blocks, 1);
    }

    #[test]
    fn a_sender_above_a_lowered_cap_is_refused_even_a_requested_block() {
        let area = PendingBlocks::new(limits(10, usize::MAX, 10));
        insert(&area, &block(1, 1), PendingClass::Solicited);
        insert(&area, &block(2, 1), PendingClass::Solicited);
        area.set_limits(limits(10, usize::MAX, 1));
        assert_eq!(
            insert(&area, &block(3, 1), PendingClass::Solicited),
            PendingInsert::SenderLimitReached
        );
        assert_eq!(
            insert(&area, &block(4, 2), PendingClass::Solicited),
            PendingInsert::Accepted
        );
        assert_eq!(area.len(), 3);
    }

    #[test]
    fn a_duplicate_insert_is_accepted_without_a_second_entry() {
        let area = PendingBlocks::new(limits(10, usize::MAX, 10));
        insert(&area, &block(1, 1), PendingClass::Unsolicited);
        assert_eq!(
            insert(&area, &block(1, 1), PendingClass::Solicited),
            PendingInsert::Accepted
        );
        assert_eq!(area.len(), 1);
        assert_eq!(area.bytes(), size());
    }

    #[test]
    fn the_byte_count_is_the_encoded_size_that_the_area_holds() {
        use models::rust::casper::protocol::casper_message::Justification;

        let mut big = block(1, 1);
        big.justifications = (0..10_000u32)
            .map(|i| Justification {
                validator: Bytes::from(vec![1u8; 65]).into(),
                latest_block_hash: Bytes::copy_from_slice(&[i.to_be_bytes(); 8].concat()),
            })
            .collect();
        let encoded = encode(&big);
        let area = PendingBlocks::new(PendingBlockLimits::default());

        insert(&area, &big, PendingClass::Unsolicited);

        assert_eq!(area.bytes(), encoded.len());
        assert_eq!(area.usage().bytes, encoded.len());
        assert_eq!(area.get_encoded(&big.block_hash), Some(encoded));
        assert_eq!(area.get(&big.block_hash), Some(big));
    }

    #[test]
    fn room_reserved_for_a_block_is_refused_to_others_and_taken_by_it() {
        let area = PendingBlocks::new(limits(1, usize::MAX, 10));
        let (kept, other) = (block(1, 1), block(2, 2));
        area.reserve(&kept.block_hash, &kept.sender, size());
        assert_eq!(area.usage().blocks, 1);
        assert_eq!(
            insert(&area, &other, PendingClass::Solicited),
            PendingInsert::AreaFull
        );
        assert_eq!(
            insert(&area, &kept, PendingClass::Solicited),
            PendingInsert::Accepted
        );
        assert_eq!(
            area.usage().blocks,
            1,
            "the insert took its own reservation"
        );
        assert!(!area.release(&kept.block_hash));
    }

    #[test]
    fn a_released_reservation_frees_its_room() {
        let area = PendingBlocks::new(limits(1, usize::MAX, 10));
        let (kept, other) = (block(1, 1), block(2, 2));
        area.reserve(&kept.block_hash, &kept.sender, size());
        assert!(area.release(&kept.block_hash));
        assert_eq!(area.usage(), PendingUsage {
            limits: limits(1, usize::MAX, 10),
            ..PendingUsage::default()
        });
        assert_eq!(
            insert(&area, &other, PendingClass::Solicited),
            PendingInsert::Accepted
        );
    }

    #[test]
    fn room_reserved_for_a_sender_counts_against_its_share() {
        let area = PendingBlocks::new(limits(10, usize::MAX, 1));
        let kept = block(1, 7);
        area.reserve(&kept.block_hash, &kept.sender, size());
        assert_eq!(
            insert(&area, &block(2, 7), PendingClass::Solicited),
            PendingInsert::SenderLimitReached
        );
        assert_eq!(
            insert(&area, &block(3, 8), PendingClass::Solicited),
            PendingInsert::Accepted
        );
        assert_eq!(
            insert(&area, &kept, PendingClass::Solicited),
            PendingInsert::Accepted
        );
    }
}
