use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::Arc;

use rspace_plus_plus::rspace::errors::{HistoryError, RadixTreeError, RootError};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::cold_store::{
    ContinuationsLeaf, DataLeaf, JoinsLeaf, PersistedData,
};
use rspace_plus_plus::rspace::history::history_repository::HistoryRepositoryInstances;
use rspace_plus_plus::rspace::history::instances::radix_history::RadixHistory;
use rspace_plus_plus::rspace::history::radix_tree::{
    ExportByteLimit, ExportData, ExportDataSettings, Item, empty_node, hash_node,
    sequential_export, sequential_export_within, try_decode,
};
use rspace_plus_plus::rspace::hot_store::{HotStoreInstances, HotStoreState};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::state::exporters::rspace_exporter_items::{
    RSpaceExporterItems, STORE_ITEM_OVERHEAD_BYTES,
};
use rspace_plus_plus::rspace::state::rspace_exporter::RSpaceExporter;
use rspace_plus_plus::rspace::state::rspace_importer::{
    RSpaceImporter, RSpaceImporterInstance, StateItemsError,
};
use serde::{Deserialize, Serialize};
use shared::rust::{Byte, ByteVector};

// See rspace/src/main/scala/coop/rchain/rspace/examples/StringExamples.scala
#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
enum Pattern {
    #[default]
    Wildcard,
    StringMatch(String),
}

#[derive(Clone)]
struct StringMatch;

impl Match<Pattern, String, String> for StringMatch {
    fn pattern_size(&self, _: &Pattern) -> usize { 1 }

    fn data_size(&self, a: &String) -> usize { a.len() }

    fn get(&self, p: &Pattern, a: &String) -> Option<String> {
        match p {
            Pattern::Wildcard => Some(a.clone()),
            Pattern::StringMatch(value) => {
                if value == a {
                    Some(a.clone())
                } else {
                    None
                }
            }
        }
    }
}

// See rspace/src/test/scala/coop/rchain/rspace/ExportImportTests.scala
// TODO: Don't works for MergingHistory
#[tokio::test]
async fn export_and_import_of_one_page_should_works_correctly() {
    let (space1, exporter1, importer1, space2, _, importer2) = test_setup().await;

    let page_size = 1000;
    let data_size = 10;
    let start_skip = 0;
    let pattern = vec![Pattern::Wildcard];
    let continuation = "continuation".to_string();

    // Generate init data in space1
    for i in 0..data_size {
        let res = space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await;
        assert!(res.is_ok());
    }

    let init_point = space1.create_checkpoint().await.unwrap();

    // Export 1 page from space1
    let init_start_path: Vec<(Blake2b256Hash, Option<Byte>)> =
        vec![(init_point.root.clone(), None)];
    let export_data = RSpaceExporterItems::get_history_and_data(
        exporter1,
        init_start_path.clone(),
        start_skip,
        page_size,
    )
    .unwrap();
    let history_items = export_data.0.items;
    let data_items = export_data.1.items;

    // println!("\ndata_items_page: {:?}", data_items);

    // Validate exporting page
    RSpaceImporterInstance::validate_state_items(
        &history_items,
        &data_items,
        init_start_path,
        &export_data.0.last_path,
        page_size,
        start_skip,
        importer1,
    )
    .unwrap();

    // Import page to space2
    importer2.set_history_items(history_items);
    importer2.set_data_items(data_items);
    importer2.set_root(&init_point.root);
    let _ = space2.reset(&init_point.root).await;

    // space2.store.print();

    // Testing data in space2 (match all installed channels)
    for i in 0..data_size {
        let res = space2
            .consume(
                vec![format!("ch{}", i)],
                pattern.clone(),
                continuation.clone(),
                false,
                BTreeSet::new(),
            )
            .await;
        assert!(res.is_ok());
    }

    // println!("\nspace2: {:?}", space2.to_map());

    let end_point = space2.create_checkpoint().await.unwrap();
    assert_eq!(end_point.root, RadixHistory::empty_root_node_hash())
}

#[tokio::test]
async fn a_reader_opens_on_an_imported_root_only_once_it_is_recorded() {
    let (space1, exporter1, _, space2, _, importer2) = test_setup().await;
    let channels = 50;
    for i in 0..channels {
        space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await
            .unwrap();
    }
    let root = space1.create_checkpoint().await.unwrap().root;
    let (history, data) = RSpaceExporterItems::get_history_and_data(
        exporter1,
        vec![(root.clone(), None)],
        0,
        100_000,
    )
    .unwrap();
    let repo2 = space2.get_history_repository();

    importer2.set_history_items(history.items);
    assert!(
        matches!(
            repo2.get_history_reader(&root),
            Err(HistoryError::RootError(RootError::RootNotFound(_)))
        ),
        "a root whose leaves have not arrived must not be readable"
    );

    importer2.set_data_items(data.items);
    importer2.set_root(&root);
    let reader = repo2
        .get_history_reader(&root)
        .expect("a recorded root is readable");
    let base = reader.base();
    for i in 0..channels {
        assert_eq!(base.get_data(&format!("ch{}", i)).len(), 1);
    }
}

