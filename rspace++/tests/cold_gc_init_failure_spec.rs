use std::any::Any;
use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::cold_gc::ColdGc;
use rspace_plus_plus::rspace::history::cold_gc_lmdb::LmdbColdGc;
use rspace_plus_plus::rspace::history::radix_tree::{Item, empty_node, encode, hash_node};
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use shared::rust::ByteBuffer;
use shared::rust::store::key_value_store::{KeyValueStore, KvStoreError};

#[derive(Clone)]
struct FailSecondRead {
    inner: Arc<dyn KeyValueStore>,
    reads: Arc<AtomicUsize>,
}

impl KeyValueStore for FailSecondRead {
    fn as_any(&self) -> &dyn Any { self }

    fn get(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
        if self.reads.fetch_add(1, Ordering::SeqCst) == 1 {
            return Err(KvStoreError::IoError("injected read failure".into()));
        }
        self.inner.get(keys)
    }

    fn put(&self, kv_pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
        self.inner.put(kv_pairs)
    }

    fn put_one_if_absent(&self, key: ByteBuffer, value: ByteBuffer) -> Result<bool, KvStoreError> {
        self.inner.put_one_if_absent(key, value)
    }

    fn delete(&self, keys: Vec<ByteBuffer>) -> Result<usize, KvStoreError> {
        self.inner.delete(keys)
    }

    fn delete_if_value(
        &self,
        key: &ByteBuffer,
        expected: &ByteBuffer,
    ) -> Result<bool, KvStoreError> {
        self.inner.delete_if_value(key, expected)
    }

    fn iterate(&self, f: fn(ByteBuffer, ByteBuffer)) -> Result<(), KvStoreError> {
        self.inner.iterate(f)
    }

    fn iterate_while(
        &self,
        f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
    ) -> Result<(), KvStoreError> {
        self.inner.iterate_while(f)
    }

    fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

    fn to_map(&self) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
        self.inner.to_map()
    }

    fn print_store(&self) -> Result<(), KvStoreError> { self.inner.print_store() }

    fn non_empty(&self) -> Result<bool, KvStoreError> { self.inner.non_empty() }

    fn size_bytes(&self) -> usize { self.inner.size_bytes() }
}

#[test]
fn incomplete_init_never_sweeps_and_resumes_after_restart() {
    let history: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
    let refcounts: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
    let retained: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
    let cold: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
    let leaves =
        [Blake2b256Hash::from_bytes(vec![0xA1; 32]), Blake2b256Hash::from_bytes(vec![0xB2; 32])];
    let roots: Vec<_> = leaves
        .iter()
        .map(|leaf| {
            let mut node = empty_node();
            node[0] = Item::Leaf {
                prefix: vec![0x01],
                value: leaf.bytes(),
            };
            let hash = hash_node(&node);
            history.put(vec![(hash.0.clone(), encode(&node))]).unwrap();
            cold.put(vec![(leaf.bytes(), vec![1])]).unwrap();
            Blake2b256Hash::from_bytes(hash.0)
        })
        .collect();
    let orphan = Blake2b256Hash::from_bytes(vec![0xC3; 32]);
    cold.put(vec![(orphan.bytes(), vec![1])]).unwrap();

    let gc = LmdbColdGc::new(refcounts.clone(), retained.clone());
    let failing_history = FailSecondRead {
        inner: history.clone(),
        reads: Arc::new(AtomicUsize::new(0)),
    };
    assert!(
        gc.advance_retention(&roots, &roots, &failing_history)
            .is_err()
    );
    assert!(
        gc.sweep(cold.as_ref())
            .unwrap()
            .skipped_preconditions_not_met
    );
    for leaf in &leaves {
        assert!(cold.get_one(&leaf.bytes()).unwrap().is_some());
    }

    let restarted = LmdbColdGc::new(refcounts, retained);
    assert!(
        restarted
            .sweep(cold.as_ref())
            .unwrap()
            .skipped_preconditions_not_met
    );
    restarted
        .advance_retention(&roots, &roots, history.as_ref())
        .unwrap();
    for leaf in &leaves {
        assert_eq!(restarted.refcount(leaf).unwrap(), 1);
    }
    let report = restarted.sweep(cold.as_ref()).unwrap();
    assert_eq!(report.deleted, 1);
    assert!(cold.get_one(&orphan.bytes()).unwrap().is_none());
    for leaf in &leaves {
        assert!(cold.get_one(&leaf.bytes()).unwrap().is_some());
    }

    restarted
        .advance_retention(&roots[..1], &[], history.as_ref())
        .unwrap();
    assert_eq!(restarted.sweep(cold.as_ref()).unwrap().deleted, 1);
    assert!(cold.get_one(&leaves[0].bytes()).unwrap().is_some());
    assert!(cold.get_one(&leaves[1].bytes()).unwrap().is_none());
}
