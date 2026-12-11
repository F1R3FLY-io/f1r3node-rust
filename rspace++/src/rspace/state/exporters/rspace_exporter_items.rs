use std::collections::HashSet;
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
        let page_take = if max_bytes == 0 {
            None
        } else {
            Self::page_take_within(exporter.as_ref(), start_path.clone(), skip, take, max_bytes)?
        };
        let (history, data) = Self::get_history_and_data(
            exporter.clone(),
            start_path.clone(),
            skip,
            page_take.unwrap_or(take),
        )?;
        if max_bytes == 0 || !Self::ends_on_last_node(exporter.as_ref(), &history.last_path)? {
            return Ok(BoundedPage {
                history,
                data,
                page_take,
            });
        }
        let page_take = match page_take.unwrap_or(take) {
            page_take if page_take > 1 => Some(page_take - 1),
            _ if take > 1 => None,
            _ => {
                return Ok(BoundedPage {
                    history,
                    data,
                    page_take,
                });
            }
        };
        let (history, data) =
            Self::get_history_and_data(exporter, start_path, skip, page_take.unwrap_or(take))?;
        Ok(BoundedPage {
            history,
            data,
            page_take,
        })
    }

    pub fn ends_on_last_node(
        exporter: &dyn RSpaceExporter,
        last_path: &NodePath,
    ) -> Result<bool, RadixTreeError> {
        Ok(last_path.len() > 1 &&
            exporter
                .get_page_layout(last_path.clone(), 0, 1)?
                .node_keys
                .is_empty())
    }

    pub fn page_take_within(
        exporter: &dyn RSpaceExporter,
        start_path: NodePath,
        skip: i32,
        take: i32,
        max_bytes: u64,
    ) -> Result<Option<i32>, RadixTreeError> {
        let layout = exporter.get_page_layout(start_path, skip, take)?;
        let mut seen = HashSet::new();
        let mut cost = |key: &Blake2b256Hash, is_leaf: bool| -> Result<u64, RadixTreeError> {
            if !seen.insert((key.clone(), is_leaf)) {
                return Ok(0);
            }
            let items = if is_leaf {
                exporter.get_data_items(vec![key.clone()])
            } else {
                exporter.get_history_items(vec![key.clone()])
            }
            .map_err(RadixTreeError::KvStoreError)?;
            Ok(items
                .iter()
                .map(|(_, value)| value.len() as u64 + STORE_ITEM_OVERHEAD_BYTES)
                .sum())
        };

        let mut bytes = 0u64;
        let mut leaf = 0usize;
        let mut fitting_nodes = 0usize;
        for (index, node) in layout.node_keys.iter().enumerate() {
            let leaves_before = layout
                .leaves_before_node
                .get(index)
                .copied()
                .unwrap_or(leaf);
            while leaf < leaves_before {
                bytes += cost(&layout.leaf_keys[leaf], true)?;
                leaf += 1;
            }
            bytes += cost(node, false)?;
            if bytes > max_bytes {
                break;
            }
            fitting_nodes = index + 1;
        }
        if fitting_nodes == layout.node_keys.len() {
            while leaf < layout.leaf_keys.len() && bytes <= max_bytes {
                bytes += cost(&layout.leaf_keys[leaf], true)?;
                leaf += 1;
            }
            if bytes <= max_bytes || fitting_nodes <= 1 {
                return Ok(None);
            }
            return Ok(Some(fitting_nodes as i32 - 1));
        }
        Ok(Some(fitting_nodes.max(1) as i32))
    }

    pub fn last_path(nodes: &[TrieNode<Blake2b256Hash>]) -> Option<NodePath> {
        let last_entry = nodes.last()?;
        let mut last_path = last_entry.path.clone();
        last_path.push((last_entry.hash.clone(), None));
        Some(last_path)
    }
}
