// Proof tests for BlockAPI::deploy_finalization_status and the pure
// `resolve` lookup.
//
// The resolver is a LOOKUP over the deploy-lifecycle register: terminal
// verdicts are determined once by `finality::deploy_lifecycle` (specced in
// `finalized_floor::deploy_lifecycle_spec`) and persisted write-once; this
// file pins the lookup surface — terminal-record mapping, open-row Pending
// display, the unknown/fallback preludes, and the corruption sentinel —
// plus one end-to-end pin that the finalizer writes verdicts on a real node.

use std::collections::HashMap;
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
use block_storage::rust::dag::deploy_lifecycle_types::{TerminalRecord, TerminalState};
use casper::rust::api::block_api::BlockAPI;
use casper::rust::api::deploy_finalization_status::{self, DeployFinalizationState};
use casper::rust::casper::MultiParentCasper;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::engine_with_casper::EngineWithCasper;
// Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): on protocol 6 the cycle's
// LFB, not its floor, decides Finalized, so no test of this file derives a floor. It was:
// use casper::rust::finality::floor::floor_of_block;
// use casper::rust::safety::clique_oracle::FtThreshold;
use crypto::rust::public_key::PublicKey;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

struct TestContext {
    genesis: GenesisContext,
}

impl TestContext {
    async fn new() -> Self {
        fn bonds_function(
            validators: Vec<PublicKey>,
        ) -> HashMap<PublicKey, shared::rust::token_amount::TokenAmount> {
            validators
                .into_iter()
                .zip(vec![10u64, 10u64, 10u64])
                .map(|(key, stake)| (key, stake.into()))
                .collect()
        }

        let parameters =
            GenesisBuilder::build_genesis_parameters_with_defaults(Some(bonds_function), None);
        let genesis = GenesisBuilder::new()
            .build_genesis_with_parameters(Some(parameters))
            .await
            .expect("Failed to build genesis");

        Self { genesis }
    }
}

async fn create_engine_cell(node: &TestNode) -> EngineCell {
    let engine = EngineWithCasper::new(node.casper.clone());
    let engine_cell = EngineCell::init();
    engine_cell.set(Arc::new(engine)).await;
    engine_cell
}

/// A sig never seen anywhere returns the "unknown" pending state: no
/// rejection count, no latest block hash. Regression guard for the most
/// common polling case (client polls right after deploy submission).
#[tokio::test]
async fn unknown_sig_returns_pending_with_empty_fields() {
    let ctx = TestContext::new().await;
    let nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
        .await
        .unwrap();
    let engine_cell = create_engine_cell(&nodes[0]).await;

    let unknown_sig = vec![0xAA; 32];
    let status = BlockAPI::deploy_finalization_status(&engine_cell, &unknown_sig)
        .await
        .expect("resolver should not fail");

    assert_eq!(status.state, DeployFinalizationState::Pending);
    assert_eq!(status.rejection_count, 0);
    assert!(
        status.latest_block_hash.is_none(),
        "unknown sig must have no latest_block_hash, got {:?}",
        status.latest_block_hash
    );
}

/// Calls the pure `resolve` function directly (bypassing the async
/// `BlockAPI` wrapper) to confirm it is callable from non-engine-cell
/// contexts.
#[tokio::test]
async fn resolve_pure_function_returns_pending_for_unknown_sig() {
    let ctx = TestContext::new().await;
    let nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
        .await
        .unwrap();

    let dag = nodes[0]
        .casper
        .block_dag()
        .await
        .expect("fetch dag representation");
    let block_store = nodes[0].casper.block_store();

    let unknown_sig = vec![0xBB; 32];
    let status = deploy_finalization_status::resolve(&dag, block_store, &unknown_sig, None)
        .expect("resolve should not fail for unknown sig");

    assert_eq!(status.state, DeployFinalizationState::Pending);
    assert_eq!(status.rejection_count, 0);
    assert!(status.latest_block_hash.is_none());
}

