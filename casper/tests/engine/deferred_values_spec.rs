use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::sync::atomic::AtomicUsize;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use casper::rust::engine::deferred_values::{
    missing_values, DeferredValue, PartOutcome, ValueFetch, MAX_VALUE_BYTES,
};
use casper::rust::engine::engine::Engine;
use casper::rust::engine::initializing::{HorizonRequester, TupleSpaceRequester};
use casper::rust::engine::lfs_horizon_requester::MAX_IN_FLIGHT_REQUESTS;
use casper::rust::engine::lfs_tuple_space_requester::StatePartPath;
use casper::rust::engine::{
    lfs_horizon_requester, lfs_tuple_space_requester, runtime_state_requester,
};
use casper::rust::errors::CasperError;
use comm::rust::rp::rp_conf::RPConf;
use futures::StreamExt;
use models::routing::protocol::Message as ProtocolMessage;
use models::routing::Protocol;
use models::rust::casper::protocol::casper_message::{
    ApprovedBlock, ApprovedBlockCandidate, CasperMessage, StoreItemsMessage,
    StoreItemsMessageRequest, StoreValuePart, StoreValuePartRequest,
};
use prost::bytes::Bytes;
use prost::Message;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::cold_store::{ContinuationsLeaf, DataLeaf, PersistedData};
use rspace_plus_plus::rspace::history::history_repository::{
    HistoryRepositoryInstances, PREFIX_DATUM, PREFIX_KONT,
};
use rspace_plus_plus::rspace::hot_store_trie_action::{
    HotStoreTrieAction, TrieInsertAction, TrieInsertBinaryProduce,
};
use rspace_plus_plus::rspace::rspace::RSpaceStore;
use tokio::sync::{broadcast, mpsc};

use crate::engine::runtime_state_requester_spec::{
    export_chunks, history_keys, importer_and_has_root, private_store, wait_for,
};
use crate::engine::setup::TestFixture;

const JOINER_LIMIT: u64 = 32 * 1024;
const LARGE_VALUE_BYTES: usize = 100_000;
const SYNC_DEADLINE: Duration = Duration::from_secs(20);

fn to_casper_message(sent: Protocol) -> CasperMessage {
    let Some(ProtocolMessage::Packet(packet)) = sent.message else {
        panic!("expected a packet");
    };
    let proto = casper::rust::protocol::to_casper_message_proto(&packet)
        .get()
        .unwrap();
    casper::rust::protocol::casper_message_from_proto(proto).unwrap()
}

fn state_of(store: &RSpaceStore, values: Vec<Vec<u8>>) -> Blake2b256Hash {
    let actions = values
        .into_iter()
        .enumerate()
        .map(|(index, value)| {
            let mut key = vec![7; 32];
            key[1] = index as u8;
            HotStoreTrieAction::TrieInsertAction(TrieInsertAction::TrieInsertBinaryProduce(
                TrieInsertBinaryProduce {
                    hash: Blake2b256Hash::from_bytes(key),
                    data: vec![value],
                },
            ))
        })
        .collect();
    HistoryRepositoryInstances::<(), (), (), ()>::lmdb_repository(
        store.history.clone(),
        store.roots.clone(),
        store.cold.clone(),
    )
    .unwrap()
    .do_checkpoint(actions)
    .root()
}

fn state_with_one_large_value(store: &RSpaceStore) -> Blake2b256Hash {
    let large = (0..LARGE_VALUE_BYTES).map(|i| (i % 251) as u8).collect();
    state_of(store, vec![vec![1; 10], large, vec![2; 10]])
}

fn state_with_one_large_node(store: &RSpaceStore) -> Blake2b256Hash {
    state_of(store, (0..100u8).map(|i| vec![i; 1024]).collect())
}

fn state_with_small_values(store: &RSpaceStore) -> Blake2b256Hash {
    state_of(store, (0..10u8).map(|i| vec![i; 100]).collect())
}

fn state_with_a_dense_node(store: &RSpaceStore) -> Blake2b256Hash {
    state_of(store, (0..200u8).map(|i| vec![i; 1024]).collect())
}

