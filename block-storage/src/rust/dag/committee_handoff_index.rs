//! The block in which each validator made its committee handoff for an epoch.
//! Keys are the epoch, big-endian so keys sort by epoch, then the sender.

use std::sync::Arc;

use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, Statement};
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};

const PRUNE_PAGE: usize = 256;

#[derive(Clone)]
pub struct CommitteeHandoffIndex {
    store: Arc<dyn KeyValueStore>,
}

impl CommitteeHandoffIndex {
    pub fn new(store: Arc<dyn KeyValueStore>) -> Self { Self { store } }

    /// In-memory index for test fixtures that build a representation from
    /// parts.
    pub fn in_memory() -> Self { Self::new(Arc::new(InMemoryKeyValueStore::new())) }

    fn key(epoch: i64, sender: &[u8]) -> Result<Vec<u8>, KvStoreError> {
        let epoch = u64::try_from(epoch).map_err(|_| {
            KvStoreError::InvalidArgument(format!("committee handoff epoch {epoch} is negative"))
        })?;
        let mut key = epoch.to_be_bytes().to_vec();
        key.extend_from_slice(sender);
        Ok(key)
    }

    /// The rows `block` adds: one per committee handoff it carries.
    pub fn rows(&self, block: &BlockMessage) -> Result<Vec<(Vec<u8>, Vec<u8>)>, KvStoreError> {
        block
            .body
            .statements
            .iter()
            .filter_map(|statement| match statement {
                Statement::CommitteeHandoff { epoch, .. } => Some(
                    Self::key(*epoch, &block.sender).map(|key| (key, block.block_hash.to_vec())),
                ),
                Statement::RecoveryCommitment { .. }
                | Statement::Recovery { .. }
                | Statement::Vote { .. } => None,
            })
            .collect()
    }

    /// Writes `block`'s rows directly, for storage without a transactional
    /// group.
    pub fn record(&self, block: &BlockMessage) -> Result<(), KvStoreError> {
        let rows = self.rows(block)?;
        if rows.is_empty() {
            return Ok(());
        }
        self.store.put(rows)
    }

    /// The block in which `sender` made its handoff for `epoch`.
    pub fn handoff_of(&self, epoch: i64, sender: &[u8]) -> Result<Option<BlockHash>, KvStoreError> {
        Ok(self
            .store
            .get_one(&Self::key(epoch, sender)?)?
            .map(BlockHash::from))
    }

    /// The blocks in which any validator made its handoff for `epoch`.
    pub fn handoffs_for(&self, epoch: i64) -> Result<Vec<BlockHash>, KvStoreError> {
        let prefix = Self::key(epoch, &[])?;
        let mut handoffs = Vec::new();
        let mut after: Option<Vec<u8>> = None;
        loop {
            let page = self.store.scan_page(after.as_deref(), PRUNE_PAGE)?;
            for (key, value) in &page.rows {
                match key.get(..8).cmp(&Some(&prefix[..])) {
                    std::cmp::Ordering::Less => {}
                    std::cmp::Ordering::Equal => handoffs.push(BlockHash::from(value.clone())),
                    std::cmp::Ordering::Greater => return Ok(handoffs),
                }
            }
            match page.next {
                Some(next) => after = Some(next),
                None => return Ok(handoffs),
            }
        }
    }

    /// The oldest epoch with a row, if any.
    pub fn lowest_epoch(&self) -> Result<Option<i64>, KvStoreError> {
        let page = self.store.scan_page(None, 1)?;
        page.rows
            .first()
            .map(|(key, _)| {
                let epoch: [u8; 8] = key
                    .get(..8)
                    .and_then(|bytes| bytes.try_into().ok())
                    .ok_or_else(|| {
                        KvStoreError::InvalidArgument(
                            "a committee handoff key is shorter than its epoch".to_string(),
                        )
                    })?;
                i64::try_from(u64::from_be_bytes(epoch)).map_err(|_| {
                    KvStoreError::InvalidArgument(
                        "a committee handoff epoch exceeds i64".to_string(),
                    )
                })
            })
            .transpose()
    }

    /// Drops every row of an epoch below `epoch`. Returns how many it dropped.
    pub fn prune_below(&self, epoch: i64) -> Result<usize, KvStoreError> {
        let Ok(cutoff) = u64::try_from(epoch) else {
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

    fn handoff_block(epoch: i64, sender: &[u8]) -> BlockMessage {
        let mut block = get_random_block_default();
        block.sender = Bytes::copy_from_slice(sender);
        block.body.statements = vec![Statement::CommitteeHandoff {
            epoch,
            committee_root: Bytes::from_static(&[7; 32]),
        }];
        block
    }

    #[test]
    fn a_handoff_is_found_by_epoch_and_sender_until_its_epoch_is_pruned() {
        let index = CommitteeHandoffIndex::in_memory();
        let early = handoff_block(3, b"validator a");
        let late = handoff_block(4, b"validator a");
        index.record(&early).unwrap();
        index.record(&late).unwrap();

        assert_eq!(
            index.handoff_of(3, b"validator a").unwrap(),
            Some(early.block_hash.clone())
        );
        assert_eq!(index.handoff_of(3, b"validator b").unwrap(), None);
        assert_eq!(index.handoffs_for(3).unwrap(), vec![early
            .block_hash
            .clone()]);

        assert_eq!(index.lowest_epoch().unwrap(), Some(3));
        assert_eq!(index.prune_below(4).unwrap(), 1);
        assert_eq!(index.lowest_epoch().unwrap(), Some(4));
        assert_eq!(index.handoff_of(3, b"validator a").unwrap(), None);
        assert_eq!(
            index.handoff_of(4, b"validator a").unwrap(),
            Some(late.block_hash)
        );
    }
}