/// The lookup maps every terminal register state onto the API enum with
/// the record's frozen display fields — no recomputation anywhere.
#[tokio::test]
async fn terminal_records_map_states_and_frozen_fields() {
    let ctx = TestContext::new().await;
    let nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
        .await
        .unwrap();
    let dag = nodes[0].casper.block_dag().await.expect("dag");
    let block_store = nodes[0].casper.block_store();

    let cases = [
        (TerminalState::Finalized, DeployFinalizationState::Finalized),
        (TerminalState::Expired, DeployFinalizationState::Expired),
        (TerminalState::Failed, DeployFinalizationState::Failed),
    ];
    for (i, (register_state, api_state)) in cases.into_iter().enumerate() {
        let sig = vec![0xC0 + i as u8; 32];
        let latest = vec![0xD0 + i as u8; 32];
        dag.put_deploy_terminal_if_absent(&sig, TerminalRecord {
            state: register_state,
            rejection_count: 3,
            latest_height: 7,
            latest_block_hash: latest.clone(),
        })
        .expect("write terminal record");

        let status =
            deploy_finalization_status::resolve(&dag, block_store, &sig, None).expect("resolve");
        assert_eq!(
            status.state, api_state,
            "state mapping for {:?}",
            register_state
        );
        assert_eq!(status.rejection_count, 3, "frozen rejection count");
        assert_eq!(
            status.latest_block_hash,
            Some(prost::bytes::Bytes::from(latest)),
            "frozen latest block hash"
        );
    }
}

/// The write-once contract at the lookup level: a second terminal write
/// for the same sig is refused, and the lookup keeps answering with the
/// first record.
#[tokio::test]
async fn terminal_lookup_is_write_once() {
    let ctx = TestContext::new().await;
    let nodes = TestNode::create_network(ctx.genesis.clone(), 1, None, None, None, None)
        .await
        .unwrap();
    let dag = nodes[0].casper.block_dag().await.expect("dag");
    let block_store = nodes[0].casper.block_store();

    let sig = vec![0xE1; 32];
    dag.put_deploy_terminal_if_absent(&sig, TerminalRecord {
        state: TerminalState::Expired,
        rejection_count: 1,
        latest_height: 4,
        latest_block_hash: vec![0xE2; 32],
    })
    .expect("first terminal write");
    let survivor = dag
        .put_deploy_terminal_if_absent(&sig, TerminalRecord {
            state: TerminalState::Finalized,
            rejection_count: 9,
            latest_height: 9,
            latest_block_hash: vec![0xE3; 32],
        })
        .expect("second terminal write attempt");
    assert_eq!(
        survivor.state,
        TerminalState::Expired,
        "the store must refuse the overwrite and return the survivor"
    );

    let status =
        deploy_finalization_status::resolve(&dag, block_store, &sig, None).expect("resolve");
    assert_eq!(status.state, DeployFinalizationState::Expired);
    assert_eq!(status.rejection_count, 1);
}

/// A caller-claimed block whose body does not list the sig still
/// propagates the typed sentinel for the API layer to downcast — the
/// known-block fallback's consistency check.
#[tokio::test]
async fn resolve_returns_typed_err_for_claimed_but_missing_from_body() {
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::api::deploy_finalization_status::DeployFinalizationCorruption;
    use models::rust::block_implicits;

    use crate::util::rholang::resources::{
        block_dag_storage_from_dyn, generate_scope_id, mk_test_rnode_store_manager_shared,
    };

    let ctx = TestContext::new().await;
    let genesis_block = ctx.genesis.genesis_block.clone();
    let genesis_hash = genesis_block.block_hash.clone();

    let mut kvm = mk_test_rnode_store_manager_shared(generate_scope_id());
    let block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");
    let dag_storage = block_dag_storage_from_dyn(&mut *kvm)
        .await
        .expect("dag storage");

    block_store
        .put_block_message(&genesis_block)
        .expect("store genesis");
    dag_storage
        .insert(&genesis_block, InsertMode::Approved)
        .expect("dag genesis");

    // Build a block with NO deploys in its body.
    let block_a = block_implicits::get_random_block(
        Some(1),
        Some(1),
        None,
        None,
        None,
        None,
        Some(0),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        Some(Vec::new()), // empty body.deploys
        Some(Vec::new()),
        Some(genesis_block.body.state.bonds.clone()),
        Some(genesis_block.shard_id.clone()),
        None,
    );
    block_store.put_block_message(&block_a).expect("store A");
    dag_storage
        .insert(&block_a, InsertMode::Normal)
        .expect("dag insert A");

    // The inconsistency arrives from the CALLER: a claimed block hash for a
    // sig that block's body does not list.
    let corrupt_sig = vec![0xDEu8; 32];
    let dag = dag_storage
        .get_representation()
        .expect("get_representation");

    let result = deploy_finalization_status::resolve(
        &dag,
        &block_store,
        &corrupt_sig,
        Some(&block_a.block_hash),
    );

    let err = result.expect_err(
        "indexed-but-missing-from-body must propagate a typed Err for the API layer to downcast",
    );
    let corruption = err.downcast_ref::<DeployFinalizationCorruption>().expect(
        "Err must carry a DeployFinalizationCorruption sentinel so block_api can detect \
             and convert it; got {err}",
    );
    assert_eq!(
        corruption.sig.as_ref(),
        corrupt_sig.as_slice(),
        "sentinel must carry the corrupt sig",
    );
    assert_eq!(
        corruption.block_hash, block_a.block_hash,
        "sentinel must carry the inconsistent block hash",
    );
}

