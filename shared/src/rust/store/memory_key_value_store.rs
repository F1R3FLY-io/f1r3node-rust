use std::collections::BTreeMap;
use std::ops::Bound;
use std::sync::{Arc, RwLock};

use super::atomic_store::AtomicStoreGroup;
use super::key_value_store::{
    check_scan_limit, AtomicStoreMutation, AtomicStoreOperation, EntryReader, KeyValueStore,
    KvStoreError, StorePage, ValueReader,
};
use super::soak_snapshot::encode_length_prefixed;
use crate::rust::ByteBuffer;

type Records = BTreeMap<Vec<u8>, Vec<u8>>;

const LENGTH_PREFIX_BYTES: usize = std::mem::size_of::<u64>();

const INLINE_KEY_BYTES: usize = 64;

fn with_encoded_key<T>(key: &[u8], f: impl FnOnce(&[u8]) -> T) -> T {
    match LENGTH_PREFIX_BYTES.checked_add(key.len()) {
        Some(length) if length <= INLINE_KEY_BYTES => {
            let mut encoded = [0u8; INLINE_KEY_BYTES];
            encoded[..LENGTH_PREFIX_BYTES].copy_from_slice(&(key.len() as u64).to_le_bytes());
            encoded[LENGTH_PREFIX_BYTES..length].copy_from_slice(key);
            f(&encoded[..length])
        }
        _ => f(&encode_length_prefixed(key)),
    }
}

#[derive(Default)]
pub(crate) struct MemoryState {
    pub(crate) tables: BTreeMap<u64, Records>,
    next_table: u64,
}

#[derive(Default)]
pub struct MemoryEnvironment {
    pub(crate) state: RwLock<MemoryState>,
}

impl MemoryEnvironment {
    pub fn new() -> Self { Self::default() }

    pub fn create_store(self: &Arc<Self>) -> MemoryKeyValueStore {
        let mut state = self.state.write().unwrap_or_else(|e| e.into_inner());
        let table = state.next_table;
        state.next_table = table
            .checked_add(1)
            .expect("memory table identifiers exhausted");
        state.tables.insert(table, BTreeMap::new());
        MemoryKeyValueStore {
            environment: self.clone(),
            table,
        }
    }
}

#[derive(Clone)]
pub struct MemoryKeyValueStore {
    pub(crate) environment: Arc<MemoryEnvironment>,
    pub(crate) table: u64,
}

impl Default for MemoryKeyValueStore {
    fn default() -> Self { Self::new() }
}

impl MemoryKeyValueStore {
    pub fn new() -> Self { Arc::new(MemoryEnvironment::new()).create_store() }

    fn with_rows_mut<T>(&self, f: impl FnOnce(&mut Records) -> T) -> T {
        let mut state = self
            .environment
            .state
            .write()
            .unwrap_or_else(|e| e.into_inner());
        f(state
            .tables
            .get_mut(&self.table)
            .expect("memory table missing"))
    }

    fn with_rows<T>(&self, f: impl FnOnce(&Records) -> T) -> T {
        let state = self
            .environment
            .state
            .read()
            .unwrap_or_else(|e| e.into_inner());
        f(state.tables.get(&self.table).expect("memory table missing"))
    }

    pub fn clear(&self) { self.with_rows_mut(Records::clear); }

    pub fn num_records(&self) -> usize { self.with_rows(Records::len) }
}

impl KeyValueStore for MemoryKeyValueStore {
    fn entry_count(&self) -> Result<Option<usize>, KvStoreError> {
        Ok(Some(self.with_rows(|rows| rows.len())))
    }
    fn as_any(&self) -> &dyn std::any::Any { self }

    fn get(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
        Ok(self.with_rows(|rows| {
            keys.iter()
                .map(|key| rows.get(&encode_length_prefixed(key)).cloned())
                .collect()
        }))
    }

