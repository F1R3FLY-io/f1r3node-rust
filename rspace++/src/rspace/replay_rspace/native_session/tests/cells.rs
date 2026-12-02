//! Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in
//! native replay; step 5): tests of the session's cell view
//! (lanes/I/recfmt-design.md 9.7, with the review's V1), against dev's hot
//! store over the same history.

use super::*;
use crate::rspace::hot_store_action::{
    DeleteAction, DeleteData, HotStoreAction, InsertAction, InsertData,
};

type History = Arc<Box<dyn HistoryRepository<String, String, String, String> + Send + Sync>>;
type Legacy = Box<dyn HotStore<String, String, String, String>>;

const CELLS: [&str; 3] = ["c0", "c1", "c2"];

fn cell(index: usize) -> String { CELLS[index % CELLS.len()].to_owned() }

/// A history whose data are two cells on `c0`, one on `c1` and none on `c2`.
async fn seeded_history() -> History {
    let mut stores = InMemoryStoreManager::new();
    let (play, _) = RSpace::<String, String, String, String>::create_with_replay(
        stores.r_space_stores().await.expect("in-memory stores"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("a play space");
    for (channel, value, persist) in [("c0", "h1", false), ("c0", "h2", true), ("c1", "h3", false)]
    {
        play.produce(channel.to_owned(), value.to_owned(), persist)
            .await
            .expect("a stored produce");
    }
    play.create_checkpoint().await.expect("a checkpoint");
    play.get_history_repository()
}

fn seeded_session(history: &History) -> Session {
    Session::new(history.clone(), Arc::new(Box::new(Matcher)), Epoch::default()).expect("a session")
}

/// Dev's hot store over the root of `history`, as play's runtime reads it.
fn hot_store(history: &History) -> Legacy {
    let reader = history
        .get_history_reader(&history.root())
        .expect("a history reader");
    HotStoreInstances::create_from_hr(reader.base())
}

/// The root that a checkpoint of `actions` would publish over `history`.
fn merged_root(
    history: &History,
    actions: Vec<HotStoreAction<String, String, String, String>>,
) -> Blake2b256Hash {
    history
        .prepare_native_checkpoint(actions)
        .expect("a checkpoint preparation")
        .root
        .unwrap_or_else(|| history.root())
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("a test runtime")
}

#[derive(Clone, Debug)]
enum CellOp {
    Get(usize),
    Put {
        cell: usize,
        value: u8,
        persist: bool,
    },
    Remove {
        cell: usize,
        index: i32,
    },
}

fn cell_op() -> impl Strategy<Value = CellOp> {
    prop_oneof![
        (0usize..3).prop_map(CellOp::Get),
        (0usize..3, 0u8..4, any::<bool>()).prop_map(|(cell, value, persist)| CellOp::Put {
            cell,
            value,
            persist
        }),
        (0usize..3, -1i32..4).prop_map(|(cell, index)| CellOp::Remove { cell, index }),
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(128))]

    /// recfmt 9.2 and 9.7: the cell view reads, prepends and removes as dev's hot store does over
    /// the same history; a removal out of bounds gives the same error text and leaves the session
    /// invalid; and the session's changes give the root of the hot store's changes (the same
    /// mid_root for the merge).
    #[test]
    fn session_cells_match_hot_store_cells(ops in prop::collection::vec(cell_op(), 0..32)) {
        let runtime = runtime();
        let history = runtime.block_on(seeded_history());
        let session = seeded_session(&history);
        let legacy = hot_store(&history);
        for op in &ops {
            match op {
                CellOp::Get(index) => {
                    let name = cell(*index);
                    prop_assert_eq!(session.cell_data(&name), Ok(legacy.get_data(&name)));
                }
                CellOp::Put { cell: index, value, persist } => {
                    let name = cell(*index);
                    let datum = Datum::create(&name, format!("v{value}"), *persist);
                    prop_assert_eq!(session.put_cell(&name, datum.clone()), Ok(()));
                    legacy.put_datum(&name, datum);
                }
                CellOp::Remove { cell: index, index: position } => {
                    let name = cell(*index);
                    let native = session.remove_cell(&name, *position);
                    let oracle = legacy.remove_datum(&name, *position);
                    prop_assert_eq!(
                        native.clone().map_err(|error| error.to_string()),
                        oracle.map_err(|error| error.to_string())
                    );
                    if native.is_err() {
                        prop_assert!(session.cell_data(&name).is_err());
                        prop_assert!(runtime.block_on(session.get_data(&name)).is_err());
                        prop_assert!(session.epoch.state.lock().expect("the epoch state").3);
                        return Ok(());
                    }
                }
            }
        }
        let changes = runtime.block_on(session.changes()).expect("the session's changes");
        prop_assert_eq!(merged_root(&history, changes), merged_root(&history, legacy.changes()));
    }
}

/// recfmt 9.3: checkpoint and restore undo the view's writes, the dirty flags
/// included, as they undo a produce's writes.
#[tokio::test]
async fn session_restore_undoes_cell_writes() {
    let history = seeded_history().await;
    let session = seeded_session(&history);
    let c0 = cell(0);
    let c2 = cell(2);
    let before = session.cell_data(&c0).expect("a cold read");
    assert_eq!(before.len(), 2);
    let checkpoint = session.checkpoint().await.expect("a checkpoint");
    session
        .put_cell(&c0, Datum::create(&c0, "new".to_owned(), false))
        .expect("a put");
    session.remove_cell(&c0, 1).expect("a removal");
    session
        .put_cell(&c2, Datum::create(&c2, "fresh".to_owned(), false))
        .expect("a put on a cold cell");
    assert_ne!(session.cell_data(&c0).expect("a warm read"), before);
    assert_eq!(session.changes().await.expect("the changes").len(), 2);
    session.restore(checkpoint).await.expect("a restore");
    assert_eq!(session.cell_data(&c0).expect("a read"), before);
    assert!(session.cell_data(&c2).expect("a read").is_empty());
    assert!(session.changes().await.expect("the changes").is_empty());
}

/// recfmt 9.1 and the review's V2: an error of the view leaves the session
/// invalid, so the next session operation fails with `unavailable()` and the
/// replay ends. The cases are a removal out of bounds and a session boundary
/// that holds the gate.
#[tokio::test]
async fn session_cells_fault_invalidates_replay() {
    let history = seeded_history().await;
    let session = seeded_session(&history);
    let c1 = cell(1);
    let error = session
        .remove_cell(&c1, 5)
        .expect_err("a removal out of bounds");
    assert_eq!(
        error,
        RSpaceError::BugFoundError("Index 5 out of bounds when removing datum (len=1)".to_owned())
    );
    assert!(session.epoch.state.lock().expect("the epoch state").3);
    assert_eq!(session.cell_data(&c1), Err(unavailable()));
    assert_eq!(session.get_data(&c1).await, Err(unavailable()));
    assert!(session.checkpoint().await.is_err());
    assert!(session.changes().await.is_err());

    let session = seeded_session(&history);
    let boundary = session.gate.write().await;
    assert!(session.cell_data(&c1).is_err());
    drop(boundary);
    assert!(session.epoch.state.lock().expect("the epoch state").3);
    assert_eq!(session.cell_data(&c1), Err(unavailable()));
    assert_eq!(
        session.put_cell(&c1, Datum::create(&c1, "late".to_owned(), false)),
        Err(unavailable())
    );
}

/// recfmt 9.1(d): the session's changes list only the entries that a write
/// changed; a cold read lists nothing, and a cell emptied by its writes is a
/// deletion.
#[tokio::test]
async fn session_changes_list_dirty_entries_only() {
    let history = seeded_history().await;
    let session = seeded_session(&history);
    for index in 0..3 {
        session.cell_data(&cell(index)).expect("a cold read");
    }
    assert!(session.changes().await.expect("the changes").is_empty());
    let c1 = cell(1);
    let put = Datum::create(&c1, "put".to_owned(), false);
    session.put_cell(&c1, put.clone()).expect("a put");
    let stored = session.cell_data(&c1).expect("a read");
    assert_eq!(stored.len(), 2);
    assert_eq!(stored[0], put);
    assert_eq!(session.changes().await.expect("the changes"), vec![HotStoreAction::Insert(
        InsertAction::InsertData(InsertData {
            channel: c1.clone(),
            data: stored,
        })
    )]);
    session.remove_cell(&c1, 0).expect("a removal");
    session.remove_cell(&c1, 0).expect("a removal");
    assert_eq!(session.changes().await.expect("the changes"), vec![HotStoreAction::Delete(
        DeleteAction::DeleteData(DeleteData { channel: c1 })
    )]);
}

/// recfmt 9.5 and the review's V1: first reads of one cold cell from several
/// threads, which hold no channel lock, leave the session valid and return the
/// same data. The store test `concurrent_first_warm_reads_keep_the_first_entry`
/// forces the interleaving, and its negative
/// control `concurrent_first_strict_reads_reject_the_second_fill` shows that
/// the strict fill of `data` fails under it.
#[test]
fn concurrent_first_cell_reads_keep_the_session_valid() {
    const READERS: usize = 4;
    let runtime = runtime();
    let history = runtime.block_on(seeded_history());
    for _ in 0..64 {
        let session = Arc::new(seeded_session(&history));
        let barrier = Arc::new(std::sync::Barrier::new(READERS));
        let mut readers = Vec::with_capacity(READERS);
        for _ in 0..READERS {
            let session = Arc::clone(&session);
            let barrier = Arc::clone(&barrier);
            readers.push(std::thread::spawn(move || {
                barrier.wait();
                session.cell_data(&cell(0))
            }));
        }
        let mut results = Vec::with_capacity(READERS);
        for reader in readers {
            results.push(reader.join().expect("a reader thread"));
        }
        let first = results[0].clone().expect("a first read");
        assert_eq!(first.len(), 2);
        for result in results {
            assert_eq!(result, Ok(first.clone()));
        }
        assert!(!session.unavailable.load(Ordering::Acquire));
        assert_eq!(runtime.block_on(session.get_data(&cell(0))), Ok(first));
    }
}
