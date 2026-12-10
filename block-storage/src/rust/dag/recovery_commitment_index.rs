//! The recovery commitments and recovery statements each block carries, kept
//! apart from its body so a pruned body does not hide them: the commitments a
//! block must restate are read from its sender's previous block, and a
//! validator's earlier recoveries from its own chain.
//! Keys are the block number, big-endian so keys sort by height, then the
//! block hash.

use std::sync::Arc;

use models::casper::StatementProto;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use prost::Message;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};

const PRUNE_PAGE: usize = 256;

#[derive(Clone)]
pub struct RecoveryCommitmentIndex {
    store: Arc<dyn KeyValueStore>,
}

impl RecoveryCommitmentIndex {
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

    /// The row `block` adds: its recovery commitments, when it carries any.
    pub fn rows(&self, block: &BlockMessage) -> Result<Vec<(Vec<u8>, Vec<u8>)>, KvStoreError> {
        let mut encoded = Vec::new();
        for statement in &block.body.statements {
            if matches!(
                statement,
                Statement::RecoveryCommitment { .. } | Statement::Recovery { .. }
            ) {
                statement
                    .to_proto()
                    .encode_length_delimited(&mut encoded)
                    .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
            }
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

    /// The recovery commitments of the block `block_hash` at `block_number`.
    pub fn commitments_of(
        &self,
        block_number: i64,
        block_hash: &BlockHash,
    ) -> Result<Vec<Statement>, KvStoreError> {
        let Some(bytes) = self.store.get_one(&Self::key(block_number, block_hash)?)? else {
            return Ok(Vec::new());
        };
        let mut remaining = bytes.as_slice();
        let mut commitments = Vec::new();
        while !remaining.is_empty() {
            let proto = StatementProto::decode_length_delimited(&mut remaining)
                .map_err(|error| KvStoreError::SerializationError(error.to_string()))?;
            commitments
                .push(Statement::from_proto(proto).map_err(KvStoreError::SerializationError)?);
        }
        Ok(commitments)
    }

    /// Drops every row of a block below `block_number`.
    pub fn prune_below(&self, block_number: i64) -> Result<usize, KvStoreError> {
        let Ok(cutoff) = u64::try_from(block_number) else {
            return Ok(0);
        };
        let cutoff = cutoff.to_be_bytes();
        let mut removed = 0;
        loop {
            let page = self.store.scan_page(None, PRUNE_PAGE)?;
            let below: Vec<Vec<u8>> = page
                .rows
                .into_iter()
                .map(|(key, _)| key)
                .take_while(|key| key.len() >= 8 && key[..8] < cutoff[..])
                .collect();
            if below.is_empty() {
                return Ok(removed);
            }
            removed += self.store.delete(below)?;
        }
    }
}

#[cfg(test)]
mod tests {
    use models::rust::block_implicits::get_random_block_default;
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

    #[test]
    fn a_block_s_commitments_are_read_back_until_its_height_is_pruned() {
        let index = RecoveryCommitmentIndex::in_memory();
        let mut block = get_random_block_default();
        block.body.state.block_number = 12;
        block.body.statements = vec![commitment(1), commitment(5)];
        let mut plain = get_random_block_default();
        plain.body.state.block_number = 13;
        plain.body.statements = Vec::new();
        index.record(&block).unwrap();
        index.record(&plain).unwrap();

        assert_eq!(index.commitments_of(12, &block.block_hash).unwrap(), vec![
            commitment(1),
            commitment(5)
        ]);
        assert_eq!(index.commitments_of(13, &plain.block_hash).unwrap(), vec![]);
        assert_eq!(index.prune_below(13).unwrap(), 1);
        assert_eq!(index.commitments_of(12, &block.block_hash).unwrap(), vec![]);
    }
}
