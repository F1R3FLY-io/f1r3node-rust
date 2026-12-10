//! Two blocks of one validator stand on different lines when a recovery lies
//! above the block where their chains meet on exactly one side: the side with
//! the recovery is the validator's chain, the other its stale history.
//!
//! A block counts as a recovery when it carries a recovery statement, whether
//! or not the recovery is valid: that is in the block itself, so every node
//! decides alike whatever it holds and in whichever order it received it. An
//! invalid recovery makes its block invalid, which validation judges apart.

use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use shared::rust::store::key_value_store::KvStoreError;

use super::recovery_commitment_index::RecoveryCommitmentIndex;

fn carries_recovery(block: &BlockMessage) -> bool {
    block
        .body
        .statements
        .iter()
        .any(|statement| matches!(statement, Statement::Recovery { .. }))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    First,
    Second,
}

/// One block of the two compared, and what is needed to walk below it.
#[derive(Clone)]
pub struct ChainEnd {
    hash: BlockHash,
    block_number: i64,
    seq_num: i32,
    self_parent: Option<BlockHash>,
    recovery: Recovery,
}

/// Whether a block carries a recovery: known from the body of a block not yet
/// held, read from the statement index for a held one.
#[derive(Clone, Copy)]
enum Recovery {
    Carried(bool),
    Indexed,
}

impl ChainEnd {
    /// `block`, not held yet.
    pub fn arriving(block: &BlockMessage) -> Self {
        Self {
            hash: block.block_hash.clone(),
            block_number: block.body.state.block_number,
            seq_num: block.seq_num,
            self_parent: block
                .justifications
                .iter()
                .find(|justification| justification.validator == block.sender)
                .map(|justification| justification.latest_block_hash.clone()),
            recovery: Recovery::Carried(carries_recovery(block)),
        }
    }

    /// A held block, an equivocation included.
    pub fn held(metadata: &BlockMetadata) -> Self {
        Self {
            hash: metadata.block_hash.clone(),
            block_number: metadata.block_number,
            seq_num: metadata.sequence_number,
            self_parent: metadata
                .justifications
                .iter()
                .find(|justification| justification.validator == metadata.sender)
                .map(|justification| justification.latest_block_hash.clone()),
            recovery: Recovery::Indexed,
        }
    }

    fn recovers(&self, index: &RecoveryCommitmentIndex) -> Result<bool, KvStoreError> {
        match self.recovery {
            Recovery::Carried(carried) => Ok(carried),
            Recovery::Indexed => Ok(index
                .commitments_of(self.block_number, &self.hash)?
                .iter()
                .any(|statement| matches!(statement, Statement::Recovery { .. }))),
        }
    }
}

/// Of `held`, the sender's blocks at `block`'s sequence number, the one on
/// `block`'s line with the lowest hash: the block that makes `block` an
/// equivocation.
pub fn twin_of(
    block: &BlockMessage,
    held: Vec<BlockHash>,
    lookup: impl Fn(&BlockHash) -> Result<Option<BlockMetadata>, KvStoreError>,
    index: &RecoveryCommitmentIndex,
) -> Result<Option<BlockHash>, KvStoreError> {
    let mut twins = Vec::new();
    for hash in held.into_iter().filter(|hash| *hash != block.block_hash) {
        let metadata = lookup(&hash)?.ok_or_else(|| {
            KvStoreError::KeyNotFound(format!(
                "block {} is held at a sequence number without metadata",
                hex::encode(&hash)
            ))
        })?;
        let lines = recovered_side(
            ChainEnd::arriving(block),
            ChainEnd::held(&metadata),
            &lookup,
            index,
        )?;
        if lines.is_none() {
            twins.push(hash);
        }
    }
    Ok(twins.into_iter().min())
}

