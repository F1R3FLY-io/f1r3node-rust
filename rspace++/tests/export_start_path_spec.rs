use std::sync::Arc;

use rspace_plus_plus::rspace::errors::RadixTreeError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::radix_tree::{Item, empty_node, hash_node};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::state::exporters::rspace_exporter_items::RSpaceExporterItems;
use rspace_plus_plus::rspace::state::instances::rspace_exporter_store::RSpaceExporterStore;
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;

async fn empty_exporter() -> Arc<dyn RSpaceExporter> {
    let mut manager = InMemoryStoreManager::new();
    let history = manager.store("history".to_owned()).await.unwrap();
    let values = manager.store("values".to_owned()).await.unwrap();
    let roots = manager.store("roots".to_owned()).await.unwrap();
    Arc::new(RSpaceExporterStore::create(history, values, roots))
}

#[tokio::test]
async fn unavailable_export_root_keeps_its_typed_diagnostic() {
    let root = Blake2b256Hash::from_bytes(vec![1; 32]);
    let result = RSpaceExporterItems::get_history_and_data(
        empty_exporter().await,
        vec![(root.clone(), None)],
        0,
        1,
    );
    assert!(matches!(result, Err(RadixTreeError::MissingNode { ptr }) if ptr == root));
}

#[tokio::test]
async fn malformed_export_cursor_keeps_its_prefix_diagnostic() {
    let root = Blake2b256Hash::from_bytes(vec![1; 32]);
    let incomplete_cursor = Blake2b256Hash::from_bytes(vec![2; 32]);
    let result = RSpaceExporterItems::get_history_and_data(
        empty_exporter().await,
        vec![(root, None), (incomplete_cursor, None)],
        0,
        1,
    );
    assert!(matches!(result, Err(RadixTreeError::PrefixError(_))));
}

#[tokio::test]
async fn missing_export_child_reports_its_hash_on_fresh_and_resumed_requests() {
    let mut manager = InMemoryStoreManager::new();
    let history = manager.store("history".to_owned()).await.unwrap();
    let values = manager.store("values".to_owned()).await.unwrap();
    let roots = manager.store("roots".to_owned()).await.unwrap();
    let missing_child = Blake2b256Hash::from_bytes(vec![1; 32]);
    let child_slot = 7;
    let mut node = empty_node();
    node[usize::from(child_slot)] = Item::NodePtr {
        prefix: Vec::new(),
        ptr: missing_child.bytes(),
    };
    let (root_hash, root_bytes) = hash_node(&node);
    history.put(vec![(root_hash.clone(), root_bytes)]).unwrap();
    let exporter = Arc::new(RSpaceExporterStore::create(history, values, roots));

    let fresh_path = vec![(Blake2b256Hash::from_bytes(root_hash), None)];
    let mut resumed_path = fresh_path.clone();
    for first_byte in [1, child_slot, 0, 0, 0] {
        let mut bytes = vec![0; 32];
        bytes[0] = first_byte;
        resumed_path.push((Blake2b256Hash::from_bytes(bytes), None));
    }

    for path in [fresh_path, resumed_path] {
        let error = RSpaceExporterItems::get_history_and_data(exporter.clone(), path, 0, 2)
            .err()
            .expect("export should report the missing child");
        assert!(
            matches!(
                &error,
                RadixTreeError::MissingNode { ptr } if ptr == &missing_child
            ),
            "{error:?}"
        );
    }
}