/// A sig with no register row resolves against a caller-provided block
/// hash — the client-side fallback for a block the node holds but has
/// not yet inserted (so the register has not seen it).
#[tokio::test]
async fn resolve_uses_known_block_fallback_when_the_register_misses() {
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::util::construct_deploy;
    use models::rust::block_implicits;
    use models::rust::casper::protocol::casper_message::ProcessedDeploy;

    use crate::util::rholang::resources::{
        block_dag_storage_from_dyn, generate_scope_id, mk_test_rnode_store_manager_shared,
    };

    let ctx = TestContext::new().await;
    let genesis_block = ctx.genesis.genesis_block.clone();
    let genesis_hash = genesis_block.block_hash.clone();

    let mut kvm = mk_test_rnode_store_manager_shared(generate_scope_id());
    let block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");
    let dag_storage = block_dag_storage_from_dyn(&mut *kvm)
        .await
        .expect("dag storage");

    block_store
        .put_block_message(&genesis_block)
        .expect("store genesis");
    dag_storage
        .insert(&genesis_block, InsertMode::Approved)
        .expect("dag genesis");

    let deploy =
        construct_deploy::source_deploy_now_full("Nil".to_string(), None, None, None, None, None)
            .expect("construct deploy");
    let deploy_sig = deploy.sig.to_vec();
    let block_a = block_implicits::get_random_block(
        Some(1),
        Some(1),
        None,
        None,
        None,
        None,
        Some(0),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        Some(vec![ProcessedDeploy::empty(deploy)]),
        Some(Vec::new()),
        Some(genesis_block.body.state.bonds.clone()),
        Some(genesis_block.shard_id.clone()),
        None,
    );
    // Stored but NOT dag-inserted: the register never ingested it.
    block_store.put_block_message(&block_a).expect("store A");

    let dag = dag_storage
        .get_representation()
        .expect("dag representation");

    let without_known_block =
        deploy_finalization_status::resolve(&dag, &block_store, &deploy_sig, None)
            .expect("index-miss resolve should not fail");
    assert_eq!(without_known_block.state, DeployFinalizationState::Pending);
    assert!(without_known_block.latest_block_hash.is_none());

    let with_known_block = deploy_finalization_status::resolve(
        &dag,
        &block_store,
        &deploy_sig,
        Some(&block_a.block_hash),
    )
    .expect("known-block resolve should not fail");

    // The fallback's observable: the sig resolves against the provided
    // block (latest_block_hash populated) instead of pending_unknown.
    assert_eq!(with_known_block.state, DeployFinalizationState::Pending);
    assert_eq!(
        with_known_block.latest_block_hash.as_ref(),
        Some(&block_a.block_hash),
    );
    assert_eq!(with_known_block.rejection_count, 0);
}

