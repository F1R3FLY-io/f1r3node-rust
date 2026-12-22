//! The recovery commitments and recovery statements each block carries, kept
//! apart from its body so a pruned body does not hide them: the commitments a
//! block must restate are read from its sender's previous block, and a
//! validator's earlier recoveries from its own chain.
//! Keys are the block number, big-endian so keys sort by height, then the
//! block hash. Each recovery is also kept in a store of its own under its
//! validator and recovery id, so a node knows which recoveries it holds.

use std::sync::Arc;

use models::casper::StatementProto;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use prost::Message;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};

#[derive(Clone)]
pub struct RecoveryCommitmentIndex {
    store: Arc<dyn KeyValueStore>,
    recoveries: Arc<dyn KeyValueStore>,
}

/// The rows a block adds to each store of the index.
#[derive(Debug, Default, PartialEq)]
pub struct IndexRows {
    pub statements: Vec<(Vec<u8>, Vec<u8>)>,
    pub recoveries: Vec<(Vec<u8>, Vec<u8>)>,
}

impl RecoveryCommitmentIndex {
    pub fn new(store: Arc<dyn KeyValueStore>, recoveries: Arc<dyn KeyValueStore>) -> Self {
        Self { store, recoveries }
    }

    pub fn in_memory() -> Self {
        Self::new(
            Arc::new(InMemoryKeyValueStore::new()),
            Arc::new(InMemoryKeyValueStore::new()),
        )
    }

    fn key(block_number: i64, block_hash: &[u8]) -> Result<Vec<u8>, KvStoreError> {
        let number = u64::try_from(block_number).map_err(|_| {
            KvStoreError::InvalidArgument(format!("block number {block_number} is negative"))
        })?;
        let mut key = number.to_be_bytes().to_vec();
        key.extend_from_slice(block_hash);
        Ok(key)
    }

    fn recovery_key(validator: &[u8], recovery_id: &[u8]) -> Vec<u8> {
        let mut key = (validator.len() as u32).to_be_bytes().to_vec();
        key.extend_from_slice(validator);
        key.extend_from_slice(recovery_id);
        key
    }

    /// The rows `block` adds: its recovery commitments and recoveries, when
    /// it carries any, and each recovery under its validator and id.
    pub fn rows(&self, block: &BlockMessage) -> Result<IndexRows, KvStoreError> {
        let mut encoded = Vec::new();
        let mut rows = IndexRows::default();
        for statement in &block.body.statements {
            if let Statement::Recovery { recovery_id, .. } = statement {
                rows.recoveries.push((
                    Self::recovery_key(&block.sender, recovery_id),
                    block.block_hash.to_vec(),
                ));
            }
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
        if !encoded.is_empty() {
            rows.statements.push((
                Self::key(block.body.state.block_number, &block.block_hash)?,
                encoded,
            ));
        }
        Ok(rows)
    }

    /// Whether a held block of `validator` carries its recovery `recovery_id`.
    pub fn holds_recovery(
        &self,
        validator: &[u8],
        recovery_id: &[u8],
    ) -> Result<bool, KvStoreError> {
        Ok(self
            .recoveries
            .get_one(&Self::recovery_key(validator, recovery_id))?
            .is_some())
    }

    /// Writes `block`'s rows directly, for storage without a transactional
    /// group.
    pub fn record(&self, block: &BlockMessage) -> Result<(), KvStoreError> {
        let IndexRows {
            statements,
            recoveries,
        } = self.rows(block)?;
        if !statements.is_empty() {
            self.store.put(statements)?;
        }
        if !recoveries.is_empty() {
            self.recoveries.put(recoveries)?;
        }
        Ok(())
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
    fn a_block_s_commitments_are_read_back_by_its_height_and_hash() {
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
        assert_eq!(index.commitments_of(13, &block.block_hash).unwrap(), vec![]);
    }

    #[test]
    fn a_held_recovery_is_known_by_its_validator_and_id() {
        let index = RecoveryCommitmentIndex::in_memory();
        let recovery_id = Bytes::from_static(&[2; 32]);
        let mut block = get_random_block_default();
        block.body.state.block_number = 12;
        block.body.statements = vec![commitment(1), Statement::Recovery {
            recovery_id: recovery_id.clone(),
            recovered_to: Bytes::from_static(&[3; 32]),
            unheard: Vec::new(),
        }];
        assert!(!index.holds_recovery(&block.sender, &recovery_id).unwrap());
        index.record(&block).unwrap();

        assert!(index.holds_recovery(&block.sender, &recovery_id).unwrap());
        assert!(!index
            .holds_recovery(&block.sender, &Bytes::from_static(&[4; 32]))
            .unwrap());
        assert!(!index.holds_recovery(&[1; 65], &recovery_id).unwrap());
        assert_eq!(
            index.commitments_of(12, &block.block_hash).unwrap().len(),
            2
        );
    }
}
