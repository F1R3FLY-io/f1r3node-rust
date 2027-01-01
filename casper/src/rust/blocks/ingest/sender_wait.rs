use std::collections::{HashMap, VecDeque};

use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::identifier::ValidatorId;
use parking_lot::Mutex;
use prost::bytes::Bytes;

pub const MAX_BLOCKS_WAITING_FOR_SENDER_KEYS: usize = 64;
pub const MAX_BLOCKS_WAITING_FOR_ONE_SENDER: usize = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Held,
    AlreadyHeld,
    HeldAndDropped { dropped: usize },
}

#[derive(Debug, Default)]
struct Waiting {
    by_sender: HashMap<Bytes, VecDeque<BlockMessage>>,
    order: VecDeque<(Bytes, BlockHash)>,
}

impl Waiting {
    fn remove(&mut self, sender: &Bytes, hash: &BlockHash) -> bool {
        let Some(blocks) = self.by_sender.get_mut(sender) else {
            return false;
        };
        let before = blocks.len();
        blocks.retain(|block| &block.block_hash != hash);
        let removed = blocks.len() != before;
        if blocks.is_empty() {
            self.by_sender.remove(sender);
        }
        removed
    }
}

#[derive(Debug)]
pub struct SenderWaitList {
    max_total: usize,
    max_per_sender: usize,
    waiting: Mutex<Waiting>,
}

impl SenderWaitList {
    pub fn new(max_total: usize, max_per_sender: usize) -> Self {
        SenderWaitList {
            max_total,
            max_per_sender,
            waiting: Mutex::new(Waiting::default()),
        }
    }

    pub fn len(&self) -> usize { self.waiting.lock().order.len() }

    pub fn is_empty(&self) -> bool { self.len() == 0 }

    pub fn hold(&self, block: BlockMessage) -> Hold {
        let sender: Bytes = block.sender.clone().into();
        let hash = block.block_hash.clone();
        let mut waiting = self.waiting.lock();
        if waiting
            .by_sender
            .get(&sender)
            .is_some_and(|blocks| blocks.iter().any(|held| held.block_hash == hash))
        {
            return Hold::AlreadyHeld;
        }

        let mut dropped = 0;
        let oldest_of_sender = waiting.by_sender.get(&sender).and_then(|blocks| {
            (blocks.len() >= self.max_per_sender)
                .then(|| blocks.front().map(|block| block.block_hash.clone()))
                .flatten()
        });
        if let Some(oldest) = oldest_of_sender {
            waiting.remove(&sender, &oldest);
            waiting
                .order
                .retain(|(held_sender, held_hash)| !(held_sender == &sender && held_hash == &oldest));
            dropped += 1;
        }
        while waiting.order.len() >= self.max_total {
            let Some((oldest_sender, oldest_hash)) = waiting.order.pop_front() else {
                break;
            };
            waiting.remove(&oldest_sender, &oldest_hash);
            dropped += 1;
        }

        waiting.order.push_back((sender.clone(), hash));
        waiting.by_sender.entry(sender).or_default().push_back(block);
        if dropped == 0 {
            Hold::Held
        } else {
            Hold::HeldAndDropped { dropped }
        }
    }

    pub fn release(&self, sender: &ValidatorId) -> Vec<BlockMessage> {
        let sender: Bytes = sender.clone().into();
        let mut waiting = self.waiting.lock();
        let Some(blocks) = waiting.by_sender.remove(&sender) else {
            return Vec::new();
        };
        waiting.order.retain(|(held_sender, _)| held_sender != &sender);
        blocks.into_iter().collect()
    }
}

impl Default for SenderWaitList {
    fn default() -> Self {
        SenderWaitList::new(
            MAX_BLOCKS_WAITING_FOR_SENDER_KEYS,
            MAX_BLOCKS_WAITING_FOR_ONE_SENDER,
        )
    }
}

#[cfg(test)]
mod tests {
    use models::rust::block_implicits::get_random_block_default;

    use super::*;

    fn block(sender: u8, hash: u8) -> BlockMessage {
        let mut block = get_random_block_default();
        block.sender = Bytes::from(vec![sender; 48]).into();
        block.block_hash = Bytes::from(vec![hash; 32]);
        block
    }

    fn sender(byte: u8) -> ValidatorId { Bytes::from(vec![byte; 48]).into() }

    fn hashes(blocks: &[BlockMessage]) -> Vec<u8> {
        blocks.iter().map(|block| block.block_hash[0]).collect()
    }

    #[test]
    fn held_blocks_are_released_for_their_sender_in_the_order_of_arrival() {
        let list = SenderWaitList::new(8, 4);
        assert!(list.is_empty());
        assert_eq!(list.hold(block(1, 10)), Hold::Held);
        assert_eq!(list.hold(block(2, 20)), Hold::Held);
        assert_eq!(list.hold(block(1, 11)), Hold::Held);
        assert_eq!(list.len(), 3);

        assert_eq!(hashes(&list.release(&sender(1))), vec![10, 11]);
        assert_eq!(list.len(), 1);
        assert!(list.release(&sender(1)).is_empty());
        assert!(list.release(&sender(3)).is_empty());
        assert_eq!(hashes(&list.release(&sender(2))), vec![20]);
        assert!(list.is_empty());
    }

    #[test]
    fn a_block_is_held_one_time() {
        let list = SenderWaitList::new(8, 4);
        assert_eq!(list.hold(block(1, 10)), Hold::Held);
        assert_eq!(list.hold(block(1, 10)), Hold::AlreadyHeld);
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn one_sender_holds_at_most_its_limit_and_loses_its_oldest_block() {
        let list = SenderWaitList::new(8, 2);
        assert_eq!(list.hold(block(1, 10)), Hold::Held);
        assert_eq!(list.hold(block(1, 11)), Hold::Held);
        assert_eq!(list.hold(block(2, 20)), Hold::Held);
        assert_eq!(list.hold(block(1, 12)), Hold::HeldAndDropped { dropped: 1 });
        assert_eq!(list.len(), 3);
        assert_eq!(hashes(&list.release(&sender(1))), vec![11, 12]);
        assert_eq!(hashes(&list.release(&sender(2))), vec![20]);
    }

    #[test]
    fn the_list_holds_at_most_its_limit_and_loses_the_oldest_block_of_all() {
        let list = SenderWaitList::new(3, 4);
        assert_eq!(list.hold(block(1, 10)), Hold::Held);
        assert_eq!(list.hold(block(2, 20)), Hold::Held);
        assert_eq!(list.hold(block(3, 30)), Hold::Held);
        assert_eq!(list.hold(block(4, 40)), Hold::HeldAndDropped { dropped: 1 });
        assert_eq!(list.len(), 3);
        assert!(list.release(&sender(1)).is_empty());
        assert_eq!(hashes(&list.release(&sender(2))), vec![20]);
        assert_eq!(hashes(&list.release(&sender(4))), vec![40]);
        assert_eq!(list.len(), 1);
    }

    #[test]
    fn the_default_limits_are_the_declared_constants() {
        let list = SenderWaitList::default();
        for hash in 0..=MAX_BLOCKS_WAITING_FOR_SENDER_KEYS as u8 {
            list.hold(block(hash, hash));
        }
        assert_eq!(list.len(), MAX_BLOCKS_WAITING_FOR_SENDER_KEYS);
    }
}
