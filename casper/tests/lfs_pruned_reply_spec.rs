use std::sync::atomic::AtomicUsize;
use std::sync::Arc;
use std::time::Duration;

use async_trait::async_trait;
use casper::rust::engine::lfs_horizon_requester::{self, HorizonRequesterOps};
use casper::rust::engine::lfs_tuple_space_requester::{
    self, StatePartPath, StoreItems, TupleSpaceRequesterOps, ValidChunk,
};
use casper::rust::errors::CasperError;
use futures::StreamExt;
use models::casper::{BlockMessageProto, BodyProto, HeaderProto, RChainStateProto};
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, BlockMessage, DeferredItem, StoreItemsMessage,
    StoreItemsPrunedResponse,
};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::roots_store::{RootsStore, RootsStoreInstances};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::state::instances::rspace_importer_store::RSpaceImporterStore;
use rspace_plus_plus::rspace::state::rspace_importer::RSpaceImporter;
use tokio::sync::{broadcast, mpsc};

struct ReplyingOps {
    replies: broadcast::Sender<StoreItemsPrunedResponse>,
    reply_for_requested_path: bool,
}

#[async_trait]
impl HorizonRequesterOps for ReplyingOps {
    fn subscribe_pruned_replies(&self) -> Option<broadcast::Receiver<StoreItemsPrunedResponse>> {
        Some(self.replies.subscribe())
    }

    async fn request_for_horizon_chunk(
        &self,
        path: &StatePartPath,
        _page_size: i32,
    ) -> Result<(), CasperError> {
        self.replies
            .send(StoreItemsPrunedResponse {
                start_path: vec![(Blake2b256Hash::from_bytes(vec![2; 32]), None)],
                retention_floor: 100,
            })
            .unwrap();
        if self.reply_for_requested_path {
            self.replies
                .send(StoreItemsPrunedResponse {
                    start_path: path.clone(),
                    retention_floor: 97,
                })
                .unwrap();
        }
        Ok(())
    }
}

async fn restore_error(reply_for_requested_path: bool) -> CasperError {
    let mut store = InMemoryStoreManager::new();
    let history = store.store("history".to_owned()).await.unwrap();
    let values = store.store("values".to_owned()).await.unwrap();
    let roots = store.store("roots".to_owned()).await.unwrap();
    let importer = Arc::new(RSpaceImporterStore::create(history, values, roots));
    let (_chunks, chunks_rx) = mpsc::channel(1);
    let ops = ReplyingOps {
        replies: broadcast::channel(4).0,
        reply_for_requested_path,
    };
    let (progress, error) = lfs_horizon_requester::stream(
        vec![Blake2b256Hash::from_bytes(vec![1; 32])],
        Arc::new(|_| Ok(false)),
        importer,
        ops,
        chunks_rx,
        Duration::from_secs(5),
        Duration::from_secs(30),
    )
    .await
    .unwrap();
    let mut progress = Box::pin(progress);
    while let Some(state) = progress.next().await {
        assert!(!state.is_finished());
    }
    let failure = error.lock().unwrap().take().unwrap();
    failure
}

#[tokio::test(start_paused = true)]
async fn requested_path_pruned_reply_ends_restore_without_waiting_for_timeout() {
    let start = tokio::time::Instant::now();
    let error = restore_error(true).await;
    assert!(error.to_string().contains("retention floor 97"), "{error}");
    assert_eq!(start.elapsed(), Duration::ZERO);
}

#[tokio::test(start_paused = true)]
async fn unrelated_pruned_reply_leaves_restore_running_until_its_deadline() {
    let start = tokio::time::Instant::now();
    let error = restore_error(false).await;
    assert!(
        error.to_string().contains("peer made no progress"),
        "{error}"
    );
    assert_eq!(start.elapsed(), Duration::from_secs(30));
}

struct LfbOps {
    replies: ReplyingOps,
    chunks: mpsc::Sender<StoreItemsMessage>,
}

#[async_trait]
impl TupleSpaceRequesterOps for LfbOps {
    fn subscribe_pruned_replies(&self) -> Option<broadcast::Receiver<StoreItemsPrunedResponse>> {
        self.replies.subscribe_pruned_replies()
    }

    async fn request_for_store_item(
        &self,
        path: &StatePartPath,
        page_size: i32,
    ) -> Result<(), CasperError> {
        if self.replies.reply_for_requested_path {
            return self
                .replies
                .request_for_horizon_chunk(path, page_size)
                .await;
        }
        self.chunks
            .send(StoreItemsMessage {
                start_path: path.clone(),
                last_path: Vec::new(),
                history_items: Vec::new(),
                data_items: Vec::new(),
                page_take: 0,
                ..Default::default()
            })
            .await
            .unwrap();
        Ok(())
    }

    async fn validate_tuple_space_items(
        &self,
        history_items: StoreItems,
        data_items: StoreItems,
        _deferred_items: Vec<DeferredItem>,
        _start_path: StatePartPath,
        _last_path: StatePartPath,
        _page_take: i32,
        _importer: Arc<dyn RSpaceImporter>,
    ) -> Result<ValidChunk, CasperError> {
        Ok(ValidChunk {
            history_items,
            data_items,
            complete: true,
            deferred: Vec::new(),
        })
    }
}

async fn lfb_root_registration(path_unavailable: bool) {
    let root = Blake2b256Hash::from_bytes(vec![1; 32]);
    let block = BlockMessage::from_proto(BlockMessageProto {
        header: Some(HeaderProto::default()),
        body: Some(BodyProto {
            state: Some(RChainStateProto {
                post_state_hash: root.bytes().into(),
                ..Default::default()
            }),
            ..Default::default()
        }),
        ..Default::default()
    })
    .unwrap();
    let approved = ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block,
            required_sigs: 0,
        },
        sigs: Vec::new(),
        floor_seed: None,
    };
    let mut store = InMemoryStoreManager::new();
    let history = store.store("history".to_owned()).await.unwrap();
    let values = store.store("values".to_owned()).await.unwrap();
    let roots = store.store("roots".to_owned()).await.unwrap();
    let roots_index = RootsStoreInstances::roots_store(roots.clone());
    let importer = Arc::new(RSpaceImporterStore::create(history, values, roots));
    let (chunks, chunks_rx) = mpsc::channel(1);
    let replies = ReplyingOps {
        replies: broadcast::channel(4).0,
        reply_for_requested_path: path_unavailable,
    };
    let (progress, error) = lfs_tuple_space_requester::stream(
        &approved,
        chunks_rx,
        Arc::new(AtomicUsize::new(0)),
        Duration::from_secs(5),
        LfbOps { replies, chunks },
        importer,
        Duration::from_secs(30),
    )
    .await
    .unwrap();

    let mut progress = Box::pin(progress);
    while let Some(state) = progress.next().await {
        assert_eq!(
            roots_index.contains_root(&root).unwrap(),
            state.is_finished()
        );
    }

    let failure = error.lock().unwrap().take();
    if path_unavailable {
        let failure = failure.expect("unavailable path ends the attempt");
        assert!(
            failure.to_string().contains("retention floor 97"),
            "{failure}"
        );
    } else {
        assert!(failure.is_none(), "{failure:?}");
    }
    assert_eq!(roots_index.contains_root(&root).unwrap(), !path_unavailable);
}

#[tokio::test(start_paused = true)]
async fn incomplete_lfb_download_leaves_root_unregistered() { lfb_root_registration(true).await; }

#[tokio::test(start_paused = true)]
async fn completed_lfb_download_registers_root() { lfb_root_registration(false).await; }
