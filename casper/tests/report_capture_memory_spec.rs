// A captured trace charges its events' bincode size to the shared trace budget
// of `ReportCaptureBuffer`, but the events take more space on the heap (#1536).
// The budget bounds the heap of all captures only if that ratio stays small, so
// this test counts the heap that a captured trace frees and checks the ratio.
// It is its own test binary because it installs a global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::sync::atomic::{AtomicUsize, Ordering};

use casper::rust::report_store::{CompressedBlockEventInfoStore, EncodedBlockReport};
use casper::rust::reporting_casper::{self, CapturedReport, ReportCaptureBuffer};
use casper::rust::util::{construct_deploy, proto_util};
use models::rust::casper::protocol::casper_message::BlockMessage;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;

// Only the helper files that `TestNode` needs, so this binary runs no other tests.
#[allow(dead_code, unused_imports)]
mod helper {
    pub mod inline_ingest;
    pub mod test_node;
}
#[allow(dead_code, unused_imports)]
mod util {
    pub mod comm {
        pub mod transport_layer_test_impl;
    }
    pub mod genesis_builder;
    pub mod rholang {
        pub mod resources;
    }
}

use helper::test_node::TestNode;
use util::genesis_builder::GenesisBuilder;

// The shared test helpers call `crate::init_logger`.
pub fn init_logger() { shared::rust::tracing_init::init_for_tests(); }

struct CountingAllocator;

static LIVE: AtomicUsize = AtomicUsize::new(0);
static PEAK: AtomicUsize = AtomicUsize::new(0);

unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let ptr = unsafe { System.alloc(layout) };
        if !ptr.is_null() {
            let live = LIVE.fetch_add(layout.size(), Ordering::Relaxed) + layout.size();
            PEAK.fetch_max(live, Ordering::Relaxed);
        }
        ptr
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        unsafe { System.dealloc(ptr, layout) };
        LIVE.fetch_sub(layout.size(), Ordering::Relaxed);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        let new = unsafe { System.realloc(ptr, layout, new_size) };
        if !new.is_null() {
            if new_size >= layout.size() {
                let grown = new_size - layout.size();
                let live = LIVE.fetch_add(grown, Ordering::Relaxed) + grown;
                PEAK.fetch_max(live, Ordering::Relaxed);
            } else {
                LIVE.fetch_sub(layout.size() - new_size, Ordering::Relaxed);
            }
        }
        new
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

const TRANSFER_TERM: &str = r#"
    new
        rl(`rho:registry:lookup`), SystemVaultCh,
        deployerId(`rho:system:deployerId`),
        vaultAddressOps(`rho:vault:address`),
        vaultAddrCh, vaultCh, targetVaultCh, authKeyCh, ret
    in {
        rl!(`rho:vault:system`, *SystemVaultCh) |
        for (@(_, SystemVault) <- SystemVaultCh) {
            vaultAddressOps!("fromDeployerId", *deployerId, *vaultAddrCh) |
            for (@vaultAddr <- vaultAddrCh) {
                @SystemVault!("findOrCreate", vaultAddr, *vaultCh) |
                @SystemVault!("findOrCreate", "1111111111111111111111111111111111111111111111111111", *targetVaultCh) |
                @SystemVault!("deployerAuthKey", *deployerId, *authKeyCh) |
                for (@(true, vault) <- vaultCh & @(true, _) <- targetVaultCh & key <- authKeyCh) {
                    @vault!("transfer", "1111111111111111111111111111111111111111111111111111", 100, *key, *ret)
                }
            }
        }
    }
"#;

async fn capture(node: &TestNode, block: &BlockMessage) -> CapturedReport {
    let invalid_blocks = proto_util::slash_evidence_senders(proto_util::slash_evidence(block));
    let (post_state, captured) = node
        .runtime_manager
        .replay_compute_state_capturing_report(
            &ReportCaptureBuffer::new(1, 1 << 30),
            &proto_util::pre_state_hash(block),
            block.body.deploys.clone(),
            block.body.system_deploys.clone(),
            &BlockData::from_block(block),
            Some(invalid_blocks),
            false,
        )
        .await
        .expect("validation replay with report capture failed");
    assert_eq!(post_state, proto_util::post_state_hash(block));
    captured.expect("the block fits the default trace budget")
}

