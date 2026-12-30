use casper::rust::blocks::ingest::ingest_state::{StateFetchDrop, StateFetchResult};
use models::rust::casper::protocol::casper_message::StoreItemsPrunedResponse;

use super::*;

#[tokio::test]
async fn pruned_reply_resolves_only_the_matching_request_from_bootstrap() {
    let fixture = TestFixture::new().await;
    fixture.transport_layer.reset();
    let store = private_store().await;
    let (importer, has_root) = importer_and_has_root(&store);
    let mut handles = runtime_state_requester::spawn(
        fixture.transport_layer.clone(),
        fixture.rp_conf_ask.clone(),
        importer,
        has_root,
    );
    let engine = running(&fixture, handles.items_tx.clone());
    let root = Blake2b256Hash::new(b"first missing root");
    let other = Blake2b256Hash::new(b"second missing root");
    for hash in [&root, &other] {
        handles.fetch_tx.send(hash.clone()).await.unwrap();
    }
    wait_for("both root requests", || {
        fixture.transport_layer.request_count() >= 2
    })
    .await;

    let pruned = |hash: Blake2b256Hash, retention_floor| {
        CasperMessage::StoreItemsPrunedResponse(StoreItemsPrunedResponse {
            start_path: vec![(hash, None)],
            retention_floor,
        })
    };
    engine
        .handle(stranger(), pruned(other.clone(), 999))
        .await
        .unwrap();
    engine
        .handle(
            bootstrap(&fixture),
            pruned(Blake2b256Hash::new(b"unsolicited root"), 999),
        )
        .await
        .unwrap();
    engine
        .handle(bootstrap(&fixture), pruned(root.clone(), 693))
        .await
        .unwrap();

    let received = tokio::time::timeout(Duration::from_secs(2), handles.results.recv())
        .await
        .unwrap();
    assert_eq!(
        received,
        Some((
            root.clone(),
            StateFetchResult::Dropped(StateFetchDrop::Pruned {
                retention_floor: 693
            },)
        ))
    );

    engine
        .handle(bootstrap(&fixture), pruned(root, 999))
        .await
        .unwrap();
    engine
        .handle(bootstrap(&fixture), pruned(other.clone(), 694))
        .await
        .unwrap();
    let received = tokio::time::timeout(Duration::from_secs(2), handles.results.recv())
        .await
        .unwrap();
    assert_eq!(
        received,
        Some((
            other,
            StateFetchResult::Dropped(StateFetchDrop::Pruned {
                retention_floor: 694
            },)
        ))
    );
}
