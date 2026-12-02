use std::time::Duration;

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the pending candidate of the anchor's offer, which retires. Restore:
// git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '3,3p'
use casper::rust::engine::engine::Engine;
use casper::rust::protocol::{casper_message_from_proto, to_casper_message_proto};
// Changed by the dev merge of 2026-11-18 (DR-138): the blocks are signed, which
// computes their hash; see `offered_block`.
// use casper::rust::util::proto_util;
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the import
// of the adopted policy, which only the retired envelope play took. Restore:
// git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '9,9p'
// Changed by the dev merge of 2026-11-18 (DR-138): dev removed the
// mergeable-entry exchange (a6f7fedd8).
// use models::rust::casper::protocol::casper_message::{
//     ApprovedBlockCandidate, FloorCacheResponse, MergeableEntryResponse,
// };
use models::rust::casper::protocol::casper_message::{ApprovedBlockCandidate, FloorCacheResponse};
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;

use super::*;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the builder of the anchor's offer, which retires. Restore:
// git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '20,20p'
use crate::util::rholang::resources::{
    generate_scope_id, mk_runtime_manager_with_history_at, mk_test_rnode_store_manager_shared,
};

// Added by the dev merge of 2026-11-18 (DR-138): dev removed
// `RuntimeManager::put_mergeable_entry_bytes` with the mergeable-entry exchange
// (a6f7fedd8). These restores still start from a joiner that already holds an
// entry, so the test writes the producer's entry to the joiner's typed store, as
// the removed method did.
pub(super) fn put_transferred_entry(
    runtime_manager: &casper::rust::util::rholang::runtime_manager::RuntimeManager,
    key_bytes: Vec<u8>,
    value_bytes: Vec<u8>,
) {
    let value: Vec<
        rholang::rust::interpreter::merging::rholang_merging_logic::DeployMergeableData,
    > = bincode::deserialize(&value_bytes).expect("the producer's entry decodes");
    runtime_manager
        .mergeable_store
        .put_one(key_bytes, value)
        .expect("the joiner holds the transferred entry");
}

