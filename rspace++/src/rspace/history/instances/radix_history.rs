// See rspace/src/main/scala/coop/rchain/rspace/history/instances/RadixHistory.
// scala

use std::collections::HashSet;
use std::sync::Arc;

use shared::rust::ByteVector;
use shared::rust::store::key_value_store::KeyValueStore;

use crate::rspace::errors::{HistoryError, RadixTreeError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::history::history::{History, StagedHistory};
use crate::rspace::history::history_action::{HistoryAction, HistoryActionTrait};
use crate::rspace::history::radix_tree::{Node, RadixTreeImpl, empty_node, hash_node};

pub struct RadixHistory {
    root_hash: Blake2b256Hash,
    root_node: Node,
    imple: RadixTreeImpl,
    store: Arc<dyn KeyValueStore>,
}

impl RadixHistory {
    pub fn create(
        root: Blake2b256Hash,
        store: Arc<dyn KeyValueStore>,
    ) -> Result<RadixHistory, HistoryError> {
        let imple = RadixTreeImpl::new(store.clone());
        let node = Self::load_root(&imple, &root)?;

        Ok(RadixHistory {
            root_hash: root,
            root_node: node,
            imple,
            store,
        })
    }

    /// The empty tree is never written to the store, so its root is the one
    /// root that may be absent.
    fn load_root(imple: &RadixTreeImpl, root: &Blake2b256Hash) -> Result<Node, RadixTreeError> {
        match imple.load_node(root.bytes()) {
            Err(RadixTreeError::MissingNode { .. }) if *root == Self::empty_root_node_hash() => {
                Ok(empty_node())
            }
            result => result,
        }
    }

    pub fn create_store(store: Arc<dyn KeyValueStore>) -> Arc<dyn KeyValueStore> { store }

    pub fn empty_root_node_hash() -> Blake2b256Hash {
        let node_hash_bytes = hash_node(&empty_node()).0;

        Blake2b256Hash::from_bytes(node_hash_bytes)
    }

    fn has_no_duplicates(&self, actions: &Vec<HistoryAction>) -> bool {
        let keys: HashSet<_> = actions.iter().map(|action| action.key()).collect();
        keys.len() == actions.len()
    }
}

impl History for RadixHistory {
    fn read(&self, key: ByteVector) -> Result<Option<ByteVector>, HistoryError> {
        let read_result = self.imple.read(&self.root_node, key.as_slice())?;
        Ok(read_result)
    }

    fn process(&self, actions: Vec<HistoryAction>) -> Result<Box<dyn History>, HistoryError> {
        let (next, nodes) = self.stage(actions)?;
        self.store.put(nodes)?;
        Ok(next)
    }

    fn stage(&self, actions: Vec<HistoryAction>) -> Result<StagedHistory, HistoryError> {
        if !self.has_no_duplicates(&actions) {
            return Err(HistoryError::ActionError(
                "Cannot process duplicate actions on one key.".to_string(),
            ));
        }

        let new_root_node_opt = self.imple.make_actions(&self.root_node, actions)?;

        match new_root_node_opt {
            Some(new_root_node) => {
                let node_hash_bytes = self.imple.save_node(new_root_node.clone());
                let root_hash = Blake2b256Hash::from_bytes(node_hash_bytes);
                // Avoid cloning RadixTreeImpl caches into each checkpointed history instance.
                // A fresh tree backed by the same store preserves correctness and reduces
                // allocator pressure from DashMap clone paths.
                let new_imple = RadixTreeImpl::new(self.store.clone());
                let new_history = RadixHistory {
                    root_hash,
                    root_node: new_root_node,
                    imple: new_imple,
                    store: self.store.clone(),
                };
                let nodes = self.imple.pending_writes()?;

                self.imple.clear_write_cache();
                self.imple.clear_read_cache();

                Ok((Box::new(new_history), nodes))
            }
            None => Ok((
                Box::new(RadixHistory {
                    root_hash: self.root_hash.clone(),
                    root_node: self.root_node.clone(),
                    imple: RadixTreeImpl::new(self.store.clone()),
                    store: self.store.clone(),
                }),
                Vec::new(),
            )),
        }
    }

    fn root(&self) -> Blake2b256Hash { self.root_hash.clone() }

    fn reset(&self, root: &Blake2b256Hash) -> Result<Box<dyn History>, HistoryError> {
        let imple = RadixTreeImpl::new(self.store.clone());
        let node = Self::load_root(&imple, root)?;

        Ok(Box::new(RadixHistory {
            root_hash: root.clone(),
            root_node: node,
            imple,
            store: self.store.clone(),
        }))
    }
}
