//! The statements each block carries that a node reads from blocks other than
//! the one it judges, kept apart from block bodies so a pruned body does not
//! hide them: the recovery commitments a block must restate are read from its
//! sender's previous block and a validator's earlier recoveries from its own
//! chain, both at any depth, so recovery statements are kept as long as the
//! DAG keeps the block. Votes are read to rebuild a node's vote tally and to
//! judge a nay, both within a retention window below the last finalized
//! block, and are pruned below it.
//!
//! A key is the kind of its row, the block number big-endian so rows of a
//! kind sort by height, then the block hash.

use std::sync::Arc;

use models::casper::StatementProto;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use prost::Message;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};

const RECOVERY: u8 = 0;
const VOTES: u8 = 1;
const PRUNED: u8 = 2;
const KEY_LENGTH: usize = 1 + 8 + 32;
const PAGE: usize = 1_024;

#[derive(Clone)]
pub struct StatementIndex {
    store: Arc<dyn KeyValueStore>,
}

impl StatementIndex {
    pub fn new(store: Arc<dyn KeyValueStore>) -> Self { Self { store } }

    pub fn in_memory() -> Self { Self::new(Arc::new(InMemoryKeyValueStore::new())) }

    fn key(kind: u8, block_number: i64, block_hash: &[u8]) -> Result<Vec<u8>, KvStoreError> {
        let number = u64::try_from(block_number).map_err(|_| {
            KvStoreError::InvalidArgument(format!("block number {block_number} is negative"))
        })?;
        let mut key = vec![kind];
        key.extend_from_slice(&number.to_be_bytes());
        key.extend_from_slice(block_hash);
        if key.len() != KEY_LENGTH {
            return Err(KvStoreError::InvalidArgument(format!(
                "a block hash of {} bytes",
                block_hash.len()
            )));
        }
        Ok(key)
    }

    /// The greatest key of `kind` at `block_number`, the cursor after which
    /// every row above that height begins: stores order keys by length before
    /// bytes, and every key has one length.
    fn last_key_at(kind: u8, block_number: u64) -> Vec<u8> {
        let mut key = vec![kind];
        key.extend_from_slice(&block_number.to_be_bytes());
        key.extend_from_slice(&[0xFF; 32]);
        key
    }

    fn pruned_key() -> Vec<u8> { vec![PRUNED; KEY_LENGTH] }

    fn height_of(key: &[u8]) -> u64 {
        u64::from_be_bytes(key[1..9].try_into().expect("a key holds a height"))
    }

