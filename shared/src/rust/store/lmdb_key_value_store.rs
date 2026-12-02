use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::Arc;

use heed::types::{Bytes, SerdeBincode};
use heed::{Database, Env, Error as HeedError, MdbError, PutFlags};

use super::key_value_store::{
    check_scan_limit, encode_bincode_key, AtomicStoreMutation, AtomicStoreOperation, KeyValueStore,
    KvStoreError, StorePage,
};
use crate::rust::blocking::in_blocking;
use crate::rust::ByteBuffer;

// `heed::Database` is a `Copy` handle (a `u32` dbi) and is `Send + Sync`; it
// carries no mutable state. It was previously wrapped in `Arc<Mutex<Database>>`,
// which forced every read to take a blocking `std::sync::Mutex` and serialised
// all history-store reads across concurrent par-branches — the dominant
// serialisation point on the LMDB-backed node (CPU stuck at ~2 cores during
// intra-deploy parallel execution). LMDB is MVCC: independent read
// transactions run concurrently, and writers are already serialised by LMDB's
// own single-writer lock inside `env.write_txn()`. The Mutex was therefore
// unnecessary and is removed so reads proceed in parallel.
pub struct LmdbKeyValueStore {
    pub env: Arc<Env>,
    pub db: Database<SerdeBincode<ByteBuffer>, SerdeBincode<ByteBuffer>>,
}

impl KeyValueStore for LmdbKeyValueStore {
    fn as_any(&self) -> &dyn std::any::Any { self }

    fn visit_entries(
        &self,
        reader: &mut crate::rust::store::key_value_store::EntryReader<'_>,
    ) -> Result<(), KvStoreError> {
        in_blocking(|| {
            let transaction = self.env.read_txn()?;
            let database = self.db.remap_types::<Bytes, Bytes>();
            for entry in database.iter(&transaction)? {
                let (key, value) = entry?;
                reader(
                    bincode::deserialize::<&[u8]>(key)?,
                    bincode::deserialize::<&[u8]>(value)?,
                )?;
            }
            Ok(())
        })
    }

    fn with_value(
        &self,
        key: &ByteBuffer,
        reader: &mut crate::rust::store::key_value_store::ValueReader<'_>,
    ) -> Result<(), KvStoreError> {
        in_blocking(|| {
            let transaction = self.env.read_txn()?;
            let database = self.db.remap_data_type::<Bytes>();
            let payload = database
                .get(&transaction, key)?
                .map(bincode::deserialize::<&[u8]>)
                .transpose()?;
            reader(payload)
        })
    }

    // Point reads run on the calling worker. A caller that loops over many of
    // them hands the worker off around the whole loop with `in_blocking`.
    fn get(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
        let reader = self.env.read_txn()?;
        keys.iter()
            .map(|key| self.db.get(&reader, key).map_err(|e| e.into()))
            .collect()
    }

    fn put(&self, kv_pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
        in_blocking(|| {
            let mut writer = self.env.write_txn()?;
            for (key, value) in kv_pairs {
                self.db.put(&mut writer, &key, &value)?;
            }
            writer.commit()?;

            Ok(())
        })
    }

    fn put_one_if_absent(&self, key: ByteBuffer, value: ByteBuffer) -> Result<bool, KvStoreError> {
        in_blocking(|| {
            let mut writer = self.env.write_txn()?;
            match self
                .db
                .put_with_flags(&mut writer, PutFlags::NO_OVERWRITE, &key, &value)
            {
                Ok(()) => {
                    writer.commit()?;
                    Ok(true)
                }
                Err(HeedError::Mdb(MdbError::KeyExist)) => Ok(false),
                Err(error) => Err(error.into()),
            }
        })
    }