#[tokio::test]
async fn multipage_export_should_work_correctly() {
    let (space1, exporter1, importer1, space2, _, importer2) = test_setup().await;

    let page_size = 10;
    let data_size = 1000;
    let start_skip = 0;
    let pattern = vec![Pattern::Wildcard];
    let continuation = "continuation".to_string();

    type Params = (
        Vec<(Blake2b256Hash, ByteVector)>,   // HistoryItems
        Vec<(Blake2b256Hash, ByteVector)>,   // DataItems
        Vec<(Blake2b256Hash, Option<Byte>)>, // StartPath
    );

    let multipage_export = |params: Params,
                            exporter1: Arc<dyn RSpaceExporter>,
                            importer1: Arc<dyn RSpaceImporter>|
     -> Result<Params, Params> {
        let (history_items, data_items, start_path) = params;
        // Export 1 page from space1
        let export_data = RSpaceExporterItems::get_history_and_data(
            exporter1,
            start_path.clone(),
            start_skip,
            page_size,
        )
        .unwrap();

        let history_items_page = export_data.0.items;
        let data_items_page = export_data.1.items;
        let last_path = export_data.0.last_path;

        // Validate exporting page
        RSpaceImporterInstance::validate_state_items(
            &history_items_page,
            &data_items_page,
            start_path,
            &last_path,
            page_size,
            start_skip,
            importer1,
        )
        .unwrap();

        let r = (
            [history_items, history_items_page.clone()].concat(),
            [data_items, data_items_page].concat(),
            last_path,
        );

        if (history_items_page.len() as i32) < page_size {
            Err(r)
        } else {
            Ok(r)
        }
    };

    let init_history_items: Vec<(Blake2b256Hash, ByteVector)> = Vec::new();
    let init_data_items: Vec<(Blake2b256Hash, ByteVector)> = Vec::new();
    let init_child_num: Option<Byte> = None;

    // Generate init data in space1
    for i in 0..data_size {
        let res = space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await;
        assert!(res.is_ok());
    }

    let init_point = space1.create_checkpoint().await.unwrap();

    // Multipage export from space1
    let init_start_path: Vec<(Blake2b256Hash, Option<Byte>)> =
        vec![(init_point.root.clone(), init_child_num)];
    let init_export_data = (init_history_items, init_data_items, init_start_path);
    let mut export_data = init_export_data;
    loop {
        match multipage_export(export_data, exporter1.clone(), importer1.clone()) {
            Ok(data) => {
                export_data = data;
            }
            Err(final_data) => {
                export_data = final_data;
                break;
            }
        }
    }

    let history_items = export_data.0;
    let data_items = export_data.1;

    // Import page to space2
    importer2.set_history_items(history_items);
    importer2.set_data_items(data_items);
    importer2.set_root(&init_point.root);
    let _ = space2.reset(&init_point.root).await;

    // Testing data in space2 (match all installed channels)
    for i in 0..data_size {
        let res = space2
            .consume(
                vec![format!("ch{}", i)],
                pattern.clone(),
                continuation.clone(),
                false,
                BTreeSet::new(),
            )
            .await;
        assert!(res.is_ok());
    }
    let end_point = space2.create_checkpoint().await.unwrap();
    assert_eq!(end_point.root, RadixHistory::empty_root_node_hash())
}

// Attention! Skipped export is significantly slower than last path export.
// But on the other hand, this allows you to work simultaneously with several
// nodes.
#[tokio::test]
async fn multipage_export_with_skip_should_work_correctly() {
    let (space1, exporter1, importer1, space2, _, importer2) = test_setup().await;

    let page_size = 10;
    let data_size = 1000;
    let start_skip = 0;
    let pattern = vec![Pattern::Wildcard];
    let continuation = "continuation".to_string();

    type Params = (
        Vec<(Blake2b256Hash, ByteVector)>,   // HistoryItems
        Vec<(Blake2b256Hash, ByteVector)>,   // DataItems
        Vec<(Blake2b256Hash, Option<Byte>)>, // StartPath
        i32,                                 // Size of skip
    );

    let multipage_export_with_skip = |params: Params,
                                      exporter1: Arc<dyn RSpaceExporter>,
                                      importer1: Arc<dyn RSpaceImporter>|
     -> Result<Params, Params> {
        let (history_items, data_items, start_path, skip) = params;
        // Export 1 page from space1
        let export_data = RSpaceExporterItems::get_history_and_data(
            exporter1,
            start_path.clone(),
            skip,
            page_size,
        )
        .unwrap();

        let history_items_page = export_data.0.items;
        let data_items_page = export_data.1.items;

        // Validate exporting page
        RSpaceImporterInstance::validate_state_items(
            &history_items_page,
            &data_items_page,
            start_path.clone(),
            &export_data.0.last_path,
            page_size,
            skip,
            importer1,
        )
        .unwrap();

        let r = (
            [history_items, history_items_page.clone()].concat(),
            [data_items, data_items_page].concat(),
            start_path,
            skip + page_size,
        );

        if (history_items_page.len() as i32) < page_size {
            Err(r)
        } else {
            Ok(r)
        }
    };

    let init_history_items: Vec<(Blake2b256Hash, ByteVector)> = Vec::new();
    let init_data_items: Vec<(Blake2b256Hash, ByteVector)> = Vec::new();
    let init_child_num: Option<Byte> = None;

    // Generate init data in space1
    for i in 0..data_size {
        let res = space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await;
        assert!(res.is_ok());
    }

    let init_point = space1.create_checkpoint().await.unwrap();

    // Multipage export with skip from space1
    let init_start_path: Vec<(Blake2b256Hash, Option<Byte>)> =
        vec![(init_point.root.clone(), init_child_num)];
    let init_export_data = (init_history_items, init_data_items, init_start_path, start_skip);
    let mut export_data = init_export_data;
    loop {
        match multipage_export_with_skip(export_data, exporter1.clone(), importer1.clone()) {
            Ok(data) => {
                export_data = data;
            }
            Err(final_data) => {
                export_data = final_data;
                break;
            }
        }
    }

    let history_items = export_data.0;
    let data_items = export_data.1;

    // Import page to space2
    importer2.set_history_items(history_items);
    importer2.set_data_items(data_items);
    importer2.set_root(&init_point.root);
    let _ = space2.reset(&init_point.root).await;

    // Testing data in space2 (match all installed channels)
    for i in 0..data_size {
        let res = space2
            .consume(
                vec![format!("ch{}", i)],
                pattern.clone(),
                continuation.clone(),
                false,
                BTreeSet::new(),
            )
            .await;
        assert!(res.is_ok());
    }
    let end_point = space2.create_checkpoint().await.unwrap();
    assert_eq!(end_point.root, RadixHistory::empty_root_node_hash())
}