/// The reproduction from #474: a finality advance must settle the verdicts it
/// decides, without waiting for another block to be admitted.
///
/// `finalization_rate = 0` suppresses the detached finalizer, so the LFB moves
/// only at the explicit finalizer cycles below, and no block is admitted
/// between the advance and the assertion.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finality_advance_settles_the_verdict_without_another_block() {
    use crate::helper::offered_deploy as construct_deploy;

    // Single-validator genesis: silent bonded validators never contribute
    // witnessing weight, so the LFB cannot advance at all without them.
    let genesis_parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .expect("build single-validator genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network_with_overrides(genesis, 1, ShardOverrides {
        max_parent_depth: Some(10),
        finalization_rate: Some(0),
        ..Default::default()
    })
    .await
    .expect("create_network");
    nodes[0].allow_empty_blocks = true;

    let deploy = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::source_deploy_now_full(
            r#"@"finality_advance_settles"!(1)"#.to_string(),
            None,
            None,
            None,
            Some(0),
            Some(shard_id.clone()),
        )
        .expect("build deploy")
    };
    let sig = deploy.sig.clone();
    let carrier = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .expect("propose the carrier");

    // Build height above the carrier so an advance has somewhere to go. No
    // finalizer runs during this, so the LFB stays at genesis throughout.
    for round in 0..12i32 {
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
                .expect("marker")
        };
        nodes[0]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("proposal");
    }

    let dag = nodes[0].casper.block_dag().await.expect("dag");
    assert_eq!(
        deploy_finalization_status::resolve(&dag, nodes[0].casper.block_store(), &sig, None)
            .expect("resolve")
            .state,
        DeployFinalizationState::Pending,
        "with no finalizer the LFB never moved, so nothing can be settled yet"
    );

    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P17): on protocol 6 a
    // finalizer cycle commits the block that dev's rule finalizes as the order floor
    // (finalization_runner.rs `adopt`, `commit_order`). The last finalized block, the state floor,
    // moves only to a block whose execution validators with more than two thirds of the stake attest
    // (v6/core.rs `attested_position`, finalization_runner.rs `commit_state_floor`), and a validator
    // attests in its blocks. The marker blocks above came before the engine executed anything, so
    // they attest only the genesis. The cycles here move the order floor, the engine executes the
    // ordered blocks, and two more marker blocks attest the execution, with no cycle after them. The
    // advance below then still admits no block.
    for _ in 0..12 {
        nodes[0]
            .casper
            .finalize()
            .await
            .expect("an order floor cycle");
    }
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P17, round 3): the
    // engine executes a block once the order floor passes it, and it fixes the block only when a
    // later ordered block carries the block's record (v6/core.rs `next_action`; store.rs `executed`
    // reads only fixed blocks). A validator attests its last fixed block (v6/core.rs `attestation`).
    // So the engine first executes the ordered blocks, two marker blocks carry the records, cycles
    // order them, and the engine fixes the carrier. Rounds 1 and 2 waited for the carrier's record or
    // fixed root right after the first cycles, before any block carried a record. It was:
    // assert!(
    //     crate::helper::v6_network::wake_until(&nodes, 100, |node| {
    //         crate::helper::v6_network::engine(node)
    //             .executed(&carrier.block_hash)
    //             .is_some()
    //     })
    //     .await,
    //     "the engine executes the carrier once the order floor passes it"
    // );
    crate::helper::v6_network::tick_until_idle(&nodes[0], 1_000).await;
    for round in 14..16i32 {
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
                .expect("marker")
        };
        nodes[0]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("a proposal that carries records");
    }
    for _ in 0..12 {
        nodes[0]
            .casper
            .finalize()
            .await
            .expect("an order floor cycle");
    }
    crate::helper::v6_network::tick_until_idle(&nodes[0], 1_000).await;
    assert!(
        crate::helper::v6_network::engine(&nodes[0])
            .executed(&carrier.block_hash)
            .is_some(),
        "the engine fixes the carrier once an ordered block carries its record"
    );
    // The replaced loop was `for round in 12..14i32 {`; one attesting block follows the fix.
    for round in 12..13i32 {
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
                .expect("marker")
        };
        nodes[0]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("an attesting proposal");
    }
    let dag = nodes[0].casper.block_dag().await.expect("dag");
    assert_eq!(
        deploy_finalization_status::resolve(&dag, nodes[0].casper.block_store(), &sig, None)
            .expect("resolve")
            .state,
        DeployFinalizationState::Pending,
        "no cycle ran after the attesting blocks, so the LFB has not passed the carrier yet"
    );

    // Advance the LFB, admitting NO further block. Each cycle adopts at most
    // one new LFB.
    for _ in 0..12 {
        nodes[0].casper.finalize().await.expect("finalizer cycle");
    }

    // The control: without it the test would look identical if the LFB had
    // never moved, which would make it red for a reason that is not the defect.
    let dag = nodes[0].casper.block_dag().await.expect("dag");
    let lfb = dag.last_finalized_block();
    assert!(
        lfb == carrier.block_hash
            || dag
                .is_dag_ancestor(&carrier.block_hash, &lfb)
                .expect("ancestry"),
        "the LFB must have advanced past the carrier for the verdict to be decidable"
    );

    assert_eq!(
        deploy_finalization_status::resolve(&dag, nodes[0].casper.block_store(), &sig, None)
            .expect("resolve")
            .state,
        DeployFinalizationState::Finalized,
        "the LFB passed the carrier, so the verdict is decided; leaving it unwritten \
         until some later block happens to be admitted is the defect"
    );
}

