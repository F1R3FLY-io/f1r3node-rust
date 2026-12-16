//! The statements each block carries that a node reads from blocks other than
//! the one it judges, kept apart from block bodies so a pruned body does not
//! hide them: the recovery commitments a block must restate are read from its
//! sender's previous block, a validator's earlier recoveries from its own
//! chain, and the votes a validator has cast from its own chain.
//!
//! Rows are keyed by the block number, big-endian so keys sort by height, then
//! the block hash, and are kept as long as the DAG keeps the block: a block
//! arriving however late is judged against the same statements.

use std::sync::Arc;

use models::casper::StatementProto;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use prost::Message;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};

#[derive(Clone)]
pub struct StatementIndex {
    store: Arc<dyn KeyValueStore>,
}

impl StatementIndex {
    pub fn new(store: Arc<dyn KeyValueStore>) -> Self { Self { store } }

    pub fn in_memory() -> Self { Self::new(Arc::new(InMemoryKeyValueStore::new())) }

    fn key(block_number: i64, block_hash: &[u8]) -> Result<Vec<u8>, KvStoreError> {
        let number = u64::try_from(block_number).map_err(|_| {
            KvStoreError::InvalidArgument(format!("block number {block_number} is negative"))
        })?;
        let mut key = number.to_be_bytes().to_vec();
        key.extend_from_slice(block_hash);
        Ok(key)
    }

    fn indexed(statement: &Statement) -> bool {
        matches!(
            statement,
            Statement::RecoveryCommitment { .. }
                | Statement::Recovery { .. }
                | Statement::Vote { .. }
        )
    }

    /// The row `block` adds: its recovery statements and votes, when it carries
    /// any.
    pub fn rows(&self, block: &BlockMessage) -> Result<Vec<(Vec<u8>, Vec<u8>)>, KvStoreError> {
        let mut encoded = Vec::new();
        for statement in block
            .body
            .statements
            .iter()
            .filter(|statement| Self::indexed(statement))
        {
            statement
                .to_proto()
                .encode_length_delimited(&mut encoded)
                .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
        }
        if encoded.is_empty() {
            return Ok(Vec::new());
        }
        Ok(vec![(
            Self::key(block.body.state.block_number, &block.block_hash)?,
            encoded,
        )])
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

    fn statements_of(
        &self,
        block_number: i64,
        block_hash: &BlockHash,
    ) -> Result<Vec<Statement>, KvStoreError> {
        let Some(bytes) = self.store.get_one(&Self::key(block_number, block_hash)?)? else {
            return Ok(Vec::new());
        };
        let mut remaining = bytes.as_slice();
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
        let mut statements = self.statements_of(block_number, block_hash)?;
        statements.retain(|statement| !matches!(statement, Statement::Vote { .. }));
        Ok(statements)
    }

    /// The votes of the block `block_hash` at `block_number`.
    pub fn votes_of(
        &self,
        block_number: i64,
        block_hash: &BlockHash,
    ) -> Result<Vec<Statement>, KvStoreError> {
        let mut statements = self.statements_of(block_number, block_hash)?;
        statements.retain(|statement| matches!(statement, Statement::Vote { .. }));
        Ok(statements)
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

    #[test]
    fn a_block_s_statements_are_read_back_by_its_height_and_hash() {
        let index = StatementIndex::in_memory();
        let block = block_at(12, vec![commitment(1), vote(4, true), commitment(5)]);
        let plain = block_at(13, Vec::new());
        index.record(&block).unwrap();
        index.record(&plain).unwrap();

        assert_eq!(index.commitments_of(12, &block.block_hash).unwrap(), vec![
            commitment(1),
            commitment(5)
        ]);
        assert_eq!(index.votes_of(12, &block.block_hash).unwrap(), vec![vote(
            4, true
        )]);
        assert_eq!(index.commitments_of(13, &plain.block_hash).unwrap(), vec![]);
        assert_eq!(index.votes_of(13, &plain.block_hash).unwrap(), vec![]);
        assert_eq!(index.commitments_of(13, &block.block_hash).unwrap(), vec![]);
    }
}
