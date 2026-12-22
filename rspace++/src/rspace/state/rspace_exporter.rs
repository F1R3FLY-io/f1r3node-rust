// See rspace/src/main/scala/coop/rchain/rspace/state/RSpaceExporter.scala

use std::collections::HashSet;
use std::sync::Arc;

use shared::rust::{Byte, ByteVector};

use crate::rspace::errors::RadixTreeError;
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::history::radix_tree::{
    ExportByteLimit, ExportData, ExportDataSettings, sequential_export_with_lookup,
    sequential_export_within,
};
use crate::rspace::shared::trie_exporter::{ExportedPage, NodePath, TrieExporter, TrieNode};
use crate::rspace::state::exporters::rspace_exporter_items::STORE_ITEM_OVERHEAD_BYTES;

pub trait RSpaceExporter: TrieExporter + Send + Sync {}

pub type LeafKeys = Vec<(Blake2b256Hash, ByteVector)>;

pub fn node_cursor(root_hash: Blake2b256Hash, prefix: &[u8]) -> NodePath {
    let mut size = vec![0u8; 32];
    size[0] = prefix.len() as u8;
    let mut padded = prefix.to_vec();
    padded.resize(128, 0);

    let mut path = vec![(root_hash, None), (Blake2b256Hash::from_bytes(size), None)];
    path.extend(
        padded
            .chunks(32)
            .map(|chunk| (Blake2b256Hash::from_bytes(chunk.to_vec()), None)),
    );
    path
}

fn create_last_prefix(
    prefix_vec: Vec<Blake2b256Hash>,
) -> Result<Option<ByteVector>, RadixTreeError> {
    if prefix_vec.is_empty() {
        Ok(None) // Start from root
    } else {
        // Max prefix length = 127 bytes.
        // Prefix coded 5 Blake256 elements (0 - size, 1..4 - value of prefix).
        if prefix_vec.len() < 5 {
            return Err(RadixTreeError::PrefixError(
                "RSpace Exporter: Invalid path during export".to_string(),
            ));
        }

        let Some(&size_byte) = prefix_vec[0].bytes().first() else {
            return Err(RadixTreeError::PrefixError(
                "RSpace Exporter: Invalid path during export".to_string(),
            ));
        };
        let (size_prefix, vec): (usize, Vec<Blake2b256Hash>) =
            (size_byte as usize & 0xff, prefix_vec[1..].to_vec());

        let mut prefix128 = vec[0].bytes();
        prefix128.extend(vec[1].bytes());
        prefix128.extend(vec[2].bytes());
        prefix128.extend(vec[3].bytes());

        Ok(Some(prefix128.iter().take(size_prefix).cloned().collect()))
    }
}

pub struct RSpaceExporterInstance;

impl RSpaceExporterInstance {
    pub fn traverse_history(
        start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
        skip: i32,
        take: i32,
        get_from_history: Arc<dyn Fn(&ByteVector) -> Option<ByteVector>>,
    ) -> Vec<TrieNode<Blake2b256Hash>> {
        Self::try_traverse_history(start_path, skip, take, get_from_history)
            .expect("RSpace Exporter: Failed to export")
    }

    pub fn try_traverse_history(
        start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
        skip: i32,
        take: i32,
        get_from_history: Arc<dyn Fn(&ByteVector) -> Option<ByteVector>>,
    ) -> Result<Vec<TrieNode<Blake2b256Hash>>, RadixTreeError> {
        Self::try_traverse_history_with_lookup(start_path, skip, take, |key| {
            Ok(get_from_history(key))
        })
    }

    pub(crate) fn try_traverse_history_with_lookup(
        start_path: NodePath,
        skip: i32,
        take: i32,
        get_from_history: impl Fn(&ByteVector) -> Result<Option<ByteVector>, RadixTreeError>,
    ) -> Result<Vec<TrieNode<Blake2b256Hash>>, RadixTreeError> {
        Self::traverse(start_path, skip, take, get_from_history, false).map(|(nodes, _)| nodes)
    }

    pub fn try_export_page_with_lookup(
        start_path: NodePath,
        skip: i32,
        take: i32,
        max_bytes: u64,
        get_from_history: impl Fn(&ByteVector) -> Result<Option<ByteVector>, RadixTreeError>,
        get_data: impl FnMut(&[ByteVector]) -> Result<Vec<Option<ByteVector>>, RadixTreeError>,
    ) -> Result<Option<ExportedPage>, RadixTreeError> {
        let Some(((root_hash, _), prefix_path)) = start_path.split_first() else {
            return Ok(None);
        };
        let last_prefix =
            create_last_prefix(prefix_path.iter().map(|(hash, _)| hash.clone()).collect())?;
        let settings = ExportDataSettings {
            flag_node_prefixes: false,
            flag_node_keys: true,
            flag_node_values: true,
            flag_leaf_prefixes: false,
            flag_leaf_values: true,
        };
        let limit = ExportByteLimit {
            max_bytes,
            item_overhead: STORE_ITEM_OVERHEAD_BYTES,
            read_leaf_data: Box::new(get_data),
        };
        let (data, next_prefix) = sequential_export_within(
            root_hash.bytes(),
            last_prefix,
            skip,
            take,
            get_from_history,
            settings,
            limit,
        )?;
        let Some(last_key) = data.node_keys.last() else {
            return Ok(None);
        };
        let mut last_path = match next_prefix {
            Some(prefix) => node_cursor(root_hash.clone(), &prefix),
            None => Vec::new(),
        };
        last_path.push((Blake2b256Hash::from_bytes(last_key.clone()), None));

        let mut seen = HashSet::new();
        let history = data
            .node_keys
            .into_iter()
            .zip(data.node_values)
            .filter(|(key, _)| seen.insert(key.clone()))
            .map(|(key, value)| (Blake2b256Hash::from_bytes(key), value))
            .collect();
        let mut seen = HashSet::new();
        let leaves = data
            .leaf_values
            .into_iter()
            .zip(data.leaf_data)
            .filter(|(key, _)| seen.insert(key.clone()))
            .filter_map(|(key, value)| Some((Blake2b256Hash::from_bytes(key), value?)))
            .collect();
        Ok(Some(ExportedPage {
            history,
            data: leaves,
            last_path,
            page_take: data.page_take,
        }))
    }