#[tokio::test]
async fn export_with_an_unknown_or_malformed_start_path_returns_an_error() {
    let (space1, exporter1, _, _, _, _) = test_setup().await;
    for i in 0..10 {
        space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await
            .unwrap();
    }
    let root = space1.create_checkpoint().await.unwrap().root;
    let filled = |b: u8| Blake2b256Hash::from_bytes(vec![b; 32]);

    let honest = RSpaceExporterItems::get_history_and_data(
        exporter1.clone(),
        vec![(root.clone(), None)],
        0,
        750,
    )
    .expect("an honest root request must export");
    assert!(!honest.1.items.is_empty());

    let mut prefix_size = vec![32u8];
    prefix_size.extend(vec![0u8; 31]);
    let malformed = [
        vec![],
        vec![(filled(0x42), None)],
        vec![(root.clone(), None), (filled(1), None), (filled(2), None)],
        vec![
            (root.clone(), None),
            (Blake2b256Hash::from_bytes(prefix_size), None),
            (filled(0xFF), None),
            (filled(0), None),
            (filled(0), None),
            (filled(0), None),
        ],
        vec![(Blake2b256Hash::from_bytes(vec![1, 2, 3]), None)],
        vec![
            (root.clone(), None),
            (Blake2b256Hash::from_bytes(vec![]), None),
            (filled(0), None),
            (filled(0), None),
            (filled(0), None),
            (filled(0), None),
        ],
    ];
    for start_path in malformed {
        let len = start_path.len();
        let result =
            RSpaceExporterItems::get_history_and_data(exporter1.clone(), start_path, 0, 750);
        assert!(
            result.is_err(),
            "a {len}-element bad start path must be an error, not a panic or an export"
        );
    }
}

#[tokio::test]
async fn imported_state_exports_its_data_items() {
    let (space1, exporter1, _, _, exporter2, importer2) = test_setup().await;

    for i in 0..10 {
        space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await
            .unwrap();
    }
    let root = space1.create_checkpoint().await.unwrap().root;
    let start_path: Vec<(Blake2b256Hash, Option<Byte>)> = vec![(root.clone(), None)];

    let (history, data) =
        RSpaceExporterItems::get_history_and_data(exporter1, start_path.clone(), 0, 1000).unwrap();
    assert!(!data.items.is_empty(), "the source state has data items");
    importer2.set_history_items(history.items.clone());
    importer2.set_data_items(data.items.clone());
    importer2.set_root(&root);

    let (reexported_history, reexported_data) =
        RSpaceExporterItems::get_history_and_data(exporter2, start_path, 0, 1000).unwrap();
    let sorted = |mut items: Vec<(Blake2b256Hash, ByteVector)>| {
        items.sort_by_key(|item| item.0.bytes());
        items
    };
    assert_eq!(sorted(reexported_history.items), sorted(history.items));
    assert_eq!(
        sorted(reexported_data.items),
        sorted(data.items),
        "the imported state exports without the data items it was imported with"
    );
}

