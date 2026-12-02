// Reproduces the integration-suite `test_contract_lifecycle` failure mode at
// unit level: two bridge contracts deployed concurrently from different
// validators, then a multi-parent merge block. Under the original
// (pre-bitmask-tag) merge semantics, the second bridge's deploy is rejected
// at merge because the registry's TreeHashMap interior nodes conflict.
//
// This test captures the merge block's `body.rejected_deploys` field and
// asserts it is empty. With the bitmask-tag fix correctly engaged, the
// registry's interior-node bitmaps are OR-merged across chains and no
// rejection should occur. Without the fix, one bridge gets rejected and
// this test fails — that is the observable repro.
//
// Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): bridge-v2.rho keeps its
// REV in the rho:rev:wallet wallet of a private name, and the test also merges both phases of a
// lock on each bridge (lane J design section 5.5). The lines were:
// Bridge fixture invariant: bridge-v2.rho calls
// `SystemVault.findOrCreate(bridgeVaultAddr)` at init. Without that call,
// transfers to the bridge's vault have their `_deposit` send orphaned. This
// test covers merge behavior only; the lock flow is covered by the
// integration test `test_multi_block_state_evolution`.
//
// Diagnostic mode: run with `RUST_LOG=f1r3fly.merge.tag_check=trace` to
// observe whether `is_mergeable_channel` ever returns `Some(BitmaskOr)`
// during bridge deployment. Three possible outcomes:
//
//   (a) Test passes (no rejections), bitmask trace fires on registry channels
//       → bitmask fix is working end-to-end.
//   (b) Test fails (rejection observed), bitmask trace NEVER fires on
//       registry channels → bitmask tag binding isn't reaching Registry.rho
//       (URI binding issue, Par-equality issue, scope issue).
//   (c) Test fails (rejection observed), bitmask trace DOES fire → bitmask
//       fix engages on registry but the rejection is on a different shared
//       channel (vault, gas accumulator, etc.).

// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::construct_deploy;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

struct TestContext {
    genesis: GenesisContext,
}

impl TestContext {
    async fn new() -> Self {
        let genesis = GenesisBuilder::new()
            .build_genesis_with_parameters(None)
            .await
            .unwrap();

        Self { genesis }
    }
}

/// Reads `bridge-v2.rho` from the test resources dir.
fn read_bridge_rho() -> String {
    std::fs::read_to_string(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/resources/bridge-v2.rho"),
    )
    .expect("read bridge-v2.rho")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the name that
// `rho:system:deployId` binds for an offered deploy with lookup identity `sig`.
fn deploy_id_par(sig: &[u8]) -> models::rhoapi::Par {
    use models::rhoapi::g_unforgeable::UnfInstance;
    use models::rhoapi::{GDeployId, GUnforgeable, Par};
    Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployIdBody(GDeployId { sig: sig.to_vec() })),
    }])
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the items of a list.
fn list_items(par: &models::rhoapi::Par) -> &[models::rhoapi::Par] {
    use models::rhoapi::expr::ExprInstance;
    match par.exprs.first().and_then(|e| e.expr_instance.as_ref()) {
        Some(ExprInstance::EListBody(list)) => &list.ps,
        other => panic!("expected a list, got {other:?}"),
    }
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): the lock URI, the second
// of the three URIs that a bridge publishes on its deploy id.
fn lock_uri(published: &[models::rhoapi::Par]) -> String {
    use models::rhoapi::expr::ExprInstance;
    published
        .iter()
        .find_map(|par| match &par.exprs.first()?.expr_instance {
            Some(ExprInstance::EListBody(list)) if list.ps.len() == 3 => {
                match &list.ps[1].exprs.first()?.expr_instance {
                    Some(ExprInstance::GUri(uri)) => Some(uri.clone()),
                    _ => None,
                }
            }
            _ => None,
        })
        .expect("the bridge publishes its three contract URIs on deployId")
}

// Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): validators 0 and 1
// propose `first` and `second` as sibling blocks, validator 2 proposes an empty sibling, every node
// syncs, and validator 0 proposes the block that merges them with `trigger`. It returns the merge
// block.
async fn merge_concurrent_offers(
    nodes: &mut [TestNode],
    first: &construct_deploy::OfferedDeploy,
    second: &construct_deploy::OfferedDeploy,
    trigger: &construct_deploy::OfferedDeploy,
) -> models::rust::casper::protocol::casper_message::BlockMessage {
    for (index, offer) in [(0, first), (1, second)] {
        let sibling = nodes[index]
            .add_block_from_deploys(std::slice::from_ref(offer))
            .await
            .expect("a validator proposes its sibling block");
        assert_eq!(
            sibling.body.deploys.len(),
            1,
            "validator {index} includes its offer"
        );
        assert!(
            sibling
                .body
                .deploys
                .iter()
                .all(|deploy| !deploy.is_failed()),
            "the offer of validator {index} failed"
        );
    }
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P12, round 3):
    // validate.rs's progress rule refuses an empty block whose parents are all ancestors of its
    // sender's previous block, and a protocol-6 block carries no heartbeat close-block deploy. After
    // the record rounds (v6_network::records_of) validator 2 can be the last proposer, so its sibling
    // carries a marker offer of its own, valid after the highest block (window fix F19). Round 2
    // failed here with `Left(Invalid(InvalidParents))`. The highest block is the one in validator
    // 2's DAG: the siblings of validators 0 and 1 are one block higher and not yet synced, so in
    // round 3 an offer valid after them was outside the window of validator 2's block, the block
    // was empty, and the progress rule refused it again. It was:
    // nodes[2]
    //     .add_block_from_deploys(&[])
    //     .await
    //     .expect("validator 2 proposes an empty sibling block");
    let sibling_marker = construct_deploy::source_deploy_now(
        format!(
            r#"@"bridge_merge_sibling_{}"!(0)"#,
            hex::encode(&trigger.sig[..8.min(trigger.sig.len())])
        ),
        Some(construct_deploy::DEFAULT_SEC2.clone()),
        Some(crate::helper::v6_network::highest_block_number(
            std::slice::from_ref(&nodes[2]),
        )),
        Some(nodes[2].genesis.shard_id.clone()),
    )
    .expect("the sibling marker signs");
    nodes[2]
        .add_block_from_deploys(std::slice::from_ref(&sibling_marker))
        .await
        .expect("validator 2 proposes its sibling block");
    TestNode::sync_all(nodes).await.expect("full pairwise sync");
    nodes[0]
        .add_block_from_deploys(std::slice::from_ref(trigger))
        .await
        .expect("validator 0 proposes the merge block")
}