    fn put_if_absent(&self, kv_pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
        in_blocking(|| {
            let mut writer = self.env.write_txn()?;
            for (key, value) in kv_pairs {
                match self
                    .db
                    .put_with_flags(&mut writer, PutFlags::NO_OVERWRITE, &key, &value)
                {
                    Ok(()) | Err(HeedError::Mdb(MdbError::KeyExist)) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            writer.commit()?;
            Ok(())
        })
    }

    fn delete_if_value(
        &self,
        key: &ByteBuffer,
        expected: &ByteBuffer,
    ) -> Result<bool, KvStoreError> {
        in_blocking(|| {
            let mut writer = self.env.write_txn()?;
            if self.db.get(&writer, key)?.as_ref() != Some(expected) {
                return Ok(false);
            }
            let removed = self.db.delete(&mut writer, key)?;
            writer.commit()?;
            Ok(removed)
        })
    }

    fn delete(&self, keys: Vec<ByteBuffer>) -> Result<usize, KvStoreError> {
        in_blocking(|| {
            let mut writer = self.env.write_txn()?;
            let mut delete_count = 0;
            for key in &keys {
                if self.db.delete(&mut writer, key)? {
                    delete_count += 1;
                }
            }
            writer.commit()?;
            Ok(delete_count)
        })
    }

    fn iterate(&self, f: fn(ByteBuffer, ByteBuffer)) -> Result<(), KvStoreError> {
        in_blocking(|| {
            let reader = self.env.read_txn()?;
            let iter = self.db.iter(&reader)?;
            for result in iter {
                let (key, value) = result?;
                f(key.to_vec(), value);
            }
            drop(reader);
            Ok(())
        })
    }

    fn iterate_while(
        &self,
        f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
    ) -> Result<(), KvStoreError> {
        in_blocking(|| {
            let reader = self.env.read_txn()?;
            let iter = self.db.iter(&reader)?;
            for result in iter {
                let (key, value) = result?;
                if !f(key.to_vec(), value)? {
                    break;
                }
            }
            drop(reader);
            Ok(())
        })
    }

    /// Cursor-paginated scan over raw-byte key order.
    ///
    /// Reads via `remap_types::<Bytes, Bytes>` to compare keys lexicographically
    /// over the bincode-encoded form LMDB stores them in. For same-length keys
    /// (the rspace/history node-hash case this is built for — 32-byte Blake2b)
    /// that is byte-identical to raw-key order, so the cursor the caller sees
    /// is the raw key. Values are still bincode-encoded in the env, so we
    /// deserialize them back on the way out, matching what `get`/`iter_while`
    /// expose. Same pattern as `atomic_store::scan_lmdb`; one env read
    /// transaction per page, no cross-page snapshot invariant.
    fn scan_page(&self, after: Option<&[u8]>, limit: usize) -> Result<StorePage, KvStoreError> {
        check_scan_limit(limit)?;
        in_blocking(|| {
            let reader = self.env.read_txn()?;
            let raw = self
                .db
                .remap_types::<heed::types::Bytes, heed::types::Bytes>();
            // Keys are stored bincode-encoded: an 8-byte little-endian length
            // prefix followed by the raw bytes. A raw-byte cursor from a
            // previous page is the un-prefixed key, so wrap it before passing
            // to `range`. Values are deserialized back from bincode on the
            // way out.
            let encoded_after = after.map(encode_bincode_key);
            let start: Bound<&[u8]> = match encoded_after.as_ref() {
                Some(bytes) => Bound::Excluded(bytes.as_slice()),
                None => Bound::Unbounded,
            };
            let range = (start, Bound::<&[u8]>::Unbounded);
            let mut rows = Vec::with_capacity(limit);
            for row in raw.range(&reader, &range)?.take(limit) {
                let (key_bytes, value_bytes) = row?;
                let key: ByteBuffer = bincode::deserialize(key_bytes)?;
                let value: ByteBuffer = bincode::deserialize(value_bytes)?;
                rows.push((key, value));
            }
            drop(reader);
            let next =
                (rows.len() == limit).then(|| rows.last().expect("positive page limit").0.clone());
            Ok(StorePage { rows, next })
        })
    }

    fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

    fn to_map(&self) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
        in_blocking(|| {
            let reader = self.env.read_txn()?;
            let iter = self.db.iter(&reader)?;
            let mut map = BTreeMap::new();
            for result in iter {
                let (key, value) = result?;
                map.insert(key.to_vec(), value);
            }
            drop(reader);
            Ok(map)
        })
    }

    fn strict_atomic_mutate(
        &self,
        mutations: &[AtomicStoreMutation<'_>],
    ) -> Result<(), KvStoreError> {
        in_blocking(|| {
            let stores = mutations
                .iter()
                .map(|mutation| {
                    mutation
                        .store
                        .as_any()
                        .downcast_ref::<LmdbKeyValueStore>()
                        .ok_or_else(|| {
                            KvStoreError::AtomicityUnavailable(
                                "strict LMDB transaction includes a non-LMDB store".to_string(),
                            )
                        })
                })
                .collect::<Result<Vec<_>, _>>()?;
            if stores
                .iter()
                .any(|store| !Arc::ptr_eq(&self.env, &store.env))
            {
                return Err(KvStoreError::AtomicityUnavailable(
                    "strict LMDB transaction spans multiple environments".to_string(),
                ));
            }
            let mut writer = self.env.write_txn()?;
            for (mutation, store) in mutations.iter().zip(stores) {
                match &mutation.operation {
                    AtomicStoreOperation::Put(value) => {
                        store.db.put(&mut writer, &mutation.key, value)?;
                    }
                    AtomicStoreOperation::PutIfAbsentOrEqual(value) => {
                        match store.db.get(&writer, &mutation.key)? {
                            Some(existing) if existing != *value => {
                                return Err(KvStoreError::TransactionConflict(format!(
                                    "existing value differs for key {}",
                                    hex::encode(&mutation.key)
                                )));
                            }
                            Some(_) => {}
                            None => store.db.put(&mut writer, &mutation.key, value)?,
                        }
                    }
                    AtomicStoreOperation::Delete => {
                        store.db.delete(&mut writer, &mutation.key)?;
                    }
                    AtomicStoreOperation::CompareAndSwap {
                        expected,
                        replacement,
                    } => {
                        let current = store.db.get(&writer, &mutation.key)?;
                        if current.as_ref() != expected.as_ref() {
                            return Err(KvStoreError::TransactionConflict(format!(
                                "compare-and-swap expectation failed for key {}",
                                hex::encode(&mutation.key)
                            )));
                        }
                        match replacement {
                            Some(value) => store.db.put(&mut writer, &mutation.key, value)?,
                            None => {
                                store.db.delete(&mut writer, &mutation.key)?;
                            }
                        }
                    }
                }
                #[cfg(all(test, unix))]
                transaction_crash_tests::checkpoint("mutation");
            }
            #[cfg(all(test, unix))]
            transaction_crash_tests::checkpoint("before-commit");
            writer.commit()?;
            #[cfg(all(test, unix))]
            transaction_crash_tests::checkpoint("after-commit");
            Ok(())
        })
    }

    fn supports_strict_atomic_mutate(&self) -> bool { true }

    // This is only needed for testing purposes
    fn size_bytes(&self) -> usize { todo!() }

    fn print_store(&self) -> Result<(), KvStoreError> {
        let kv_store_map = self.to_map()?;

        for (key, value) in &kv_store_map {
            println!(
                "Key: {:?}, Value: {:?}",
                hex::encode(key),
                hex::encode(value)
            );
        }

        Ok(())
    }

    fn non_empty(&self) -> Result<bool, KvStoreError> {
        let reader = self.env.read_txn()?;
        let has_first = {
            let mut iter = self.db.iter(&reader)?;
            iter.next().is_some()
        };
        drop(reader);
        Ok(has_first)
    }

    fn entry_count(&self) -> Result<Option<usize>, KvStoreError> {
        let reader = self.env.read_txn()?;
        let count = self.db.len(&reader)?;
        drop(reader);
        Ok(Some(count as usize))
    }
}

#[cfg(all(test, unix))]
#[path = "lmdb_transaction_crash_tests.rs"]
mod transaction_crash_tests;

/// One store's worth of key/value pairs to write, paired with the store to write them to.
pub type StoreWrite<'a> = (&'a dyn KeyValueStore, Vec<(ByteBuffer, ByteBuffer)>);

type LmdbStoreWrite<'a> = (&'a LmdbKeyValueStore, &'a Vec<(ByteBuffer, ByteBuffer)>);

pub fn shares_one_lmdb_env(stores: &[&dyn KeyValueStore]) -> bool {
    let lmdb: Option<Vec<&LmdbKeyValueStore>> = stores
        .iter()
        .map(|store| store.as_any().downcast_ref::<LmdbKeyValueStore>())
        .collect();
    lmdb.is_some_and(|stores| stores.windows(2).all(|w| Arc::ptr_eq(&w[0].env, &w[1].env)))
}

/// Writes to multiple stores in a single LMDB write transaction when they
/// are all `LmdbKeyValueStore`s backed by the same `Env` — LMDB serialises
/// all writers on one environment-wide lock (see the module comment above),
/// so combining N separate `put()` calls (N lock acquisitions) into one
/// transaction (one lock acquisition) directly reduces contention on that
/// lock under concurrent block processing. Falls back to independent
/// `put()` calls — preserving prior behavior exactly — when any store isn't
/// an `LmdbKeyValueStore` (e.g. an in-memory test double) or the stores
/// don't all share one `Env`. The batched path writes via `db.put` directly
/// rather than through `LmdbKeyValueStore::put`, but the two are equivalent:
/// `put` is itself a plain `write_txn` + `db.put` loop + `commit`, with no
/// additional map-full/resize handling to lose.
pub fn batched_put(writes: Vec<StoreWrite<'_>>) -> Result<(), KvStoreError> {
    let stores: Vec<&dyn KeyValueStore> = writes.iter().map(|(store, _)| *store).collect();
    let lmdb_stores: Option<Vec<LmdbStoreWrite<'_>>> = if shares_one_lmdb_env(&stores) {
        writes
            .iter()
            .map(|(store, kv_pairs)| {
                store
                    .as_any()
                    .downcast_ref::<LmdbKeyValueStore>()
                    .map(|s| (s, kv_pairs))
            })
            .collect()
    } else {
        None
    };

