use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::cold_gc::ColdGc;
use rspace_plus_plus::rspace::history::cold_gc_lmdb::LmdbColdGc;
use rspace_plus_plus::rspace::history::radix_tree::{Item, Node, empty_node, encode, hash_node};
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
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

const SHARED_LEAVES: u32 = 2_000;

fn put_node(store: &dyn KeyValueStore, node: &Node) -> Blake2b256Hash {
    let hash = hash_node(node);
    store.put(vec![(hash.0.clone(), encode(node))]).unwrap();
    Blake2b256Hash::from_bytes(hash.0)
}

fn shared_subtree(store: &dyn KeyValueStore) -> Blake2b256Hash {
    let mut groups = empty_node();
    for group in 0..((SHARED_LEAVES / 256) + 1) {
        let mut node = empty_node();
        for slot in 0..256u32 {
            let i = group * 256 + slot;
            if i >= SHARED_LEAVES {
                break;
            }
            let mut child = empty_node();
            child[0] = Item::Leaf {
                prefix: vec![0x00],
                value: Blake2b256Hash::from_bytes(
                    [i.to_be_bytes().to_vec(), vec![0x5A; 28]].concat(),
                )
                .bytes(),
            };
            node[slot as usize] = Item::NodePtr {
                prefix: vec![],
                ptr: put_node(store, &child).bytes(),
            };
        }
        groups[group as usize] = Item::NodePtr {
            prefix: vec![],
            ptr: put_node(store, &node).bytes(),
        };
    }
    put_node(store, &groups)
}

fn retirement_peak_bytes(retiring: u32) -> usize {
    let history: Arc<dyn KeyValueStore> = Arc::new(InMemoryKeyValueStore::new());
    let shared = shared_subtree(history.as_ref());
    let roots: Vec<Blake2b256Hash> = (0..retiring)
        .map(|i| {
            let mut root = empty_node();
            root[0] = Item::NodePtr {
                prefix: vec![],
                ptr: shared.bytes(),
            };
            root[1] = Item::Leaf {
                prefix: vec![0x01],
                value: Blake2b256Hash::from_bytes(
                    [i.to_be_bytes().to_vec(), vec![0xC3; 28]].concat(),
                )
                .bytes(),
            };
            put_node(history.as_ref(), &root)
        })
        .collect();
    let gc = LmdbColdGc::new(
        Arc::new(InMemoryKeyValueStore::new()),
        Arc::new(InMemoryKeyValueStore::new()),
    );
    for root in &roots {
        gc.on_checkpoint(root, history.as_ref()).unwrap();
    }
    gc.advance_retention(&roots, &[], history.as_ref()).unwrap();

    let baseline = LIVE_BYTES.load(Ordering::SeqCst);
    PEAK_BYTES.store(baseline, Ordering::SeqCst);
    let retired = gc.advance_retention(&[], &[], history.as_ref()).unwrap();
    let peak = PEAK_BYTES.load(Ordering::SeqCst);
    assert_eq!(retired.len(), retiring as usize);
    peak - baseline
}

#[test]
fn retiring_roots_that_share_state_holds_memory_independent_of_how_many_retire() {
    let _guard = MEASURING.lock().unwrap();
    let few = retirement_peak_bytes(8);
    let many = retirement_peak_bytes(64);
    eprintln!("peak_bytes roots=8 {few} roots=64 {many}");
    assert!(
        many < 2 * few,
        "retiring 64 roots peaked at {many} bytes against {few} for 8 roots over the same \
         {SHARED_LEAVES}-leaf shared state"
    );
}