#[tokio::test]
async fn a_page_with_a_swapped_leaf_kind_is_rejected() {
    let (space1, exporter1, _, _, _, importer2) = test_setup().await;
    for i in 0..10 {
        space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await
            .unwrap();
    }
    space1
        .consume(
            vec!["waiting".to_string()],
            vec![Pattern::Wildcard],
            "continuation".to_string(),
            false,
            BTreeSet::new(),
        )
        .await
        .unwrap();
    let root = space1.create_checkpoint().await.unwrap().root;
    let start_path = vec![(root, None)];
    let (history, data) =
        RSpaceExporterItems::get_history_and_data(exporter1, start_path.clone(), 0, 1000).unwrap();
    let validate = |data_items: &[(Blake2b256Hash, ByteVector)]| {
        RSpaceImporterInstance::validate_state_items(
            &history.items,
            data_items,
            start_path.clone(),
            &history.last_path,
            1000,
            0,
            importer2.clone(),
        )
    };
    assert_eq!(validate(&data.items), Ok(()));

    let swaps = |persisted: PersistedData| -> Vec<PersistedData> {
        let original = std::mem::discriminant(&persisted);
        let bytes = match persisted {
            PersistedData::Data(DataLeaf { bytes }) |
            PersistedData::Continuations(ContinuationsLeaf { bytes }) |
            PersistedData::Joins(JoinsLeaf { bytes }) => bytes,
        };
        let all = [
            PersistedData::Data(DataLeaf {
                bytes: bytes.clone(),
            }),
            PersistedData::Continuations(ContinuationsLeaf {
                bytes: bytes.clone(),
            }),
            PersistedData::Joins(JoinsLeaf { bytes }),
        ];
        all.into_iter()
            .filter(|swapped| std::mem::discriminant(swapped) != original)
            .collect()
    };
    let mut checked = 0;
    for (index, (_, value)) in data.items.iter().enumerate() {
        let persisted: PersistedData = bincode::deserialize(value).unwrap();
        for swapped in swaps(persisted) {
            let mut forged = data.items.clone();
            forged[index].1 = bincode::serialize(&swapped).unwrap();
            assert!(
                matches!(validate(&forged), Err(StateItemsError::InvalidDataItem(_))),
                "a data item with only its leaf kind changed must be rejected"
            );
            checked += 1;
        }
    }
    assert!(checked >= 2 * 12, "the page must hold data, continuation and join leaves");
}

#[tokio::test]
async fn a_page_with_a_forged_last_path_is_rejected() {
    let (space1, exporter1, _, _, _, importer2) = test_setup().await;
    for i in 0..100 {
        space1
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await
            .unwrap();
    }
    let root = space1.create_checkpoint().await.unwrap().root;
    let start_path = vec![(root, None)];
    let (history, data) =
        RSpaceExporterItems::get_history_and_data(exporter1, start_path.clone(), 0, 10).unwrap();
    assert_ne!(history.last_path, start_path, "the first page must not be the last one");
    let validate = |last_path: &[(Blake2b256Hash, Option<Byte>)]| {
        RSpaceImporterInstance::validate_state_items(
            &history.items,
            &data.items,
            start_path.clone(),
            last_path,
            10,
            0,
            importer2.clone(),
        )
    };
    assert_eq!(validate(&history.last_path), Ok(()));

    let mut redirected = history.last_path.clone();
    redirected[0] = (Blake2b256Hash::new(b"another root"), None);
    for forged in [start_path.clone(), redirected, Vec::new()] {
        assert_eq!(validate(&forged), Err(StateItemsError::LastPathMismatch));
    }
}

#[derive(Default)]
struct SyncedPages {
    largest_page: u64,
    truncated_pages: usize,
    history_keys: HashSet<Blake2b256Hash>,
    data_keys: HashSet<Blake2b256Hash>,
}

fn page_bytes(items: &[(Blake2b256Hash, ByteVector)]) -> u64 {
    items
        .iter()
        .map(|(_, value)| value.len() as u64 + STORE_ITEM_OVERHEAD_BYTES)
        .sum()
}

fn sync_pages(
    exporter: Arc<dyn RSpaceExporter>,
    importer: Arc<dyn RSpaceImporter>,
    root: Blake2b256Hash,
    page_size: i32,
    max_bytes: u64,
) -> SyncedPages {
    let mut synced = SyncedPages::default();
    let mut start_path = vec![(root, None)];
    loop {
        let page = RSpaceExporterItems::get_history_and_data_within(
            exporter.clone(),
            start_path.clone(),
            0,
            page_size,
            max_bytes,
        )
        .unwrap();
        let take =
            RSpaceImporterInstance::page_take(page_size, page.page_take.unwrap_or(0)).unwrap();
        RSpaceImporterInstance::validate_state_items(
            &page.history.items,
            &page.data.items,
            start_path,
            &page.history.last_path,
            take,
            0,
            importer.clone(),
        )
        .unwrap();
        synced.largest_page = synced
            .largest_page
            .max(page_bytes(&page.history.items) + page_bytes(&page.data.items));
        synced.truncated_pages += usize::from(page.page_take.is_some());
        synced
            .history_keys
            .extend(page.history.items.iter().map(|(key, _)| key.clone()));
        synced
            .data_keys
            .extend(page.data.items.iter().map(|(key, _)| key.clone()));
        importer.set_history_items(page.history.items);
        importer.set_data_items(page.data.items);
        if page.history.last_path.len() == 1 {
            return synced;
        }
        start_path = page.history.last_path;
    }
}

async fn state_with_large_values(
    space: &RSpace<String, Pattern, String, String>,
) -> Blake2b256Hash {
    for i in 0..2_000 {
        space
            .produce(format!("ch{}", i), format!("data{}", i), false)
            .await
            .unwrap();
    }
    for i in 0..64 {
        space
            .produce(format!("large{}", i), format!("{}{}", i, "x".repeat(16 * 1024)), false)
            .await
            .unwrap();
    }
    space.create_checkpoint().await.unwrap().root
}