/// Mirrors the integration-test scenario: two validators each deploy a bridge
/// concurrently (siblings off genesis), then a third validator proposes a
/// merge block that multi-parents over both. Asserts that no deploy gets
/// rejected at merge.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn two_concurrent_bridges_should_merge_without_rejection() {
    crate::init_logger();

    let ctx = TestContext::new().await;

    // 3-validator network. Default unlimited max-parents; no synchrony
    // constraint. validators[0] = bridge1 proposer, validators[1] = bridge2
    // proposer, validators[2] = merge proposer.
    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();
    // Heartbeat mode: non-leader proposers emit empty support blocks instead
    // of erroring NoNewDeploys under deploy-inclusion leadership.
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let bridge_rho = read_bridge_rho();
    let shard_id = ctx.genesis.genesis_block.shard_id.clone();

    // Two distinct bridge deploys signed by different genesis-funded keys.
    // Each deploy gets its own timestamp, so no two deploys are byte-identical.
    // Bridge deploys need a large phlo budget — they register 3 contracts via
    // insertArbitrary (each is a TreeHashMap insert) plus call findOrCreate
    // for the bridge's own vault. Genesis funds each deployer with 9M, so the
    // limit must stay below that or payment fails before the contract runs.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64;
    let deploy = |source: String, phlo_limit: i64, sec, offset: i64| {
        construct_deploy::source_deploy(
            source,
            now + offset,
            Some(phlo_limit),
            None,
            Some(sec),
            None,
            Some(shard_id.clone()),
        )
        .unwrap()
    };
    let bridge1_deploy = deploy(
        bridge_rho.clone(),
        5_000_000,
        construct_deploy::DEFAULT_SEC.clone(),
        0,
    );
    let bridge2_deploy = deploy(
        bridge_rho.clone(),
        5_000_000,
        construct_deploy::DEFAULT_SEC2.clone(),
        1,
    );
    // Trigger deploy for the merge block. Without this, block_creator returns
    // NoNewDeploys and the multi-parent merge path doesn't fire.
    let trigger_deploy = deploy(
        "Nil".to_string(),
        1_000_000,
        construct_deploy::DEFAULT_SEC.clone(),
        2,
    );
    // Third sibling deploy so all three validators have a sibling block,
    // ensuring fork choice on the merge proposer multi-parents over them.
    // Changed by DR-134 (DR-66 item 1): a block that only fills a sibling slot
    // carries no offer. Two offers of one signer share a cost cursor, and
    // DEFAULT_SEC2 also signs bridge2 in the unrelated sibling block2.
    // let nil_sibling_deploy = deploy(
    //     "Nil".to_string(),
    //     1_000_000,
    //     construct_deploy::DEFAULT_SEC2.clone(),
    //     3,
    // );

    let bridge1_sig = bridge1_deploy.sig.clone();
    let bridge2_sig = bridge2_deploy.sig.clone();

    // Phase 1: each validator proposes a sibling block off genesis without
    // sync between them — three concurrent siblings.
    let block1 = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&bridge1_deploy))
        .await
        .expect("validator 0 propose bridge1");
    let block2 = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&bridge2_deploy))
        .await
        .expect("validator 1 propose bridge2");
    // Changed by DR-134 (DR-66 item 1): the third sibling is an empty block,
    // which heartbeat mode allows.
    // let block3 = nodes[2]
    //     .add_block_from_deploys(std::slice::from_ref(&nil_sibling_deploy))
    //     .await
    //     .expect("validator 2 propose third sibling");
    let block3 = nodes[2]
        .add_block_from_deploys(&[])
        .await
        .expect("validator 2 propose third sibling");

    for block in [&block1, &block2] {
        assert!(
            block.body.deploys.iter().all(|deploy| !deploy.is_failed()),
            "a bridge deploy failed: {:?}",
            block
                .body
                .deploys
                .iter()
                .map(|deploy| deploy
                    .as_legacy()
                    .and_then(|legacy| legacy.system_deploy_error.clone()))
                .collect::<Vec<_>>()
        );
    }

    eprintln!(
        "PHASE 1 siblings: block1={} (bridge1), block2={} (bridge2), block3={} (third)",
        hex::encode(&block1.block_hash[..std::cmp::min(8, block1.block_hash.len())]),
        hex::encode(&block2.block_hash[..std::cmp::min(8, block2.block_hash.len())]),
        hex::encode(&block3.block_hash[..std::cmp::min(8, block3.block_hash.len())]),
    );

    // Phase 2: full pairwise sync so every node has both sibling blocks
    // in its DAG. After this, validators[2]'s next proposal will multi-parent
    // over both.
    TestNode::sync_all(&mut nodes)
        .await
        .expect("full pairwise sync");

    // Phase 3: validators[0] proposes a follow-up block. With its own sibling
    // and both peers' siblings visible, fork choice picks all three as
    // parents, exercising the multi-parent merge path. The merge block's
    // `rejected_deploys` field captures any deploys that were rejected during
    // the merge — that's the observable we assert against.
    let merge_block = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&trigger_deploy))
        .await
        .expect("validator 0 propose merge block");

    eprintln!(
        "PHASE 3 merge block: hash={}, parents={}, rejected_deploys={}",
        hex::encode(&merge_block.block_hash[..std::cmp::min(8, merge_block.block_hash.len())]),
        merge_block.header.parents_hash_list.len(),
        merge_block.body.rejected_deploys.len(),
    );

    assert!(
        merge_block.header.parents_hash_list.len() >= 2,
        "Expected merge block to multi-parent over the two sibling proposals; got {} parents",
        merge_block.header.parents_hash_list.len(),
    );

    // The critical assertion. Without the bitmask-tag fix, one of bridge1
    // or bridge2 ends up here. With the fix correctly engaged on registry
    // interior-node channels, neither does.
    let rejected_sigs: Vec<Vec<u8>> = merge_block
        .body
        .rejected_deploys
        .iter()
        .map(|r| r.sig.to_vec())
        .collect();

    let bridge1_rejected = rejected_sigs.iter().any(|s| s == &bridge1_sig.to_vec());
    let bridge2_rejected = rejected_sigs.iter().any(|s| s == &bridge2_sig.to_vec());

    eprintln!(
        "REJECTION OBSERVED: bridge1_rejected={}, bridge2_rejected={}, total_rejected_deploys={}",
        bridge1_rejected,
        bridge2_rejected,
        rejected_sigs.len(),
    );

    assert!(
        !bridge1_rejected && !bridge2_rejected,
        "REPRO: bridge rejection observed at multi-parent merge. \
         bridge1_rejected={}, bridge2_rejected={}. \
         If `is_mergeable_channel` trace shows BitmaskOr firing on registry \
         channels, the conflict source is something OTHER than the registry's \
         TreeHashMap (case 2 — vault, gas, or other shared channel). \
         If the trace never shows BitmaskOr firing, the bitmask tag binding \
         isn't reaching Registry.rho (case 1 or 3 — URI scope or Par equality).",
        bridge1_rejected,
        bridge2_rejected,
    );

    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): both phases of a
    // lock on each bridge merge in one block each (lane J design section 5.5). In each phase the
    // two sibling offers have different signers, so they share no cost cursor.
    TestNode::sync_all(&mut nodes)
        .await
        .expect("full pairwise sync after the bridge merge");
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P12): the body of a
    // protocol-6 block holds the root that it attests, the state before its own deploys. The engine
    // executes the merge block after both bridge blocks, its parents, so both bridges are installed at
    // the post-state root of the merge block's record. It was
    // `let bridges_state = casper::rust::util::proto_util::post_state_hash(&merge_block);`.
    let bridges_state =
        crate::helper::v6_network::record_post_root(&mut nodes, &merge_block.block_hash).await;
    let mut lock_uris = Vec::with_capacity(2);
    for sig in [&bridge1_sig, &bridge2_sig] {
        let published = nodes[0]
            .runtime_manager
            .get_data(bridges_state.clone(), &deploy_id_par(sig))
            .await
            .expect("the bridge data reads");
        lock_uris.push(lock_uri(&published));
    }
    let deposit_source = |lock_uri: &str| {
        format!(
            r#"
new w(`rho:rev:wallet`), deployerId(`rho:system:deployerId`), rl(`rho:registry:lookup`),
    depositSlot, deposited, lockCh, requested in {{
  w!("transfer", (*deployerId, *depositSlot, 100), *deposited) |
  rl!(`{lock_uri}`, *lockCh) |
  for (lock <- lockCh) {{
    lock!("requestLock", 100, "0x0000000000000000000000000000000000000001", *depositSlot, *requested)
  }}
}}
"#
        )
    };
    let settle_source = |lock_uri: &str| {
        format!(
            r#"
new rl(`rho:registry:lookup`), deployId(`rho:system:deployId`), lockCh in {{
  rl!(`{lock_uri}`, *lockCh) |
  for (lock <- lockCh) {{ lock!("settle", *deployId) }}
}}
"#
        )
    };

    let deposit1 = deploy(
        deposit_source(&lock_uris[0]),
        5_000_000,
        construct_deploy::DEFAULT_SEC.clone(),
        3,
    );
    let deposit2 = deploy(
        deposit_source(&lock_uris[1]),
        5_000_000,
        construct_deploy::DEFAULT_SEC2.clone(),
        4,
    );
    let deposit_trigger = deploy(
        "Nil".to_string(),
        1_000_000,
        construct_deploy::DEFAULT_SEC.clone(),
        5,
    );
    let deposit_merge =
        merge_concurrent_offers(&mut nodes, &deposit1, &deposit2, &deposit_trigger).await;
    assert!(
        deposit_merge.header.parents_hash_list.len() >= 2,
        "the deposit merge block has {} parents",
        deposit_merge.header.parents_hash_list.len()
    );
    assert!(
        deposit_merge.body.rejected_deploys.is_empty(),
        "the deposit phase rejected {} deploys at the merge",
        deposit_merge.body.rejected_deploys.len()
    );

    TestNode::sync_all(&mut nodes)
        .await
        .expect("full pairwise sync after the deposit merge");
    let settle1 = deploy(
        settle_source(&lock_uris[0]),
        5_000_000,
        construct_deploy::DEFAULT_SEC.clone(),
        6,
    );
    let settle2 = deploy(
        settle_source(&lock_uris[1]),
        5_000_000,
        construct_deploy::DEFAULT_SEC2.clone(),
        7,
    );
    let settle_trigger = deploy(
        "Nil".to_string(),
        1_000_000,
        construct_deploy::DEFAULT_SEC.clone(),
        8,
    );
    let settle_merge =
        merge_concurrent_offers(&mut nodes, &settle1, &settle2, &settle_trigger).await;
    assert!(
        settle_merge.header.parents_hash_list.len() >= 2,
        "the settle merge block has {} parents",
        settle_merge.header.parents_hash_list.len()
    );
    assert!(
        settle_merge.body.rejected_deploys.is_empty(),
        "the settle phase rejected {} deploys at the merge",
        settle_merge.body.rejected_deploys.len()
    );

    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P12, round 2): only
    // validator 0 holds the settle merge block, and the record rounds broadcast each block to every
    // node (v6_network::records_of), so every node first receives it. Round 1 failed here with
    // `block rejected: Left(MissingBlocks)`.
    TestNode::sync_all(&mut nodes)
        .await
        .expect("full pairwise sync after the settle merge");
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P12): both settles
    // are at the post-state root of the settle merge block's record. It was
    // `let settled_state = casper::rust::util::proto_util::post_state_hash(&settle_merge);`.
    let settled_state =
        crate::helper::v6_network::record_post_root(&mut nodes, &settle_merge.block_hash).await;
    for settle in [&settle1, &settle2] {
        let answers = nodes[0]
            .runtime_manager
            .get_data(settled_state.clone(), &deploy_id_par(&settle.sig))
            .await
            .expect("the settle data reads");
        assert_eq!(answers.len(), 1, "{answers:?}");
        let results = list_items(&answers[0]);
        assert_eq!(results.len(), 1, "{results:?}");
        let marker = list_items(&results[0])
            .first()
            .and_then(|par| par.exprs.first())
            .and_then(|expr| expr.expr_instance.as_ref());
        assert!(
            matches!(
                marker,
                Some(models::rhoapi::expr::ExprInstance::GString(text)) if text == "bridge lock OK"
            ),
            "the settle reports {marker:?}"
        );
    }
}