    let batchable_stores = lmdb_stores.as_ref();

    if let Some(stores) = batchable_stores {
        let Some((first, _)) = stores.first() else {
            return Ok(());
        };
        if stores.iter().all(|(_, kv_pairs)| kv_pairs.is_empty()) {
            return Ok(());
        }
        let mut wtxn = first.env.write_txn()?;
        for (store, kv_pairs) in stores {
            for (key, value) in kv_pairs.iter() {
                store.db.put(&mut wtxn, key, value)?;
            }
        }
        wtxn.commit()?;
        Ok(())
    } else {
        for (store, kv_pairs) in writes {
            store.put(kv_pairs)?;
        }
        Ok(())
    }
}

impl LmdbKeyValueStore {
    pub fn new(
        env: Arc<Env>,
        db: Database<SerdeBincode<ByteBuffer>, SerdeBincode<ByteBuffer>>,
    ) -> Self {
        LmdbKeyValueStore { env, db }
    }
}

impl Clone for LmdbKeyValueStore {
    fn clone(&self) -> Self {
        Self {
            db: self.db,
            env: self.env.clone(),
        }
    }
}

#[cfg(test)]
mod batched_put_tests {
    use std::collections::BTreeMap;
    use std::ops::Deref;

    use heed::EnvOpenOptions;
    use tempfile::TempDir;

    use super::*;
    use crate::rust::store::key_value_store::strict_atomic_mutate;

    pub(super) struct TestEnv {
        env: Arc<Env>,
        _dir: TempDir,
    }

    impl Deref for TestEnv {
        type Target = Arc<Env>;

        fn deref(&self) -> &Self::Target { &self.env }
    }

    pub(super) fn open_env() -> TestEnv {
        let scratch = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .unwrap()
            .join("target/shared-test-scratch");
        std::fs::create_dir_all(&scratch).unwrap();
        let dir = tempfile::Builder::new()
            .prefix("lmdb-")
            .tempdir_in(scratch)
            .unwrap();
        let mut builder = EnvOpenOptions::new();
        builder.map_size(10 * 1024 * 1024);
        builder.max_dbs(4);
        let env = unsafe { builder.open(dir.path()).unwrap() };
        TestEnv {
            env: Arc::new(env),
            _dir: dir,
        }
    }

    pub(super) fn open_store(env: &Arc<Env>, name: &str) -> LmdbKeyValueStore {
        let mut wtxn = env.write_txn().unwrap();
        let db = env.create_database(&mut wtxn, Some(name)).unwrap();
        wtxn.commit().unwrap();
        LmdbKeyValueStore::new(env.clone(), db)
    }

    // Bundles an owned TestEnv with the store so the Env closes and the
    // TempDir is removed when the test binding drops. Returned by the helper
    // tests that used to leak the dir.
    pub(super) struct TestLmdbStore {
        store: LmdbKeyValueStore,
        _env: TestEnv,
    }

    impl std::ops::Deref for TestLmdbStore {
        type Target = LmdbKeyValueStore;
        fn deref(&self) -> &Self::Target { &self.store }
    }

    pub(super) fn open_scoped_store(name: &str) -> TestLmdbStore {
        let env = open_env();
        let store = open_store(&env, name);
        TestLmdbStore { store, _env: env }
    }

    pub(super) fn kv(pairs: &[(&str, &str)]) -> Vec<(ByteBuffer, ByteBuffer)> {
        pairs
            .iter()
            .map(|(k, v)| (k.as_bytes().to_vec(), v.as_bytes().to_vec()))
            .collect()
    }

    #[derive(Clone)]
    struct InMemStore {
        map: Arc<std::sync::Mutex<BTreeMap<ByteBuffer, ByteBuffer>>>,
    }

    impl InMemStore {
        fn new() -> Self {
            Self {
                map: Arc::new(std::sync::Mutex::new(BTreeMap::new())),
            }
        }
    }

    impl KeyValueStore for InMemStore {
        fn as_any(&self) -> &dyn std::any::Any { self }

        fn with_value(
            &self,
            key: &ByteBuffer,
            reader: &mut crate::rust::store::key_value_store::ValueReader<'_>,
        ) -> Result<(), KvStoreError> {
            let map = self.map.lock().unwrap();
            reader(map.get(key).map(Vec::as_slice))
        }

        fn visit_entries(
            &self,
            reader: &mut crate::rust::store::key_value_store::EntryReader<'_>,
        ) -> Result<(), KvStoreError> {
            let map = self.map.lock().unwrap();
            for (key, value) in map.iter() {
                reader(key, value)?;
            }
            Ok(())
        }