#[tokio::test]
async fn byte_bounded_pages_stay_within_the_budget_and_cover_the_whole_state() {
    let (space1, exporter1, _, _, _, importer2) = test_setup().await;
    let (_, _, _, _, _, importer3) = test_setup().await;
    let root = state_with_large_values(&space1).await;
    let max_bytes = 128 * 1024;

    let unbounded = sync_pages(exporter1.clone(), importer2, root.clone(), 750, 0);
    assert!(unbounded.largest_page > max_bytes);
    assert_eq!(unbounded.truncated_pages, 0);

    let bounded = sync_pages(exporter1, importer3, root, 750, max_bytes);
    assert!(
        bounded.largest_page <= max_bytes,
        "largest page {} exceeds the budget {}",
        bounded.largest_page,
        max_bytes
    );
    assert!(bounded.truncated_pages > 0);
    assert_eq!(bounded.history_keys, unbounded.history_keys);
    assert_eq!(bounded.data_keys, unbounded.data_keys);
}

#[tokio::test]
async fn pages_of_every_take_carry_every_data_value() {
    let (space1, exporter1, _, _, _, importer2) = test_setup().await;
    let root = state_with_large_values(&space1).await;
    let start_path = vec![(root.clone(), None)];
    let node_count = exporter1
        .get_nodes(start_path.clone(), 0, 10_000)
        .unwrap()
        .iter()
        .filter(|node| !node.is_leaf)
        .count() as i32;
    let (_, data) =
        RSpaceExporterItems::get_history_and_data(exporter1.clone(), start_path, 0, 10_000)
            .unwrap();
    let all_data_keys: HashSet<Blake2b256Hash> =
        data.items.into_iter().map(|(key, _)| key).collect();

    let mut lossy_pages = Vec::new();
    for max_bytes in [0, u64::MAX, 128 * 1024] {
        for take in 1..=node_count {
            let synced =
                sync_pages(exporter1.clone(), importer2.clone(), root.clone(), take, max_bytes);
            let lost = all_data_keys.difference(&synced.data_keys).count();
            if lost > 0 {
                lossy_pages.push((take, max_bytes, lost));
            }
        }
    }
    assert!(
        lossy_pages.is_empty(),
        "(take, byte budget, lost data values) of {} nodes and {} data values: {:?}",
        node_count,
        all_data_keys.len(),
        lossy_pages
    );
}

#[tokio::test]
async fn a_page_without_a_history_node_carries_the_data_of_its_last_leaf() {
    let (space1, exporter1, _, _, _, importer2) = test_setup().await;
    let root = state_with_large_values(&space1).await;
    let start_path = vec![(root, None)];
    let node_count = exporter1
        .get_nodes(start_path.clone(), 0, 10_000)
        .unwrap()
        .iter()
        .filter(|node| !node.is_leaf)
        .count() as i32;

    let (_, all_data) =
        RSpaceExporterItems::get_history_and_data(exporter1.clone(), start_path.clone(), 0, 10_000)
            .unwrap();
    let (first, first_data) =
        RSpaceExporterItems::get_history_and_data(exporter1.clone(), start_path, 0, node_count)
            .unwrap();
    assert_eq!(first.items.len() as i32, node_count);
    assert!(first.last_path.len() > 1);
    importer2.set_history_items(first.items);

    let (history, data) = RSpaceExporterItems::get_history_and_data(
        exporter1,
        first.last_path.clone(),
        0,
        node_count,
    )
    .unwrap();
    assert!(history.items.is_empty());
    let keys = |items: &[(Blake2b256Hash, ByteVector)]| {
        items
            .iter()
            .map(|(key, _)| key.clone())
            .collect::<HashSet<_>>()
    };
    assert_eq!(&keys(&first_data.items) | &keys(&data.items), keys(&all_data.items));
    let validate = |data_items: &[(Blake2b256Hash, ByteVector)]| {
        RSpaceImporterInstance::validate_state_items(
            &history.items,
            data_items,
            first.last_path.clone(),
            &history.last_path,
            node_count,
            0,
            importer2.clone(),
        )
    };

    assert_eq!(validate(&data.items), Ok(()));
    for lost in 0..data.items.len() {
        let mut without_one = data.items.clone();
        without_one.remove(lost);
        assert_eq!(validate(&without_one), Err(StateItemsError::DataItemsCorrupted));
    }
}

#[tokio::test]
async fn a_request_without_a_byte_limit_gets_the_unbounded_page() {
    let (space1, exporter1, _, _, _, _) = test_setup().await;
    let root = state_with_large_values(&space1).await;
    let start_path = vec![(root, None)];

    let (history, data) =
        RSpaceExporterItems::get_history_and_data(exporter1.clone(), start_path.clone(), 0, 750)
            .unwrap();
    let page =
        RSpaceExporterItems::get_history_and_data_within(exporter1, start_path, 0, 750, 0).unwrap();

    assert_eq!(page.page_take, None);
    let sorted = |mut items: Vec<(Blake2b256Hash, ByteVector)>| {
        items.sort_by_key(|(key, _)| key.bytes());
        items
    };
    assert_eq!(sorted(page.history.items), sorted(history.items));
    assert_eq!(page.history.last_path, history.last_path);
    assert_eq!(sorted(page.data.items), sorted(data.items));
}

