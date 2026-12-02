use std::sync::Arc;

use rspace_plus_plus::rspace::errors::RadixTreeError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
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