    pub fn try_traverse_history_with_leaf_keys(
        start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
        skip: i32,
        take: i32,
        get_from_history: Arc<dyn Fn(&ByteVector) -> Option<ByteVector>>,
    ) -> Result<(Vec<TrieNode<Blake2b256Hash>>, LeafKeys), RadixTreeError> {
        Self::traverse(start_path, skip, take, |key| Ok(get_from_history(key)), true)
    }

    fn traverse(
        start_path: Vec<(Blake2b256Hash, Option<Byte>)>,
        skip: i32,
        take: i32,
        get_from_history: impl Fn(&ByteVector) -> Result<Option<ByteVector>, RadixTreeError>,
        flag_leaf_prefixes: bool,
    ) -> Result<(Vec<TrieNode<Blake2b256Hash>>, LeafKeys), RadixTreeError> {
        let settings = ExportDataSettings {
            flag_node_prefixes: false,
            flag_node_keys: true,
            flag_node_values: false,
            flag_leaf_prefixes,
            flag_leaf_values: true,
        };

        fn construct_nodes(
            leaf_keys: Vec<Vec<u8>>,
            node_keys: Vec<Vec<u8>>,
        ) -> Vec<TrieNode<Blake2b256Hash>> {
            let mut data_keys: Vec<TrieNode<Blake2b256Hash>> = leaf_keys
                .into_iter()
                .map(|key| {
                    let hash = Blake2b256Hash::from_bytes(key);
                    TrieNode::new(hash, true, Vec::new())
                })
                .collect();

            let history_keys: Vec<TrieNode<Blake2b256Hash>> = node_keys
                .into_iter()
                .map(|key| {
                    let hash = Blake2b256Hash::from_bytes(key);
                    TrieNode::new(hash, false, Vec::new())
                })
                .collect();

            data_keys.extend(history_keys);
            data_keys
        }

        fn construct_last_node(
            last_key: ByteVector,
            last_path: Vec<(Blake2b256Hash, Option<Byte>)>,
        ) -> Vec<TrieNode<Blake2b256Hash>> {
            let hash = Blake2b256Hash::from_bytes(last_key);
            vec![TrieNode::new(hash, false, last_path)]
        }

        if start_path.is_empty() {
            Ok((Vec::new(), Vec::new()))
        } else {
            let path_vec: Vec<Blake2b256Hash> =
                start_path.iter().map(|path| path.0.clone()).collect();
            let (root_hash, prefix_vec) =
                (path_vec.first().unwrap(), path_vec.split_first().map(|(_, tail)| tail).unwrap());

            let last_prefix = create_last_prefix(prefix_vec.to_vec())?;

            let exp_res = sequential_export_with_lookup(
                root_hash.bytes(),
                last_prefix,
                skip,
                take,
                get_from_history,
                settings,
            )?;

            let (data, new_last_prefix_opt) = exp_res;
            let ExportData {
                node_prefixes: _,
                node_keys,
                node_values: _,
                leaf_prefixes,
                leaf_values: leaf_keys,
                ..
            } = data;

            let leaves: LeafKeys = leaf_keys
                .iter()
                .map(|key| Blake2b256Hash::from_bytes(key.clone()))
                .zip(leaf_prefixes)
                .collect();
            let nodes = construct_nodes(leaf_keys, node_keys.clone());
            let mut nodes_without_last = if !nodes.is_empty() {
                nodes[..nodes.len() - 1].to_vec()
            } else {
                Vec::new()
            };

            let last_path = match new_last_prefix_opt {
                Some(bytes) => node_cursor(root_hash.clone(), &bytes),
                None => Vec::new(),
            };

            let last_history_node = match node_keys.last() {
                Some(bytes) => construct_last_node(bytes.clone(), last_path),
                None => Vec::new(),
            };

            nodes_without_last.extend(last_history_node);
            Ok((nodes_without_last, leaves))
        }
    }

    pub fn path_pretty(path: &(Blake2b256Hash, Option<u8>)) -> String {
        let (hash, idx) = path;

        // Format the index as a hexadecimal string or "--" if None
        let idx_str = match idx {
            Some(i) => format!("{:02x}", *i),
            None => "--".to_string(),
        };

        // Format the hash as hex and get the first 8 bytes
        let bytes = hash.bytes();
        let hash_str = hex::encode(&bytes[..bytes.len().min(8)]);

        // Return the formatted string
        format!("{}:{}", idx_str, hash_str)
    }
}
