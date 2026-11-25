pub use shared::rust::store::memory_key_value_store::MemoryKeyValueStore as InMemoryKeyValueStore;

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::sync::Arc;

    use proptest::prelude::*;
    use shared::rust::store::key_value_store::{
        AtomicStoreMutation, AtomicStoreOperation, KeyValueStore, KvStoreError,
        strict_atomic_mutate,
    };
    use shared::rust::store::memory_key_value_store::MemoryEnvironment;
    use shared::rust::{ByteBuffer, ByteVector};

    use super::*;

    #[test]
    fn put_if_absent_keeps_existing_and_first_batch_values() {
        let store = InMemoryKeyValueStore::new();
        store
            .put_one(b"old".to_vec(), b"original".to_vec())
            .unwrap();
        store
            .put_if_absent(vec![
                (b"old".to_vec(), b"replacement".to_vec()),
                (b"new".to_vec(), b"first".to_vec()),
                (b"new".to_vec(), b"second".to_vec()),
            ])
            .unwrap();
        assert_eq!(store.get_one(&b"old".to_vec()).unwrap(), Some(b"original".to_vec()));
        assert_eq!(store.get_one(&b"new".to_vec()).unwrap(), Some(b"first".to_vec()));
    }

    fn operation_strategy() -> impl Strategy<Value = AtomicStoreOperation> {
        prop_oneof![
            any::<u8>().prop_map(|value| AtomicStoreOperation::Put(vec![value])),
            any::<u8>().prop_map(|value| AtomicStoreOperation::PutIfAbsentOrEqual(vec![value])),
            Just(AtomicStoreOperation::Delete),
            (proptest::option::of(any::<u8>()), proptest::option::of(any::<u8>())).prop_map(
                |(expected, replacement)| AtomicStoreOperation::CompareAndSwap {
                    expected: expected.map(|value| vec![value]),
                    replacement: replacement.map(|value| vec![value]),
                }
            ),
        ]
    }

    fn dense_reference(
        initial: &[BTreeMap<ByteBuffer, ByteVector>],
        operations: &[(usize, u8, AtomicStoreOperation)],
    ) -> Option<Vec<BTreeMap<ByteBuffer, ByteVector>>> {
        let mut result = initial.to_vec();
        for (selector, key, operation) in operations {
            let store = &mut result[selector % initial.len()];
            let key = vec![*key];
            match operation {
                AtomicStoreOperation::Put(value) => {
                    store.insert(key, value.clone());
                }
                AtomicStoreOperation::PutIfAbsentOrEqual(value) => {
                    if store.get(&key).is_some_and(|current| current != value) {
                        return None;
                    }
                    store.insert(key, value.clone());
                }
                AtomicStoreOperation::Delete => {
                    store.remove(&key);
                }
                AtomicStoreOperation::CompareAndSwap {
                    expected,
                    replacement,
                } => {
                    if store.get(&key) != expected.as_ref() {
                        return None;
                    }
                    match replacement {
                        Some(value) => {
                            store.insert(key, value.clone());
                        }
                        None => {
                            store.remove(&key);
                        }
                    }
                }
            }
        }
        Some(result)
    }

    proptest! {
        #[test]
        fn sparse_transactions_match_dense_reference_with_repeated_keys_and_store_aliases(
            store_count in 1usize..9,
            initial in proptest::collection::vec((0usize..16, 0u8..6, any::<u8>()), 0..32),
            operations in proptest::collection::vec((0usize..16, 0u8..6, operation_strategy()), 0..65),
        ) {
            let environment = Arc::new(MemoryEnvironment::new());
            let stores = (0..store_count).map(|_| environment.create_store()).collect::<Vec<_>>();
            for (selector, key, value) in initial {
                stores[selector % store_count].put_one(vec![key], vec![value]).unwrap();
            }
            let before = stores.iter().map(|store| store.to_map().unwrap()).collect::<Vec<_>>();
            let handles = stores.iter().chain(&stores).cloned().collect::<Vec<_>>();
            let mutations = operations.iter().map(|(selector, key, operation)| AtomicStoreMutation {
                store: &handles[selector % handles.len()],
                key: vec![*key],
                operation: operation.clone(),
            }).collect::<Vec<_>>();
            let expected = dense_reference(&before, &operations);
            let actual = strict_atomic_mutate(&mutations);
            prop_assert_eq!(actual.is_ok(), expected.is_some());
            if actual.is_err() { prop_assert!(matches!(actual, Err(KvStoreError::TransactionConflict(_)))); }
            let observed = stores.iter().map(|store| store.to_map().unwrap()).collect::<Vec<_>>();
            prop_assert_eq!(observed, expected.unwrap_or(before));
        }
    }

    #[test]
    fn sparse_staging_preserves_deletions_across_later_operations() {
        let store = InMemoryKeyValueStore::new();
        let alias = store.clone();
        let key = vec![1];
        store.put_one(key.clone(), vec![1]).unwrap();
        let operations = [
            AtomicStoreOperation::Delete,
            AtomicStoreOperation::CompareAndSwap {
                expected: None,
                replacement: Some(vec![2]),
            },
            AtomicStoreOperation::PutIfAbsentOrEqual(vec![2]),
            AtomicStoreOperation::Put(vec![3]),
            AtomicStoreOperation::CompareAndSwap {
                expected: Some(vec![3]),
                replacement: None,
            },
            AtomicStoreOperation::PutIfAbsentOrEqual(vec![4]),
        ];
        let mutations = operations
            .into_iter()
            .enumerate()
            .map(|(index, operation)| AtomicStoreMutation {
                store: if index % 2 == 0 { &store } else { &alias },
                key: key.clone(),
                operation,
            })
            .collect::<Vec<_>>();
        strict_atomic_mutate(&mutations).unwrap();
        assert_eq!(store.get_one(&key).unwrap(), Some(vec![4]));
    }

    proptest! {
        #![proptest_config(ProptestConfig::with_cases(128))]

        #[test]
        fn state_import_retry_budget_uses_disjoint_production_alias_keys(
            prefix in any::<[u8; 31]>(),
            suffixes in proptest::collection::vec(any::<u8>(), 1..65),
        ) {
            use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;

            let mut physical = BTreeMap::new();
            let mut logical = std::collections::BTreeSet::new();
            for suffix in suffixes.iter().chain(&suffixes) {
                let mut bytes = prefix.to_vec();
                bytes.push(*suffix);
                let hash = Blake2b256Hash::from_bytes(bytes);
                let raw = hash.bytes();
                let legacy = bincode::serialize(&hash).unwrap();
                let mut expected_legacy = 32u64.to_le_bytes().to_vec();
                expected_legacy.extend(&raw);
                prop_assert_eq!(raw.len(), 32);
                prop_assert_eq!(legacy.len(), 40);
                prop_assert_ne!(&raw, &legacy);
                prop_assert_eq!(&legacy, &expected_legacy);
                prop_assert_eq!(bincode::deserialize::<Blake2b256Hash>(&legacy).unwrap(), hash.clone());
                logical.insert(raw.clone());
                for (alias, key) in [raw.clone(), legacy].into_iter().enumerate() {
                    let value = (raw.clone(), alias);
                    if let Some(previous) = physical.insert(key, value.clone()) {
                        prop_assert_eq!(previous, value);
                    }
                }
            }
            prop_assert_eq!(physical.len(), 2 * logical.len());
        }

        #[test]
        fn state_import_retry_budget_tracks_distinct_absent_aliases(
            requested in proptest::collection::vec(0u8..32, 1..65),
            initially_present in proptest::collection::vec(any::<bool>(), 64),
            arrivals in proptest::collection::vec(0usize..256, 0..129),
        ) {
            let store = InMemoryKeyValueStore::new();
            let locations = requested.iter().flat_map(|key| [vec![*key, 0], vec![*key, 1]])
                .collect::<std::collections::BTreeSet<_>>().into_iter().collect::<Vec<_>>();
            for key in &locations {
                if initially_present[usize::from(key[0]) * 2 + usize::from(key[1])] {
                    store.put_one(key.clone(), vec![key[0]]).unwrap();
                }
            }
            let mut arrivals = arrivals.into_iter();
            let mut budget = None;
            let mut previous = None::<BTreeMap<Vec<u8>, Option<Vec<u8>>>>;
            let mut conflicts = 0usize;
            let mut attempts = 0usize;
            let mut charged = std::collections::BTreeSet::new();
            loop {
                let mut observed = BTreeMap::new();
                for key in &locations {
                    if let Some(arrival) = arrivals.next() {
                        let inserted = &locations[arrival % locations.len()];
                        strict_atomic_mutate(&[AtomicStoreMutation {
                            store: &store, key: inserted.clone(),
                            operation: AtomicStoreOperation::PutIfAbsentOrEqual(vec![inserted[0]]),
                        }]).unwrap();
                    }
                    observed.insert(key.clone(), store.get_one(key).unwrap());
                }
                let missing = observed.values().filter(|value| value.is_none()).count();
                let initial_budget = *budget.get_or_insert(missing);
                if let Some(old) = previous.as_ref() {
                    prop_assert!(missing < old.values().filter(|value| value.is_none()).count());
                    for (key, value) in old {
                        if value.is_some() { prop_assert_eq!(observed.get(key), Some(value)); }
                    }
                }
                prop_assert!(conflicts + missing <= initial_budget);
                if let Some(key) = observed.iter().find_map(|(key, value)| value.is_none().then_some(key)) {
                    strict_atomic_mutate(&[AtomicStoreMutation {
                        store: &store, key: key.clone(),
                        operation: AtomicStoreOperation::PutIfAbsentOrEqual(vec![key[0]]),
                    }]).unwrap();
                }
                let before = store.to_map().unwrap();
                let mutations = observed.iter().map(|(key, expected)| AtomicStoreMutation {
                    store: &store, key: key.clone(),
                    operation: AtomicStoreOperation::CompareAndSwap {
                        expected: expected.clone(), replacement: Some(vec![key[0]]),
                    },
                }).collect::<Vec<_>>();
                attempts += 1;
                prop_assert!(attempts <= initial_budget + 1);
                match strict_atomic_mutate(&mutations) {
                    Ok(()) => {
                        prop_assert_eq!(store.to_map().unwrap(), locations.iter()
                            .map(|key| (key.clone(), vec![key[0]])).collect::<BTreeMap<_, _>>());
                        break;
                    }
                    Err(KvStoreError::TransactionConflict(_)) => {
                        conflicts += 1;
                        prop_assert!(conflicts <= initial_budget);
                        prop_assert_eq!(store.to_map().unwrap(), before.clone());
                        let changed = observed.iter().find(|(key, expected)| before.get(*key) != expected.as_ref())
                            .expect("a normalized CAS conflict must have an external mismatch");
                        prop_assert!(changed.1.is_none());
                        prop_assert!(charged.insert(changed.0.clone()));
                        previous = Some(observed);
                    }
                    Err(error) => return Err(TestCaseError::fail(format!("unexpected storage error: {error}"))),
                }
            }
        }
    }

    #[test]
    fn concurrent_sparse_transactions_publish_only_the_winning_cross_store_write() {
        let environment = Arc::new(MemoryEnvironment::new());
        let guard = environment.create_store();
        let payloads = environment.create_store();
        guard.put_one(vec![0], vec![0]).unwrap();
        let start = Arc::new(std::sync::Barrier::new(3));
        let threads = (1..=2u8)
            .map(|id| {
                let guard = guard.clone();
                let payloads = payloads.clone();
                let start = start.clone();
                std::thread::spawn(move || {
                    start.wait();
                    let result = strict_atomic_mutate(&[
                        AtomicStoreMutation {
                            store: &payloads,
                            key: vec![id],
                            operation: AtomicStoreOperation::Put(vec![id]),
                        },
                        AtomicStoreMutation {
                            store: &guard,
                            key: vec![0],
                            operation: AtomicStoreOperation::CompareAndSwap {
                                expected: Some(vec![0]),
                                replacement: Some(vec![id]),
                            },
                        },
                    ]);
                    (id, result)
                })
            })
            .collect::<Vec<_>>();
        start.wait();
        let results = threads
            .into_iter()
            .map(|thread| thread.join().unwrap())
            .collect::<Vec<_>>();
        assert_eq!(results.iter().filter(|(_, result)| result.is_ok()).count(), 1);
        let winner = results.iter().find(|(_, result)| result.is_ok()).unwrap().0;
        assert_eq!(guard.get_one(&vec![0]).unwrap(), Some(vec![winner]));
        assert_eq!(payloads.to_map().unwrap(), BTreeMap::from([(vec![winner], vec![winner])]));
    }

    #[test]
    fn shared_environment_commits_and_rolls_back_across_stores() {
        let environment = Arc::new(MemoryEnvironment::new());
        let a = environment.create_store();
        let b = environment.create_store();
        a.put_one(b"guard".to_vec(), b"current".to_vec()).unwrap();
        let commit = [
            AtomicStoreMutation {
                store: &a,
                key: b"guard".to_vec(),
                operation: AtomicStoreOperation::CompareAndSwap {
                    expected: Some(b"current".to_vec()),
                    replacement: Some(b"next".to_vec()),
                },
            },
            AtomicStoreMutation {
                store: &b,
                key: b"row".to_vec(),
                operation: AtomicStoreOperation::PutIfAbsentOrEqual(b"value".to_vec()),
            },
        ];
        strict_atomic_mutate(&commit).unwrap();
        let rollback = [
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
                    replacement: None,
                },
            },
        ];

        assert!(matches!(
            strict_atomic_mutate(&rollback),
            Err(KvStoreError::TransactionConflict(_))
        ));
        assert_eq!(a.get_one(&b"guard".to_vec()).unwrap(), Some(b"next".to_vec()));
        assert_eq!(b.get_one(&b"row".to_vec()).unwrap(), Some(b"value".to_vec()));
        assert_eq!(b.get_one(&b"uncommitted".to_vec()).unwrap(), None);
    }

    #[test]
    fn distinct_environments_fail_closed() {
        let a = InMemoryKeyValueStore::new();
        let b = InMemoryKeyValueStore::new();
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
}

#[cfg(test)]
mod conditional_delete_tests {
    use std::sync::Arc;

    use shared::rust::store::key_value_store::KeyValueStore;

    use super::*;

    #[test]
    fn conditional_delete_preserves_different_and_absent_values() {
        let store = InMemoryKeyValueStore::new();
        let key = b"key".to_vec();
        let value = b"value".to_vec();
        store.put_one(key.clone(), value.clone()).unwrap();
        assert!(!store.delete_if_value(&key, &b"other".to_vec()).unwrap());
        assert_eq!(store.get_one(&key).unwrap(), Some(value.clone()));
        assert!(store.delete_if_value(&key, &value).unwrap());
        assert!(!store.delete_if_value(&key, &value).unwrap());
    }

    #[test]
    fn concurrent_conditional_deletes_remove_one_memory_record() {
        let store = InMemoryKeyValueStore::new();
        store.put_one(b"key".to_vec(), b"value".to_vec()).unwrap();
        let barrier = Arc::new(std::sync::Barrier::new(2));
        let handles: Vec<_> = (0..2)
            .map(|_| {
                let store = store.clone();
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
        assert_eq!(store.get_one(&b"key".to_vec()).unwrap(), None);
    }
}