/// The side whose chain alone holds a recovery above the block where the two
/// chains meet, or `None` when both or neither do. The walk stops where a
/// chain leaves the held blocks.
pub fn recovered_side(
    first: ChainEnd,
    second: ChainEnd,
    lookup: impl Fn(&BlockHash) -> Result<Option<BlockMetadata>, KvStoreError>,
    index: &RecoveryCommitmentIndex,
) -> Result<Option<Side>, KvStoreError> {
    let mut ends = [first, second];
    let mut recovered = [false, false];
    'walk: while ends[0].hash != ends[1].hash {
        let stepping: &[usize] = match ends[0].seq_num.cmp(&ends[1].seq_num) {
            std::cmp::Ordering::Greater => &[0],
            std::cmp::Ordering::Less => &[1],
            std::cmp::Ordering::Equal => &[0, 1],
        };
        for &side in stepping {
            recovered[side] |= ends[side].recovers(index)?;
            let Some(parent) = ends[side].self_parent.clone() else {
                break 'walk;
            };
            if parent == ends[1 - side].hash {
                ends[side] = ends[1 - side].clone();
                continue;
            }
            let Some(metadata) = lookup(&parent)? else {
                break 'walk;
            };
            let below = ChainEnd::held(&metadata);
            if below.seq_num >= ends[side].seq_num {
                break 'walk;
            }
            ends[side] = below;
        }
    }
    Ok(match recovered {
        [true, false] => Some(Side::First),
        [false, true] => Some(Side::Second),
        _ => None,
    })
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::Justification;
    use prost::bytes::Bytes;

    use super::*;

    struct Held {
        blocks: HashMap<BlockHash, BlockMetadata>,
        index: RecoveryCommitmentIndex,
    }

    impl Held {
        fn hold(&mut self, block: &BlockMessage, invalid: bool) {
            self.index.record(block).unwrap();
            self.blocks.insert(
                block.block_hash.clone(),
                BlockMetadata::from_block(block, invalid.then(Bytes::new), None, None),
            );
        }

        fn side(&self, first: &BlockMessage, second: &BlockMessage) -> Option<Side> {
            recovered_side(
                ChainEnd::held(&self.blocks[&first.block_hash]),
                ChainEnd::held(&self.blocks[&second.block_hash]),
                |hash| Ok(self.blocks.get(hash).cloned()),
                &self.index,
            )
            .unwrap()
        }
    }

    fn block(id: u8, seq_num: i32, parent: Option<&BlockMessage>, recovers: bool) -> BlockMessage {
        let sender = Bytes::from_static(&[1; 65]);
        let mut block = get_random_block_default();
        block.block_hash = Bytes::from(vec![id; 32]);
        block.sender = sender.clone();
        block.seq_num = seq_num;
        block.body.state.block_number = i64::from(seq_num);
        block.justifications = parent
            .map(|parent| {
                vec![Justification {
                    validator: sender,
                    latest_block_hash: parent.block_hash.clone(),
                }]
            })
            .unwrap_or_default();
        block.body.statements = if recovers {
            vec![Statement::Recovery {
                recovery_id: Bytes::from_static(&[7; 32]),
                recovered_to: parent
                    .map(|parent| parent.block_hash.clone())
                    .unwrap_or_default(),
                unheard: Vec::new(),
            }]
        } else {
            Vec::new()
        };
        block
    }

    /// b1 <- b2, the recovery point; the stale line b2 <- x3 <- x4; the
    /// recovery b2 <- r3 <- r4; a twin recovery t3 and a recovery q3 held as
    /// an equivocation, both on b2.
    #[test]
    fn a_recovery_separates_its_line_from_the_stale_one_and_from_nothing_else() {
        let b1 = block(1, 1, None, false);
        let b2 = block(2, 2, Some(&b1), false);
        let x3 = block(3, 3, Some(&b2), false);
        let x4 = block(4, 4, Some(&x3), false);
        let r3 = block(5, 3, Some(&b2), true);
        let r4 = block(6, 4, Some(&r3), false);
        let t3 = block(7, 3, Some(&b2), true);
        let q3 = block(8, 3, Some(&b2), true);
        let mut held = Held {
            blocks: HashMap::new(),
            index: RecoveryCommitmentIndex::in_memory(),
        };
        for block in [&b1, &b2, &x3, &x4, &r3, &r4, &t3] {
            held.hold(block, false);
        }
        held.hold(&q3, true);

        assert_eq!(held.side(&r3, &x3), Some(Side::First), "n+1");
        assert_eq!(held.side(&x3, &r3), Some(Side::Second), "n+1, reversed");
        assert_eq!(held.side(&x4, &r3), Some(Side::Second), "n+2 against n+1");
        assert_eq!(
            held.side(&r4, &x4),
            Some(Side::First),
            "descendant against n+2"
        );
        assert_eq!(held.side(&r3, &b2), Some(Side::First), "the recovery point");
        assert_eq!(held.side(&r4, &r3), None, "one line");
        assert_eq!(held.side(&x4, &b1), None, "the stale line's ancestry");
        assert_eq!(held.side(&r3, &t3), None, "twin recoveries");
        assert_eq!(
            held.side(&x3, &q3),
            Some(Side::Second),
            "a recovery held as an equivocation separates like any other"
        );

        let lookup = |hash: &BlockHash| Ok(held.blocks.get(hash).cloned());
        let at_three = vec![
            x3.block_hash.clone(),
            r3.block_hash.clone(),
            t3.block_hash.clone(),
        ];
        assert_eq!(
            twin_of(&x3, at_three.clone(), lookup, &held.index).unwrap(),
            None,
            "the stale block twins no recovery"
        );
        assert_eq!(
            twin_of(&r3, at_three.clone(), lookup, &held.index).unwrap(),
            Some(t3.block_hash.clone()),
            "a recovery twins another recovery, not the stale block"
        );
        assert_eq!(
            twin_of(&q3, at_three, lookup, &held.index).unwrap(),
            Some(r3.block_hash.clone()),
            "a recovery held as an equivocation twins the recoveries, not the stale block"
        );
    }
}