        fn get(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
            let map = self.map.lock().unwrap();
            Ok(keys.iter().map(|k| map.get(k).cloned()).collect())
        }

        fn put(&self, kv_pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
            let mut map = self.map.lock().unwrap();
            for (k, v) in kv_pairs {
                map.insert(k, v);
            }
            Ok(())
        }

        fn put_one_if_absent(
            &self,
            key: ByteBuffer,
            value: ByteBuffer,
        ) -> Result<bool, KvStoreError> {
            let mut map = self.map.lock().unwrap();
            match map.entry(key) {
                std::collections::btree_map::Entry::Occupied(_) => Ok(false),
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(value);
                    Ok(true)
                }
            }
        }

        fn delete_if_value(
            &self,
            key: &ByteBuffer,
            expected: &ByteBuffer,
        ) -> Result<bool, KvStoreError> {
            let mut map = self.map.lock().unwrap();
            if map.get(key) != Some(expected) {
                return Ok(false);
            }
            Ok(map.remove(key).is_some())
        }

        fn delete(&self, keys: Vec<ByteBuffer>) -> Result<usize, KvStoreError> {
            let mut map = self.map.lock().unwrap();
            Ok(keys.iter().filter(|k| map.remove(*k).is_some()).count())
        }

        fn iterate(&self, _f: fn(ByteBuffer, ByteBuffer)) -> Result<(), KvStoreError> { Ok(()) }

        fn iterate_while(
            &self,
            _f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
        ) -> Result<(), KvStoreError> {
            Ok(())
        }

        fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

        fn to_map(&self) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
            Ok(self.map.lock().unwrap().clone())
        }

        fn print_store(&self) -> Result<(), KvStoreError> { Ok(()) }

        fn non_empty(&self) -> Result<bool, KvStoreError> {
            Ok(!self.map.lock().unwrap().is_empty())
        }

        fn size_bytes(&self) -> usize { 0 }
    }

    #[test]
    fn same_env_writes_land_in_one_transaction() {
        let env = open_env();
        let a = open_store(&env, "a");
        let b = open_store(&env, "b");

        batched_put(vec![(&a, kv(&[("k1", "v1")])), (&b, kv(&[("k2", "v2")]))]).unwrap();

        assert_eq!(a.get_one(&b"k1".to_vec()).unwrap(), Some(b"v1".to_vec()));
        assert_eq!(b.get_one(&b"k2".to_vec()).unwrap(), Some(b"v2".to_vec()));
    }

    #[test]
    fn cross_env_falls_back_to_independent_puts() {
        let env_a = open_env();
        let env_b = open_env();
        let a = open_store(&env_a, "a");
        let b = open_store(&env_b, "b");

        batched_put(vec![(&a, kv(&[("k1", "v1")])), (&b, kv(&[("k2", "v2")]))]).unwrap();

        assert_eq!(a.get_one(&b"k1".to_vec()).unwrap(), Some(b"v1".to_vec()));
        assert_eq!(b.get_one(&b"k2".to_vec()).unwrap(), Some(b"v2".to_vec()));
    }

    #[test]
    fn non_lmdb_store_falls_back_to_independent_puts() {
        let env = open_env();
        let a = open_store(&env, "a");
        let mem = InMemStore::new();

        batched_put(vec![(&a, kv(&[("k1", "v1")])), (&mem, kv(&[("k2", "v2")]))]).unwrap();

        assert_eq!(a.get_one(&b"k1".to_vec()).unwrap(), Some(b"v1".to_vec()));
        assert_eq!(mem.get_one(&b"k2".to_vec()).unwrap(), Some(b"v2".to_vec()));
    }

    #[test]
    fn empty_input_is_a_noop() { batched_put(vec![]).unwrap(); }

    #[test]
    fn strict_transaction_commits_same_environment_mutations() {
        let env = open_env();
        let a = open_store(&env, "strict-a");
        let b = open_store(&env, "strict-b");
        let mutations = [
            AtomicStoreMutation {
                store: &a,
                key: b"a".to_vec(),
                operation: AtomicStoreOperation::PutIfAbsentOrEqual(b"one".to_vec()),
            },
            AtomicStoreMutation {
                store: &b,
                key: b"b".to_vec(),
                operation: AtomicStoreOperation::CompareAndSwap {
                    expected: None,
                    replacement: Some(b"two".to_vec()),
                },
            },
        ];

        strict_atomic_mutate(&mutations).unwrap();

        assert_eq!(a.get_one(&b"a".to_vec()).unwrap(), Some(b"one".to_vec()));
        assert_eq!(b.get_one(&b"b".to_vec()).unwrap(), Some(b"two".to_vec()));
    }

    #[test]
    fn strict_unconditional_mutations_do_not_decode_replaced_values() {
        let env = open_env();
        let store = open_store(&env, "strict-replace-malformed");
        let root = b"root".to_vec();
        let obsolete = b"obsolete".to_vec();
        let mut writer = env.write_txn().unwrap();
        let raw = store.db.remap_data_type::<Bytes>();
        raw.put(&mut writer, &root, &[0xff]).unwrap();
        raw.put(&mut writer, &obsolete, &[0xff]).unwrap();
        writer.commit().unwrap();
        assert!(store.get_one(&root).is_err());
        assert!(store.get_one(&obsolete).is_err());

        strict_atomic_mutate(&[
            AtomicStoreMutation {
                store: &store,
                key: root.clone(),
                operation: AtomicStoreOperation::Put(b"next".to_vec()),
            },
            AtomicStoreMutation {
                store: &store,
                key: obsolete.clone(),
                operation: AtomicStoreOperation::Delete,
            },
        ])
        .unwrap();

        assert_eq!(store.get_one(&root).unwrap(), Some(b"next".to_vec()));
        assert_eq!(store.get_one(&obsolete).unwrap(), None);
    }

    #[test]
    fn strict_transaction_rolls_back_every_mutation_on_conflict() {
        let env = open_env();
        let a = open_store(&env, "rollback-a");
        let b = open_store(&env, "rollback-b");
        a.put_one(b"guard".to_vec(), b"current".to_vec()).unwrap();
        let mutations = [
            AtomicStoreMutation {
                store: &b,
                key: b"uncommitted".to_vec(),
                operation: AtomicStoreOperation::Put(b"value".to_vec()),
            },
            AtomicStoreMutation {
                store: &a,
                key: b"guard".to_vec(),
                operation: AtomicStoreOperation::CompareAndSwap {
                    expected: Some(b"stale".to_vec()),
                    replacement: Some(b"next".to_vec()),
                },
            },
        ];

        assert!(matches!(
            strict_atomic_mutate(&mutations),
            Err(KvStoreError::TransactionConflict(_))
        ));
        assert_eq!(
            a.get_one(&b"guard".to_vec()).unwrap(),
            Some(b"current".to_vec())
        );
        assert_eq!(b.get_one(&b"uncommitted".to_vec()).unwrap(), None);
    }

    #[test]
    fn strict_transaction_rejects_cross_environment_mutations() {
        let env_a = open_env();
        let env_b = open_env();
        let a = open_store(&env_a, "cross-a");
        let b = open_store(&env_b, "cross-b");
        let mutations = [
            AtomicStoreMutation {
                store: &a,
                key: b"a".to_vec(),
                operation: AtomicStoreOperation::Put(b"one".to_vec()),
            },
            AtomicStoreMutation {
                store: &b,
                key: b"b".to_vec(),
                operation: AtomicStoreOperation::Put(b"two".to_vec()),
            },
        ];

        assert!(matches!(
            strict_atomic_mutate(&mutations),
            Err(KvStoreError::AtomicityUnavailable(_))
        ));
        assert_eq!(a.get_one(&b"a".to_vec()).unwrap(), None);
        assert_eq!(b.get_one(&b"b".to_vec()).unwrap(), None);
    }

    #[test]
    fn state_import_duplicate_cas_guards_repeat_conflict_without_external_progress() {
        let env = open_env();
        let store = open_store(&env, "import-duplicate-guards");
        let mutation = AtomicStoreMutation {
            store: &store,
            key: b"alias".to_vec(),
            operation: AtomicStoreOperation::CompareAndSwap {
                expected: None,
                replacement: Some(b"value".to_vec()),
            },
        };
        for _ in 0..3 {
            let duplicate = AtomicStoreMutation {
                store: &store,
                key: mutation.key.clone(),
                operation: mutation.operation.clone(),
            };
            let first = AtomicStoreMutation {
                store: &store,
                key: mutation.key.clone(),
                operation: mutation.operation.clone(),
            };
            assert!(matches!(
                strict_atomic_mutate(&[first, duplicate]),
                Err(KvStoreError::TransactionConflict(_))
            ));
            assert_eq!(store.get_one(&mutation.key).unwrap(), None);
        }
        strict_atomic_mutate(&[mutation]).unwrap();
        assert_eq!(
            store.get_one(&b"alias".to_vec()).unwrap(),
            Some(b"value".to_vec())
        );
    }

    #[test]
    fn compare_and_swap_has_one_winner_under_concurrency() {
        let env = open_env();
        let store = Arc::new(open_store(&env, "cas-race"));
        let barrier = Arc::new(std::sync::Barrier::new(16));
        let handles = (0u8..16)
            .map(|value| {
                let store = store.clone();
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    strict_atomic_mutate(&[AtomicStoreMutation {
                        store: store.as_ref(),
                        key: b"winner".to_vec(),
                        operation: AtomicStoreOperation::CompareAndSwap {
                            expected: None,
                            replacement: Some(vec![value]),
                        },
                    }])
                })
            })
            .collect::<Vec<_>>();

        let winners = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .filter(Result::is_ok)
            .count();

        assert_eq!(winners, 1);
        assert!(store.get_one(&b"winner".to_vec()).unwrap().is_some());
    }

    #[test]
    fn shares_one_lmdb_env_only_for_lmdb_stores_on_one_env() {
        let env = open_env();
        let (a, b) = (open_store(&env, "a"), open_store(&env, "b"));
        let other = open_store(&open_env(), "c");
        let mem = InMemStore::new();
        assert!(shares_one_lmdb_env(&[&a, &b]));
        assert!(!shares_one_lmdb_env(&[&a, &other]));
        assert!(!shares_one_lmdb_env(&[&a, &mem]));
    }

    #[test]
    fn single_store_batches_trivially() {
        let env = open_env();
        let a = open_store(&env, "a");

        batched_put(vec![(&a, kv(&[("k1", "v1"), ("k2", "v2")]))]).unwrap();

        assert_eq!(a.get_one(&b"k1".to_vec()).unwrap(), Some(b"v1".to_vec()));
        assert_eq!(a.get_one(&b"k2".to_vec()).unwrap(), Some(b"v2".to_vec()));
    }
}

