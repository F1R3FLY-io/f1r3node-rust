use std::marker::PhantomData;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use shared::rust::store::key_value_store::KeyValueStore;

use crate::rspace::errors::HistoryError;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::{hash, hash_from_vec};
use crate::rspace::history::cold_store::PersistedData;
use crate::rspace::history::history::History;
use crate::rspace::history::history_reader::{HistoryReader, HistoryReaderBase};
use crate::rspace::history::history_repository::{PREFIX_DATUM, PREFIX_JOINS, PREFIX_KONT};
use crate::rspace::history::history_repository_impl::prepend_bytes;
use crate::rspace::internal::{Datum, WaitingContinuation};
use crate::rspace::metrics_constants::{
    HISTORY_FETCH_DATA_CALLS_METRIC, HISTORY_FETCH_DATA_DESERIALIZE_NS_METRIC,
    HISTORY_FETCH_DATA_LEAF_GET_NS_METRIC, HISTORY_FETCH_DATA_TIME_NS_METRIC,
    HISTORY_FETCH_DATA_TRIE_READ_NS_METRIC, RSPACE_METRICS_SOURCE,
};
use crate::rspace::serializers::serializers::{decode_continuations, decode_datums, decode_joins};

#[derive(Clone)]
pub struct RSpaceHistoryReaderImpl<C, P, A, K> {
    target_history: Arc<Box<dyn History>>,
    leaf_store: Arc<dyn KeyValueStore>,
    /// Issue #1225: when true, `fetch_data` returns an error instead
    /// of `Ok(None)` when the trie points at a cold-store leaf that
    /// is absent. Flag-gated because joiner / LFS-bootstrap paths may
    /// legitimately have trie entries ahead of their cold-store sync;
    /// enabling makes those paths loud.
    strict_missing_leaf: bool,
    _marker: PhantomData<(C, P, A, K)>,
}

impl<C, P, A, K> RSpaceHistoryReaderImpl<C, P, A, K> {
    pub fn new(
        target_history: Box<dyn History>,
        leaf_store: Arc<dyn KeyValueStore>,
        strict_missing_leaf: bool,
    ) -> Self {
        RSpaceHistoryReaderImpl {
            target_history: Arc::new(target_history),
            leaf_store,
            strict_missing_leaf,
            _marker: PhantomData,
        }
    }

    /** Fetch data on a hash pointer */
    fn fetch_data(
        &self,
        prefix: u8,
        key: &Blake2b256Hash,
    ) -> Result<Option<PersistedData>, HistoryError> {
        self.fetch_data_with(prefix, key, self.strict_missing_leaf)
    }

