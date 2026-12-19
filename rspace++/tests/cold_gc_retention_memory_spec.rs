use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::history_repository::{
    ColdSweep, HistoryRepository, HistoryRepositoryInstances,
};
use rspace_plus_plus::rspace::hot_store_action::{HotStoreAction, InsertAction, InsertData};
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use rspace_plus_plus::rspace::trace::event::Produce;
use shared::rust::store::key_value_store::KeyValueStore;

struct CountingAllocator;

static LIVE_BYTES: AtomicUsize = AtomicUsize::new(0);
static PEAK_BYTES: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE_BYTES.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK_BYTES.fetch_max(live, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        LIVE_BYTES.fetch_sub(layout.size(), Ordering::Relaxed);
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

static MEASURING: Mutex<()> = Mutex::new(());

const SHARED_LEAVES: i32 = 2_000;

type Repository = Box<dyn HistoryRepository<String, String, String, String> + Send + Sync>;

fn insert(channel: String, value: i32) -> HotStoreAction<String, String, String, String> {
    let a = format!("{channel}-{value}");
    HotStoreAction::Insert(InsertAction::InsertData(InsertData {
        channel,
        data: vec![Datum {
            size: a.len(),
            persist: false,
            source: Produce {
                channel_hash: Blake2b256Hash::new(a.as_bytes()),
                hash: Blake2b256Hash::new(format!("produce-{a}").as_bytes()),
                persistent: false,
                is_deterministic: true,
                output_value: vec![],
                failed: false,
                guard_charges: vec![],
            },
            a,
        }],
    }))
}

fn run_pass(repo: &Repository, retained: &[Blake2b256Hash]) {
    let pass = repo.begin_prune_pass();
    repo.prune_history_atomic_in_pass(retained, &pass, ColdSweep::Delete)
        .unwrap();
}

fn retirement_peak_bytes(retiring: i32) -> usize {
    let store = || -> Arc<dyn KeyValueStore> { Arc::new(InMemoryKeyValueStore::new()) };
    let repo: Repository =
        HistoryRepositoryInstances::lmdb_repository(store(), store(), store()).unwrap();
    let mut head = repo.checkpoint(
        (0..SHARED_LEAVES)
            .map(|i| insert(format!("shared-{i}"), i))
            .collect(),
    );
    let mut roots = vec![head.root()];
    for i in 0..retiring {
        head = head.checkpoint(vec![insert("churn".to_string(), i)]);
        roots.push(head.root());
    }
    for _ in 0..3 {
        run_pass(&head, &roots);
    }

    let baseline = LIVE_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(baseline, Ordering::SeqCst);
    run_pass(&head, &[head.root()]);
    PEAK_BYTES.load(Ordering::SeqCst) - baseline
}

#[test]
fn retiring_roots_that_share_state_holds_memory_independent_of_how_many_retire() {
    let _guard = MEASURING.lock().unwrap();
    let few = retirement_peak_bytes(8);
    let many = retirement_peak_bytes(64);
    assert!(
        many < 2 * few,
        "a pass retiring 64 roots peaked at {many} bytes against {few} for 8 roots over the same \
         {SHARED_LEAVES}-leaf shared state"
    );
}