    // Changed by the dev merge of 2026-11-18 (DR-138): the branch's in-memory
    // store lent the stored bytes to the reader under its snapshot guard, and
    // `in_memory_framing_never_copies_the_cold_payload` pins that no read
    // copies a cold payload. The reader runs under the environment's read
    // lock, and the lookup key is encoded without a heap allocation.
    // fn with_value(
    //     &self,
    //     key: &ByteBuffer,
    //     reader: &mut ValueReader<'_>,
    // ) -> Result<(), KvStoreError> {
    //     let value = self.with_rows(|rows| rows.get(&encode_length_prefixed(key)).cloned());
    //     reader(value.as_deref())
    // }
    //
    // fn visit_entries(&self, reader: &mut EntryReader<'_>) -> Result<(), KvStoreError> {
    //     let snapshot: Vec<(ByteBuffer, ByteBuffer)> = self.with_rows(|rows| {
    //         rows.iter()
    //             .map(|(key, value)| (key[8..].to_vec(), value.clone()))
    //             .collect()
    //     });
    //     for (key, value) in &snapshot {
    //         reader(key, value)?;
    //     }
    //     Ok(())
    // }
    fn with_value(
        &self,
        key: &ByteBuffer,
        reader: &mut ValueReader<'_>,
    ) -> Result<(), KvStoreError> {
        with_encoded_key(key, |encoded| {
            self.with_rows(|rows| reader(rows.get(encoded).map(Vec::as_slice)))
        })
    }

    fn visit_entries(&self, reader: &mut EntryReader<'_>) -> Result<(), KvStoreError> {
        self.with_rows(|rows| {
            for (key, value) in rows {
                reader(&key[LENGTH_PREFIX_BYTES..], value)?;
            }
            Ok(())
        })
    }

    fn put(&self, pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
        self.with_rows_mut(|rows| {
            for (key, value) in pairs {
                rows.insert(encode_length_prefixed(&key), value);
            }
        });
        Ok(())
    }