    fn fetch_data_with(
        &self,
        prefix: u8,
        key: &Blake2b256Hash,
        strict_missing_leaf: bool,
    ) -> Result<Option<PersistedData>, HistoryError> {
        let __fetch_start = std::time::Instant::now();
        metrics::counter!(HISTORY_FETCH_DATA_CALLS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(1);

        let __trie_start = std::time::Instant::now();
        let read_bytes = self
            .target_history
            .read(prepend_bytes(prefix, &key.bytes()))?;
        metrics::counter!(HISTORY_FETCH_DATA_TRIE_READ_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(__trie_start.elapsed().as_nanos() as u64);

        let result = match read_bytes {
            Some(ref bytes) => {
                let __leaf_start = std::time::Instant::now();
                let get_opt = self.leaf_store.get_one(bytes)?;
                metrics::counter!(HISTORY_FETCH_DATA_LEAF_GET_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
                    .increment(__leaf_start.elapsed().as_nanos() as u64);

                match get_opt {
                    Some(store_value_bytes) => {
                        let __deser_start = std::time::Instant::now();
                        let decoded = bincode::deserialize(&store_value_bytes).map_err(|e| {
                            HistoryError::ActionError(format!(
                                "RSpace History Reader Impl: Failed to deserialize persisted \
                                 leaf: {}",
                                e
                            ))
                        })?;
                        metrics::counter!(HISTORY_FETCH_DATA_DESERIALIZE_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
                            .increment(__deser_start.elapsed().as_nanos() as u64);
                        Ok(Some(decoded))
                    }
                    None => {
                        // Issue #1225: the trie read succeeded (there
                        // is a cold-key hash at this channel) but the
                        // cold store has no entry under either key
                        // shape. Pre-fix: silent Ok(None) → caller
                        // sees empty data → replay diverges → nodes
                        // reject each other's blocks. Flag-gated
                        // because joiner / LFS-bootstrap paths may
                        // legitimately have trie-ahead-of-cold state.
                        if strict_missing_leaf {
                            Err(HistoryError::ActionError(format!(
                                "RSpace History Reader Impl: cold store is missing leaf \
                                 referenced by history trie (prefix=0x{:02x}, trie_key={}, \
                                 cold_key_hex={})",
                                prefix,
                                key,
                                hex::encode(bytes)
                            )))
                        } else {
                            Ok(None)
                        }
                    }
                }
            }
            None => Ok(None),
        };
        metrics::counter!(HISTORY_FETCH_DATA_TIME_NS_METRIC, "source" => RSPACE_METRICS_SOURCE)
            .increment(__fetch_start.elapsed().as_nanos() as u64);
        result
    }
}

impl<C, P, A, K> RSpaceHistoryReaderImpl<C, P, A, K>
where A: Clone + for<'a> Deserialize<'a>
{
    fn data_at(
        &self,
        key: &Blake2b256Hash,
        strict_missing_leaf: bool,
    ) -> Result<Vec<Datum<A>>, HistoryError> {
        match self.fetch_data_with(PREFIX_DATUM, key, strict_missing_leaf)? {
            Some(PersistedData::Data(data_leaf)) => Ok(decode_datums(&data_leaf.bytes)),
            Some(p) => {
                panic!(
                    "Found unexpected leaf while looking for data at key {:?}, data: {:?}",
                    key, p
                );
            }
            None => Ok(Vec::new()),
        }
    }

    pub fn get_data_proj_checked(
        &self,
        key: &Blake2b256Hash,
    ) -> Result<Vec<Datum<A>>, HistoryError> {
        self.data_at(key, true)
    }
}

impl<C, P, A, K> HistoryReader<Blake2b256Hash, C, P, A, K> for RSpaceHistoryReaderImpl<C, P, A, K>
where
    C: Clone + for<'a> Deserialize<'a> + Serialize + 'static + Sync + Send,
    P: Clone + for<'a> Deserialize<'a> + 'static + Sync + Send,
    A: Clone + for<'a> Deserialize<'a> + 'static + Sync + Send,
    K: Clone + for<'a> Deserialize<'a> + 'static + Sync + Send,
{
    fn root(&self) -> Blake2b256Hash { self.target_history.root() }

    fn get_data_proj(&self, key: &Blake2b256Hash) -> Result<Vec<Datum<A>>, HistoryError> {
        self.data_at(key, self.strict_missing_leaf)
    }

    fn get_data_proj_binary(&self, key: &Blake2b256Hash) -> Result<Vec<Vec<u8>>, HistoryError> {
        match self.fetch_data(PREFIX_DATUM, key)? {
            Some(PersistedData::Data(data_leaf)) => Ok(bincode::deserialize(&data_leaf.bytes)
                .expect("RSpace History Reader Impl: Failed to deserialize")),
            Some(p) => {
                panic!(
                    "Found unexpected leaf while looking for data at key {:?}, data: {:?}",
                    key, p
                );
            }
            None => Ok(Vec::new()),
        }
    }

    fn get_continuations_proj(
        &self,
        key: &Blake2b256Hash,
    ) -> Result<Vec<WaitingContinuation<P, K>>, HistoryError> {
        match self.fetch_data(PREFIX_KONT, key)? {
            Some(PersistedData::Continuations(continuation_leaf)) => {
                Ok(decode_continuations(&continuation_leaf.bytes))
            }
            Some(p) => {
                panic!(
                    "Found unexpected leaf while looking for continuations at key {:?}, data: {:?}",
                    key, p
                );
            }
            None => Ok(Vec::new()),
        }
    }

    fn get_continuations_proj_binary(
        &self,
        key: &Blake2b256Hash,
    ) -> Result<Vec<Vec<u8>>, HistoryError> {
        match self.fetch_data(PREFIX_KONT, key)? {
            Some(PersistedData::Continuations(continuation_leaf)) => {
                Ok(bincode::deserialize(&continuation_leaf.bytes)
                    .expect("RSpace History Reader Impl: Failed to deserialize"))
            }
            Some(p) => {
                panic!(
                    "Found unexpected leaf while looking for continuations at key {:?}, data: {:?}",
                    key, p
                );
            }
            None => Ok(Vec::new()),
        }
    }

    fn get_joins_proj(&self, key: &Blake2b256Hash) -> Result<Vec<Vec<C>>, HistoryError> {
        match self.fetch_data(PREFIX_JOINS, key)? {
            Some(PersistedData::Joins(joins_leaf)) => Ok(decode_joins(&joins_leaf.bytes)),
            Some(p) => {
                panic!(
                    "Found unexpected leaf while looking for joins at key {:?}, data: {:?}",
                    key, p
                );
            }
            None => Ok(Vec::new()),
        }
    }

    fn get_joins_proj_binary(&self, key: &Blake2b256Hash) -> Result<Vec<Vec<u8>>, HistoryError> {
        match self.fetch_data(PREFIX_JOINS, key)? {
            Some(PersistedData::Joins(joins_leaf)) => Ok(bincode::deserialize(&joins_leaf.bytes)
                .expect("RSpace History Reader Impl: Failed to deserialize")),
            Some(p) => {
                panic!(
                    "Found unexpected leaf while looking for joins at key {:?}, data: {:?}",
                    key, p
                );
            }
            None => Ok(Vec::new()),
        }
    }

    fn base(&self) -> Box<dyn HistoryReaderBase<C, P, A, K>> {
        struct HistoryReaderBaseImpl<C, P, A, K> {
            outer: Arc<RSpaceHistoryReaderImpl<C, P, A, K>>,
        }

        impl<C, P, A, K> HistoryReaderBase<C, P, A, K> for HistoryReaderBaseImpl<C, P, A, K>
        where
            C: Clone + for<'de> Deserialize<'de> + Serialize + 'static + Sync + Send,
            P: Clone + for<'de> Deserialize<'de> + 'static + Sync + Send,
            A: Clone + for<'de> Deserialize<'de> + 'static + Sync + Send,
            K: Clone + for<'de> Deserialize<'de> + 'static + Sync + Send,
        {
            fn get_data_proj(&self, key: &C) -> Vec<Datum<A>> {
                self.outer
                    .get_data_proj(&hash(key))
                    .expect("Failed to get data proj")
            }

            fn get_data_checked(&self, key: &C) -> Result<Vec<Datum<A>>, HistoryError> {
                self.outer.get_data_proj_checked(&hash(key))
            }

            fn get_continuations_proj(&self, key: &Vec<C>) -> Vec<WaitingContinuation<P, K>> {
                self.outer
                    .get_continuations_proj(&hash_from_vec(key))
                    .expect("Failed to get continuations proj")
            }

            fn get_joins_proj(&self, key: &C) -> Vec<Vec<C>> {
                self.outer
                    .get_joins_proj(&hash(key))
                    .expect("Failed to get joins proj")
            }
        }

        let outer_arc = Arc::new(self.clone());
        Box::new(HistoryReaderBaseImpl { outer: outer_arc })
    }

    fn get_data_proj_generic(&self, key: &C) -> Vec<Datum<A>> {
        self.get_data_proj(&hash(key))
            .expect("Failed to get data proj")
    }

    fn get_continuations_proj_generic(&self, key: &Vec<C>) -> Vec<WaitingContinuation<P, K>> {
        self.get_continuations_proj(&hash_from_vec(key))
            .expect("Failed to get continuations proj")
    }

    fn get_joins_proj_generic(&self, key: &C) -> Vec<Vec<C>> {
        self.get_joins_proj(&hash(key))
            .expect("Failed to get joins proj")
    }
}

#[cfg(test)]
mod strict_missing_leaf_tests {
    //! Issue #1225 defense-in-depth. When the history trie reads
    //! return a cold-key hash but the cold store has no entry, the
    //! permissive path (`strict_missing_leaf = false`) returns empty
    //! data — the original defect-1 mechanism that masked
    //! cold-sweep-induced divergence. The strict path returns `Err`
    //! so the caller aborts rather than computing a wrong state.
    use std::sync::Arc;

    use shared::rust::store::key_value_store::KeyValueStore;

    use super::*;
    use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
    use crate::rspace::history::history::HistoryInstances;
    use crate::rspace::history::radix_tree::{Item, empty_node, encode, hash_node};
    use crate::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;

    /// Build a radix-tree history whose root points at a leaf that
    /// references `cold_key`, and an EMPTY cold store. Returns the
    /// pair `(history, cold_store)`.
    fn trie_with_dangling_leaf(
        channel_hash: &Blake2b256Hash,
        cold_key: &Blake2b256Hash,
    ) -> (Box<dyn History>, Arc<dyn KeyValueStore>) {
        let history_store: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
        let cold_store: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());

        // Trie layout: root node has one `Item::Leaf` whose prefix+
        // position encode the channel hash prefix (PREFIX_DATUM +
        // first bytes of channel_hash), and whose `value` is the
        // cold key hash.
        let composite_key = prepend_bytes(PREFIX_DATUM, &channel_hash.bytes());
        let slot = composite_key[0] as usize;
        let prefix = composite_key[1..].to_vec();
        let mut root = empty_node();
        root[slot] = Item::Leaf {
            prefix,
            value: cold_key.bytes(),
        };
        let root_bytes = hash_node(&root);
        history_store
            .put(vec![(root_bytes.0.clone(), encode(&root))])
            .unwrap();
        let root_hash = Blake2b256Hash::from_bytes(root_bytes.0);

        let base_history = HistoryInstances::create(root_hash, history_store.clone()).unwrap();
        let history: Box<dyn History> = Box::new(base_history);
        (history, cold_store)
    }

    #[test]
    fn permissive_mode_returns_empty_on_missing_cold_leaf() {
        let channel = Blake2b256Hash::from_bytes(vec![0x11; 32]);
        let cold_key = Blake2b256Hash::from_bytes(vec![0x22; 32]);
        let (history, cold_store) = trie_with_dangling_leaf(&channel, &cold_key);
        let reader: RSpaceHistoryReaderImpl<String, String, String, String> =
            RSpaceHistoryReaderImpl::new(history, cold_store, false);
        let result = reader
            .get_data_proj(&channel)
            .expect("non-strict must not error");
        assert!(
            result.is_empty(),
            "non-strict mode returns Ok(empty) on missing cold leaf (pre-#1225 behaviour)"
        );
    }

    #[test]
    fn strict_mode_errors_on_missing_cold_leaf() {
        let channel = Blake2b256Hash::from_bytes(vec![0x11; 32]);
        let cold_key = Blake2b256Hash::from_bytes(vec![0x22; 32]);
        let (history, cold_store) = trie_with_dangling_leaf(&channel, &cold_key);
        let reader: RSpaceHistoryReaderImpl<String, String, String, String> =
            RSpaceHistoryReaderImpl::new(history, cold_store, true);
        let err = reader
            .get_data_proj(&channel)
            .expect_err("strict mode must error on missing cold leaf");
        let msg = format!("{}", err);
        assert!(
            msg.contains("missing leaf"),
            "error message should mention missing leaf, got: {msg}"
        );
        assert!(
            msg.contains(&hex::encode(cold_key.bytes())),
            "error message should include the cold key hex, got: {msg}"
        );
    }

    #[test]
    fn strict_mode_returns_empty_when_trie_has_no_entry() {
        // Channel not in the trie at all → trie read returns None →
        // this is "no data here", not "missing cold leaf". Strict
        // mode must NOT error in this case.
        let channel = Blake2b256Hash::from_bytes(vec![0x33; 32]);
        let cold_key = Blake2b256Hash::from_bytes(vec![0x44; 32]);
        let other_channel = Blake2b256Hash::from_bytes(vec![0x55; 32]);
        let (history, cold_store) = trie_with_dangling_leaf(&other_channel, &cold_key);
        let reader: RSpaceHistoryReaderImpl<String, String, String, String> =
            RSpaceHistoryReaderImpl::new(history, cold_store, true);
        let result = reader
            .get_data_proj(&channel)
            .expect("strict mode must not error when trie has no entry at this channel");
        assert!(result.is_empty());
    }

    fn permissive_reader_with_dangling_leaf(
        channel: &String,
    ) -> RSpaceHistoryReaderImpl<String, String, String, String> {
        let cold_key = Blake2b256Hash::from_bytes(vec![0x66; 32]);
        let (history, cold_store) = trie_with_dangling_leaf(&hash(channel), &cold_key);
        RSpaceHistoryReaderImpl::new(history, cold_store, false)
    }

    #[test]
    fn a_checked_read_errors_on_a_missing_cold_leaf_when_the_reader_is_permissive() {
        let channel = "rules".to_string();
        let base = permissive_reader_with_dangling_leaf(&channel).base();
        assert!(base.get_data(&channel).is_empty());
        let err = base
            .get_data_checked(&channel)
            .expect_err("a checked read must not hide a missing cold leaf");
        assert!(format!("{err:?}").contains("missing leaf"), "got: {err:?}");
        assert!(
            base.get_data_checked(&"absent".to_string())
                .expect("a channel without a trie entry is empty")
                .is_empty()
        );
    }

    #[test]
    fn the_hot_store_reports_a_missing_cold_leaf_on_a_checked_read() {
        use crate::rspace::hot_store::HotStoreInstances;

        let channel = "rules".to_string();
        let store = HotStoreInstances::create_from_hr(
            permissive_reader_with_dangling_leaf(&channel).base(),
        );
        assert!(store.get_data(&channel).is_empty());
        assert!(store.get_data_checked(&channel).is_err());
        assert!(store.get_data_checked(&channel).is_err());
        assert!(
            store
                .get_data_checked(&"absent".to_string())
                .expect("a channel without a trie entry is empty")
                .is_empty()
        );

        let other = "written".to_string();
        store.put_datum(&other, Datum::create(&other, "v".to_string(), false, 0));
        assert_eq!(store.get_data_checked(&other).unwrap().len(), 1);
    }
}