/// An advance that was persisted by a cycle that then failed, timed out or
/// crashed before settling is settled by the next cycle, even one that does
/// not advance the LFB.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_advance_persisted_without_its_settle_is_settled_by_the_next_cycle() {
    use crate::helper::offered_deploy as construct_deploy;

    let genesis_parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .expect("build single-validator genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network_with_overrides(genesis, 1, ShardOverrides {
        max_parent_depth: Some(10),
        finalization_rate: Some(0),
        ..Default::default()
    })
    .await
    .expect("create_network");
    nodes[0].allow_empty_blocks = true;

    let deploy = construct_deploy::source_deploy_now_full(
        r#"@"unsettled_advance"!(1)"#.to_string(),
        None,
        None,
        None,
        Some(0),
        Some(shard_id.clone()),
    )
    .expect("build deploy");
    let sig = deploy.sig.clone();
    // Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 2): on protocol 6 the register
    // keeps a row Pending while the LFB has no position, and the engine gives a block a position
    // only when it fixes the block (store.rs `fix_rows`). The persisted tip below had no position,
    // because no cycle had ordered a block, so no settle could decide the row. A cycle persists
    // only the engine's state floor (finalization_runner.rs `commit_state_floor`): a block that the
    // engine fixed and a later block attests. So the cycles below order the blocks until the engine
    // fixes the carrier, one block attests the fix, and the state floor is persisted without a
    // settle, as by a cycle that stopped after its commit. `record_directly_finalized` ignores a
    // refused commit, so the test checks that the LFB is that state floor and covers the carrier.
    // It was:
    // nodes[0]
    //     .add_block_from_deploys(std::slice::from_ref(&deploy))
    //     .await
    //     .expect("propose the carrier");
    // let mut tip = None;
    // for round in 0..3i32 {
    //     let marker = {
    //         tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
    //         construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
    //             .expect("marker")
    //     };
    //     tip = Some(
    //         nodes[0]
    //             .add_block_from_deploys(std::slice::from_ref(&marker))
    //             .await
    //             .expect("proposal"),
    //     );
    // }
    //
    // // The advance is persisted, but no settle ran after it.
    // nodes[0]
    //     .block_dag_storage
    //     .record_directly_finalized(tip.expect("tip").block_hash, 1.0, |_| async { Ok(()) })
    //     .await
    //     .expect("persist the advance");
    let carrier = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .expect("propose the carrier");
    let engine = crate::helper::v6_network::engine(&nodes[0]);
    let mut round = 0i32;
    while engine.executed(&carrier.block_hash).is_none() {
        assert!(
            round < 20,
            "fixture precondition: the engine fixes the carrier within the driven rounds"
        );
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
                .expect("marker")
        };
        nodes[0]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("a proposal that carries records");
        nodes[0]
            .casper
            .finalize()
            .await
            .expect("an order floor cycle");
        crate::helper::v6_network::tick_until_idle(&nodes[0], 1_000).await;
        round += 1;
    }
    let marker = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone())).expect("marker")
    };
    nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&marker))
        .await
        .expect("an attesting proposal");
    let advance = engine
        .state_floor()
        .await
        .expect("the state floor reads")
        .expect("the attesting block lets the state floor pass the LFB");

    // The advance is persisted, but no settle ran after it.
    nodes[0]
        .block_dag_storage
        .record_directly_finalized(advance.clone(), 1.0, |_| async { Ok(()) })
        .await
        .expect("persist the advance");
    let dag = nodes[0].casper.block_dag().await.expect("dag");
    assert!(
        dag.last_finalized_block() == advance
            && (advance == carrier.block_hash
                || dag
                    .is_dag_ancestor(&carrier.block_hash, &advance)
                    .expect("ancestry")),
        "fixture precondition: the persisted LFB is the state floor, and it covers the carrier"
    );
    assert_eq!(
        deploy_finalization_status::resolve(&dag, nodes[0].casper.block_store(), &sig, None)
            .expect("resolve")
            .state,
        DeployFinalizationState::Pending,
        "fixture precondition: nothing has settled the persisted advance yet"
    );

    nodes[0].casper.finalize().await.expect("finalizer cycle");
    let dag = nodes[0].casper.block_dag().await.expect("dag");
    // Added by the ca-canary merge of 2026-12-01 (DR-142, decision 2): the control that the cycle
    // under test leaves the LFB where the persisted advance put it. A cycle may move the order
    // floor, but only an attestation above the state floor moves the LFB, and no block came after
    // the attesting one.
    assert_eq!(
        dag.last_finalized_block(),
        advance,
        "the cycle under test does not advance the LFB"
    );
    assert_eq!(
        deploy_finalization_status::resolve(&dag, nodes[0].casper.block_store(), &sig, None)
            .expect("resolve")
            .state,
        DeployFinalizationState::Finalized,
        "a cycle that does not advance must still settle the persisted LFB"
    );
}

// Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): on protocol 6 the register
// writes Finalized when the first status of the envelope is Included at a position at or below
// the position of the LFB. The engine executed every position up to the LFB, and validators
// attest it, so the LFB, not its floor, is compared (deploy_lifecycle.rs `status_answer`). End to
// end on a real node, the cycle whose LFB first covers the carrier writes the Finalized verdict,
// no later block is needed, and the API reports it. The lines were:
// /// End to end on a real node: the cycle that puts the deploy's effect on the
// /// state lineage of the adopted LFB's floor also writes its Finalized
// /// verdict. No later block is needed for the verdict to appear, and the API
// /// reports it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_finalizer_cycle_writes_the_verdict_it_decides() {
    use crate::helper::offered_deploy as construct_deploy;

    // A SINGLE-validator genesis: with silent bonded validators the LFB
    // cannot advance (their witnessing weight never arrives), so the one
    // running validator must hold all the stake.
    let genesis_parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .expect("build single-validator genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    // Finite parent depth — the register's contestability bound; the
    // TestNode default is the i32::MAX disabled sentinel.
    let mut nodes = TestNode::create_network(genesis, 1, None, None, Some(10), None)
        .await
        .expect("create_network");
    nodes[0].allow_empty_blocks = true;

    let deploy = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::source_deploy_now_full(
            r#"@"dfs_e2e"!(1)"#.to_string(),
            None,
            None,
            None,
            Some(0),
            Some(shard_id.clone()),
        )
        .expect("build deploy")
    };
    let sig = deploy.sig.clone();
    let carrier = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .expect("propose the carrier");

    let mut finalized = false;
    for round in 0..20i32 {
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
                .expect("marker")
        };
        nodes[0]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("proposal");
        let lfb = nodes[0].casper.finalize().await.expect("finalizer cycle");
        let dag = nodes[0].casper.block_dag().await.expect("dag");
        // Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): the cycle's LFB
        // decides. The engine fixes the blocks of this single chain in chain order and stores the
        // first status of the envelope when it fixes the carrier, so that status is Included at a
        // position at or below the LFB's exactly when the LFB is the carrier or a descendant of it.
        // It was:
        // let floor = floor_of_block(
        //     &dag,
        //     nodes[0].casper.block_store(),
        //     &lfb.block_hash,
        //     FtThreshold::from_ppm(100_000),
        // )
        // .await
        // .expect("floor of the LFB");
        // let covered = floor.hash == carrier.block_hash
        //     || dag
        //         .is_dag_ancestor(&carrier.block_hash, &floor.hash)
        //         .expect("ancestry");
        let covered = lfb.block_hash == carrier.block_hash
            || dag
                .is_dag_ancestor(&carrier.block_hash, &lfb.block_hash)
                .expect("ancestry");
        let state =
            deploy_finalization_status::resolve(&dag, nodes[0].casper.block_store(), &sig, None)
                .expect("resolve")
                .state;
        // Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): the message names the
        // LFB. It was:
        // "the verdict must be Finalized exactly when the floor of the cycle's \
        //  LFB covers the single-parent carrier: covered={covered}, state={state:?}"
        assert_eq!(
            covered,
            state == DeployFinalizationState::Finalized,
            "the verdict must be Finalized exactly when the cycle's LFB covers the \
             single-parent carrier: covered={covered}, state={state:?}"
        );
        if covered {
            finalized = true;
            break;
        }
    }
    // Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): the message names the LFB.
    // It was:
    // "the carrier must reach the LFB's floor within the driven rounds"
    assert!(
        finalized,
        "the LFB must reach the carrier within the driven rounds"
    );

    let api_status =
        BlockAPI::deploy_finalization_status(&create_engine_cell(&nodes[0]).await, &sig)
            .await
            .expect("API status");
    assert_eq!(api_status.state, DeployFinalizationState::Finalized);
}