pub(super) async fn offered_block(fixture: &TestFixture) -> BlockMessage {
    // Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // adopted policy of the producer, which only the retired envelope play took. Restore:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '45,49p'
    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // the user's ruling of 2026-11-29): the offer of the anchor. The runtime manager plays no offer
    // (the envelope play retires), and the restore of the joiner replays the anchor through the
    // runtime manager (initializing.rs replay_single_block), which refuses offered entries, so the
    // anchor holds no user deploy. Restore:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '50,59p'
    let mut block = fixture.genesis.clone();
    block.header.parents_hash_list = vec![fixture.genesis.block_hash.clone()];
    block.header.timestamp = 1;
    block.body.state.block_number = 1;
    block.body.state.pre_state_hash = fixture.genesis.body.state.post_state_hash.clone();
    block.sender = fixture.validator_pk.bytes.clone();
    block.seq_num = 1;
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // the user's ruling of 2026-11-29): the anchor holds no user deploy, and the play runs through
    // `compute_state_with_bonds`, because the envelope play retires. It was:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '67,79p'
    let (post_state, deploys, system_deploys, bonds, _leaves) = fixture
        .runtime_manager
        .compute_state_with_bonds(
            &block.body.state.pre_state_hash,
            Vec::new(),
            Vec::new(),
            BlockData::from_block(&block),
            None,
            None,
        )
        .await
        .expect("the producer executes the anchor");
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
    // F5): the anchor holds no user deploy. It was:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '80,81p'
    assert!(deploys.is_empty());
    block.body.state.post_state_hash = post_state;
    block.body.state.bonds = bonds;
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // anchor holds no user deploy (asserted above). It was:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '84,84p'
    block.body.deploys = Vec::new();
    block.body.system_deploys = system_deploys;
    // Changed by the dev merge of 2026-11-18 (DR-138): the LFS block requester of
    // dev checks the signature of a block that is not the genesis (ed522c3c7), so
    // the producer signs its block.
    // block.block_hash = proto_util::hash_block(&block);
    // block
    fixture.validator_id.sign_block(&block)
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5; the
// user's ruling of 2026-11-29): the forged post-state case retires with its test, so the anchor
// stays as the producer made it. It was:
// git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '94,97p'
// Restored by the ca-canary merge of 2026-12-01 (the forged post-state case of
// offered_restore_rejects_a_wrong_post_state_on_every_retry: the joiner still replays the anchor and
// compares its post-state, initializing.rs replay_single_block). It was:
// async fn restore_offered_block(cached: bool) {
//     let anchor = offered_block(&joiner).await;
async fn restore_offered_block(cached: bool, invalid_post_state: bool) {
    crate::init_logger();
    let mut joiner = TestFixture::new().await;
    let mut anchor = offered_block(&joiner).await;
    let genesis = joiner.genesis.clone();
    // Restored by the ca-canary merge of 2026-12-01 (the producer makes the forged post-state of
    // offered_restore_rejects_a_wrong_post_state_on_every_retry).
    let producer_runtime_manager = joiner.runtime_manager.clone();
    let expected_entry = joiner
        .runtime_manager
        .get_mergeable_entry_bytes(&anchor)
        .expect("the producer has the offered entry");
    let exporter: Arc<dyn RSpaceExporter> = Arc::new(RSpaceExporterStore::create(
        joiner.rspace_store.history.clone(),
        joiner.rspace_store.cold.clone(),
        joiner.rspace_store.roots.clone(),
    ));
    let mut stores = mk_test_rnode_store_manager_shared(generate_scope_id());
    let (runtime_manager, history) = mk_runtime_manager_with_history_at(&mut *stores).await;
    joiner.runtime_manager = Arc::new(runtime_manager);
    joiner.rspace_store = stores
        .r_space_stores()
        .await
        .expect("the joiner has its own store");
    joiner.rspace_state_manager = RSpaceStateManager::new(history.exporter(), history.importer());
    joiner.casper_shard_conf.max_parent_depth = 10;
    assert!(!joiner
        .runtime_manager
        .has_root(&Blake2b256Hash::from_bytes_prost(
            &anchor.body.state.post_state_hash,
        ))
        .expect("the fresh joiner's history is readable"));
    assert!(!joiner
        .runtime_manager
        .has_mergeable_entry(&anchor)
        .expect("the fresh joiner's mergeable store is readable"));
    assert!(expected_entry.1.is_some());
    if cached {
        // Changed by the dev merge of 2026-11-18 (DR-138): dev removed
        // `put_mergeable_entry_bytes`; see `put_transferred_entry`.
        // joiner
        //     .runtime_manager
        //     .put_mergeable_entry_bytes(
        //         expected_entry.0.clone(),
        //         expected_entry.1.clone().expect("the produced entry exists"),
        //     )
        //     .expect("the joiner holds the transferred entry");
        put_transferred_entry(
            &joiner.runtime_manager,
            expected_entry.0.clone(),
            expected_entry.1.clone().expect("the produced entry exists"),
        );
    }
    // Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // the user's ruling of 2026-11-29): the forged post-state of the retired test. Restore:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '144,150p'
    // Restored by the ca-canary merge of 2026-12-01 (the forged post-state of
    // offered_restore_rejects_a_wrong_post_state_on_every_retry; the anchor holds no user deploy, so
    // its post-state is the genesis post-state. The forged post-state is another state of the
    // producer that holds the PoS contract, the settled root of one offer on the genesis
    // post-state, because the joiner reads the fault-tolerance threshold from the anchor's
    // post-state before it replays the anchor). It was:
    // anchor.body.state.post_state_hash = genesis.body.state.post_state_hash.clone();
    if invalid_post_state {
        let offer = crate::helper::offered_deploy::source_deploy(
            "@\"restore-forged\"!(1)".to_string(),
            1,
            None,
            None,
            None,
            None,
            None,
        )
        .expect("the offer of the forged post-state builds");
        let forged_post_state =
            casper::rust::v6::executor::EnvelopeExecutor::new(producer_runtime_manager.clone(), 1)
                .execute(
                    &anchor.body.state.pre_state_hash,
                    vec![offer.envelope],
                    BlockData::from_block(&anchor),
                )
                .await
                .expect("the producer executes the offer of the forged post-state")
                .settled_root;
        assert_ne!(
            forged_post_state, anchor.body.state.post_state_hash,
            "the forged post-state differs from the post-state of the anchor"
        );
        anchor.body.state.post_state_hash = forged_post_state;
        // Changed by the dev merge of 2026-11-18 (DR-138): the forged block is
        // signed, as the LFS block requester of dev requires (ed522c3c7).
        // anchor.block_hash = proto_util::hash_block(&anchor);
        anchor = joiner.validator_id.sign_block(&anchor);
    }
    joiner.casper_shard_conf.casper_version = 1;
    // Changed by the dev merge of 2026-11-18 (DR-138, P-PRICE): the shard's
    // minimum price is a `TokenAmount`.
    // joiner.casper_shard_conf.min_phlo_price = 999;
    joiner.casper_shard_conf.min_phlo_price = shared::rust::token_amount::TokenAmount::from(999u64);
    let engine_cell = Arc::new(EngineCell::init());
    let initializing = create_initializing_engine(
        &joiner,
        Arc::new(|| Box::pin(async { Ok(()) })),
        engine_cell.clone(),
    )
    .await
    .expect("the joining engine builds");
    engine_cell.set(initializing.clone()).await;
    let respond = async {
        let mut next_request = 0;
        loop {
            let Some((_, protocol)) = joiner.transport_layer.get_request(next_request) else {
                tokio::time::sleep(Duration::from_millis(10)).await;
                continue;
            };
            next_request += 1;
            let Some(ProtocolMessage::Packet(packet)) = protocol.message else {
                continue;
            };
            let request = casper_message_from_proto(
                to_casper_message_proto(&packet)
                    .get()
                    .expect("the request packet decodes"),
            )
            .expect("the request message decodes");
            let response = match request {
                CasperMessage::BlockRequest(request) => {
                    let block = if request.hash == anchor.block_hash {
                        anchor.clone()
                    } else {
                        assert_eq!(request.hash, genesis.block_hash);
                        genesis.clone()
                    };
                    CasperMessage::BlockMessage(block)
                }
                CasperMessage::StoreItemsMessageRequest(request) => {
                    let (history, data) = RSpaceExporterItems::get_history_and_data(
                        exporter.clone(),
                        request.start_path.clone(),
                        request.skip,
                        request.take,
                    )
                    .expect("the requested producer state exports");
                    CasperMessage::StoreItemsMessage(StoreItemsMessage {
                        start_path: request.start_path,
                        last_path: history.last_path,
                        history_items: history
                            .items
                            .into_iter()
                            .map(|(k, v)| (k, v.into()))
                            .collect(),
                        data_items: data.items.into_iter().map(|(k, v)| (k, v.into())).collect(),
                    })
                }
                // Changed by the dev merge of 2026-11-18 (DR-138): dev removed the
                // mergeable-entry exchange (a6f7fedd8), so no joiner asks for an entry.
                // CasperMessage::MergeableEntryRequest(request) => {
                //     CasperMessage::MergeableEntryResponse(MergeableEntryResponse {
                //         block_hash: request.block_hash,
                //         serialized_entry: Vec::new().into(),
                //     })
                // }
                CasperMessage::FloorCacheRequest(_) => {
                    CasperMessage::FloorCacheResponse(FloorCacheResponse {
                        entries: Vec::new(),
                        genesis_hash: genesis.block_hash.clone(),
                        genesis_block: Some(genesis.clone()),
                    })
                }
                _ => continue,
            };
            initializing
                .handle(joiner.local.clone(), response)
                .await
                .expect("the joining engine receives the bootstrap response");
        }
    };
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5;
    // the user's ruling of 2026-11-29): one restore attempt, because the retries of the forged
    // post-state retire with their test. It was:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '234,293p'
    // Restored by the ca-canary merge of 2026-12-01 (the three attempts of a forged post-state;
    // initializing.rs recover_from_restore_failure allows three, and the joiner's replay refuses the
    // forged post-state with "Block #1 replay state mismatch").
    let restore = async {
        if invalid_post_state {
            for attempt in 1..=3 {
                let result = initializing
                    .handle(
                        joiner.local.clone(),
                        CasperMessage::ApprovedBlock(ApprovedBlock {
                            candidate: ApprovedBlockCandidate {
                                block: anchor.clone(),
                                required_sigs: 0,
                            },
                            floor_seed: None,
                            sigs: Vec::new(),
                        }),
                    )
                    .await;
                assert!(engine_cell.get().await.with_casper().is_none());
                assert!(!joiner
                    .runtime_manager
                    .has_mergeable_entry(&anchor)
                    .expect("the joiner's mergeable store is readable"));
                if attempt == 3 {
                    let error = result.expect_err("three invalid restores exhaust the retries");
                    // It was: .contains("post-state differs from commitment"),
                    assert!(
                        error.to_string().contains("Block #1 replay state mismatch"),
                        "{error}"
                    );
                } else {
                    result.expect("an invalid restore permits another attempt");
                }
            }
            return;
        }
        initializing
            .handle(
                joiner.local.clone(),
                CasperMessage::ApprovedBlock(ApprovedBlock {
                    candidate: ApprovedBlockCandidate {
                        block: anchor.clone(),
                        required_sigs: 0,
                    },
                    floor_seed: None,
                    sigs: Vec::new(),
                }),
            )
            .await
            .expect("the offered restore succeeds");
        let running = engine_cell.get().await;
        let casper = running.with_casper().expect("restore reaches Running");
        assert_eq!(
            casper
                .last_finalized_block()
                .await
                .expect("the restored LFB is available")
                .block_hash,
            anchor.block_hash
        );
        assert_eq!(casper.get_version(), genesis.header.version);
        let policy = casper
            .adopted_resource_policy()
            .expect("Running retains the adopted policy");
        assert_eq!(
            policy.genesis().genesis_root(),
            &genesis.body.state.post_state_hash
        );
        assert_eq!(
            joiner
                .runtime_manager
                .get_mergeable_entry_bytes(&anchor)
                .expect("the joiner's mergeable store is readable"),
            expected_entry
        );
    };
    tokio::time::timeout(Duration::from_secs(90), async {
        tokio::select! {
            _ = respond => panic!("the bootstrap responder stopped before restore"),
            _ = restore => {},
        }
    })
    .await
    .expect("offered restore completes within the test deadline");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_fresh_joiner_reconstructs_missing_offered_mergeable_data() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1; review F5; the user's ruling of
    // 2026-11-29): the helper takes no forged post-state flag. It was:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '306,306p'
    // Restored by the ca-canary merge of 2026-12-01 (the helper takes the forged post-state flag
    // again). It was: restore_offered_block(false).await;
    restore_offered_block(false, false).await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_joiner_preserves_cached_offered_mergeable_data() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1; review F5; the user's ruling of
    // 2026-11-29): the helper takes no forged post-state flag. It was:
    // git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '311,311p'
    // Restored by the ca-canary merge of 2026-12-01 (the helper takes the forged post-state flag
    // again). It was: restore_offered_block(true).await;
    restore_offered_block(true, false).await;
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the commitment check of the offered replay (offered_block.rs:865, deleted) refused the forged
// post-state on every attempt. The runtime manager replays no offered entry, and the anchor holds
// no user deploy, so its post-state is the genesis post-state that the test forges. Restore:
// git show 14b867d52:casper/tests/engine/initializing_spec/offered_restore.rs | sed -n '314,317p'
// Restored by the ca-canary merge of 2026-12-01 (the joiner's replay of the anchor compares the
// recorded post-state, initializing.rs replay_single_block, and recover_from_restore_failure allows
// three attempts; the test forges another state of the producer).
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn offered_restore_rejects_a_wrong_post_state_on_every_retry() {
    restore_offered_block(false, true).await;
}
