use super::instances::radix_history::RadixHistory;
use crate::rspace::errors::RootError;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::history::roots_store::RootsStore;

// See rspace/src/main/scala/coop/rchain/rspace/history/RootRepository.scala
pub struct RootRepository {
    pub roots_store: Box<dyn RootsStore>,
}

impl RootRepository {
    pub fn commit(&self, root: &Blake2b256Hash) -> Result<(), RootError> {
        tracing::debug!("[RootRepository] commit {}", root);
        self.roots_store.record_root(root)
    }

    pub fn validate_root(&self, root: &Blake2b256Hash) -> Result<(), RootError> {
        if *root == RadixHistory::empty_root_node_hash() || self.roots_store.contains_root(root)? {
            Ok(())
        } else {
            tracing::error!(root = %root, "root not found in store: cannot reset");
            Err(RootError::RootNotFound(root.clone()))
        }
    }

    /// Pure lookup: returns true if the root is recorded in the store.
    pub fn contains_root(&self, root: &Blake2b256Hash) -> Result<bool, RootError> {
        self.roots_store.contains_root(root)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::sync::Mutex;

    use super::*;

    struct InmemRootsStore {
        roots: Mutex<HashSet<Blake2b256Hash>>,
    }

    impl RootsStore for InmemRootsStore {
        fn record_root(&self, key: &Blake2b256Hash) -> Result<(), RootError> {
            self.roots.lock().unwrap().insert(key.clone());
            Ok(())
        }

        fn contains_root(&self, key: &Blake2b256Hash) -> Result<bool, RootError> {
            Ok(self.roots.lock().unwrap().contains(key))
        }
    }

    fn make_repo() -> RootRepository {
        RootRepository {
            roots_store: Box::new(InmemRootsStore {
                roots: Mutex::new(HashSet::new()),
            }),
        }
    }

    fn hash_for(seed: u8) -> Blake2b256Hash {
        let mut bytes = vec![0u8; 32];
        bytes[0] = seed;
        Blake2b256Hash::from_bytes(bytes)
    }

    #[test]
    fn contains_root_returns_true_for_present_root() {
        let repo = make_repo();
        let h = hash_for(1);
        repo.commit(&h).unwrap();
        assert!(repo.contains_root(&h).unwrap());
    }

    #[test]
    fn contains_root_returns_false_for_absent_root() {
        let repo = make_repo();
        assert!(!repo.contains_root(&hash_for(42)).unwrap());
    }
}