    fn put_one_if_absent(&self, key: ByteBuffer, value: ByteBuffer) -> Result<bool, KvStoreError> {
        self.with_rows_mut(|rows| match rows.entry(encode_length_prefixed(&key)) {
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(value);
                Ok(true)
            }
            std::collections::btree_map::Entry::Occupied(_) => Ok(false),
        })
    }

    fn put_if_absent(&self, kv_pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
        self.with_rows_mut(|rows| {
            for (key, value) in kv_pairs {
                rows.entry(encode_length_prefixed(&key)).or_insert(value);
            }
        });
        Ok(())
    }

    fn strict_atomic_mutate(
        &self,
        mutations: &[AtomicStoreMutation<'_>],
    ) -> Result<(), KvStoreError> {
        let mut stores: Vec<Arc<dyn KeyValueStore>> = Vec::with_capacity(mutations.len());
        for mutation in mutations {
            let store = mutation
                .store
                .as_any()
                .downcast_ref::<MemoryKeyValueStore>()
                .ok_or_else(|| {
                    KvStoreError::AtomicityUnavailable(
                        "strict memory transaction includes a non-memory store".to_string(),
                    )
                })?;
            if !Arc::ptr_eq(&self.environment, &store.environment) {
                return Err(KvStoreError::AtomicityUnavailable(
                    "strict memory transaction spans multiple environments".to_string(),
                ));
            }
            stores.push(Arc::new(store.clone()));
        }
        if stores.is_empty() {
            return Ok(());
        }
        AtomicStoreGroup::new(stores)?.transaction(|transaction| {
            for (index, mutation) in mutations.iter().enumerate() {
                match &mutation.operation {
                    AtomicStoreOperation::Put(value) => {
                        transaction.put(index, mutation.key.clone(), value.clone())?;
                    }
                    AtomicStoreOperation::PutIfAbsentOrEqual(value) => {
                        match transaction.get(index, &mutation.key)? {
                            Some(existing) if existing != *value => {
                                return Err(KvStoreError::TransactionConflict(format!(
                                    "existing value differs for key {}",
                                    hex::encode(&mutation.key)
                                )));
                            }
                            Some(_) => {}
                            None => transaction.put(index, mutation.key.clone(), value.clone())?,
                        }
                    }
                    AtomicStoreOperation::Delete => {
                        transaction.delete(index, &mutation.key)?;
                    }
                    AtomicStoreOperation::CompareAndSwap {
                        expected,
                        replacement,
                    } => {
                        let current = transaction.get(index, &mutation.key)?;
                        if current.as_ref() != expected.as_ref() {
                            return Err(KvStoreError::TransactionConflict(format!(
                                "compare-and-swap expectation failed for key {}",
                                hex::encode(&mutation.key)
                            )));
                        }
                        match replacement {
                            Some(value) => {
                                transaction.put(index, mutation.key.clone(), value.clone())?
                            }
                            None => {
                                transaction.delete(index, &mutation.key)?;
                            }
                        }
                    }
                }
            }
            Ok(())
        })
    }

    fn supports_strict_atomic_mutate(&self) -> bool { true }

    fn delete(&self, keys: Vec<ByteBuffer>) -> Result<usize, KvStoreError> {
        Ok(self.with_rows_mut(|rows| {
            keys.into_iter()
                .filter(|key| rows.remove(&encode_length_prefixed(key)).is_some())
                .count()
        }))
    }

    fn delete_if_value(
        &self,
        key: &ByteBuffer,
        expected: &ByteBuffer,
    ) -> Result<bool, KvStoreError> {
        self.with_rows_mut(|rows| {
            let key = encode_length_prefixed(key);
            if rows.get(&key) != Some(expected) {
                return Ok(false);
            }
            rows.remove(&key);
            Ok(true)
        })
    }

    fn iterate(&self, f: fn(ByteBuffer, ByteBuffer)) -> Result<(), KvStoreError> {
        self.iterate_while(&mut |key, value| {
            f(key, value);
            Ok(true)
        })
    }

    fn iterate_while(
        &self,
        f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
    ) -> Result<(), KvStoreError> {
        let mut after = std::ops::Bound::Unbounded;
        loop {
            let next = self.with_rows(|rows| {
                rows.range((after.clone(), std::ops::Bound::Unbounded))
                    .next()
                    .map(|(key, value)| (key.clone(), value.clone()))
            });
            let Some((key, value)) = next else {
                break;
            };
            after = std::ops::Bound::Excluded(key.clone());
            if !f(key[8..].to_vec(), value)? {
                break;
            }
        }
        Ok(())
    }

    /// Cursor-paginated scan matching [`KeyValueStore::scan_page`] semantics.
    /// Rows are stored length-prefixed internally (8-byte big-endian length
    /// via `encode_length_prefixed`), but the cursor and returned keys are
    /// raw bytes. The order BTreeMap visits them in is the same as the order
    /// `LmdbKeyValueStore::scan_page` returns, by construction: both encode
    /// the length prefix before the raw bytes, so same-length keys sort by
    /// raw bytes and different-length keys sort by length first.
    fn scan_page(&self, after: Option<&[u8]>, limit: usize) -> Result<StorePage, KvStoreError> {
        check_scan_limit(limit)?;
        let encoded_after = after.map(encode_length_prefixed);
        let start: Bound<Vec<u8>> = match encoded_after {
            Some(bytes) => Bound::Excluded(bytes),
            None => Bound::Unbounded,
        };
        let rows: Vec<(ByteBuffer, ByteBuffer)> = self.with_rows(|rows| {
            rows.range((start, Bound::Unbounded))
                .take(limit)
                .map(|(key, value)| (key[8..].to_vec(), value.clone()))
                .collect()
        });
        let next =
            (rows.len() == limit).then(|| rows.last().expect("positive page limit").0.clone());
        Ok(StorePage { rows, next })
    }

    fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

    fn to_map(&self) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
        let mut result = BTreeMap::new();
        self.iterate_while(&mut |key, value| {
            result.insert(key, value);
            Ok(true)
        })?;
        Ok(result)
    }

    fn print_store(&self) -> Result<(), KvStoreError> {
        for (key, value) in self.to_map()? {
            println!(
                "Key: {:?}, Value: {:?}",
                hex::encode(key),
                hex::encode(value)
            );
        }
        Ok(())
    }

    fn non_empty(&self) -> Result<bool, KvStoreError> { Ok(self.num_records() != 0) }

    fn size_bytes(&self) -> usize {
        self.with_rows(|rows| rows.iter().map(|(k, v)| k.len() - 8 + v.len()).sum())
    }
}