#[cfg(test)]
mod store_tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::batched_put_tests::{
        kv, open_env, open_scoped_store, open_store, TestEnv, TestLmdbStore,
    };
    use super::*;

    fn new_store() -> (TestEnv, LmdbKeyValueStore) {
        let env = open_env();
        let store = open_store(&env, "s");
        (env, store)
    }

    fn seeded_store() -> (TestEnv, LmdbKeyValueStore) {
        let (env, store) = new_store();
        store
            .put(kv(&[("k1", "v1"), ("k2", "v2"), ("k3", "v3")]))
            .unwrap();
        (env, store)
    }

    #[test]
    fn get_returns_values_in_key_order_with_none_for_missing() {
        let (_env, store) = seeded_store();
        let results = store
            .get(&vec![b"k2".to_vec(), b"missing".to_vec(), b"k1".to_vec()])
            .unwrap();
        assert_eq!(results, vec![
            Some(b"v2".to_vec()),
            None,
            Some(b"v1".to_vec())
        ]);
    }

    #[test]
    fn borrowed_value_is_the_mapped_payload_and_preserves_writer_encoding() {
        let (_env, store) = new_store();
        let key = vec![1];
        let value = vec![7; 4096];
        store.put(vec![(key.clone(), value.clone())]).unwrap();
        let transaction = store.env.read_txn().unwrap();
        let database = store.db.remap_data_type::<Bytes>();
        let encoded = database.get(&transaction, &key).unwrap().unwrap();
        assert_eq!(encoded, bincode::serialize(&value).unwrap());
        let expected_address = encoded[8..].as_ptr();
        drop(transaction);
        let mut calls = 0;
        store
            .with_value(&key, &mut |bytes| {
                calls += 1;
                let bytes = bytes.unwrap();
                assert_eq!(bytes, value);
                assert_eq!(bytes.as_ptr(), expected_address);
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, 1);
        store
            .with_value(&vec![2], &mut |bytes| {
                calls += 1;
                assert!(bytes.is_none());
                Ok(())
            })
            .unwrap();
        assert_eq!(calls, 2);
    }

    #[test]
    fn borrowed_value_keeps_its_snapshot_across_a_concurrent_commit() {
        let (_env, store) = new_store();
        let key = vec![1];
        store.put(vec![(key.clone(), vec![7; 4096])]).unwrap();
        let writer = store.clone();
        let writer_key = key.clone();
        let (begin_tx, begin_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            begin_rx.recv().unwrap();
            writer.put(vec![(writer_key, vec![8; 4096])]).unwrap();
            done_tx.send(()).unwrap();
        });
        store
            .with_value(&key, &mut |bytes| {
                let bytes = bytes.unwrap();
                assert!(bytes.iter().all(|byte| *byte == 7));
                begin_tx.send(()).unwrap();
                done_rx
                    .recv_timeout(std::time::Duration::from_secs(10))
                    .unwrap();
                assert!(bytes.iter().all(|byte| *byte == 7));
                Err(KvStoreError::InvalidArgument(
                    "injected callback failure".to_string(),
                ))
            })
            .unwrap_err();
        thread.join().unwrap();
        store
            .with_value(&key, &mut |bytes| {
                assert!(bytes.unwrap().iter().all(|byte| *byte == 8));
                Ok(())
            })
            .unwrap();
    }

    #[test]
    fn malformed_outer_lengths_never_reach_the_borrowed_callback() {
        let (_env, store) = new_store();
        let key = vec![1];
        for declared in [1u64, 4096, u64::MAX] {
            let mut transaction = store.env.write_txn().unwrap();
            store
                .db
                .remap_data_type::<Bytes>()
                .put(&mut transaction, &key, &declared.to_le_bytes())
                .unwrap();
            transaction.commit().unwrap();
            let mut calls = 0;
            assert!(store
                .with_value(&key, &mut |_| {
                    calls += 1;
                    Ok(())
                })
                .is_err());
            assert_eq!(calls, 0);
        }
    }

    #[test]
    fn put_overwrites_existing_keys() {
        let (_env, store) = seeded_store();
        store.put(kv(&[("k1", "updated")])).unwrap();
        assert_eq!(
            store.get_one(&b"k1".to_vec()).unwrap(),
            Some(b"updated".to_vec())
        );
    }

    #[test]
    fn borrowed_scan_visits_each_mapped_payload_once_and_releases_on_error() {
        let (_env, store) = seeded_store();
        let transaction = store.env.read_txn().unwrap();
        let addresses = store
            .db
            .remap_types::<Bytes, Bytes>()
            .iter(&transaction)
            .unwrap()
            .map(|entry| {
                let (key, value) = entry.unwrap();
                let key = bincode::deserialize::<&[u8]>(key).unwrap();
                let value = bincode::deserialize::<&[u8]>(value).unwrap();
                (
                    key.to_vec(),
                    (key.as_ptr() as usize, value.as_ptr() as usize),
                )
            })
            .collect::<BTreeMap<_, _>>();
        drop(transaction);
        let mut visited = BTreeMap::new();
        store
            .visit_entries(&mut |key, value| {
                assert_eq!(
                    addresses[key],
                    (key.as_ptr() as usize, value.as_ptr() as usize)
                );
                assert!(visited.insert(key.to_vec(), value.to_vec()).is_none());
                Ok(())
            })
            .unwrap();
        assert_eq!(visited, store.to_map().unwrap());
        let mut calls = 0;
        let error = KvStoreError::InvalidArgument("injected visitor error".to_string());
        assert_eq!(
            store.visit_entries(&mut |_, _| {
                calls += 1;
                Err(error.clone())
            }),
            Err(error)
        );
        assert_eq!(calls, 1);
        assert_eq!(store.to_map().unwrap(), visited);
    }

    #[test]
    fn borrowed_scan_retains_one_snapshot_across_concurrent_replacement() {
        let (_env, store) = seeded_store();
        let expected = store.to_map().unwrap();
        let writer = store.clone();
        let (begin_tx, begin_rx) = std::sync::mpsc::channel();
        let (done_tx, done_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            begin_rx.recv().unwrap();
            writer
                .put(kv(&[
                    ("k1", "new1"),
                    ("k2", "new2"),
                    ("k3", "new3"),
                    ("k4", "new4"),
                ]))
                .unwrap();
            done_tx.send(()).unwrap();
        });
        let mut observed = BTreeMap::new();
        store
            .visit_entries(&mut |key, value| {
                if observed.is_empty() {
                    begin_tx.send(()).unwrap();
                    done_rx
                        .recv_timeout(std::time::Duration::from_secs(10))
                        .unwrap();
                }
                observed.insert(key.to_vec(), value.to_vec());
                Ok(())
            })
            .unwrap();
        thread.join().unwrap();
        assert_eq!(observed, expected);
        assert_eq!(store.to_map().unwrap().len(), 4);
        assert_eq!(
            store.get_one(&b"k1".to_vec()).unwrap(),
            Some(b"new1".to_vec())
        );
    }

    #[test]
    fn borrowed_scan_rejects_malformed_outer_keys_and_values_before_visiting() {
        for corrupt_key in [false, true] {
            for declared in [1u64, 4096, u64::MAX] {
                let (_env, store) = new_store();
                let valid = bincode::serialize(&vec![1u8]).unwrap();
                let corrupt = declared.to_le_bytes();
                let (key, value) = if corrupt_key {
                    (corrupt.as_slice(), valid.as_slice())
                } else {
                    (valid.as_slice(), corrupt.as_slice())
                };
                let mut transaction = store.env.write_txn().unwrap();
                store
                    .db
                    .remap_types::<Bytes, Bytes>()
                    .put(&mut transaction, key, value)
                    .unwrap();
                transaction.commit().unwrap();
                let mut calls = 0;
                assert!(store
                    .visit_entries(&mut |_, _| {
                        calls += 1;
                        Ok(())
                    })
                    .is_err());
                assert_eq!(calls, 0);
            }
        }
    }

    #[test]
    fn put_one_if_absent_inserts_once_and_keeps_first_value() {
        let (_env, store) = new_store();
        assert!(store
            .put_one_if_absent(b"k".to_vec(), b"first".to_vec())
            .unwrap());
        assert!(!store
            .put_one_if_absent(b"k".to_vec(), b"second".to_vec())
            .unwrap());
        assert_eq!(
            store.get_one(&b"k".to_vec()).unwrap(),
            Some(b"first".to_vec())
        );
    }

    #[test]
    fn delete_returns_count_of_keys_actually_removed() {
        let (_env, store) = seeded_store();
        let deleted = store
            .delete(vec![b"k1".to_vec(), b"missing".to_vec(), b"k3".to_vec()])
            .unwrap();
        assert_eq!(deleted, 2);
        assert_eq!(store.get_one(&b"k1".to_vec()).unwrap(), None);
        assert_eq!(
            store.get_one(&b"k2".to_vec()).unwrap(),
            Some(b"v2".to_vec())
        );
    }

    #[test]
    fn conditional_delete_preserves_different_and_absent_values() {
        let (_env, store) = seeded_store();
        let key = b"k1".to_vec();
        assert!(!store.delete_if_value(&key, &b"other".to_vec()).unwrap());
        assert_eq!(store.get_one(&key).unwrap(), Some(b"v1".to_vec()));
        assert!(store.delete_if_value(&key, &b"v1".to_vec()).unwrap());
        assert!(!store.delete_if_value(&key, &b"v1".to_vec()).unwrap());
        assert_eq!(
            store.get_one(&b"k2".to_vec()).unwrap(),
            Some(b"v2".to_vec())
        );
    }

    #[test]
    fn concurrent_conditional_deletes_remove_one_lmdb_record() {
        let env = open_env();
        let stores = [open_store(&env, "shared"), open_store(&env, "shared")];
        stores[0]
            .put_one(b"key".to_vec(), b"value".to_vec())
            .unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = stores
            .into_iter()
            .map(|store| {
                let barrier = barrier.clone();
                std::thread::spawn(move || {
                    barrier.wait();
                    store
                        .delete_if_value(&b"key".to_vec(), &b"value".to_vec())
                        .unwrap()
                })
            })
            .collect();
        let removed = handles
            .into_iter()
            .map(|handle| usize::from(handle.join().unwrap()))
            .sum::<usize>();
        assert_eq!(removed, 1);
        assert_eq!(
            open_store(&env, "shared")
                .get_one(&b"key".to_vec())
                .unwrap(),
            None
        );
    }

    #[test]
    fn iterate_visits_every_entry() {
        static VISITED: AtomicUsize = AtomicUsize::new(0);
        fn visit(_key: ByteBuffer, _value: ByteBuffer) { VISITED.fetch_add(1, Ordering::SeqCst); }

        let (_env, store) = seeded_store();
        store.iterate(visit).unwrap();
        assert_eq!(VISITED.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn iterate_while_stops_when_callback_returns_false() {
        let (_env, store) = seeded_store();
        let mut seen = Vec::new();
        store
            .iterate_while(&mut |key, _value| {
                seen.push(key);
                Ok(seen.len() < 2)
            })
            .unwrap();
        assert_eq!(seen.len(), 2);
    }

    #[test]
    fn iterate_while_propagates_callback_errors() {
        let (_env, store) = seeded_store();
        let result = store.iterate_while(&mut |_key, _value| {
            Err(KvStoreError::InvalidArgument("boom".to_string()))
        });
        assert_eq!(
            result,
            Err(KvStoreError::InvalidArgument("boom".to_string()))
        );
    }

    #[test]
    fn to_map_and_print_store_reflect_all_entries() {
        let (_env, store) = seeded_store();
        let map = store.to_map().unwrap();
        assert_eq!(map.len(), 3);
        assert_eq!(map.get(b"k2".as_slice()), Some(&b"v2".to_vec()));
        store.print_store().unwrap();
    }

    #[test]
    fn entry_count_tracks_puts_and_deletes() {
        let store = open_store(&open_env(), "s");
        assert_eq!(store.entry_count().unwrap(), Some(0));
        store.put_one(b"a".to_vec(), b"v".to_vec()).unwrap();
        store.put_one(b"b".to_vec(), b"v".to_vec()).unwrap();
        store.put_one(b"a".to_vec(), b"w".to_vec()).unwrap();
        assert_eq!(store.entry_count().unwrap(), Some(2));
        store.delete(vec![b"a".to_vec()]).unwrap();
        assert_eq!(store.entry_count().unwrap(), Some(1));
    }

    #[test]
    fn non_empty_flips_when_first_entry_lands() {
        let (_env, store) = new_store();
        assert!(!store.non_empty().unwrap());
        store.put_one(b"k".to_vec(), b"v".to_vec()).unwrap();
        assert!(store.non_empty().unwrap());
    }

    #[test]
    fn boxed_clone_shares_the_same_database() {
        let (_env, store) = seeded_store();
        let boxed: Box<dyn KeyValueStore> = store.clone_box();
        let cloned = boxed.clone();
        assert_eq!(
            cloned.get_one(&b"k1".to_vec()).unwrap(),
            Some(b"v1".to_vec())
        );
        cloned.put_one(b"k4".to_vec(), b"v4".to_vec()).unwrap();
        assert_eq!(
            store.get_one(&b"k4".to_vec()).unwrap(),
            Some(b"v4".to_vec())
        );
    }

    #[test]
    fn trait_contains_and_atomic_put_if_absent_work_through_lmdb() {
        let (_env, store) = seeded_store();
        assert_eq!(
            store
                .contains(&vec![b"k1".to_vec(), b"missing".to_vec()])
                .unwrap(),
            vec![true, false]
        );

        store
            .put_if_absent(kv(&[("k1", "clobbered"), ("k9", "fresh")]))
            .unwrap();
        assert_eq!(
            store.get_one(&b"k1".to_vec()).unwrap(),
            Some(b"v1".to_vec())
        );
        assert_eq!(
            store.get_one(&b"k9".to_vec()).unwrap(),
            Some(b"fresh".to_vec())
        );
        store
            .put_if_absent(kv(&[("new", "first"), ("new", "second"), ("k9", "later")]))
            .unwrap();
        assert_eq!(
            store.get_one(&b"new".to_vec()).unwrap(),
            Some(b"first".to_vec())
        );
        assert_eq!(
            store.get_one(&b"k9".to_vec()).unwrap(),
            Some(b"fresh".to_vec())
        );
    }

    #[test]
    fn atomic_put_if_absent_rolls_back_an_earlier_insert_on_late_error() {
        let (_env, store) = new_store();
        let result = store.put_if_absent(vec![
            (b"first".to_vec(), b"value".to_vec()),
            (vec![0; 4096], b"invalid key".to_vec()),
        ]);
        assert!(result.is_err());
        assert_eq!(store.get_one(&b"first".to_vec()).unwrap(), None);
    }

    fn seeded_store_at(keys: &[&[u8]]) -> TestLmdbStore {
        let store = open_scoped_store("scan");
        let pairs: Vec<(ByteBuffer, ByteBuffer)> =
            keys.iter().map(|k| (k.to_vec(), k.to_vec())).collect();
        store.put(pairs).unwrap();
        store
    }

    #[test]
    fn scan_page_returns_empty_store_without_next() {
        let store = open_scoped_store("empty");
        let page = store.scan_page(None, 16).unwrap();
        assert!(page.rows.is_empty());
        assert!(page.next.is_none(), "empty store never has a next cursor");
    }

    #[test]
    fn scan_page_walks_same_length_keys_in_byte_order() {
        // 32-byte Blake2b-shaped keys — the rspace/history production case.
        let keys: Vec<Vec<u8>> = (0u8..10).map(|n| vec![n; 32]).collect();
        let refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        let store = seeded_store_at(&refs);

        let mut seen: Vec<ByteBuffer> = Vec::new();
        let mut cursor: Option<ByteBuffer> = None;
        loop {
            let page = store.scan_page(cursor.as_deref(), 3).unwrap();
            assert!(page.rows.len() <= 3);
            seen.extend(page.rows.iter().map(|(k, _)| k.clone()));
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(seen, keys, "every key visited exactly once in byte order");
    }

    #[test]
    fn scan_page_cursor_is_exclusive() {
        let keys: Vec<Vec<u8>> = (0u8..5).map(|n| vec![n; 32]).collect();
        let refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        let store = seeded_store_at(&refs);

        let first = store.scan_page(None, 2).unwrap();
        assert_eq!(first.rows.iter().map(|(k, _)| k).collect::<Vec<_>>(), vec![
            &keys[0], &keys[1]
        ]);
        let second = store.scan_page(first.next.as_deref(), 2).unwrap();
        assert_eq!(
            second.rows.iter().map(|(k, _)| k).collect::<Vec<_>>(),
            vec![&keys[2], &keys[3]]
        );
        let third = store.scan_page(second.next.as_deref(), 2).unwrap();
        assert_eq!(third.rows.iter().map(|(k, _)| k).collect::<Vec<_>>(), vec![
            &keys[4]
        ]);
        assert!(
            third.next.is_none(),
            "page below limit must not request another"
        );
    }

    #[test]
    fn scan_page_values_round_trip() {
        let store = open_scoped_store("values");
        store
            .put(vec![
                (b"aa".to_vec(), b"alpha".to_vec()),
                (b"bb".to_vec(), b"beta".to_vec()),
            ])
            .unwrap();
        let page = store.scan_page(None, 16).unwrap();
        assert_eq!(page.rows, vec![
            (b"aa".to_vec(), b"alpha".to_vec()),
            (b"bb".to_vec(), b"beta".to_vec()),
        ]);
    }

    #[test]
    fn scan_page_limit_out_of_range_is_rejected() {
        let store = open_scoped_store("bounds");
        assert!(matches!(
            store.scan_page(None, 0),
            Err(KvStoreError::InvalidArgument(_))
        ));
        assert!(matches!(
            store.scan_page(None, 1025),
            Err(KvStoreError::InvalidArgument(_))
        ));
    }

    #[test]
    fn scan_page_cursor_past_the_end_returns_empty() {
        let keys: Vec<Vec<u8>> = (0u8..3).map(|n| vec![n; 32]).collect();
        let refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        let store = seeded_store_at(&refs);

        let past_end = vec![0xff; 32];
        let page = store.scan_page(Some(&past_end), 16).unwrap();
        assert!(page.rows.is_empty());
        assert!(page.next.is_none());
    }

    // Run manually:
    // cargo test -p shared --release concurrent_point_reads -- --ignored --nocapture
    //
    // Point reads per second from 1, 16 and 64 concurrent tasks on a runtime
    // with a worker per core. Throughput should grow with the readers; a read
    // path that serializes callers caps it near the single-reader rate.
    #[tokio::test(flavor = "multi_thread", worker_threads = 16)]
    #[ignore]
    async fn concurrent_point_reads_scale_with_readers() {
        let _ = tracing_subscriber::fmt().with_test_writer().try_init();
        let store = open_scoped_store("reads");
        let keys: Arc<Vec<ByteBuffer>> =
            Arc::new((0..1024u32).map(|i| i.to_be_bytes().to_vec()).collect());
        store
            .put(keys.iter().map(|key| (key.clone(), key.clone())).collect())
            .unwrap();

        for readers in [1usize, 16, 64] {
            let reads = Arc::new(AtomicUsize::new(0));
            let window = std::time::Duration::from_secs(2);
            let deadline = std::time::Instant::now() + window;
            let tasks: Vec<_> = (0..readers)
                .map(|reader| {
                    let (store, keys, reads) = (store.clone(), keys.clone(), reads.clone());
                    tokio::spawn(async move {
                        let mut index = reader;
                        while std::time::Instant::now() < deadline {
                            store.get_one(&keys[index % keys.len()]).unwrap();
                            reads.fetch_add(1, Ordering::Relaxed);
                            index += readers;
                            tokio::task::yield_now().await;
                        }
                    })
                })
                .collect();
            for task in tasks {
                task.await.unwrap();
            }
            tracing::info!(
                target: "f1r3.bench.lmdb_point_reads",
                readers,
                reads_per_second = reads.load(Ordering::Relaxed) as f64 / window.as_secs_f64(),
                "concurrent point reads"
            );
        }
    }
}