#[tokio::test]
async fn a_truncated_page_validates_only_with_its_page_take() {
    let (space1, exporter1, importer1, _, _, _) = test_setup().await;
    let root = state_with_large_values(&space1).await;
    let start_path = vec![(root, None)];
    let page = RSpaceExporterItems::get_history_and_data_within(
        exporter1,
        start_path.clone(),
        0,
        750,
        128 * 1024,
    )
    .unwrap();
    let page_take = page.page_take.expect("the first page must be truncated");
    let validate = |take: i32| {
        RSpaceImporterInstance::validate_state_items(
            &page.history.items,
            &page.data.items,
            start_path.clone(),
            &page.history.last_path,
            take,
            0,
            importer1.clone(),
        )
    };

    assert_eq!(validate(page_take), Ok(()));
    assert_eq!(validate(750), Err(StateItemsError::LastPathMismatch));
    assert_eq!(RSpaceImporterInstance::page_take(750, 0), Ok(750));
    for invalid in [-1, 751] {
        assert_eq!(
            RSpaceImporterInstance::page_take(750, invalid),
            Err(StateItemsError::InvalidPageTake {
                page_size: 750,
                page_take: invalid,
            })
        );
    }
}

#[tokio::test]
async fn a_deferred_page_names_each_value_it_leaves_out_once() {
    let (space1, exporter1, importer1, _, _, _) = test_setup().await;
    let root = state_with_large_values(&space1).await;
    let start_path = vec![(root, None)];
    let mut page = RSpaceExporterItems::get_history_and_data_within(
        exporter1,
        start_path.clone(),
        0,
        750,
        128 * 1024,
    )
    .unwrap();
    let take = page.page_take.unwrap();
    let full = page.data.items.clone();
    let max_bytes = page_bytes(&page.history.items) + page_bytes(&page.data.items);
    assert!(!RSpaceExporterItems::defer_large_values(&mut page, 0));
    assert!(!RSpaceExporterItems::defer_large_values(&mut page, max_bytes));
    assert!(RSpaceExporterItems::defer_large_values(&mut page, max_bytes - 1));
    assert_eq!(page.data.items.len(), full.len() - 1);

    let validate = |data_items: &[(Blake2b256Hash, Vec<u8>)], deferred_data: bool| {
        RSpaceImporterInstance::validate_page(
            &page.history.items,
            data_items,
            deferred_data,
            start_path.clone(),
            &page.history.last_path,
            take,
            0,
            None,
            importer1.clone(),
        )
    };
    let deferred = validate(&page.data.items, true).unwrap();
    assert_eq!(deferred.len(), 1);
    let (key, _) = &deferred[0];
    let largest = full.iter().find(|(k, _)| k == key).unwrap().1.len();
    assert!(
        page.data
            .items
            .iter()
            .all(|(k, value)| k != key && value.len() <= largest)
    );
    assert_eq!(validate(&page.data.items, false), Err(StateItemsError::DataItemsCorrupted));
    assert_eq!(validate(&full, true), Ok(Vec::new()));

    let mut foreign = page.data.items.clone();
    foreign.push((Blake2b256Hash::new(b"not in the page"), vec![1]));
    assert_eq!(validate(&foreign, true), Err(StateItemsError::DataItemsCorrupted));

    let all = validate(&[], true).unwrap();
    let distinct: HashSet<&Blake2b256Hash> = all.iter().map(|(key, _)| key).collect();
    assert_eq!(distinct.len(), all.len());
    assert_eq!(distinct, full.iter().map(|(key, _)| key).collect());
}

#[tokio::test]
async fn malformed_radix_bytes_at_the_start_path_are_an_error_not_a_panic() {
    let (_, _, _, _, _, importer2) = test_setup().await;
    let malformed = vec![0x00, 0x05, 0xAA];
    let hash = Blake2b256Hash::new(&malformed);
    assert!(try_decode(&malformed).is_err());

    let result = RSpaceImporterInstance::validate_state_items(
        &[(hash.clone(), malformed)],
        &[],
        vec![(hash.clone(), None)],
        &[(hash, None)],
        750,
        0,
        importer2,
    );
    assert!(
        matches!(result, Err(StateItemsError::Traversal(RadixTreeError::SerializationError(_)))),
        "got {result:?}"
    );
}

async fn test_setup() -> (
    RSpace<String, Pattern, String, String>,
    Arc<dyn RSpaceExporter>,
    Arc<dyn RSpaceImporter>,
    RSpace<String, Pattern, String, String>,
    Arc<dyn RSpaceExporter>,
    Arc<dyn RSpaceImporter>,
) {
    let mut kvm = InMemoryStoreManager::new();

    let roots1 = kvm.store("roots1".to_string()).await.unwrap();
    let cold1 = kvm.store("cold1".to_string()).await.unwrap();
    let history1 = kvm.store("history1".to_string()).await.unwrap();

    let history_repository1 = Arc::new(
        HistoryRepositoryInstances::<String, Pattern, String, String>::lmdb_repository(
            roots1, cold1, history1,
        )
        .unwrap(),
    );

    let cache1: HotStoreState<String, Pattern, String, String> = HotStoreState::default();
    let history_reader = history_repository1
        .get_history_reader(&history_repository1.root())
        .unwrap();

    let store1 = {
        let hr = history_reader.base();
        HotStoreInstances::create_from_hs_and_hr(cache1, hr)
    };

    let exporter1 = history_repository1.exporter();
    let importer1 = history_repository1.importer();

    let space1 = RSpace::apply(history_repository1, store1, Arc::new(Box::new(StringMatch)));

    let roots2 = kvm.store("roots2".to_string()).await.unwrap();
    let cold2 = kvm.store("cold2".to_string()).await.unwrap();
    let history2 = kvm.store("history2".to_string()).await.unwrap();

    let history_repository2 = Arc::new(
        HistoryRepositoryInstances::<String, Pattern, String, String>::lmdb_repository(
            roots2, cold2, history2,
        )
        .unwrap(),
    );

    let cache2: HotStoreState<String, Pattern, String, String> = HotStoreState::default();
    let history_reader = history_repository2
        .get_history_reader(&history_repository2.root())
        .unwrap();

    let store2 = {
        let hr = history_reader.base();
        HotStoreInstances::create_from_hs_and_hr(cache2, hr)
    };

    let exporter2 = history_repository2.exporter();
    let importer2 = history_repository2.importer();

    let space2 = RSpace::apply(history_repository2, store2, Arc::new(Box::new(StringMatch)));

    (space1, exporter1, importer1, space2, exporter2, importer2)
}

