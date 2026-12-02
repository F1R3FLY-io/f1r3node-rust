// Issue #294 (B4): loss-aware adjudication end to end, proposer and
// validator alike.
//
// A cheap deploy meets a strictly costlier same-cell contender every round.
// Content ordering (cost first) rejects the cheap deploy deterministically —
// round after round, a fresh costlier contender arrives and the same deploy
// loses again, exactly the starvation the Heavy Pipeline observed. The fix
// under test: after the first loss, the deploy's kept rejection record is in
// the DAG every validator sees, its derived priority beats content ordering,
// and it lands. Every `process_block` here is also the validator half of the
// claim: a peer that recomputes a DIFFERENT rejection set refuses the block
// (`InvalidRejectedDeploy`), so cross-node acceptance proves the proposer and
// validators computed identical rejection sets from the same on-DAG data.

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30; removals.tsv rows R6-R7):
// imports whose only users retire, with the DR-116 note of the first. Restore:
// sed -n '15,19p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__loss_priority_spec.rs
use crypto::rust::private_key::PrivateKey;
// Changed by DR-116 (gap G6): unused after the port to offered envelopes.
// use crypto::rust::signatures::signed::Signed;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::Par;
// Changed by DR-116 (gap G6): unused after the port to offered envelopes.
// use models::rust::casper::protocol::casper_message::DeployData;
use serial_test::serial;

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30; removals.tsv rows R6-R7):
// an import whose only users retire. Restore:
// sed -n '29,29p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__loss_priority_spec.rs
// Changed by DR-116 (gap G6): the recovery family runs on offered envelopes.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

async fn build_genesis(n_validators: usize) -> GenesisContext {
    let genesis_parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(n_validators));
    // Changed by DR-116 (gap G6): an offered-funded genesis.
    // GenesisBuilder::new()
    GenesisBuilder::offered_v6()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .unwrap()
}

/// Cheap same-cell write: the content ordering's permanent loser.
// Changed by DR-116 (gap G6): the builder returns an offered deploy.
// fn cheap_write(key: &str, sec: &PrivateKey, shard_id: &str) -> Signed<DeployData> {
fn cheap_write(key: &str, sec: &PrivateKey, shard_id: &str) -> construct_deploy::OfferedDeploy {
    let rho = format!(r#"for (@m <- @"m") {{ @"m"!(m.set("{}", 1)) }}"#, key);
    construct_deploy::source_deploy_now_full(
        rho,
        None,
        None,
        Some(sec.clone()),
        None,
        Some(shard_id.to_string()),
    )
    .expect("build cheap write")
}

// Changed by DR-116 (gap G6): the native meter does not charge arithmetic.
// /// Strictly costlier same-cell write: extra arithmetic buys enough phlo cost
// /// that the content ordering (total cost first) always prefers it.
/// Strictly costlier same-cell write: two extra COMMs buy enough phlo cost
/// that the content ordering (total cost first) always prefers it.
// Changed by DR-116 (gap G6): the builder returns an offered deploy.
// fn costly_write(key: &str, val: i64, sec: &PrivateKey, shard_id: &str) -> Signed<DeployData> {
fn costly_write(
    key: &str,
    val: i64,
    sec: &PrivateKey,
    shard_id: &str,
) -> construct_deploy::OfferedDeploy {
    // Changed by DR-116 (gap G6): the native meter charges COMMs and bytes,
    // not arithmetic, so the costlier write adds two COMMs.
    // let rho = format!(
    //     r#"match ((1 + 2) * (3 + 4) + (5 * 6)) % 7 {{ _ => Nil }} |
    //        match ((7 + 8) * (9 + 10) + (11 * 12)) % 13 {{ _ => Nil }} |
    //        for (@m <- @"m") {{ @"m"!(m.set("{}", {})) }}"#,
    //     key, val
    // );
    let rho = format!(
        r#"match ((1 + 2) * (3 + 4) + (5 * 6)) % 7 {{ _ => Nil }} |
           match ((7 + 8) * (9 + 10) + (11 * 12)) % 13 {{ _ => Nil }} |
           new c in {{ c!(0) | for (_ <- c) {{ c!(1) | for (_ <- c) {{ Nil }} }} }} |
           for (@m <- @"m") {{ @"m"!(m.set("{}", {})) }}"#,
        key, val
    );
    construct_deploy::source_deploy_now_full(
        rho,
        None,
        None,
        Some(sec.clone()),
        None,
        Some(shard_id.to_string()),
    )
    .expect("build costly write")
}

fn par_to_i64(p: &Par) -> Option<i64> {
    p.exprs.first().and_then(|e| match &e.expr_instance {
        Some(ExprInstance::GInt(n)) => Some(*n),
        _ => None,
    })
}

/// True iff `key` is present in the cell at `state_hash`.
async fn key_landed(node: &TestNode, state_hash: &prost::bytes::Bytes, key: &str) -> bool {
    let term = format!(
        r#"new return in {{ for (@m <<- @"m") {{ return!(m.getOrElse("{}", -999)) }} }}"#,
        key
    );
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the same
    // arguments. The line was
    // `.play_exploratory_deploy(term, state_hash, None, node.adopted_policy(), Vec::new())`.
    match node
        .runtime_manager
        .play_exploratory_dry_run(term, state_hash, None, node.adopted_policy(), Vec::new())
        .await
    {
        Ok((res, _)) => res.first().and_then(par_to_i64) != Some(-999),
        Err(_) => false,
    }
}

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R7):
// `three_validator_neutral_base_applies_prior_loss_priority`, which checks that the first merge rejects
// the starved deploy and that a neutral base then applies the prior loss priority. As row R6. Restore:
// sed -n '129,334p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__loss_priority_spec.rs

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
#[ignore = "issue #294 expected RED base-bias sentinel: a fixed contender-owner proposer \
            keeps the retry structurally stale. Start C1 only if soak evidence shows \
            residual expiry."]