/// The register's ingest covers every inserted block regardless of how it
/// hangs in the DAG: a sig whose only inclusion is in a block reachable
/// solely through a SECONDARY parent slot still has a row, so the
/// resolver answers with that inclusion instead of `pending_unknown`.
/// (The strong form — such an inclusion FINALIZES via merge + floor
/// state — is pinned end-to-end by
/// `verdict_convergence_spec::a_deploy_finalizes_from_a_carrier_the_spine_never_holds`.)
///
/// ```text
///     genesis (h=0)
///       |   |
///       A   B       both at h=1; the sig lives only in B.body.deploys
///        \ /
///         C         h=2, parents=[A, B] — B is the secondary slot
/// ```
#[tokio::test]
async fn resolve_finds_sig_in_secondary_parent_branch() {
    use block_storage::rust::key_value_block_store::KeyValueBlockStore;
    use casper::rust::util::construct_deploy;
    use models::rust::block_implicits;
    use models::rust::casper::protocol::casper_message::ProcessedDeploy;

    use crate::util::rholang::resources::{
        block_dag_storage_from_dyn, generate_scope_id, mk_test_rnode_store_manager_shared,
    };

    let ctx = TestContext::new().await;
    let genesis_block = ctx.genesis.genesis_block.clone();
    let genesis_hash = genesis_block.block_hash.clone();

    let mut kvm = mk_test_rnode_store_manager_shared(generate_scope_id());
    let block_store = KeyValueBlockStore::create_from_kvm(&mut *kvm)
        .await
        .expect("block store");
    let dag_storage = block_dag_storage_from_dyn(&mut *kvm)
        .await
        .expect("dag storage");

    block_store
        .put_block_message(&genesis_block)
        .expect("store genesis");
    dag_storage
        .insert(&genesis_block, InsertMode::Approved)
        .expect("dag genesis");

    let deploy_b =
        construct_deploy::source_deploy_now_full("Nil".to_string(), None, None, None, None, None)
            .expect("construct deploy");
    let deploy_b_sig = deploy_b.sig.to_vec();

    let block_a = block_implicits::get_random_block(
        Some(1),
        Some(1),
        None,
        None,
        None,
        None,
        Some(0),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_block.body.state.bonds.clone()),
        Some(genesis_block.shard_id.clone()),
        None,
    );
    let block_b = block_implicits::get_random_block(
        Some(1),
        Some(1),
        None,
        None,
        None,
        None,
        Some(0),
        Some(vec![genesis_hash.clone()]),
        Some(Vec::new()),
        Some(vec![ProcessedDeploy::empty(deploy_b)]),
        Some(Vec::new()),
        Some(genesis_block.body.state.bonds.clone()),
        Some(genesis_block.shard_id.clone()),
        None,
    );
    let block_c = block_implicits::get_random_block(
        Some(2),
        Some(2),
        None,
        None,
        None,
        None,
        Some(0),
        Some(vec![block_a.block_hash.clone(), block_b.block_hash.clone()]),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(Vec::new()),
        Some(genesis_block.body.state.bonds.clone()),
        Some(genesis_block.shard_id.clone()),
        None,
    );
    for block in [&block_a, &block_b, &block_c] {
        block_store.put_block_message(block).expect("store block");
        dag_storage
            .insert(block, InsertMode::Normal)
            .expect("dag insert");
    }

    let dag = dag_storage
        .get_representation()
        .expect("dag representation");
    let status = deploy_finalization_status::resolve(&dag, &block_store, &deploy_b_sig, None)
        .expect("resolve");

    assert_eq!(status.state, DeployFinalizationState::Pending);
    assert_eq!(
        status.latest_block_hash.as_ref(),
        Some(&block_b.block_hash),
        "the row fed at B's insert must surface B as the sig's appearance \
         even though B is reachable only through C's secondary parent slot"
    );
    assert_eq!(status.rejection_count, 0);
}