type NodeStore = HashMap<ByteVector, ByteVector>;
type NodeReader = Arc<dyn Fn(&ByteVector) -> Option<ByteVector>>;

fn store_radix_node(keys: &[ByteVector], depth: usize, store: &mut NodeStore) -> ByteVector {
    let mut node = empty_node();
    for group in keys.chunk_by(|a, b| a[depth] == b[depth]) {
        let (first, last) = (&group[0], &group[group.len() - 1]);
        node[first[depth] as usize] = if group.len() == 1 {
            Item::Leaf {
                prefix: first[depth + 1..].to_vec(),
                value: Blake2b256Hash::new(first).bytes(),
            }
        } else {
            let mut child_depth = depth + 1;
            while first[child_depth] == last[child_depth] {
                child_depth += 1;
            }
            Item::NodePtr {
                prefix: first[depth + 1..child_depth].to_vec(),
                ptr: store_radix_node(group, child_depth, store),
            }
        };
    }
    let (hash, bytes) = hash_node(&node);
    store.insert(hash.clone(), bytes);
    hash
}

fn radix_tree_of(leaf_count: u32) -> (ByteVector, NodeStore) {
    let mut keys: Vec<ByteVector> = (0..leaf_count)
        .map(|i| {
            let mut key = Blake2b256Hash::new(&i.to_le_bytes()).bytes();
            if i % 7 == 0 {
                key[..3].copy_from_slice(&[1, 2, 3]);
            }
            key
        })
        .collect();
    keys.sort();
    let mut store = NodeStore::new();
    let root = store_radix_node(&keys, 0, &mut store);
    (root, store)
}

fn depth_first(hash: &ByteVector, prefix: ByteVector, store: &NodeStore, out: &mut ExportData) {
    out.node_keys.push(hash.clone());
    for (index, item) in try_decode(&store[hash]).unwrap().into_iter().enumerate() {
        let mut full = prefix.clone();
        full.push(index as u8);
        match item {
            Item::EmptyItem => {}
            Item::Leaf { prefix, value } => {
                full.extend(prefix);
                out.leaf_prefixes.push(full);
                out.leaf_values.push(value);
            }
            Item::NodePtr { prefix, ptr } => {
                full.extend(prefix);
                depth_first(&ptr, full, store, out);
            }
        }
    }
}

fn export_settings() -> ExportDataSettings {
    ExportDataSettings {
        flag_node_prefixes: false,
        flag_node_keys: true,
        flag_node_values: false,
        flag_leaf_prefixes: true,
        flag_leaf_values: true,
    }
}

fn empty_export() -> ExportData { ExportData::default() }

fn reader(store: &NodeStore) -> NodeReader {
    let store = store.clone();
    Arc::new(move |hash: &ByteVector| store.get(hash).cloned())
}

#[test]
fn pages_of_any_size_join_into_the_depth_first_export() {
    let (root, store) = radix_tree_of(2_000);
    let mut expected = empty_export();
    depth_first(&root, Vec::new(), &store, &mut expected);

    for take in [1, 2, 7, 64, 1_024, 100_000] {
        let mut joined = empty_export();
        let mut last_prefix = None;
        loop {
            let (page, next) = sequential_export(
                root.clone(),
                last_prefix,
                0,
                take,
                reader(&store),
                export_settings(),
            )
            .unwrap();
            assert!(page.node_keys.len() <= take as usize);
            joined.node_keys.extend(page.node_keys);
            joined.leaf_prefixes.extend(page.leaf_prefixes);
            joined.leaf_values.extend(page.leaf_values);
            if next.is_none() {
                break;
            }
            last_prefix = next;
        }
        assert_eq!(joined.node_keys, expected.node_keys, "take {take}");
        assert_eq!(joined.leaf_prefixes, expected.leaf_prefixes, "take {take}");
        assert_eq!(joined.leaf_values, expected.leaf_values, "take {take}");
    }
}

#[test]
fn a_skip_drops_exactly_the_leading_nodes() {
    let (root, store) = radix_tree_of(500);
    let export = |skip, take| {
        sequential_export(root.clone(), None, skip, take, reader(&store), export_settings())
            .unwrap()
            .0
            .node_keys
    };
    let all = export(0, 100_000);
    assert_eq!(export(5, 20), all[5..25]);
    assert_eq!(export(1, 1), all[1..2]);
}

