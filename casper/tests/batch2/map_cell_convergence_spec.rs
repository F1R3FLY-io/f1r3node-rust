// Concurrent single-value-cell convergence ladder.
//
// N validators each concurrently write a DISTINCT key to one single-value Map cell
// `@"m"`. Because the cell holds one value, the merge can keep only one whole-cell
// write per merge; the losers must be recovered (re-executed on top of the winner,
// composing the distinct keys) until every key lands. The invariants under test:
//   1. CONVERGENCE: every distinct key written eventually appears in the final cell.
//   2. FS MONOTONICITY: the finalized cell only grows — no key present at one LFB is
//      ever absent at a later LFB (FS never regresses or oscillates).
//
// Graded smallest->largest so a failure isolates the contention degree:
//   - two_writers:        2-way contention, the simplest concurrent case
//   - three_writers:      3-way contention (the case where a main_parent writer starves)
//   - three_writers_load: 3-way contention sustained over multiple write rounds
//
// These are the green-gate for the sealed-floor / record-driven-recovery design and
// run as part of the normal `cargo test -p casper` suite (CI gate). They pass on the
// floor-based merge with the channel_change netting fix.

use casper::rust::blocks::proposer::block_creator;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::casper::{Casper, MultiParentCasper};
// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the post-root
// of a protocol-6 record.
use casper::rust::v6::record::ExecutionRecord;
use crypto::rust::private_key::PrivateKey;
// Changed by DR-116 (gap G6): unused after the port to offered envelopes.
// use crypto::rust::signatures::signed::Signed;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{Expr, Par};
// Changed by DR-116 (gap G6): unused after the port to offered envelopes.
// use models::rust::casper::protocol::casper_message::DeployData;
// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the last
// finalized block whose executed root a node reads.
use models::rust::casper::protocol::casper_message::BlockMessage;
use serial_test::serial;

// Changed by DR-116 (gap G6): the recovery family runs on offered envelopes.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the engines
// and the records of protocol-6 blocks.
use crate::helper::v6_network::{engine, records_of, wake_until};
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

struct TestContext {
    genesis: GenesisContext,
}

impl TestContext {
    async fn new(n_validators: usize) -> Self {
        let genesis_parameters =
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(n_validators));
        // Changed by DR-116 (gap G6): an offered-funded genesis.
        // let genesis = GenesisBuilder::new()
        let genesis = GenesisBuilder::offered_v6()
            .build_genesis_with_parameters(Some(genesis_parameters))
            .await
            .unwrap();
        Self { genesis }
    }
}

/// Distinct, genesis-funded deployer keys (one per validator) so the only conflict is
/// the single-value-cell keep-one, not a shared-vault precharge. Supports up to 3.
/// All three MUST be genesis-funded: 0/1 are DEFAULT_SEC/SEC2; 2 is the first EXTRA
/// genesis vault key (funded 9M Rev for the default 4-validator genesis). An UNFUNDED
/// key here fails precharge and never writes — which silently breaks the test.
fn signer_key(v: usize) -> PrivateKey {
    // Changed by DR-116 (gap G6): one key signs the cell seed and its writers
    // until gap G3. A deploy that consumes another signer's datum needs that
    // signer's funding (P1 Rule 4). Each writer still runs on its own validator.
    // Changed by G3 (DR-135): dev's signers return, and the writer's purse
    // funds the read.
    // assert!(v < 3, "convergence ladder supports up to 3 writers");
    // construct_deploy::DEFAULT_SEC.clone()
    match v {
        0 => construct_deploy::DEFAULT_SEC.clone(),
        1 => construct_deploy::DEFAULT_SEC2.clone(),
        2 => crate::util::genesis_builder::EXTRA_GENESIS_VAULT_KEY_PAIRS[0]
            .0
            .clone(),
        _ => panic!("convergence ladder supports up to 3 distinct funded deployer keys"),
    }
}