    fn encode<'a>(
        statements: impl Iterator<Item = &'a Statement>,
    ) -> Result<Vec<u8>, KvStoreError> {
        let mut encoded = Vec::new();
        for statement in statements {
            statement
                .to_proto()
                .encode_length_delimited(&mut encoded)
                .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
        }
        Ok(encoded)
    }

    /// The rows `block` adds: one of its recovery statements and one of its
    /// votes, each when it carries any.
    pub fn rows(&self, block: &BlockMessage) -> Result<Vec<(Vec<u8>, Vec<u8>)>, KvStoreError> {
        let statements = &block.body.statements;
        let recovery = Self::encode(statements.iter().filter(|statement| {
            matches!(
                statement,
                Statement::RecoveryCommitment { .. } | Statement::Recovery { .. }
            )
        }))?;
        let votes = Self::encode(
            statements
                .iter()
                .filter(|statement| matches!(statement, Statement::Vote { .. })),
        )?;
        let mut rows = Vec::new();
        for (kind, encoded) in [(RECOVERY, recovery), (VOTES, votes)] {
            if !encoded.is_empty() {
                rows.push((
                    Self::key(kind, block.body.state.block_number, &block.block_hash)?,
                    encoded,
                ));
            }
        }
        Ok(rows)
    }

    /// Writes `block`'s row directly, for storage without a transactional
    /// group.
    pub fn record(&self, block: &BlockMessage) -> Result<(), KvStoreError> {
        let rows = self.rows(block)?;
        if rows.is_empty() {
            return Ok(());
        }
        self.store.put(rows)
    }

    fn decode(bytes: &[u8]) -> Result<Vec<Statement>, KvStoreError> {
        let mut remaining = bytes;
        let mut statements = Vec::new();
        while !remaining.is_empty() {
            let proto = StatementProto::decode_length_delimited(&mut remaining)
                .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
            statements
                .push(Statement::from_proto(proto).map_err(KvStoreError::SerializationError)?);
        }
        Ok(statements)
    }

    /// The recovery commitments and recovery statements of the block
    /// `block_hash` at `block_number`.
    pub fn commitments_of(
        &self,
        block_number: i64,
        block_hash: &BlockHash,
    ) -> Result<Vec<Statement>, KvStoreError> {
        match self
            .store
            .get_one(&Self::key(RECOVERY, block_number, block_hash)?)?
        {
            Some(bytes) => Self::decode(&bytes),
            None => Ok(Vec::new()),
        }
    }

    /// The votes of the block `block_hash` at `block_number`. An error when
    /// votes at that height are pruned.
    pub fn votes_of(
        &self,
        block_number: i64,
        block_hash: &BlockHash,
    ) -> Result<Vec<Statement>, KvStoreError> {
        let key = Self::key(VOTES, block_number, block_hash)?;
        if self
            .pruned_below()?
            .is_some_and(|pruned| Self::height_of(&key) < pruned)
        {
            return Err(KvStoreError::InvalidArgument(format!(
                "the votes of block {block_number} are pruned"
            )));
        }
        match self.store.get_one(&key)? {
            Some(bytes) => Self::decode(&bytes),
            None => Ok(Vec::new()),
        }
    }

    /// The height below which votes are pruned, if they ever were.
    fn pruned_below(&self) -> Result<Option<u64>, KvStoreError> {
        self.store
            .get_one(&Self::pruned_key())?
            .map(|bytes| {
                bytes
                    .as_slice()
                    .try_into()
                    .map(u64::from_be_bytes)
                    .map_err(|_| {
                        KvStoreError::SerializationError(
                            "the vote prune height is not eight bytes".to_string(),
                        )
                    })
            })
            .transpose()
    }

    /// The rows of `kind` after `after`, page by page, until `visit` stops or
    /// the kind ends.
    fn scan_kind(
        &self,
        kind: u8,
        mut after: Vec<u8>,
        mut visit: impl FnMut(&[u8], &[u8]) -> Result<bool, KvStoreError>,
    ) -> Result<(), KvStoreError> {
        loop {
            let page = self.store.scan_page(Some(&after), PAGE)?;
            for (key, value) in &page.rows {
                if key.len() != KEY_LENGTH || key[0] != kind || !visit(key, value)? {
                    return Ok(());
                }
            }
            match page.next {
                Some(next) => after = next,
                None => return Ok(()),
            }
        }
    }

    /// The votes of every block numbered `from` or above: each block's hash
    /// and the votes it carries. An error when votes below `from` are pruned.
    pub fn votes_from(&self, from: i64) -> Result<Vec<(BlockHash, Vec<Statement>)>, KvStoreError> {
        let from = u64::try_from(from).map_err(|_| {
            KvStoreError::InvalidArgument(format!("block number {from} is negative"))
        })?;
        if let Some(pruned) = self.pruned_below()? {
            if from < pruned {
                return Err(KvStoreError::InvalidArgument(format!(
                    "votes below block {pruned} are pruned; asked from block {from}"
                )));
            }
        }
        let after = match from.checked_sub(1) {
            Some(below) => Self::last_key_at(VOTES, below),
            None => Self::last_key_at(RECOVERY, u64::MAX),
        };
        let mut rows = Vec::new();
        self.scan_kind(VOTES, after, |key, value| {
            rows.push((BlockHash::from(key[9..].to_vec()), Self::decode(value)?));
            Ok(true)
        })?;
        Ok(rows)
    }

    /// Drops the votes of every block numbered below `below`. Returns how many
    /// rows it dropped.
    pub fn prune_votes_below(&self, below: i64) -> Result<usize, KvStoreError> {
        let Ok(below) = u64::try_from(below) else {
            return Ok(0);
        };
        if self.pruned_below()?.is_some_and(|pruned| pruned >= below) {
            return Ok(0);
        }
        self.store
            .put(vec![(Self::pruned_key(), below.to_be_bytes().to_vec())])?;
        let mut removed = 0;
        loop {
            let mut doomed = Vec::new();
            self.scan_kind(VOTES, Self::last_key_at(RECOVERY, u64::MAX), |key, _| {
                let take = Self::height_of(key) < below && doomed.len() < PAGE;
                if take {
                    doomed.push(key.to_vec());
                }
                Ok(take)
            })?;
            if doomed.is_empty() {
                return Ok(removed);
            }
            removed += self.store.delete(doomed)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use models::rust::block_implicits::get_random_block_default;
    use models::rust::casper::protocol::casper_message::{ClaimFamily, ClaimId};
    use prost::bytes::Bytes;

    use super::*;

    fn commitment(target: u8) -> Statement {
        Statement::RecoveryCommitment {
            target: Bytes::from(vec![target; 65]),
            recovery_id: Bytes::from_static(&[2; 32]),
            latest_hash: Bytes::from_static(&[3; 32]),
            latest_seq: 7,
            since_epoch: 4,
        }
    }

    fn vote(target: u8, yea: bool) -> Statement {
        Statement::Vote {
            claim: ClaimId {
                family: ClaimFamily::Eject,
                target: Bytes::from(vec![target; 65]),
                opened_at: 3,
                proposer: Bytes::from(vec![9; 65]),
            },
            yea,
            testimony: None,
        }
    }

    fn block_at(number: i64, statements: Vec<Statement>) -> BlockMessage {
        let mut block = get_random_block_default();
        block.body.state.block_number = number;
        block.body.statements = statements;
        block
    }

    /// A block's recovery statements are read back by its height and hash,
    /// and votes from a height up by height. Votes below a height are pruned,
    /// recovery statements at every height kept, and votes are no longer read
    /// from below it.
    #[test]
    fn votes_are_pruned_below_a_height_and_recovery_statements_kept() {
        let index = StatementIndex::in_memory();
        let block = block_at(12, vec![commitment(1), vote(4, true), commitment(5)]);
        let plain = block_at(13, Vec::new());
        let above = block_at(256, vec![vote(6, false)]);
        let below = block_at(11, vec![vote(7, true), commitment(8)]);
        for recorded in [&block, &plain, &above, &below] {
            index.record(recorded).unwrap();
        }

        assert_eq!(index.commitments_of(12, &block.block_hash).unwrap(), vec![
            commitment(1),
            commitment(5)
        ]);
        assert_eq!(index.commitments_of(13, &plain.block_hash).unwrap(), vec![]);
        assert_eq!(index.commitments_of(13, &block.block_hash).unwrap(), vec![]);
        assert_eq!(index.votes_from(12).unwrap(), vec![
            (block.block_hash.clone(), vec![vote(4, true)]),
            (above.block_hash.clone(), vec![vote(6, false)]),
        ]);
        assert_eq!(index.votes_from(0).unwrap().len(), 3);
        assert_eq!(index.votes_of(12, &block.block_hash).unwrap(), vec![vote(
            4, true
        )]);
        assert_eq!(index.votes_of(13, &plain.block_hash).unwrap(), vec![]);

        assert_eq!(index.prune_votes_below(256).unwrap(), 2);
        assert_eq!(index.prune_votes_below(100).unwrap(), 0);
        assert_eq!(index.votes_from(256).unwrap(), vec![(
            above.block_hash.clone(),
            vec![vote(6, false)]
        )]);
        assert!(
            index.votes_from(255).is_err(),
            "votes are not read from below the pruned height"
        );
        assert!(
            index.votes_of(12, &block.block_hash).is_err(),
            "nor is a pruned block's"
        );
        assert_eq!(index.commitments_of(11, &below.block_hash).unwrap(), vec![
            commitment(8)
        ]);
        assert_eq!(index.commitments_of(12, &block.block_hash).unwrap(), vec![
            commitment(1),
            commitment(5)
        ]);
    }
}
