use std::sync::Arc;

use shared::rust::{Byte, ByteVector};

use crate::rspace::errors::RadixTreeError;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::shared::trie_exporter::{NodePath, TrieNode};
use crate::rspace::state::rspace_exporter::RSpaceExporter;

//See rspace/src/main/scala/coop/rchain/rspace/state/exporters/
// RSpaceExporterItems.scala
pub struct StoreItems<KeyHash, Value> {
    pub items: Vec<(KeyHash, Value)>,
    pub last_path: Vec<(KeyHash, Option<Byte>)>,
}

pub const STORE_ITEM_OVERHEAD_BYTES: u64 = 48;

pub struct BoundedPage {
    pub history: StoreItems<Blake2b256Hash, ByteVector>,
    pub data: StoreItems<Blake2b256Hash, ByteVector>,
    pub page_take: Option<i32>,
}

pub struct RSpaceExporterItems;

impl RSpaceExporterItems {
    pub fn get_history_and_data(
        exporter: Arc<dyn RSpaceExporter>,
        start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
        skip: i32,
        take: i32,
    ) -> Result<
        (StoreItems<Blake2b256Hash, ByteVector>, StoreItems<Blake2b256Hash, ByteVector>),
        RadixTreeError,
    > {
        // Traverse and collect tuple space nodes
        let nodes = exporter.get_nodes(start_path, skip, take)?;

        let Some(last_path) = Self::last_path(&nodes) else {
            return Err(RadixTreeError::KeyNotFound(
                "RSpace Exporter: empty history for the requested start path".to_string(),
            ));
        };

        // Split by leaf nodes
        let (leafs, non_leafs): (Vec<_>, Vec<_>) = nodes.iter().partition(|node| node.is_leaf);
        let history_keys: Vec<Blake2b256Hash> = non_leafs
            .iter()
            .map(|key| key.hash.clone())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        let data_keys: Vec<Blake2b256Hash> = leafs
            .iter()
            .map(|key| key.hash.clone())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();

        // Load all history and data items
        let history_items = exporter
            .get_history_items(history_keys)
            .map_err(RadixTreeError::KvStoreError)?;
        let data_items = exporter
            .get_data_items(data_keys)
            .map_err(RadixTreeError::KvStoreError)?;

        let history = StoreItems {
            items: history_items,
            last_path: last_path.clone(),
        };
        let data = StoreItems {
            items: data_items,
            last_path,
        };

        Ok((history, data))
    }

    pub fn get_history_and_data_within(
        exporter: Arc<dyn RSpaceExporter>,
        start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
        skip: i32,
        take: i32,
        max_bytes: u64,
    ) -> Result<BoundedPage, RadixTreeError> {
        if max_bytes > 0 {
            if let Some(page) =
                exporter.get_page_within(start_path.clone(), skip, take, max_bytes)?
            {
                return Ok(BoundedPage {
                    history: StoreItems {
                        items: page.history,
                        last_path: page.last_path.clone(),
                    },
                    data: StoreItems {
                        items: page.data,
                        last_path: page.last_path,
                    },
                    page_take: page.page_take,
                });
            }
        }
        let (history, data) = Self::get_history_and_data(exporter, start_path, skip, take)?;
        Ok(BoundedPage {
            history,
            data,
            page_take: None,
        })
    }

    pub fn defer_large_values(page: &mut BoundedPage, max_bytes: u64) -> bool {
        if max_bytes == 0 {
            return false;
        }
        let item_bytes = |(_, value): &(Blake2b256Hash, ByteVector)| {
            value.len() as u64 + STORE_ITEM_OVERHEAD_BYTES
        };
        let items = &mut page.data.items;
        let mut page_bytes = page
            .history
            .items
            .iter()
            .chain(items.iter())
            .map(item_bytes)
            .sum::<u64>();
        items.sort_by_key(|(_, value)| value.len());
        let mut deferred = false;
        while page_bytes > max_bytes {
            let Some(item) = items.pop() else {
                break;
            };
            page_bytes -= item_bytes(&item);
            deferred = true;
        }
        deferred
    }

    pub fn get_value_part(
        exporter: Arc<dyn RSpaceExporter>,
        key: Blake2b256Hash,
        offset: u64,
        max_bytes: u64,
    ) -> Result<(ByteVector, u64), RadixTreeError> {
        let Some((_, mut value)) = exporter
            .get_data_items(vec![key.clone()])
            .map_err(RadixTreeError::KvStoreError)?
            .pop()
        else {
            return Err(RadixTreeError::MissingNode { ptr: key });
        };
        let size = value.len() as u64;
        if max_bytes == 0 || offset >= size {
            return Err(RadixTreeError::PrefixError(format!(
                "RSpace Exporter: no part of at most {max_bytes} bytes at offset {offset} of a \
                 value of {size} bytes"
            )));
        }
        let end = offset.saturating_add(max_bytes).min(size);
        value.truncate(end as usize);
        value.drain(..offset as usize);
        Ok((value, size))
    }

    pub fn last_path(nodes: &[TrieNode<Blake2b256Hash>]) -> Option<NodePath> {
        let last_entry = nodes.last()?;
        let mut last_path = last_entry.path.clone();
        last_path.push((last_entry.hash.clone(), None));
        Some(last_path)
    }
}