// Changed by DR-116 (gap G6): the builder returns an offered deploy.
// fn map_set_deploy(key: &str, val: i64, sec: &PrivateKey, shard_id: &str) -> Signed<DeployData> {
fn map_set_deploy(
    key: &str,
    val: i64,
    sec: &PrivateKey,
    shard_id: &str,
) -> construct_deploy::OfferedDeploy {
    let rho = format!(r#"for (@m <- @"m") {{ @"m"!(m.set("{}", {})) }}"#, key, val);
    construct_deploy::source_deploy_now_full(
        rho,
        None,
        None,
        Some(sec.clone()),
        None,
        Some(shard_id.to_string()),
    )
    .expect("build map-set deploy")
}

fn par_to_i64(p: &Par) -> Option<i64> {
    p.exprs.first().and_then(|e| match &e.expr_instance {
        Some(ExprInstance::GInt(n)) => Some(*n),
        _ => None,
    })
}

/// Read which of `writes`' keys are present in `@"m"` at `state_hash` (on node 0).
async fn present_keys(
    node: &TestNode,
    state_hash: &prost::bytes::Bytes,
    writes: &[(String, i64)],
) -> Vec<String> {
    let mut keys = Vec::new();
    for (key, _) in writes {
        let term = format!(
            r#"new return in {{ for (@m <<- @"m") {{ return!(m.getOrElse("{}", -999)) }} }}"#,
            key
        );
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the
        // same arguments. The line was
        // `.play_exploratory_deploy(term, state_hash, None, node.adopted_policy(), Vec::new())`.
        if let Ok((res, _)) = node
            .runtime_manager
            .play_exploratory_dry_run(term, state_hash, None, node.adopted_policy(), Vec::new())
            .await
        {
            // Changed by the ca-canary merge of 2026-11-28 (D.1; window step 5, fix F24): a key is
            // present only when the peek returns its value. At a root without the cell, such as
            // the genesis root while the last finalized block is the genesis, the peek returns
            // nothing, and every key counted as present, so the finalized set seemed to lose a key
            // when the last finalized block left the genesis. It was
            // `if res.first().and_then(par_to_i64) != Some(-999) {`.
            if matches!(res.first().and_then(par_to_i64), Some(value) if value != -999) {
                keys.push(key.clone());
            }
        }
    }
    keys
}

/// Number of datums currently on `@"m"` at `state_hash`. A single-value cell must hold
/// EXACTLY ONE; more than one is a multi-datum merge defect (the keep-one did not collapse
/// concurrent writes) — and is precisely what makes a peek read sample non-deterministically
/// across nodes. `get_data` returns every datum on the channel, so the count is exact.
async fn m_datum_count(node: &TestNode, state_hash: &prost::bytes::Bytes) -> usize {
    let m_channel = Par {
        exprs: vec![Expr {
            expr_instance: Some(ExprInstance::GString("m".to_string())),
        }],
        ..Default::default()
    };
    node.runtime_manager
        .get_data(state_hash.clone(), &m_channel)
        .await
        .expect("get_data @\"m\"")
        .len()
}

// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
// pre-state and the post-state of a protocol-6 block are the root that its proposer attests
// (engine.rs `create_block`), so each node reads the cell at the root that its engine executed for
// a last finalized block. The engines execute the blocks in their order without merging
// (v6_order_then_execute.rs
// validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path), and a node
// sets its last finalized block at a block that its own engine executed (engine.rs `state_floor`,
// finalization_runner.rs:740-760), so two nodes can finalize different blocks at one time. Node
// identity is the root and the cell that every node executes for the last finalized block of node
// 0. It was:
// git show 14b867d52:casper/tests/batch2/map_cell_convergence_spec.rs | sed -n '149,193p'
/// Finalized cell keys read on EVERY node at the executed root of a last finalized block (LFB).
/// Asserts the single-value cell at each node's own LFB, and that every node executes node 0's LFB
/// to one root with one finalized key set — a divergence is the #71 node-identity break. Returns
/// node 0's (lfb_block_number, sorted keys).
async fn finalized_keys_all_nodes(
    nodes: &[TestNode],
    writes: &[(String, i64)],
) -> (i64, Vec<String>) {
    let lfb0 = nodes[0].casper.finalize().await.expect("lfb node0");
    let (root0, cells0) = finalized_root(&nodes[0], &lfb0).await;
    let n0 = m_datum_count(&nodes[0], &root0).await;
    assert_eq!(
        n0, cells0,
        "SINGLE-VALUE-CELL: @\"m\" holds {} datums (expected {}) on node 0 at LFB #{}",
        n0, cells0, lfb0.body.state.block_number,
    );
    let mut fs0 = present_keys(&nodes[0], &root0, writes).await;
    fs0.sort();
    for (j, node) in nodes.iter().enumerate().skip(1) {
        let lfbj = node.casper.finalize().await.expect("lfb");
        let (rootj, cellsj) = finalized_root(node, &lfbj).await;
        let nj = m_datum_count(node, &rootj).await;
        assert_eq!(
            nj, cellsj,
            "SINGLE-VALUE-CELL: @\"m\" holds {} datums (expected {}) on node {} at LFB #{}",
            nj, cellsj, j, lfbj.body.state.block_number,
        );
        let (root0_on_j, _) = finalized_root(node, &lfb0).await;
        assert_eq!(
            root0_on_j, root0,
            "NODE-IDENTITY: node {} executed LFB #{} of node 0 to another root",
            j, lfb0.body.state.block_number,
        );
        let mut fsj = present_keys(node, &root0_on_j, writes).await;
        fsj.sort();
        assert_eq!(
            fsj, fs0,
            "NODE-IDENTITY: node {} finalized cell {:?} != node 0 {:?} at LFB #{}",
            j, fsj, fs0, lfb0.body.state.block_number,
        );
    }
    (lfb0.body.state.block_number, fs0)
}

// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the root that
// the node's engine executed for `lfb`, after the node wakes its engine until it has one
// (v6_network.rs wake_until), and the number of datums that the cell holds there: none at genesis,
// which comes before the block that creates the cell, and one at every later block.
async fn finalized_root(node: &TestNode, lfb: &BlockMessage) -> (prost::bytes::Bytes, usize) {
    let executed = |node: &TestNode| engine(node).executed(&lfb.block_hash).is_some();
    assert!(
        wake_until(std::slice::from_ref(node), 100, executed).await,
        "the engine executed no root for LFB #{}",
        lfb.body.state.block_number
    );
    let root = engine(node)
        .executed(&lfb.block_hash)
        .expect("the engine executed the block");
    let cells = usize::from(lfb.block_hash != node.genesis.block_hash);
    (root, cells)
}

/// Run `n_validators` concurrent distinct-key writers across `write_rounds` rounds,
/// then `drain_rounds` quiet rounds, and assert convergence + FS monotonicity.
///
/// `require_full_convergence` gates the TERMINAL "every key landed" assertion.
/// The per-round invariants that validate the finalized-floor merge — single-value
/// cell (keep-one collapsed), cross-node LFB + finalized-key identity (no fork),
/// and FS monotonicity (no finalized write ever lost) — are asserted EVERY round
/// regardless. Terminal full convergence additionally requires the keep-one
/// RECOVERY to drain every loser; under sustained single-cell N-writer overload
/// the loser backlog grows ~(N-1)/round while recovery drains ~1/round, so old
/// losers can expire (deploy_lifespan) before recovery — a capacity bound (A10)
/// orthogonal to the floor merge. The soak passes `false` to exercise the merge
/// over 400+ blocks without asserting that orthogonal recovery-throughput bound;
/// the graded gates pass `true`.
async fn run_convergence(
    n_validators: usize,
    write_rounds: usize,
    drain_rounds: usize,
    require_full_convergence: bool,
) {
    assert!((2..=3).contains(&n_validators));
    let ctx = TestContext::new(n_validators).await;
    let shard_id = ctx.genesis.genesis_block.shard_id.clone();

    let mut nodes =
        TestNode::create_network(ctx.genesis.clone(), n_validators, None, None, None, None)
            .await
            .expect("create_network");
    // Heartbeat/liveness like a production shard: a proposer with no user deploys
    // (its write recovered or already canonical) emits an empty CloseBlock block
    // instead of erroring NoNewDeploys, so the chain keeps advancing.
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let secs: Vec<PrivateKey> = (0..n_validators).map(signer_key).collect();

    // Initialize the single-value cell on node 0 and distribute.
    let init = construct_deploy::source_deploy_now_full(
        r#"@"m"!({})"#.to_string(),
        None,
        None,
        Some(construct_deploy::DEFAULT_SEC.clone()),
        None,
        Some(shard_id.clone()),
    )
    .expect("build init");
    // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
    // nodes[0].casper.deploy(init).expect("init deploy");
    nodes[0].deploy(init).expect("init deploy");
    let init_block = nodes[0].create_block_unsafe(&[]).await.expect("init block");
    for node in nodes.iter_mut().take(n_validators) {
        node.process_block(init_block.clone())
            .await
            .expect("process init");
    }

    let mut writes: Vec<(String, i64)> = Vec::new();
    // FS-monotonicity tracking: the set of finalized keys must never shrink.
    let mut prev_fs: Vec<String> = Vec::new();
    let mut fs_violation: Option<String> = None;

    let check_fs =
        |label: &str, fs_now: &[String], prev: &mut Vec<String>, violation: &mut Option<String>| {
            for k in prev.iter() {
                if !fs_now.contains(k) && violation.is_none() {
                    *violation = Some(format!(
                        "FS REGRESSED at {}: key {} was finalized then disappeared (fs_now={:?})",
                        label, k, fs_now
                    ));
                }
            }
            *prev = fs_now.to_vec();
        };

    // Write rounds: each validator writes a distinct key concurrently (siblings),
    // then node 0 proposes a merge.
    for round in 0..write_rounds {
        let mut sibling_blocks = Vec::new();
        for v in 0..n_validators {
            let key = format!("v{}_{}", v + 1, round);
            let val = (round * n_validators + v + 1) as i64;
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            let d = map_set_deploy(&key, val, &secs[v], &shard_id);
            println!(
                "WRITE-SIG key={} sig={}",
                key,
                hex::encode(&d.sig[..8.min(d.sig.len())])
            );
            // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
            // nodes[v].casper.deploy(d).expect("deploy write");
            nodes[v].deploy(d).expect("deploy write");
            writes.push((key.clone(), val));
            let blk = nodes[v]
                .create_block_unsafe(&[])
                .await
                .expect("propose sibling");
            let own = present_keys(&nodes[v], &blk.body.state.post_state_hash, &[(
                key.clone(),
                val,
            )])
            .await;
            println!(
                "MSTACK-SIBLING v{} key={} wrote_own_key_in_own_sibling={}",
                v + 1,
                key,
                own.contains(&key)
            );
            sibling_blocks.push(blk);
        }
        for blk in &sibling_blocks {
            for node in nodes.iter_mut().take(n_validators) {
                node.process_block(blk.clone()).await.ok();
            }
        }
        let marker =
            construct_deploy::basic_deploy_data(round as i32, None, Some(shard_id.clone()))
                .expect("marker");
        // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
        // nodes[0].casper.deploy(marker).expect("marker deploy");
        nodes[0].deploy(marker).expect("marker deploy");
        let merge = nodes[0]
            .create_block_unsafe(&[])
            .await
            .expect("merge block");
        for node in nodes.iter_mut().take(n_validators) {
            node.process_block(merge.clone()).await.ok();
        }
        let (lfb_num, fs) = finalized_keys_all_nodes(&nodes, &writes).await;
        let tip = present_keys(&nodes[0], &merge.body.state.post_state_hash, &writes).await;
        println!(
            "write {}: tip=#{} LFB=#{} tip_keys={:?} fs_keys={:?}",
            round, merge.body.state.block_number, lfb_num, tip, fs
        );
        check_fs(
            &format!("write {}", round),
            &fs,
            &mut prev_fs,
            &mut fs_violation,
        );
    }

    // Drain rounds: rotate the proposer so every owner re-proposes any keep-one loser.
    for extra in 0..drain_rounds {
        let proposer = extra % n_validators;
        let marker = construct_deploy::basic_deploy_data(
            (1000 + extra) as i32,
            None,
            Some(shard_id.clone()),
        )
        .expect("drain marker");
        // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
        // nodes[proposer].casper.deploy(marker).expect("drain deploy");
        nodes[proposer].deploy(marker).expect("drain deploy");
        if let Ok(blk) = nodes[proposer].create_block_unsafe(&[]).await {
            for node in nodes.iter_mut().take(n_validators) {
                node.process_block(blk.clone()).await.ok();
            }
            let (lfb_num, fs) = finalized_keys_all_nodes(&nodes, &writes).await;
            let tip = present_keys(&nodes[0], &blk.body.state.post_state_hash, &writes).await;
            println!(
                "drain {} (proposer v{}): tip=#{} LFB=#{} tip_keys={:?} fs_keys={:?}",
                extra,
                proposer + 1,
                blk.body.state.block_number,
                lfb_num,
                tip,
                fs
            );
            check_fs(
                &format!("drain {}", extra),
                &fs,
                &mut prev_fs,
                &mut fs_violation,
            );
        }
    }

    // Settle: node 0 proposes a final block; read the cell at its post-state.
    let final_marker = construct_deploy::basic_deploy_data(9999, None, Some(shard_id.clone()))
        .expect("final marker");
    // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
    // nodes[0].casper.deploy(final_marker).expect("final deploy");
    nodes[0].deploy(final_marker).expect("final deploy");
    let final_block = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("final block");
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // pre-state and the post-state of a protocol-6 block are the root that its proposer attests
    // (engine.rs `create_block`). Every node takes the final block, and the cell is read at the
    // post-root of its record, which the engines fix once a finalizing stake orders the block
    // (v6_network.rs records_of). Each write runs in a block of its own, on the root where the
    // block before it in the order settles, so no write waits for a recovery. It was:
    // git show 14b867d52:casper/tests/batch2/map_cell_convergence_spec.rs | sed -n '382,383p'
    for node in nodes.iter_mut().take(n_validators) {
        node.process_block(final_block.clone()).await.ok();
    }
    let final_record = records_of(&mut nodes, &final_block.block_hash)
        .await
        .remove(0);
    let final_keys = present_keys(&nodes[0], final_record.post_root(), &writes).await;
    let missing: Vec<&(String, i64)> = writes
        .iter()
        .filter(|(k, _)| !final_keys.contains(k))
        .collect();

    // FS monotonicity is fix-relevant (a finalized write must never be lost) and
    // is asserted unconditionally.
    assert!(
        fs_violation.is_none(),
        "FS monotonicity violated: {}",
        fs_violation.unwrap()
    );
    if require_full_convergence {
        assert!(
            missing.is_empty(),
            "convergence failed for {} validator(s): MISSING {} of {} keys: {:?}",
            n_validators,
            missing.len(),
            writes.len(),
            missing
        );
    } else if !missing.is_empty() {
        // Soak mode: under sustained single-cell overload the keep-one recovery
        // backlog outgrows the deploy-lifespan window, so some losers expire
        // before recovery (A10 capacity bound — orthogonal to the floor merge,
        // which held every per-round invariant across the whole run).
        println!(
            "SOAK: {} of {} keys unrecovered (expired under sustained overload; \
             orthogonal to the floor-merge fix — no fork, no finalized write-loss, \
             no Δ-backstop fired across the run)",
            missing.len(),
            writes.len()
        );
    }
}

async fn create_allow_empty(node: &mut TestNode) -> BlockCreatorResult {
    let snapshot = node.casper.get_snapshot().await.expect("snapshot");
    let validator = node.casper.get_validator().expect("validator");
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B, deletion-manifest.md section 1;
    // keystone ruling; review F3 (a) and F5): a node with the v6 engine builds with the engine, as
    // `TestNode::create_block` and proposer.rs do, and another node builds with dev's creator, as
    // dev and 3c5d4fe4c do. The branch's creator of offered blocks retires. It was:
    // git show 14b867d52:casper/tests/batch2/map_cell_convergence_spec.rs | sed -n '423,439p'
    let selection = casper::rust::blocks::proposer::proposer::DeploySelection::StandardAllowEmpty;
    let created = match node.casper.v6.clone() {
        Some(engine) => engine.create_block(&snapshot, &validator, selection).await,
        None => {
            block_creator::create(
                &snapshot,
                &validator,
                None,
                node.deploy_storage.clone(),
                node.rejected_deploy_buffer.clone(),
                &node.runtime_manager,
                &mut node.block_store,
                selection,
            )
            .await
        }
    };
    created.expect("block creation")
}

/// Deploy admission under an unresolved user frontier.
///
/// Original (pre-starvation-fix) semantics required strict single-leader
/// packaging of ALL ordinary deploys — which starved fresh deploy admission
/// on live shards (every non-leader returned NoNewDeploys until the leader's
/// work finalized). The corrected semantics serialize IN-SCOPE recovery /
/// re-proposal work through the deterministic inclusion leader (covered by
/// the `deploy_inclusion_leadership_gates_ordinary_selection` unit test)
/// while allowing each validator to admit its OWN fresh local deploys under
/// the bounded `fresh_admission_fallback` cap.
///
/// This test pins the refined invariant: fresh admission is disjoint (a
/// validator packages only the fresh deploys it received; nothing is
/// double-packaged) and the already-included frontier work is never
/// re-packaged by either proposer.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn unresolved_user_frontier_fresh_admission_is_bounded_and_disjoint() {
    let context = TestContext::new(2).await;
    let shard = context.genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network(context.genesis, 2, None, None, None, None)
        .await
        .expect("network");
    let first = map_set_deploy("leader-a", 1, &signer_key(0), &shard);
    let second = map_set_deploy("leader-b", 2, &signer_key(1), &shard);
    let frontier_sigs = [first.sig.clone(), second.sig.clone()];
    let block_a = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&first))
        .await
        .expect("first sibling");
    let block_b = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&second))
        .await
        .expect("second sibling");
    for node in &mut nodes {
        node.process_block(block_a.clone()).await.ok();
        node.process_block(block_b.clone()).await.ok();
    }
    let fresh_a = map_set_deploy("fresh-a", 3, &signer_key(0), &shard);
    let fresh_b = map_set_deploy("fresh-b", 4, &signer_key(1), &shard);
    // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
    // nodes[0].casper.deploy(fresh_a.clone()).expect("fresh a");
    nodes[0].deploy(fresh_a.clone()).expect("fresh a");
    // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
    // nodes[1].casper.deploy(fresh_b.clone()).expect("fresh b");
    nodes[1].deploy(fresh_b.clone()).expect("fresh b");
    let proposal_a = create_allow_empty(&mut nodes[0]).await;
    let proposal_b = create_allow_empty(&mut nodes[1]).await;

    let packaged_sigs = |result: &BlockCreatorResult| -> Vec<prost::bytes::Bytes> {
        match result {
            BlockCreatorResult::Created(block, ..) => block
                .body
                .deploys
                .iter()
                .map(|pd| pd.identity_bytes().to_vec().into())
                .collect(),
            _ => Vec::new(),
        }
    };
    let sigs_a = packaged_sigs(&proposal_a);
    let sigs_b = packaged_sigs(&proposal_b);

    // Disjointness: nothing is packaged by both proposers.
    for sig in &sigs_a {
        assert!(
            !sigs_b.contains(sig),
            "a deploy was double-packaged by both proposers"
        );
    }
    // Locality: each validator packages at most its own fresh deploy.
    assert!(
        sigs_a.iter().all(|sig| sig == &fresh_a.sig),
        "validator 0 packaged deploys it did not receive: {sigs_a:?}"
    );
    assert!(
        sigs_b.iter().all(|sig| sig == &fresh_b.sig),
        "validator 1 packaged deploys it did not receive: {sigs_b:?}"
    );
    // Frontier work already included in blocks A/B is never re-packaged.
    for sig in frontier_sigs.iter() {
        assert!(
            !sigs_a.contains(sig) && !sigs_b.contains(sig),
            "already-included frontier deploy was re-packaged"
        );
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn two_writers_converge() { run_convergence(2, 1, 7, true).await; }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn three_writers_converge() { run_convergence(3, 1, 21, true).await; }

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn three_writers_converge_under_load() { run_convergence(3, 3, 21, true).await; }

/// 400+-block regression soak for the finalized-floor multi-parent-merge fix
/// (H1 deterministic Δ backstop + H2 persisted frontier cache / warm up-walk +
/// H3 floor-bounded merge scope). At ~422 blocks (1 init + 100×4 + 20 drain +
/// 1 final) this runs an order of magnitude past
/// `three_writers_converge_under_load` (~35 blocks) and well past the OLD silent
/// `MERGE_SCOPE_TOO_LARGE` cliff (floor_distance 256 / scope 512).
///
/// Every merge round exercises the warm frontier up-walk (`incremental_frontier`)
/// against the persisted `frontier-index`. Two implicit assertions ride on the
/// existing harness: (1) a Δ-backstop `Err` would surface as a panic on
/// `create_block_unsafe(...).expect("merge block")`, so completion proves the
/// backstop never fired; (2) `finalized_keys_all_nodes` re-checks single-datum +
/// cross-node LFB identity every round, so the frontier cache staying transparent
/// (cold == warm, no fork) is enforced continuously — plus the terminal
/// convergence + FS-monotonicity asserts.
///
/// `#[ignore]` because it is a multi-minute soak, not a per-commit gate. Run:
///   cargo test -p casper --test mod -- --ignored finalized_floor_400_block_soak
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
#[ignore = "multi-minute 400+-block soak; run explicitly with --ignored"]
async fn finalized_floor_400_block_soak() { run_convergence(3, 100, 20, false).await; }