#[test]
fn an_export_from_an_unknown_path_or_a_missing_node_is_an_error() {
    let (root, mut store) = radix_tree_of(500);
    let export = |store: &NodeStore, last_prefix| {
        sequential_export(root.clone(), last_prefix, 0, 100_000, reader(store), export_settings())
    };
    assert!(matches!(export(&store, Some(vec![1, 2])), Err(RadixTreeError::PrefixError(_))));
    assert!(matches!(export(&store, Some(vec![9; 40])), Err(RadixTreeError::PrefixError(_))));

    let child = export(&store, None).unwrap().0.node_keys[1].clone();
    store.remove(&child);
    assert!(matches!(
        export(&store, None),
        Err(RadixTreeError::MissingNode { ptr }) if ptr.bytes() == child
    ));
    assert!(matches!(
        export(&store, Some(vec![1, 2, 3])),
        Err(RadixTreeError::MissingNode { ptr }) if ptr.bytes() == child
    ));

    store.remove(&root);
    assert!(matches!(
        export(&store, None),
        Err(RadixTreeError::MissingNode { ptr }) if ptr.bytes() == root
    ));
}

fn leaf_data_of(leaf: &ByteVector) -> ByteVector {
    vec![leaf[0]; 64 + (leaf[1] as usize % 8) * 300]
}

#[test]
fn a_byte_bounded_page_reads_each_item_once_and_equals_the_plain_page_of_its_take() {
    let (root, store) = radix_tree_of(2_000);
    let mut expected = empty_export();
    depth_first(&root, Vec::new(), &store, &mut expected);
    let item_bytes = |values: &[ByteVector]| -> u64 {
        values
            .iter()
            .map(|value| value.len() as u64 + STORE_ITEM_OVERHEAD_BYTES)
            .sum()
    };

    for max_bytes in [1, 4_000, 40_000, u64::MAX] {
        for take in [1, 2, 7, 64, 100_000] {
            let mut joined = empty_export();
            let mut last_prefix = None;
            loop {
                let node_reads = std::cell::RefCell::new(HashMap::<ByteVector, usize>::new());
                let mut leaf_reads = HashMap::<ByteVector, usize>::new();
                let (page, next) = sequential_export_within(
                    root.clone(),
                    last_prefix.clone(),
                    0,
                    take,
                    |key: &ByteVector| {
                        *node_reads.borrow_mut().entry(key.clone()).or_default() += 1;
                        Ok(store.get(key).cloned())
                    },
                    export_settings(),
                    ExportByteLimit {
                        max_bytes,
                        item_overhead: STORE_ITEM_OVERHEAD_BYTES,
                        read_leaf_data: Box::new(|keys: &[ByteVector]| {
                            for key in keys {
                                *leaf_reads.entry(key.clone()).or_default() += 1;
                            }
                            Ok(keys.iter().map(|key| Some(leaf_data_of(key))).collect())
                        }),
                    },
                )
                .unwrap();
                let case = format!("budget {max_bytes}, take {take}, page from {last_prefix:?}");
                assert!(node_reads.borrow().values().all(|reads| *reads == 1), "{case}");
                assert!(leaf_reads.values().all(|reads| *reads == 1), "{case}");

                let page_take = page.page_take.unwrap_or(take);
                assert!((1..=take).contains(&page_take), "{case}");
                let (plain, plain_next) = sequential_export(
                    root.clone(),
                    last_prefix.clone(),
                    0,
                    page_take,
                    reader(&store),
                    export_settings(),
                )
                .unwrap();
                assert_eq!(page.node_keys, plain.node_keys, "{case}");
                assert_eq!(page.leaf_values, plain.leaf_values, "{case}");
                assert_eq!(next, plain_next, "{case}");
                let data: Vec<ByteVector> = page.leaf_data.iter().flatten().cloned().collect();
                assert_eq!(
                    data,
                    page.leaf_values
                        .iter()
                        .map(leaf_data_of)
                        .collect::<Vec<_>>(),
                    "{case}"
                );
                if page.node_keys.len() > 1 {
                    assert!(
                        item_bytes(&page.node_values) + item_bytes(&data) <= max_bytes,
                        "{case}"
                    );
                }

                joined.node_keys.extend(page.node_keys);
                joined.leaf_values.extend(page.leaf_values);
                if next.is_none() {
                    break;
                }
                last_prefix = next;
            }
            assert_eq!(joined.node_keys, expected.node_keys, "budget {max_bytes}, take {take}");
            assert_eq!(joined.leaf_values, expected.leaf_values, "budget {max_bytes}, take {take}");
        }
    }
}

#[test]
fn the_export_time_of_a_page_is_linear_in_its_size() {
    let (root, store) = radix_tree_of(100_000);
    let started = std::time::Instant::now();
    let (page, next) =
        sequential_export(root, None, 0, 100_000, reader(&store), export_settings()).unwrap();

    assert_eq!(page.node_keys.len(), store.len());
    assert!(next.is_none());
    assert!(
        started.elapsed() < std::time::Duration::from_secs(10),
        "the export of {} nodes took {:?}",
        store.len(),
        started.elapsed()
    );
}