async fn repeatedly_rejected_deploy_gains_priority_and_lands() {
    let ctx = build_genesis(2).await;
    let shard_id = ctx.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network(ctx, 2, None, None, None, None)
        .await
        .expect("create_network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    let starved_sec = construct_deploy::DEFAULT_SEC.clone();
    // Changed by DR-116 (gap G6): one key signs the cell seed and its readers until gap G3.
    // Changed by G3 (DR-135): dev's signer returns, and the writer's purse
    // funds the read.
    // let contender_sec = construct_deploy::DEFAULT_SEC.clone();
    let contender_sec = construct_deploy::DEFAULT_SEC2.clone();

    // Initialize the single-value cell and distribute.
    let init = construct_deploy::source_deploy_now_full(
        r#"@"m"!({})"#.to_string(),
        None,
        None,
        Some(starved_sec.clone()),
        None,
        Some(shard_id.clone()),
    )
    .expect("build init");
    // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
    // nodes[0].casper.deploy(init).expect("init deploy");
    nodes[0].deploy(init).expect("init deploy");
    let init_block = nodes[0].create_block_unsafe(&[]).await.expect("init block");
    for node in nodes.iter_mut() {
        node.process_block(init_block.clone())
            .await
            .expect("process init");
    }

    // Round 1: the cheap write meets a costlier contender; the merge must
    // reject the cheap write on content order and record it.
    let starved = cheap_write("starved", &starved_sec, &shard_id);
    let starved_sig = starved.sig.clone();
    let sibling_starved = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&starved))
        .await
        .expect("starved sibling");
    let contender = costly_write("y1", 1, &contender_sec, &shard_id);
    let sibling_contender = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&contender))
        .await
        .expect("contender sibling");
    for node in nodes.iter_mut() {
        node.process_block(sibling_starved.clone())
            .await
            .expect("cross-add starved sibling");
        node.process_block(sibling_contender.clone())
            .await
            .expect("cross-add contender sibling");
    }
    let merge1 = nodes[0]
        .create_block_unsafe(&[])
        .await
        .expect("first merge block");
    for node in nodes.iter_mut() {
        node.process_block(merge1.clone())
            .await
            .expect("validators accept first merge");
    }
    assert!(
        merge1
            .body
            .rejected_deploys
            .iter()
            .any(|r| r.sig == starved_sig),
        "FIXTURE: round 1 must reject the cheap write on content order; \
         raise the contender's arithmetic cost if this fails"
    );

    // Contention rounds, in the racing shape the Heavy Pipeline observed:
    // the owner's retry and a FRESH costlier contender propose as SIBLINGS
    // (neither sees the other), and the NON-owner proposes the merge that
    // adjudicates them. On content order the retry loses every race; its
    // kept records must buy the priority to land before the rounds run out.
    let max_rounds = 16;
    let mut landed_round = None;
    for round in 2..=max_rounds {
        let contender = costly_write(
            &format!("y{}", round),
            round as i64,
            &contender_sec,
            &shard_id,
        );
        // Changed by DR-116 (gap G6): TestNode::deploy submits both deploy formats.
        // nodes[1].casper.deploy(contender).expect("contender deploy");
        nodes[1].deploy(contender).expect("contender deploy");
        let contender_block = nodes[1]
            .create_block_unsafe(&[])
            .await
            .expect("contender sibling");
        // The owner proposes WITHOUT seeing the contender's block: its retry
        // (when the gate opens) rides a genuine sibling.
        let owner_block = nodes[0]
            .create_block_unsafe(&[])
            .await
            .expect("owner sibling");
        for node in nodes.iter_mut() {
            node.process_block(contender_block.clone())
                .await
                .expect("validators accept contender sibling");
            node.process_block(owner_block.clone())
                .await
                .expect("validators accept owner sibling");
        }
        let merge = nodes[1]
            .create_block_unsafe(&[])
            .await
            .expect("merge block");
        for node in nodes.iter_mut() {
            node.process_block(merge.clone())
                .await
                .expect("validators accept merge block");
        }
        let retry_aboard = owner_block
            .body
            .deploys
            .iter()
            .any(|pd| pd.identity_bytes() == starved_sig.as_ref());
        let merge_rejected_starved = merge
            .body
            .rejected_deploys
            .iter()
            .any(|r| r.sig == starved_sig);
        let landed = key_landed(&nodes[1], &merge.body.state.post_state_hash, "starved").await;
        println!(
            "ROUND {}: retry_aboard_owner_block={} merge_rejected_starved={} merge_records={} landed={}",
            round,
            retry_aboard,
            merge_rejected_starved,
            merge.body.rejected_deploys.len(),
            landed
        );
        if landed {
            landed_round = Some(round);
            break;
        }
    }

    assert!(
        landed_round.is_some(),
        "starved deploy never landed in {} contention rounds: every merge \
         rejected it on content order and its recorded losses bought no priority",
        max_rounds
    );
}

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R6):
// `rotating_merge_proposers_land_repeatedly_rejected_deploy_before_expiry`, which checks that rotating
// merges reject the cheap write first and that the repeatedly rejected deploy then lands before expiry.
// Merge rejection and loss priority do not exist on protocol 6 (v6/validity.rs: a v6 block carries no
// merge results). Restore:
// sed -n '494,676p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__loss_priority_spec.rs