/// The heap a captured trace may hold per byte that it charges. The doc of
/// `ReportCaptureBuffer::MAX_TRACE_BYTES` estimates the heap of all captures
/// with the measured ratio.
const MAX_HEAP_PER_CHARGED_BYTE: usize = 4;

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_captured_trace_holds_a_bounded_multiple_of_its_charged_bytes() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    node.runtime_manager.replay_cache = None;
    let shard_id = genesis.genesis_block.shard_id.clone();

    let mut timestamp = 0;
    for transfers in [1, 2, 8] {
        let deploys: Vec<_> = (0..transfers)
            .map(|_| {
                timestamp += 1;
                construct_deploy::source_deploy(
                    TRANSFER_TERM.to_string(),
                    timestamp,
                    Some(5_000_000),
                    Some(1u64.into()),
                    Some(construct_deploy::DEFAULT_SEC.clone()),
                    None,
                    Some(shard_id.clone()),
                )
                .unwrap()
            })
            .collect();
        let block = node.add_block_from_deploys(&deploys).await.unwrap();
        assert_eq!(block.body.deploys.len(), transfers);

        let captured = capture(&node, &block).await;
        let charged = captured.charged_trace_bytes();
        let report = captured.report;
        let live = LIVE.load(Ordering::SeqCst);
        drop(report);
        let freed = live.saturating_sub(LIVE.load(Ordering::SeqCst));
        println!(
            "{transfers} transfers: charged {charged} bytes, freed {freed} bytes ({:.2}x)",
            freed as f64 / charged as f64
        );
        assert!(
            freed <= charged * MAX_HEAP_PER_CHARGED_BYTE,
            "{transfers} transfers: the trace held {freed} heap bytes for {charged} charged bytes"
        );

        // Encoding moves the events into the protobuf. A copy would need as
        // much heap again as the trace while it encodes.
        let report = capture(&node, &block).await.report;
        let live = LIVE.load(Ordering::SeqCst);
        PEAK.store(live, Ordering::SeqCst);
        let encoded = reporting_casper::encode_captured_report(report);
        let extra = PEAK.load(Ordering::SeqCst).saturating_sub(live);
        println!(
            "{transfers} transfers: encoding needed {extra} bytes above the trace, encoded {} bytes",
            encoded.len()
        );
        assert!(
            extra <= freed / 4,
            "{transfers} transfers: encoding needed {extra} bytes above a trace of {freed} bytes"
        );

        // A cached report is read for the transfers of a block or a deploy. A
        // full decode takes about 25 times the encoded size; the deploys are
        // streamed one at a time instead.
        let store =
            CompressedBlockEventInfoStore::new(std::sync::Arc::new(InMemoryKeyValueStore::new()));
        let key = block.block_hash.to_vec();
        store
            .put_encoded(key.clone(), &EncodedBlockReport::new(encoded))
            .unwrap();
        let peak_of = |read: &dyn Fn()| {
            let live = LIVE.load(Ordering::SeqCst);
            PEAK.store(live, Ordering::SeqCst);
            read();
            PEAK.load(Ordering::SeqCst).saturating_sub(live)
        };
        let full = peak_of(&|| drop(store.get_encoded(&key).unwrap().unwrap().decode().unwrap()));
        let last_sig = std::cell::RefCell::new(String::new());
        let streamed = peak_of(&|| {
            let report = store.get_encoded(&key).unwrap().unwrap();
            report
                .for_each_deploy(|deploy| {
                    *last_sig.borrow_mut() = deploy.deploy_info.unwrap_or_default().sig;
                })
                .unwrap();
        });
        let found = peak_of(&|| {
            let report = store.get_encoded(&key).unwrap().unwrap();
            assert!(report.find_deploy(&last_sig.borrow()).unwrap().is_some());
        });
        println!(
            "{transfers} transfers: a cached read peaks at {full} bytes decoded, {streamed} streamed, {found} for one deploy"
        );
        // With one deploy, streaming decodes as much as a full decode. The
        // saving grows with the number of deploys.
        if transfers >= 8 {
            assert!(
                streamed * 4 <= full && found * 4 <= full,
                "{transfers} transfers: streamed {streamed} and one deploy {found} against {full} decoded"
            );
        }
    }
}
