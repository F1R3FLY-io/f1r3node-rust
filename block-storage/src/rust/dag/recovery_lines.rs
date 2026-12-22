//! Two blocks of one validator stand on different lines when the two blocks
//! where their chains part, the first above the block they share, carry
//! different recoveries: one a recovery and the other none, or recoveries
//! with different recovery ids. The line of the recovery is the validator's
//! chain, the other its stale history; of two recoveries, the one with the
//! higher block number is the later.
//!
//! Two valid recoveries with different ids at one sequence number share an
//! honest committer, which commits to the second only once its first
//! commitment lapsed unanswered: the first recovery never reached it, so it is
//! stale history like any block a quorum never saw.
//!
//! A block counts as a recovery when it carries a recovery statement, whether
//! or not the recovery is valid: that is in the block itself, so every node
//! decides alike whatever it holds and in whichever order it received it, and
//! slash authorization judges the same pair by the same rule. An invalid
//! recovery makes its block invalid, which validation judges apart.

use models::rust::block_hash::BlockHash;
use models::rust::block_metadata::BlockMetadata;
use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use prost::bytes::Bytes;
use shared::rust::store::key_value_store::{KvStoreError, MissingBlockContext};

use super::recovery_commitment_index::RecoveryCommitmentIndex;

/// The id of the recovery among `statements`, if they carry one.
pub fn recovery_id_of(statements: &[Statement]) -> Option<&Bytes> {
    statements.iter().find_map(|statement| match statement {
        Statement::Recovery { recovery_id, .. } => Some(recovery_id),
        Statement::CommitteeHandoff { .. }
        | Statement::RecoveryCommitment { .. }
        | Statement::Vote { .. } => None,
    })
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

/// The recovery a block carries: known from the body of a block not yet held,
/// read from the statement index for a held one.
#[derive(Clone)]
enum Recovery {
    Carried(Option<Bytes>),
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
            recovery: Recovery::Carried(recovery_id_of(&block.body.statements).cloned()),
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

    pub fn hash(&self) -> &BlockHash { &self.hash }

    /// The id of the recovery this block carries, if it carries one.
    pub fn recovery(&self, index: &RecoveryCommitmentIndex) -> Result<Option<Bytes>, KvStoreError> {
        match &self.recovery {
            Recovery::Carried(carried) => Ok(carried.clone()),
            Recovery::Indexed => {
                Ok(recovery_id_of(&index.commitments_of(self.block_number, &self.hash)?).cloned())
            }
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

/// Whether `block` takes its sender's latest-message slot from `slot`. A
/// block on a recovery the slot's chain lacks takes it, a block lacking a
/// recovery the slot's chain holds never does, and otherwise the higher
/// sequence number does.
pub fn takes_slot(
    block: &BlockMessage,
    slot: &BlockMetadata,
    lookup: impl Fn(&BlockHash) -> Result<Option<BlockMetadata>, KvStoreError>,
    index: &RecoveryCommitmentIndex,
) -> Result<bool, KvStoreError> {
    if slot.sender != block.sender {
        return Ok(block.seq_num >= slot.sequence_number);
    }
    Ok(
        match recovered_side(
            ChainEnd::arriving(block),
            ChainEnd::held(slot),
            lookup,
            index,
        )? {
            Some(Side::First) => true,
            Some(Side::Second) => false,
            None => block.seq_num >= slot.sequence_number,
        },
    )
}

/// The blocks each of two blocks of one validator steps past, top first, down
/// to the block where their chains meet; a side is empty when the other block
/// is in its chain. `None` when a chain begins or its sequence numbers do not
/// fall before the chains meet. A previous block this node does not hold is a
/// missing block: the chains may part below it, which only it can show.
pub fn walk_to_meeting(
    first: ChainEnd,
    second: ChainEnd,
    lookup: impl Fn(&BlockHash) -> Result<Option<BlockMetadata>, KvStoreError>,
) -> Result<Option<[Vec<ChainEnd>; 2]>, KvStoreError> {
    let mut ends = [first, second];
    let mut steps: [Vec<ChainEnd>; 2] = [Vec::new(), Vec::new()];
    while ends[0].hash != ends[1].hash {
        let stepping: &[usize] = match ends[0].seq_num.cmp(&ends[1].seq_num) {
            std::cmp::Ordering::Greater => &[0],
            std::cmp::Ordering::Less => &[1],
            std::cmp::Ordering::Equal => &[0, 1],
        };
        // Two blocks naming one previous block meet there, whether or not
        // this node holds it.
        if stepping.len() == 2
            && ends[0].self_parent.is_some()
            && ends[0].self_parent == ends[1].self_parent
        {
            let [first, second] = ends;
            steps[0].push(first);
            steps[1].push(second);
            return Ok(Some(steps));
        }
        for &side in stepping {
            let Some(parent) = ends[side].self_parent.clone() else {
                return Ok(None);
            };
            let below = if parent == ends[1 - side].hash {
                ends[1 - side].clone()
            } else {
                let Some(metadata) = lookup(&parent)? else {
                    return Err(KvStoreError::MissingBlock {
                        hash: parent,
                        context: MissingBlockContext::new("recovery line walk"),
                    });
                };
                let below = ChainEnd::held(&metadata);
                if below.seq_num >= ends[side].seq_num {
                    return Ok(None);
                }
                below
            };
            steps[side].push(std::mem::replace(&mut ends[side], below));
        }
    }
    Ok(Some(steps))
}

/// Of the two blocks where a validator's chains part, each with the id of
/// the recovery it carries, its block number and its hash, the side of the
/// later line when they stand on different lines.
pub fn later_line(
    first: (Option<&Bytes>, i64, &[u8]),
    second: (Option<&Bytes>, i64, &[u8]),
) -> Option<Side> {
    match (first.0, second.0) {
        (first_id, second_id) if first_id == second_id => None,
        (Some(_), None) => Some(Side::First),
        (None, Some(_)) => Some(Side::Second),
        _ if (first.1, first.2) > (second.1, second.2) => Some(Side::First),
        _ => Some(Side::Second),
    }
}

/// The side of the validator's later line when the two blocks stand on
/// different lines; `None` when they stand on one, when one is in the
/// other's chain, or when a chain begins before they meet. A previous block
/// not held on the way down is a missing block, as [`walk_to_meeting`]
/// reports it.
pub fn recovered_side(
    first: ChainEnd,
    second: ChainEnd,
    lookup: impl Fn(&BlockHash) -> Result<Option<BlockMetadata>, KvStoreError>,
    index: &RecoveryCommitmentIndex,
) -> Result<Option<Side>, KvStoreError> {
    let Some([first_steps, second_steps]) = walk_to_meeting(first, second, lookup)? else {
        return Ok(None);
    };
    let (Some(first), Some(second)) = (first_steps.last(), second_steps.last()) else {
        return Ok(None);
    };
    let (first_id, second_id) = (first.recovery(index)?, second.recovery(index)?);
    Ok(later_line(
        (first_id.as_ref(), first.block_number, &first.hash),
        (second_id.as_ref(), second.block_number, &second.hash),
    ))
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
        recovering(
            id,
            seq_num,
            parent,
            recovers.then_some(7),
            i64::from(seq_num),
        )
    }

    /// A block carrying the recovery `recovery`, if any, at `block_number`.
    fn recovering(
        id: u8,
        seq_num: i32,
        parent: Option<&BlockMessage>,
        recovery: Option<u8>,
        block_number: i64,
    ) -> BlockMessage {
        let sender = Bytes::from_static(&[1; 65]);
        let mut block = get_random_block_default();
        block.block_hash = Bytes::from(vec![id; 32]);
        block.sender = sender.clone();
        block.seq_num = seq_num;
        block.body.state.block_number = block_number;
        block.justifications = parent
            .map(|parent| {
                vec![Justification {
                    validator: sender,
                    latest_block_hash: parent.block_hash.clone(),
                }]
            })
            .unwrap_or_default();
        block.body.statements = if let Some(recovery) = recovery {
            vec![Statement::Recovery {
                recovery_id: Bytes::from(vec![recovery; 32]),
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
    /// an equivocation, both on b2; a block y4 on the stale line carrying a
    /// recovery; a later recovery s3 on b2 with another recovery id.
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
        let y4 = block(9, 4, Some(&x3), true);
        let s3 = recovering(10, 3, Some(&b2), Some(9), 40);
        let mut held = Held {
            blocks: HashMap::new(),
            index: RecoveryCommitmentIndex::in_memory(),
        };
        for block in [&b1, &b2, &x3, &x4, &r3, &r4, &t3, &s3] {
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
        assert_eq!(
            held.side(&r3, &b2),
            None,
            "the recovery point is in its chain"
        );
        assert_eq!(held.side(&r4, &r3), None, "one line");
        assert_eq!(held.side(&s3, &r3), Some(Side::First), "the later recovery");
        assert_eq!(
            held.side(&r4, &s3),
            Some(Side::Second),
            "the later recovery's line"
        );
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
            twin_of(&q3, at_three.clone(), lookup, &held.index).unwrap(),
            Some(r3.block_hash.clone()),
            "a recovery held as an equivocation twins the recoveries, not the stale block"
        );
        assert_eq!(
            twin_of(&s3, at_three, lookup, &held.index).unwrap(),
            None,
            "a recovery with another id twins none of them"
        );
        assert_eq!(
            twin_of(
                &y4,
                vec![x4.block_hash.clone(), r4.block_hash.clone()],
                lookup,
                &held.index
            )
            .unwrap(),
            None,
            "a recovery on the stale line twins neither line: it is judged as a recovery"
        );
    }

    /// The recovery's r5 takes the latest-message slot from the stale x4 on a
    /// node that holds both chains down to b2; a node holding only x4 and r5
    /// asks for the block below r5 instead of comparing sequence numbers.
    #[test]
    fn the_latest_message_slot_is_decided_where_the_lines_part_or_asked_for() {
        let b1 = block(1, 1, None, false);
        let b2 = block(2, 2, Some(&b1), false);
        let x3 = block(3, 3, Some(&b2), false);
        let x4 = block(4, 4, Some(&x3), false);
        let r3 = block(5, 3, Some(&b2), true);
        let r4 = block(6, 4, Some(&r3), false);
        let r5 = block(7, 5, Some(&r4), false);
        let mut full = Held {
            blocks: HashMap::new(),
            index: RecoveryCommitmentIndex::in_memory(),
        };
        for block in [&b1, &b2, &x3, &x4, &r3, &r4] {
            full.hold(block, false);
        }
        let slot = full.blocks[&x4.block_hash].clone();
        assert!(takes_slot(
            &r5,
            &slot,
            |hash| Ok(full.blocks.get(hash).cloned()),
            &full.index
        )
        .unwrap());

        let mut window = Held {
            blocks: HashMap::new(),
            index: RecoveryCommitmentIndex::in_memory(),
        };
        window.hold(&x4, false);
        match takes_slot(
            &r5,
            &slot,
            |hash| Ok(window.blocks.get(hash).cloned()),
            &window.index,
        ) {
            Err(KvStoreError::MissingBlock { hash, .. }) => assert_eq!(hash, r4.block_hash),
            other => panic!("the window node must ask for a block, not compare: {other:?}"),
        }
    }

    /// A node holding only x4 and r4 cannot see that their lines part at r3:
    /// it asks for the previous block it lacks instead of naming a twin.
    #[test]
    fn lines_parting_below_the_held_blocks_ask_for_the_block_below() {
        let b1 = block(1, 1, None, false);
        let b2 = block(2, 2, Some(&b1), false);
        let x3 = block(3, 3, Some(&b2), false);
        let x4 = block(4, 4, Some(&x3), false);
        let r3 = block(5, 3, Some(&b2), true);
        let r4 = block(6, 4, Some(&r3), false);
        let mut full = Held {
            blocks: HashMap::new(),
            index: RecoveryCommitmentIndex::in_memory(),
        };
        for block in [&b1, &b2, &x3, &x4, &r3, &r4] {
            full.hold(block, false);
        }
        let mut window = Held {
            blocks: HashMap::new(),
            index: RecoveryCommitmentIndex::in_memory(),
        };
        for block in [&x4, &r4] {
            window.hold(block, false);
        }
        let at_four = vec![x4.block_hash.clone(), r4.block_hash.clone()];
        assert_eq!(
            twin_of(
                &r4,
                at_four.clone(),
                |hash| Ok(full.blocks.get(hash).cloned()),
                &full.index,
            )
            .unwrap(),
            None,
            "two lines on the node holding both down to b2"
        );
        match twin_of(
            &r4,
            at_four,
            |hash| Ok(window.blocks.get(hash).cloned()),
            &window.index,
        ) {
            Err(KvStoreError::MissingBlock { hash, .. }) => {
                assert_eq!(hash, r3.block_hash, "the first previous block not held")
            }
            other => panic!("the window node must ask for a block, not judge: {other:?}"),
        }
    }
}