#[cfg(test)]
mod scan_tests {
    use super::*;

    fn seeded(keys: &[&[u8]]) -> MemoryKeyValueStore {
        let store = MemoryKeyValueStore::new();
        let pairs: Vec<(ByteBuffer, ByteBuffer)> =
            keys.iter().map(|k| (k.to_vec(), k.to_vec())).collect();
        store.put(pairs).unwrap();
        store
    }

    #[test]
    fn empty_store_returns_empty_page_without_next() {
        let page = MemoryKeyValueStore::new().scan_page(None, 16).unwrap();
        assert!(page.rows.is_empty());
        assert!(page.next.is_none());
    }

    #[test]
    fn walks_same_length_keys_in_byte_order() {
        let keys: Vec<Vec<u8>> = (0u8..10).map(|n| vec![n; 32]).collect();
        let refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        let store = seeded(&refs);

        let mut seen: Vec<ByteBuffer> = Vec::new();
        let mut cursor: Option<ByteBuffer> = None;
        loop {
            let page = store.scan_page(cursor.as_deref(), 3).unwrap();
            seen.extend(page.rows.iter().map(|(k, _)| k.clone()));
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        assert_eq!(seen, keys);
    }

    #[test]
    fn cursor_is_exclusive() {
        let keys: Vec<Vec<u8>> = (0u8..5).map(|n| vec![n; 32]).collect();
        let refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        let store = seeded(&refs);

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
        assert!(third.next.is_none());
    }

    #[test]
    fn limit_out_of_range_is_rejected() {
        let store = MemoryKeyValueStore::new();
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
    fn cursor_past_the_end_returns_empty() {
        let keys: Vec<Vec<u8>> = (0u8..3).map(|n| vec![n; 32]).collect();
        let refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        let store = seeded(&refs);

        let past_end = vec![0xff; 32];
        let page = store.scan_page(Some(&past_end), 16).unwrap();
        assert!(page.rows.is_empty());
        assert!(page.next.is_none());
    }

    /// Matches the LMDB impl: for same-length keys, visitation order is raw
    /// byte-order. Different-length keys sort by length first (both impls
    /// encode a length prefix; both are therefore length-then-bytes).
    #[test]
    fn lmdb_memory_visitation_order_matches_for_same_length_keys() {
        let keys: Vec<Vec<u8>> = vec![
            vec![0x10; 32],
            vec![0x01; 32],
            vec![0xff; 32],
            vec![0x80; 32],
            vec![0x00; 32],
        ];
        let refs: Vec<&[u8]> = keys.iter().map(Vec::as_slice).collect();
        let store = seeded(&refs);

        let mut seen: Vec<ByteBuffer> = Vec::new();
        let mut cursor: Option<ByteBuffer> = None;
        loop {
            let page = store.scan_page(cursor.as_deref(), 2).unwrap();
            seen.extend(page.rows.iter().map(|(k, _)| k.clone()));
            match page.next {
                Some(next) => cursor = Some(next),
                None => break,
            }
        }
        let mut expected = keys.clone();
        expected.sort();
        assert_eq!(seen, expected, "memory impl must yield keys in byte order");
    }
}

#[cfg(test)]
mod reader_tests {
    use super::*;
    use crate::rust::store::key_value_store::strict_atomic_mutate;

    fn seeded(keys: &[&[u8]]) -> MemoryKeyValueStore {
        let store = MemoryKeyValueStore::new();
        store
            .put(keys.iter().map(|k| (k.to_vec(), k.to_vec())).collect())
            .expect("memory put succeeds");
        store
    }

    #[test]
    fn with_value_reads_the_raw_key_and_reports_absence() {
        let store = seeded(&[b"alpha".as_slice(), b"beta".as_slice()]);
        let mut seen: Vec<Option<ByteBuffer>> = Vec::with_capacity(2);
        for key in [b"beta".to_vec(), b"gamma".to_vec()] {
            store
                .with_value(&key, &mut |value| {
                    seen.push(value.map(<[u8]>::to_vec));
                    Ok(())
                })
                .expect("with_value succeeds");
        }
        assert_eq!(seen, vec![Some(b"beta".to_vec()), None]);
    }

    // Disabled by the dev merge of 2026-11-18 (DR-138): it pinned the copied
    // snapshot of the first port. The branch's store lends the stored rows under
    // its guard, so a write inside the visitor blocks on that guard;
    // `borrowed_scan_visits_original_rows_once_and_releases_after_error` checks
    // the branch's contract.
    // #[test]
    // fn visit_entries_visits_one_snapshot_and_permits_reentrant_writes() {
    //     let store = seeded(&[b"a".as_slice(), b"bb".as_slice(), b"ccc".as_slice()]);
    //     let mut seen: Vec<(ByteBuffer, ByteBuffer)> = Vec::with_capacity(3);
    //     store
    //         .visit_entries(&mut |key, value| {
    //             seen.push((key.to_vec(), value.to_vec()));
    //             store.put(vec![(b"z".to_vec(), b"z".to_vec())])
    //         })
    //         .expect("visit_entries succeeds");
    //     assert_eq!(seen, vec![
    //         (b"a".to_vec(), b"a".to_vec()),
    //         (b"bb".to_vec(), b"bb".to_vec()),
    //         (b"ccc".to_vec(), b"ccc".to_vec()),
    //     ]);
    //     assert_eq!(store.num_records(), 4);
    // }

    fn guard_is_held(store: &MemoryKeyValueStore) -> bool {
        matches!(
            store.environment.state.try_write(),
            Err(std::sync::TryLockError::WouldBlock)
        )
    }

    #[test]
    fn borrowed_read_holds_the_original_value_and_releases_its_guard_on_error() {
        let store = MemoryKeyValueStore::new();
        let key = vec![1];
        store
            .put(vec![(key.clone(), vec![7; 4096])])
            .expect("memory put succeeds");
        let address = store.with_rows(|rows| rows[&encode_length_prefixed(&key)].as_ptr() as usize);
        let mut calls = 0usize;
        let result = store.with_value(&key, &mut |bytes| {
            calls += 1;
            assert_eq!(
                bytes.expect("the key is present").as_ptr() as usize,
                address
            );
            assert!(guard_is_held(&store));
            Err(KvStoreError::InvalidArgument(
                "injected reader error".to_string(),
            ))
        });
        assert_eq!(calls, 1);
        assert!(result.is_err());
        assert!(!guard_is_held(&store));
        store
            .put(vec![(key.clone(), vec![8])])
            .expect("memory put succeeds");
        store
            .with_value(&key, &mut |bytes| {
                assert_eq!(bytes, Some([8].as_slice()));
                Ok(())
            })
            .expect("with_value succeeds");
        store
            .with_value(&vec![2], &mut |bytes| {
                assert!(bytes.is_none());
                Ok(())
            })
            .expect("with_value succeeds");
    }

    #[test]
    fn borrowed_scan_visits_original_rows_once_and_releases_after_error() {
        let store = MemoryKeyValueStore::new();
        store
            .put((0..8u8).map(|key| (vec![key], vec![key; 4096])).collect())
            .expect("memory put succeeds");
        let addresses = store.with_rows(|rows| {
            rows.iter()
                .map(|(key, value)| {
                    let raw = &key[LENGTH_PREFIX_BYTES..];
                    (
                        raw.to_vec(),
                        (raw.as_ptr() as usize, value.as_ptr() as usize),
                    )
                })
                .collect::<BTreeMap<_, _>>()
        });
        let mut visited = BTreeMap::new();
        store
            .visit_entries(&mut |key, value| {
                assert_eq!(
                    addresses[key],
                    (key.as_ptr() as usize, value.as_ptr() as usize)
                );
                assert!(guard_is_held(&store));
                assert!(visited.insert(key.to_vec(), value.to_vec()).is_none());
                Ok(())
            })
            .expect("visit_entries succeeds");
        assert_eq!(visited, store.to_map().expect("memory to_map succeeds"));
        let mut calls = 0usize;
        let error = KvStoreError::InvalidArgument("injected visitor error".to_string());
        assert_eq!(
            store.visit_entries(&mut |_, _| {
                calls += 1;
                Err(error.clone())
            }),
            Err(error)
        );
        assert_eq!(calls, 1);
        assert!(!guard_is_held(&store));
        store
            .put(vec![(vec![9], vec![9])])
            .expect("memory put succeeds");
        assert_eq!(store.num_records(), 9);
    }

    #[test]
    fn borrowed_scan_excludes_concurrent_replacement_until_snapshot_release() {
        let expected = (0..8u8)
            .map(|key| (vec![key], vec![key]))
            .collect::<BTreeMap<_, _>>();
        let store = MemoryKeyValueStore::new();
        store
            .put(expected.clone().into_iter().collect())
            .expect("memory put succeeds");
        let writer = store.clone();
        let (begin_tx, begin_rx) = std::sync::mpsc::channel();
        let (blocked_tx, blocked_rx) = std::sync::mpsc::channel();
        let thread = std::thread::spawn(move || {
            begin_rx.recv().expect("the scan signals its start");
            assert!(guard_is_held(&writer));
            blocked_tx.send(()).expect("the scan waits for the check");
            writer
                .put((0..9u8).map(|key| (vec![key], vec![9])).collect())
                .expect("the concurrent put succeeds");
        });
        let mut observed = BTreeMap::new();
        store
            .visit_entries(&mut |key, value| {
                if observed.is_empty() {
                    begin_tx.send(()).expect("the writer waits for the scan");
                    blocked_rx
                        .recv_timeout(std::time::Duration::from_secs(10))
                        .expect("the writer finds the guard held");
                }
                observed.insert(key.to_vec(), value.to_vec());
                Ok(())
            })
            .expect("visit_entries succeeds");
        thread.join().expect("the writer thread finishes");
        assert_eq!(observed, expected);
        assert_eq!(store.num_records(), 9);
        assert_eq!(
            store.get_one(&vec![0]).expect("memory get succeeds"),
            Some(vec![9])
        );
    }

    #[test]
    fn inline_key_encoding_matches_the_stored_encoding_at_every_boundary() {
        let lengths = [
            0,
            1,
            INLINE_KEY_BYTES - LENGTH_PREFIX_BYTES - 1,
            INLINE_KEY_BYTES - LENGTH_PREFIX_BYTES,
            INLINE_KEY_BYTES - LENGTH_PREFIX_BYTES + 1,
            4 * INLINE_KEY_BYTES,
        ];
        let store = MemoryKeyValueStore::new();
        let keys = lengths
            .iter()
            .map(|&length| {
                (0..length)
                    .map(|byte| (byte % 251) as u8)
                    .collect::<Vec<u8>>()
            })
            .collect::<Vec<_>>();
        for key in &keys {
            with_encoded_key(key, |encoded| {
                assert_eq!(encoded, encode_length_prefixed(key))
            });
            store
                .put(vec![(key.clone(), key.iter().rev().copied().collect())])
                .expect("memory put succeeds");
        }
        for key in &keys {
            let mut value = None;
            store
                .with_value(key, &mut |bytes| {
                    value = bytes.map(<[u8]>::to_vec);
                    Ok(())
                })
                .expect("with_value succeeds");
            assert_eq!(value, Some(key.iter().rev().copied().collect::<Vec<u8>>()));
        }
    }

    #[test]
    fn visit_entries_stops_at_the_first_reader_error() {
        let store = seeded(&[b"a".as_slice(), b"b".as_slice()]);
        let mut calls = 0usize;
        let result = store.visit_entries(&mut |_, _| {
            calls += 1;
            Err(KvStoreError::InvalidArgument("stop".to_string()))
        });
        assert!(matches!(result, Err(KvStoreError::InvalidArgument(_))));
        assert_eq!(calls, 1);
    }

    #[test]
    fn with_value_propagates_reader_errors_and_later_reads_see_new_values() {
        let key = b"key".to_vec();
        let store = seeded(&[key.as_slice()]);
        let error = KvStoreError::InvalidArgument("injected reader error".to_string());
        let mut calls = 0usize;
        assert_eq!(
            store.with_value(&key, &mut |_| {
                calls += 1;
                Err(error.clone())
            }),
            Err(error)
        );
        assert_eq!(calls, 1);
        store
            .put(vec![(key.clone(), vec![8])])
            .expect("memory put succeeds");
        store
            .with_value(&key, &mut |value| {
                assert_eq!(value, Some([8].as_slice()));
                Ok(())
            })
            .expect("with_value succeeds");
    }

    // Disabled by the dev merge of 2026-11-18 (DR-138): it pinned the copied
    // snapshot of the first port, in which a concurrent writer finishes during
    // the scan. The branch's store excludes the writer until the scan releases
    // its guard; `borrowed_scan_excludes_concurrent_replacement_until_snapshot_release`
    // checks that contract.
    // #[test]
    // fn visit_entries_observes_one_snapshot_during_a_concurrent_replacement() {
    //     let expected = (0..8u8)
    //         .map(|key| (vec![key], vec![key]))
    //         .collect::<BTreeMap<_, _>>();
    //     let store = MemoryKeyValueStore::new();
    //     store
    //         .put(expected.clone().into_iter().collect())
    //         .expect("memory put succeeds");
    //     let writer = store.clone();
    //     let (begin_tx, begin_rx) = std::sync::mpsc::channel();
    //     let (done_tx, done_rx) = std::sync::mpsc::channel();
    //     let thread = std::thread::spawn(move || {
    //         begin_rx.recv().expect("the scan signals its start");
    //         writer
    //             .put((0..9u8).map(|key| (vec![key], vec![9])).collect())
    //             .expect("the concurrent put succeeds");
    //         done_tx.send(()).expect("the scan waits for the writer");
    //     });
    //     let mut observed = BTreeMap::new();
    //     store
    //         .visit_entries(&mut |key, value| {
    //             if observed.is_empty() {
    //                 begin_tx.send(()).expect("the writer waits for the scan");
    //                 done_rx
    //                     .recv_timeout(std::time::Duration::from_secs(10))
    //                     .expect("the writer finishes while the scan holds no lock");
    //             }
    //             observed.insert(key.to_vec(), value.to_vec());
    //             Ok(())
    //         })
    //         .expect("visit_entries succeeds");
    //     thread.join().expect("the writer thread finishes");
    //     assert_eq!(observed, expected);
    //     assert_eq!(store.num_records(), 9);
    //     assert_eq!(store.get_one(&vec![0]).expect("memory get succeeds"), Some(vec![9]));
    // }

    #[test]
    fn strict_transactions_preserve_unrelated_allocations_on_commit_and_rollback() {
        let environment = Arc::new(MemoryEnvironment::new());
        let stores = [environment.create_store(), environment.create_store()];
        let unrelated_key = vec![0];
        for store in &stores {
            store
                .put_one(unrelated_key.clone(), vec![7; 1024 * 1024])
                .expect("memory put succeeds");
        }
        let address = |store: &MemoryKeyValueStore| {
            store.with_rows(|rows| rows[&encode_length_prefixed(&unrelated_key)].as_ptr() as usize)
        };
        let addresses = stores.iter().map(address).collect::<Vec<_>>();
        for succeeds in [true, false] {
            let mutations = [
                AtomicStoreMutation {
                    store: &stores[0],
                    key: vec![1],
                    operation: AtomicStoreOperation::Put(vec![9]),
                },
                AtomicStoreMutation {
                    store: &stores[1],
                    key: vec![1],
                    operation: AtomicStoreOperation::CompareAndSwap {
                        expected: if succeeds { None } else { Some(vec![0]) },
                        replacement: Some(vec![9]),
                    },
                },
            ];
            assert_eq!(strict_atomic_mutate(&mutations).is_ok(), succeeds);
            assert_eq!(stores.iter().map(address).collect::<Vec<_>>(), addresses);
        }
    }
}