#[derive(Default)]
struct Served {
    dropped: usize,
    deferred: usize,
    parts: usize,
    parts_per_value: HashMap<Blake2b256Hash, usize>,
    retained: HashSet<StatePartPath>,
    peak_retained: usize,
}

struct Link<'a> {
    fixture: &'a TestFixture,
    limit: u64,
    old_responder: bool,
    repeat: usize,
    corrupt_parts: bool,
    delay: Duration,
    served: Mutex<Served>,
}

impl<'a> Link<'a> {
    fn new(fixture: &'a TestFixture) -> Self {
        fixture.transport_layer.reset();
        Self {
            fixture,
            limit: JOINER_LIMIT,
            old_responder: false,
            repeat: 1,
            corrupt_parts: false,
            delay: Duration::ZERO,
            served: Mutex::default(),
        }
    }

    fn conf(&self) -> RPConf {
        self.fixture
            .rp_conf_ask
            .clone()
            .with_max_stream_message_size(self.limit)
    }

    fn request_timeout(&self) -> Duration { Duration::from_millis(500) + self.delay * 5 }

    async fn run(&self, items_tx: mpsc::Sender<StoreItemsMessage>) {
        loop {
            while let Some(sent) = self.fixture.transport_layer.pop_request() {
                match to_casper_message(sent.msg) {
                    CasperMessage::StoreItemsMessageRequest(request) => self.serve(request).await,
                    CasperMessage::StoreItemsMessage(items) => self.deliver(items, &items_tx).await,
                    other => panic!("unexpected message {other:?}"),
                }
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
    }

    async fn serve(&self, mut request: StoreItemsMessageRequest) {
        if self.old_responder {
            request.accepts_deferred = false;
            request.value_part = None;
        }
        self.fixture
            .engine
            .handle(
                self.fixture.local.clone(),
                CasperMessage::StoreItemsMessageRequest(request),
            )
            .await
            .unwrap();
    }

    async fn deliver(
        &self,
        mut items: StoreItemsMessage,
        items_tx: &mpsc::Sender<StoreItemsMessage>,
    ) {
        {
            let mut served = self.served.lock().unwrap();
            if items.clone().to_proto().encoded_len() as u64 > self.limit {
                served.dropped += 1;
                return;
            }
            if items.deferred_data && served.retained.insert(items.start_path.clone()) {
                served.deferred += 1;
                served.peak_retained = served.peak_retained.max(served.retained.len());
            }
            if let Some(part) = &items.value_part {
                served.parts += 1;
                *served.parts_per_value.entry(part.key.clone()).or_default() += 1;
                if part.offset + part.content.len() as u64 == part.size {
                    served.retained.remove(&items.start_path);
                }
            }
        }
        if let Some(part) = items.value_part.as_mut().filter(|_| self.corrupt_parts) {
            let mut content = part.content.to_vec();
            content[0] ^= 1;
            part.content = content.into();
        }
        tokio::time::sleep(self.delay).await;
        for _ in 0..self.repeat {
            let _ = items_tx.send(items.clone()).await;
        }
    }

    async fn until<R>(
        &self,
        items_tx: mpsc::Sender<StoreItemsMessage>,
        sync: impl Future<Output = R>,
    ) -> R {
        tokio::select! {
            result = sync => result,
            _ = self.run(items_tx) => unreachable!("the link never stops"),
        }
    }
}

async fn tuple_space_sync(
    link: &Link<'_>,
    store: &RSpaceStore,
    root: &Blake2b256Hash,
    deadline: Duration,
) -> Option<CasperError> {
    let mut block = link.fixture.genesis.clone();
    block.body.state.post_state_hash = root.bytes().into();
    let approved = ApprovedBlock {
        candidate: ApprovedBlockCandidate {
            block,
            required_sigs: 0,
        },
        sigs: Vec::new(),
        anchor_proof: None,
    };
    let (importer, _) = importer_and_has_root(store);
    let (items_tx, items_rx) = mpsc::channel(64);
    let conf = link.conf();
    let pruned = broadcast::channel(4).0;
    let transport = link.fixture.transport_layer.as_ref();
    let (stream, error) = lfs_tuple_space_requester::stream(
        &approved,
        items_rx,
        Arc::new(AtomicUsize::new(0)),
        link.request_timeout(),
        TupleSpaceRequester::new(transport, &conf, &pruned),
        importer,
        deadline,
    )
    .await
    .unwrap();
    link.until(items_tx, stream.for_each(|_| async {})).await;
    let error = error.lock().unwrap().take();
    error
}

async fn horizon_sync(
    link: &Link<'_>,
    store: &RSpaceStore,
    roots: Vec<Blake2b256Hash>,
    deadline: Duration,
) -> Option<CasperError> {
    let (importer, has_root) = importer_and_has_root(store);
    let (items_tx, items_rx) = mpsc::channel(64);
    let conf = link.conf();
    let pruned = broadcast::channel(4).0;
    let transport = link.fixture.transport_layer.as_ref();
    let (stream, error) = lfs_horizon_requester::stream(
        roots,
        has_root,
        importer,
        HorizonRequester::new(transport, &conf, &pruned),
        items_rx,
        link.request_timeout(),
        deadline,
    )
    .await
    .unwrap();
    link.until(items_tx, stream.for_each(|_| async {})).await;
    let error = error.lock().unwrap().take();
    error
}

fn values(chunks: &[StoreItemsMessage]) -> std::collections::BTreeMap<Vec<u8>, Bytes> {
    chunks
        .iter()
        .flat_map(|chunk| chunk.data_items.iter())
        .map(|(key, value)| (key.bytes(), value.clone()))
        .collect()
}

fn assert_same_state(server: &RSpaceStore, joiner: &RSpaceStore, root: &Blake2b256Hash) {
    let (_, has_root) = importer_and_has_root(joiner);
    assert!(has_root(root).unwrap(), "the root is not recorded");
    let expected = export_chunks(server, root, 750).unwrap();
    let imported = export_chunks(joiner, root, 750).unwrap();
    assert_eq!(history_keys(&imported), history_keys(&expected));
    assert_eq!(values(&imported), values(&expected));
}

fn assert_synced_in_parts(link: &Link<'_>) {
    let served = link.served.lock().unwrap();
    assert_eq!(
        served.dropped, 0,
        "a response was larger than the joiner limit"
    );
    assert!(served.deferred > 0, "no value was deferred");
    assert!(served.parts >= served.deferred);
}

#[tokio::test]
async fn the_tuple_space_sync_imports_values_and_nodes_larger_than_the_stream_limit() {
    let fixture = TestFixture::with_own_rspace().await;
    for state in [state_with_one_large_value, state_with_one_large_node] {
        let root = state(&fixture.rspace_store);
        for repeat in [1, 2] {
            let link = Link {
                repeat,
                ..Link::new(&fixture)
            };
            let store = private_store().await;
            let error = tuple_space_sync(&link, &store, &root, SYNC_DEADLINE).await;
            assert!(error.is_none(), "sync failed: {error:?}");
            assert_same_state(&fixture.rspace_store, &store, &root);
            assert_synced_in_parts(&link);
        }
    }
}

#[tokio::test]
async fn the_horizon_sync_imports_values_and_nodes_larger_than_the_stream_limit() {
    let fixture = TestFixture::with_own_rspace().await;
    let roots = vec![
        state_with_one_large_value(&fixture.rspace_store),
        state_with_one_large_node(&fixture.rspace_store),
    ];
    for repeat in [1, 2] {
        let link = Link {
            repeat,
            ..Link::new(&fixture)
        };
        let store = private_store().await;
        let error = horizon_sync(&link, &store, roots.clone(), SYNC_DEADLINE).await;
        assert!(error.is_none(), "sync failed: {error:?}");
        for root in &roots {
            assert_same_state(&fixture.rspace_store, &store, root);
        }
        assert_synced_in_parts(&link);
    }
}

#[tokio::test]
async fn the_horizon_sync_asks_in_parts_for_data_that_a_held_trie_lacks() {
    let fixture = TestFixture::with_own_rspace().await;
    let root = state_with_one_large_value(&fixture.rspace_store);
    let store = private_store().await;
    let (importer, _) = importer_and_has_root(&store);
    for chunk in export_chunks(&fixture.rspace_store, &root, 750).unwrap() {
        importer.set_history_items(
            chunk
                .history_items
                .into_iter()
                .map(|(key, bytes)| (key, bytes.to_vec()))
                .collect(),
        );
    }

    let link = Link::new(&fixture);
    let error = horizon_sync(&link, &store, vec![root.clone()], SYNC_DEADLINE).await;
    assert!(error.is_none(), "sync failed: {error:?}");
    assert_same_state(&fixture.rspace_store, &store, &root);
    assert_synced_in_parts(&link);
}

#[tokio::test]
async fn the_runtime_requester_imports_values_and_nodes_larger_than_the_stream_limit() {
    let fixture = TestFixture::with_own_rspace().await;
    let roots = [
        state_with_one_large_value(&fixture.rspace_store),
        state_with_one_large_node(&fixture.rspace_store),
    ];
    for repeat in [1, 2] {
        let link = Link {
            repeat,
            ..Link::new(&fixture)
        };
        let store = private_store().await;
        let (importer, has_root) = importer_and_has_root(&store);
        let handles = runtime_state_requester::spawn(
            fixture.transport_layer.clone(),
            link.conf(),
            importer,
            has_root.clone(),
        );
        for root in &roots {
            handles.fetch_tx.send(root.clone()).await.unwrap();
        }
        link.until(
            handles.items_tx.clone(),
            wait_for("both roots", || {
                roots.iter().all(|root| has_root(root).unwrap())
            }),
        )
        .await;
        for root in &roots {
            assert_same_state(&fixture.rspace_store, &store, root);
        }
        assert_synced_in_parts(&link);
    }
}

#[tokio::test]
async fn a_new_joiner_gets_whole_pages_from_an_old_responder() {
    let fixture = TestFixture::with_own_rspace().await;
    let small = state_with_small_values(&fixture.rspace_store);
    let large = state_with_one_large_value(&fixture.rspace_store);
    let link = Link {
        old_responder: true,
        ..Link::new(&fixture)
    };

    let store = private_store().await;
    let error = tuple_space_sync(&link, &store, &small, SYNC_DEADLINE).await;
    assert!(error.is_none(), "sync failed: {error:?}");
    assert_same_state(&fixture.rspace_store, &store, &small);
    assert_eq!(link.served.lock().unwrap().deferred, 0);

    let store = private_store().await;
    let error = tuple_space_sync(&link, &store, &large, Duration::from_secs(2)).await;
    assert!(
        error.is_some(),
        "an old responder cannot serve a large value"
    );
    assert!(link.served.lock().unwrap().dropped > 0);
}

#[tokio::test]
async fn corrupted_value_parts_are_not_imported_and_do_not_hold_off_the_deadline() {
    let fixture = TestFixture::with_own_rspace().await;
    let root = state_with_one_large_value(&fixture.rspace_store);
    let link = Link {
        corrupt_parts: true,
        ..Link::new(&fixture)
    };
    let deadline = Duration::from_secs(2);

    let tuple_store = private_store().await;
    let tuple = tuple_space_sync(&link, &tuple_store, &root, deadline);
    let error = tokio::time::timeout(SYNC_DEADLINE, tuple).await.unwrap();
    assert!(error.unwrap().to_string().contains("no progress"));

    let horizon_store = private_store().await;
    let horizon = horizon_sync(&link, &horizon_store, vec![root.clone()], deadline);
    let error = tokio::time::timeout(SYNC_DEADLINE, horizon).await.unwrap();
    assert!(error.unwrap().to_string().contains("no progress"));

    let large = values(&export_chunks(&fixture.rspace_store, &root, 750).unwrap())
        .into_iter()
        .find(|(_, value)| value.len() > LARGE_VALUE_BYTES)
        .unwrap()
        .0;
    for store in [tuple_store, horizon_store] {
        let (_, has_root) = importer_and_has_root(&store);
        assert!(!has_root(&root).unwrap());
        assert_eq!(store.cold.get_one(&large).unwrap(), None);
    }
}

#[tokio::test]
async fn a_large_value_may_take_longer_than_the_no_progress_deadline() {
    let fixture = TestFixture::with_own_rspace().await;
    let root = state_with_one_large_value(&fixture.rspace_store);
    let deadline = Duration::from_secs(3);
    let link = Link {
        delay: Duration::from_secs(1),
        ..Link::new(&fixture)
    };

    let store = private_store().await;
    let started = std::time::Instant::now();
    let error = tuple_space_sync(&link, &store, &root, deadline).await;
    assert!(error.is_none(), "sync failed: {error:?}");
    assert!(started.elapsed() > deadline);
    assert_same_state(&fixture.rspace_store, &store, &root);

    let store = private_store().await;
    let started = std::time::Instant::now();
    let error = horizon_sync(&link, &store, vec![root.clone()], deadline).await;
    assert!(error.is_none(), "sync failed: {error:?}");
    assert!(started.elapsed() > deadline);
    assert_same_state(&fixture.rspace_store, &store, &root);
}

async fn reply(fixture: &TestFixture, request: StoreItemsMessageRequest) -> Option<CasperMessage> {
    fixture.transport_layer.reset();
    fixture
        .engine
        .handle(
            fixture.local.clone(),
            CasperMessage::StoreItemsMessageRequest(request),
        )
        .await
        .unwrap();
    fixture
        .transport_layer
        .pop_request()
        .map(|sent| to_casper_message(sent.msg))
}

#[tokio::test]
async fn only_a_joiner_that_accepts_deferred_values_gets_them() {
    let fixture = TestFixture::with_own_rspace().await;
    let root = state_with_one_large_value(&fixture.rspace_store);
    for (max_bytes, accepts_deferred, expected) in [(1024, false, 0), (0, true, 0), (1024, true, 1)]
    {
        let mut start_path = vec![(root.clone(), None)];
        let (mut deferred, mut data) = (0, 0);
        loop {
            let request = StoreItemsMessageRequest {
                start_path,
                take: 750,
                max_bytes,
                accepts_deferred,
                ..Default::default()
            };
            let Some(CasperMessage::StoreItemsMessage(items)) = reply(&fixture, request).await
            else {
                panic!("no page for {max_bytes} {accepts_deferred}");
            };
            deferred += usize::from(items.deferred_data);
            data += items.data_items.len();
            if items.last_path.len() <= 1 {
                break;
            }
            start_path = items.last_path;
        }
        assert_eq!((deferred, data), (expected, 3 - expected));
    }
}

#[tokio::test]
async fn a_value_part_request_outside_the_value_is_not_answered_with_data() {
    let fixture = TestFixture::with_own_rspace().await;
    let root = state_with_one_large_value(&fixture.rspace_store);
    let (key, value) = values(&export_chunks(&fixture.rspace_store, &root, 750).unwrap())
        .into_iter()
        .find(|(_, value)| value.len() > LARGE_VALUE_BYTES)
        .unwrap();
    let start_path = vec![(root, None)];
    let part = |key: Vec<u8>, offset, max_bytes| StoreItemsMessageRequest {
        start_path: start_path.clone(),
        max_bytes,
        value_part: Some(StoreValuePartRequest {
            key: Blake2b256Hash::from_bytes(key),
            offset,
        }),
        ..Default::default()
    };

    let last = value.len() as u64 - 1;
    match reply(&fixture, part(key.clone(), last, u64::MAX)).await {
        Some(CasperMessage::StoreItemsMessage(items)) => {
            assert_eq!(
                items.value_part.unwrap().content,
                value.slice(last as usize..)
            )
        }
        other => panic!("expected the last byte, got {other:?}"),
    }
    assert_eq!(reply(&fixture, part(key.clone(), last + 1, 10)).await, None);
    assert_eq!(
        reply(&fixture, part(key.clone(), u64::MAX, u64::MAX)).await,
        None
    );
    assert_eq!(reply(&fixture, part(key, 0, 0)).await, None);
    match reply(&fixture, part(vec![0x42; 32], 0, 10)).await {
        Some(CasperMessage::StoreItemsPrunedResponse(pruned)) => {
            assert_eq!(pruned.start_path, start_path)
        }
        other => panic!("expected a pruned reply for a missing value, got {other:?}"),
    }
}

fn persisted(content: Vec<u8>) -> (Blake2b256Hash, Vec<u8>) {
    let leaf = DataLeaf { bytes: content };
    let key = Blake2b256Hash::new(&bincode::serialize(&leaf).unwrap());
    let value = bincode::serialize(&PersistedData::Data(leaf)).unwrap();
    (key, value)
}

#[tokio::test]
async fn a_value_fetch_accepts_only_the_next_part_of_its_value() {
    let store = private_store().await;
    let (importer, _) = importer_and_has_root(&store);
    let (key, value) = persisted(vec![9; 100]);
    let size = value.len() as u64;
    let sized = |offset: u64, content: &[u8], size: u64| StoreValuePart {
        key: key.clone(),
        offset,
        content: Bytes::copy_from_slice(content),
        size,
    };
    let part = |offset: u64, content: &[u8]| sized(offset, content, size);
    let fetch_as = |kind| {
        ValueFetch::new(vec![DeferredValue {
            key: key.clone(),
            kind,
        }])
        .unwrap()
    };

    let mut fetch = fetch_as(PREFIX_DATUM);
    let mut other_key = part(0, &value[..10]);
    other_key.key = Blake2b256Hash::new(b"other");
    let mut too_long = value.clone();
    too_long.push(0);
    for ignored in [
        other_key,
        part(1, &value[1..]),
        part(0, &[]),
        part(0, &too_long),
        sized(0, &value[..10], 0),
        sized(0, &value[..10], MAX_VALUE_BYTES + 1),
    ] {
        assert_eq!(
            fetch.receive(ignored, &importer).await.unwrap(),
            PartOutcome::Ignored
        );
        assert_eq!(fetch.next_part().unwrap().offset, 0);
    }

    let mut corrupt = value.clone();
    corrupt[50] ^= 1;
    assert_eq!(
        fetch
            .receive(part(0, &corrupt[..60]), &importer)
            .await
            .unwrap(),
        PartOutcome::Advanced
    );
    assert_eq!(
        fetch
            .receive(sized(60, &corrupt[60..], size + 1), &importer)
            .await
            .unwrap(),
        PartOutcome::Ignored
    );
    for (offset, content, outcome) in [
        (60, &corrupt[60..], PartOutcome::Repeated),
        (0, &value[..60], PartOutcome::Repeated),
        (60, &value[60..70], PartOutcome::Repeated),
    ] {
        assert_eq!(
            fetch
                .receive(part(offset, content), &importer)
                .await
                .unwrap(),
            outcome
        );
        assert_eq!(store.cold.get_one(&key.bytes()).unwrap(), None);
    }

    let mut wrong_kind = fetch_as(PREFIX_KONT);
    assert_eq!(
        wrong_kind
            .receive(part(0, &value), &importer)
            .await
            .unwrap(),
        PartOutcome::Repeated
    );
    assert_eq!(store.cold.get_one(&key.bytes()).unwrap(), None);

    assert_eq!(
        fetch
            .receive(part(70, &value[70..]), &importer)
            .await
            .unwrap(),
        PartOutcome::Complete
    );
    assert_eq!(store.cold.get_one(&key.bytes()).unwrap(), Some(value));
}

#[tokio::test]
async fn only_a_held_value_that_decodes_to_its_key_and_kind_is_not_fetched() {
    let store = private_store().await;
    let (importer, _) = importer_and_has_root(&store);
    let (held, value) = persisted(vec![1; 10]);
    let (corrupt, _) = persisted(vec![2; 10]);
    importer.set_data_items(vec![
        (held.clone(), value),
        (corrupt.clone(), b"not a value".to_vec()),
    ]);
    let absent = Blake2b256Hash::new(b"absent");
    let missing =
        |key: &Blake2b256Hash, kind| missing_values(vec![(key.clone(), kind)], importer.as_ref());

    assert_eq!(missing(&held, PREFIX_DATUM), Vec::new());
    for (key, kind) in [
        (&held, PREFIX_KONT),
        (&corrupt, PREFIX_DATUM),
        (&absent, PREFIX_DATUM),
    ] {
        assert_eq!(missing(key, kind), vec![DeferredValue {
            key: key.clone(),
            kind,
        }]);
    }
}

#[tokio::test]
async fn a_held_value_of_another_kind_is_replaced_before_the_root_is_recorded() {
    let fixture = TestFixture::with_own_rspace().await;
    let root = state_with_one_large_value(&fixture.rspace_store);
    let (key, value) = values(&export_chunks(&fixture.rspace_store, &root, 750).unwrap())
        .into_iter()
        .find(|(_, value)| value.len() > LARGE_VALUE_BYTES)
        .unwrap();
    let PersistedData::Data(DataLeaf { bytes }) = bincode::deserialize(&value).unwrap() else {
        panic!("the large value is a datum");
    };
    let wrong_kind =
        bincode::serialize(&PersistedData::Continuations(ContinuationsLeaf { bytes })).unwrap();

    for sync in ["tuple space", "horizon"] {
        let store = private_store().await;
        store.cold.put_one(key.clone(), wrong_kind.clone()).unwrap();
        let link = Link::new(&fixture);
        let error = match sync {
            "tuple space" => tuple_space_sync(&link, &store, &root, SYNC_DEADLINE).await,
            _ => horizon_sync(&link, &store, vec![root.clone()], SYNC_DEADLINE).await,
        };
        assert!(error.is_none(), "{sync} sync failed: {error:?}");
        assert_eq!(
            store.cold.get_one(&key).unwrap().as_deref(),
            Some(&value[..]),
            "{sync} sync kept the value of another kind"
        );
        assert_same_state(&fixture.rspace_store, &store, &root);
        assert_synced_in_parts(&link);
    }
}

#[tokio::test]
async fn a_page_of_many_values_fits_the_stream_limit_and_fetches_each_value_once() {
    let fixture = TestFixture::with_own_rspace().await;
    let root = state_with_a_dense_node(&fixture.rspace_store);
    let leaves = values(&export_chunks(&fixture.rspace_store, &root, 750).unwrap()).len();
    assert_eq!(leaves, 200);

    for sync in ["tuple space", "horizon"] {
        let link = Link {
            limit: 16 * 1024,
            ..Link::new(&fixture)
        };
        let store = private_store().await;
        let error = match sync {
            "tuple space" => tuple_space_sync(&link, &store, &root, SYNC_DEADLINE).await,
            _ => horizon_sync(&link, &store, vec![root.clone()], SYNC_DEADLINE).await,
        };
        assert!(error.is_none(), "{sync} sync failed: {error:?}");
        assert_same_state(&fixture.rspace_store, &store, &root);
        assert_synced_in_parts(&link);
        let served = link.served.lock().unwrap();
        assert!(served.parts_per_value.len() <= leaves);
        assert!(
            served.parts_per_value.values().all(|&parts| parts == 1),
            "{sync} sync fetched a value more than once"
        );
    }
}

#[tokio::test]
async fn a_horizon_sync_retains_at_most_max_in_flight_pages_across_all_roots() {
    let fixture = TestFixture::with_own_rspace().await;
    let roots: Vec<Blake2b256Hash> = (0..3 * MAX_IN_FLIGHT_REQUESTS)
        .map(|i| {
            let large = (0..60_000).map(|j| ((i + j) % 251) as u8).collect();
            state_of(&fixture.rspace_store, vec![vec![1; 10], large, vec![2; 10]])
        })
        .collect();
    let link = Link::new(&fixture);
    let store = private_store().await;

    let error = horizon_sync(&link, &store, roots.clone(), SYNC_DEADLINE).await;
    assert!(error.is_none(), "sync failed: {error:?}");
    let (_, has_root) = importer_and_has_root(&store);
    assert!(roots.iter().all(|root| has_root(root).unwrap()));
    assert_same_state(&fixture.rspace_store, &store, &roots[0]);
    assert_same_state(&fixture.rspace_store, &store, roots.last().unwrap());

    let served = link.served.lock().unwrap();
    assert_eq!(served.dropped, 0);
    assert!(served.deferred >= roots.len());
    assert!(served.parts_per_value.values().all(|&parts| parts >= 3));
    assert!(
        served.peak_retained <= MAX_IN_FLIGHT_REQUESTS,
        "{} pages were held at once",
        served.peak_retained
    );
}
