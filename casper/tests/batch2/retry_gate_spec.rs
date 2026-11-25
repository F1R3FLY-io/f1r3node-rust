// Finality-gated recovery, end to end: a rejected deploy returns ONLY by
// fresh execution in a later block, gated on its rejection being settled in
// the block's frozen floor closure, with custody scoped to the owner.
//
// Ungated re-proposal regenerated same-sig sibling copies faster than merges
// could adjudicate them, pinning recovery below the first carrier and
// livelocking the shard under sustained contention. The gate
// (`FloorContext::retry_gate_open`) is a pure function of the block, so the
// proposer's deferral and every validator's `PrematureDeployRetry` verdict
// are the same computation on the same frozen inputs.
//
// Staging (three validators, default stakes {1, 3, 5}):
//   seed cell on nodes[1] -> contenders on nodes[0]/nodes[1] -> adjudicating
//   merge M on nodes[1] rejects one contender WITH a record. The loser's
//   carrier sender is the retry owner; the record is live (above every
//   floor) immediately after M.

use std::collections::{BTreeMap, HashMap};

use casper::rust::block_status::{BlockError, InvalidBlock};
use casper::rust::casper::{Casper, MultiParentCasper};
use casper::rust::finality::floor::{floor_of_block, Floor};
use casper::rust::finality::floor_context::FloorContext;
use casper::rust::safety::clique_oracle::FtThreshold;
// Changed by DR-116 (gap G6): the recovery family runs on offered envelopes.
// use casper::rust::util::{construct_deploy, proto_util};
use casper::rust::util::proto_util;
use casper::rust::util::rholang::interpreter_util;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, Justification,
};
use models::rust::validator::Validator;
use prost::bytes::Bytes;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::history::Either;
use serial_test::serial;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

fn rejected_sigs(block: &BlockMessage) -> Vec<Bytes> {
    block
        .body
        .rejected_deploys
        .iter()
        .map(|rd| rd.sig.clone())
        .collect()
}

fn short(sig: &Bytes) -> String { hex::encode(&sig[..8.min(sig.len())]) }

async fn three_node_network(deploy_lifespan: Option<i64>) -> (Vec<TestNode>, String) {
    let n_validators = 3usize;
    let genesis_parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(n_validators));
    // Changed by DR-116 (gap G6): an offered-funded genesis.
    // let genesis = GenesisBuilder::new()
    let genesis = GenesisBuilder::offered_v6()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = match deploy_lifespan {
        Some(lifespan) => {
            TestNode::create_network_with_overrides(genesis, n_validators, ShardOverrides {
                deploy_lifespan: Some(lifespan),
                ..Default::default()
            })
            .await
        }
        None => TestNode::create_network(genesis, n_validators, None, None, None, None).await,
    }
    .expect("create_network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    (nodes, shard_id)
}

/// Contest two deploys on a seeded single-value cell; the adjudicating
/// merge M (nodes[1]) rejects exactly one with a record. Returns
/// (nodes, shard_id, loser_sig, loser_owner_index, [carrier A, carrier B,
/// M] in causal order for delivery).
async fn stage_live_rejection(
    deploy_lifespan: Option<i64>,
) -> (Vec<TestNode>, String, Bytes, usize, Vec<BlockMessage>) {
    let (mut nodes, shard_id) = three_node_network(deploy_lifespan).await;

    let seed = construct_deploy::source_deploy_now_full(
        r#"@"gate_cell"!("s")"#.to_string(),
        None,
        None,
        // Changed by DR-116 (gap G6): one key signs the cell seed and its readers until gap G3.
        // Changed by G3 (DR-135): dev's signer returns, and the writer's purse
        // funds the read.
        // Some(construct_deploy::DEFAULT_SEC.clone()),
        Some(construct_deploy::DEFAULT_SEC2.clone()),
        Some(0),
        Some(shard_id.clone()),
    )
    .expect("build seed");
    let s_block = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&seed))
        .await
        .expect("seed block");
    nodes[0]
        .process_block(s_block.clone())
        .await
        .expect("nodes[0] processes seed");
    nodes[2]
        .process_block(s_block.clone())
        .await
        .expect("nodes[2] processes seed");

    let contender_a = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::source_deploy_now_full(
            r#"for (@v <- @"gate_cell") { @"gate_cell"!("a") }"#.to_string(),
            None,
            None,
            Some(construct_deploy::DEFAULT_SEC.clone()),
            Some(0),
            Some(shard_id.clone()),
        )
        .expect("build contender a")
    };
    let contender_b = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::source_deploy_now_full(
            r#"for (@v <- @"gate_cell") { @"gate_cell"!("b") }"#.to_string(),
            None,
            None,
            // Changed by DR-116 (gap G6): one key signs the cell seed and its readers until gap G3.
            // Changed by G3 (DR-135): dev's signer returns, and the writer's
            // purse funds the read.
            // Some(construct_deploy::DEFAULT_SEC.clone()),
            Some(
                crate::util::genesis_builder::EXTRA_GENESIS_VAULT_KEY_PAIRS[0]
                    .0
                    .clone(),
            ),
            None,
            Some(shard_id.clone()),
        )
        .expect("build contender b")
    };
    let a_sig: Bytes = contender_a.sig.clone();
    let b_sig: Bytes = contender_b.sig.clone();
    let a_block = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&contender_a))
        .await
        .expect("carrier A on nodes[0]");
    let b_block = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&contender_b))
        .await
        .expect("carrier B on nodes[1]");
    nodes[1]
        .process_block(a_block.clone())
        .await
        .expect("nodes[1] processes A");
    let m_block = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(
            &construct_deploy::basic_deploy_data(
                10,
                Some(construct_deploy::DEFAULT_SEC2.clone()),
                Some(shard_id.clone()),
            )
            .expect("m marker"),
        ))
        .await
        .expect("adjudicating merge M");
    let m_rejected = rejected_sigs(&m_block);
    let a_lost = m_rejected.contains(&a_sig);
    let b_lost = m_rejected.contains(&b_sig);
    assert!(
        a_lost ^ b_lost,
        "exactly one contender rejected at M (rejected: {:?})",
        m_rejected.iter().map(short).collect::<Vec<_>>(),
    );
    let (loser_sig, loser_owner) = if a_lost {
        (a_sig, 0usize)
    } else {
        (b_sig, 1usize)
    };

    (nodes, shard_id, loser_sig, loser_owner, vec![
        a_block, b_block, m_block,
    ])
}

/// Deliver `blocks` (causal order) to every node that lacks them, so M is
/// VALIDATED everywhere — a block parked on pending dependencies would
/// leave latest messages and the owner-scoped populate stale.
async fn deliver_everywhere(nodes: &mut [TestNode], blocks: &[BlockMessage]) {
    for node in nodes.iter_mut() {
        for b in blocks {
            if !node.contains(&b.block_hash) {
                node.process_block(b.clone())
                    .await
                    .expect("causal delivery");
            }
        }
    }
}

/// THE GATE, validity side: re-including a rejected sig while its kept
/// rejection is still live (above every floor) is `PrematureDeployRetry` on
/// every validator — and the proposer never mints such a block, so the
/// invalid shape is staged through the production checkpoint directly.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn premature_retry_is_rejected_by_every_validator() {
    let (mut nodes, shard_id, loser_sig, loser_owner, staged_blocks) =
        stage_live_rejection(None).await;

    // Everyone validates the contest and M (populate arms the owner's
    // buffer), then the owner attempts the retry IMMEDIATELY — the
    // rejection record sits in M, far above any floor. The proposer's own
    // create must DEFER: no block carrying the loser may be minted.
    deliver_everywhere(&mut nodes, &staged_blocks).await;
    let owner_attempt = nodes[loser_owner]
        .create_block(&[])
        .await
        .expect("owner attempts a proposal");
    if let casper::rust::blocks::proposer::propose_result::BlockCreatorResult::Created(block, ..) =
        &owner_attempt
    {
        assert!(
            !block
                .body
                .deploys
                .iter()
                .any(|pd| pd.identity_bytes() == loser_sig.as_ref()),
            "the proposer must defer a retry whose rejection is not settled \
             in its floor (gate closed); it minted the loser {} instead",
            short(&loser_sig),
        );
    }

    // Validity side: a block that DOES carry the premature retry is
    // rejected by every validator with the non-slashable verdict. No honest
    // proposer mints it (the deferral above), so it is assembled through
    // the production checkpoint directly — the same technique the
    // carrier-record spec uses for proposer-unreachable shapes.
    // Changed by DR-116 (gap G6): the owner's buffer holds the loser's
    // offered envelope.
    // let retry_holder = nodes[loser_owner]
    //     .rejected_deploy_buffer
    //     .lock()
    //     .expect("buffer lock")
    //     .read_all()
    //     .expect("buffer read");
    // let retry_deploy = retry_holder
    //     .into_iter()
    //     .find(|d| d.sig == loser_sig)
    //     .expect("owner's buffer must hold the loser (owner-scoped populate)");
    let retry_holder = nodes[loser_owner]
        .rejected_deploy_buffer
        .lock()
        .expect("buffer lock")
        .read_all_envelopes(models::rust::cost_protocol_limits::offered_funded_v6_limits().envelope)
        .expect("buffer read");
    let retry_deploy = retry_holder
        .into_iter()
        .find(|envelope| envelope.identity().as_bytes() == loser_sig.as_ref())
        .expect("owner's buffer must hold the loser (owner-scoped populate)");
    let snapshot = nodes[loser_owner]
        .casper
        .get_snapshot()
        .await
        .expect("owner snapshot");
    let validator_identity = nodes[loser_owner]
        .validator_id_opt
        .clone()
        .expect("owner validator identity");
    let runtime_manager = nodes[loser_owner].runtime_manager.clone();
    let next_block_num = snapshot.max_block_num + 1;
    let next_seq_num = snapshot
        .max_seq_nums
        .get(&validator_identity.public_key.bytes)
        .map(|seq| *seq as i32 + 1)
        .unwrap_or(1);
    let now_millis = snapshot
        .parents
        .iter()
        .map(|p| p.header.timestamp)
        .max()
        .expect("parents have timestamps")
        + 1;
    let block_data = BlockData {
        time_stamp: now_millis,
        block_number: next_block_num,
        sender: validator_identity.public_key.clone(),
        seq_num: next_seq_num,
    };
    // Changed by DR-116 (gap G6): the retry is an offered envelope, staged
    // through the offered checkpoint with the owner's adopted policy.
    // let checkpoint = interpreter_util::compute_deploys_checkpoint(
    //     &mut nodes[loser_owner].block_store,
    //     snapshot.parents.clone(),
    //     vec![retry_deploy],
    //     Vec::new(),
    //     &snapshot,
    //     &runtime_manager,
    //     block_data,
    let adopted_casper = nodes[loser_owner].casper.clone();
    let checkpoint = interpreter_util::compute_deploys_checkpoint_envelopes(
        &mut nodes[loser_owner].block_store,
        snapshot.parents.clone(),
        vec![
            block_storage::rust::deploy::key_value_deploy_storage::PendingDeployCandidate::Envelope(
                retry_deploy,
            ),
        ],
        Vec::new(),
        &snapshot,
        &runtime_manager,
        adopted_casper.adopted_resource_policy.as_ref(),
        block_data,
        HashMap::new(),
        None,
        None,
        None,
    )
    .await
    .expect("checkpoint carrying the premature retry");
    let body = Body {
        state: F1r3flyState {
            pre_state_hash: checkpoint.pre_state_hash,
            post_state_hash: checkpoint.post_state_hash,
            bonds: checkpoint.bonds,
            block_number: next_block_num,
        },
        // Changed by DR-116 (gap G6): the envelope checkpoint already holds
        // processed user deploys.
        // deploys: checkpoint.deploys.into_iter().map(Into::into).collect(),
        deploys: checkpoint.deploys,
        rejected_deploys: checkpoint.rejected_deploys,
        system_deploys: checkpoint.system_deploys,
        extra_bytes: Bytes::new(),
        applied_from_scope: checkpoint.applied_from_scope,
        merge_base: checkpoint.merge_base.unwrap_or_default(),
    };
    let header = Header {
        parents_hash_list: snapshot
            .parents
            .iter()
            .map(|p| p.block_hash.clone())
            .collect(),
        timestamp: now_millis,
        // Changed by DR-116 (gap G6): the block carries the genesis version.
        // version: 1,
        version: nodes[loser_owner].genesis.header.version,
        extra_bytes: Bytes::new(),
        chain_id: snapshot.chain_id.clone(),
    };
    let justifications: Vec<Justification> = snapshot.justifications.iter().cloned().collect();
    let unsigned = proto_util::unsigned_block_proto(
        body,
        header,
        justifications,
        shard_id.clone(),
        Some(next_seq_num),
    );
    let premature_block = validator_identity.sign_block(&unsigned);

    let verdict = nodes[2]
        .process_block(premature_block)
        .await
        .expect("nodes[2] processes the premature retry");
    assert_eq!(
        verdict,
        Either::Left(BlockError::Invalid(InvalidBlock::PrematureDeployRetry)),
        "re-inclusion against a live contest must be PrematureDeployRetry \
         (non-slashable) on every validator",
    );
}

/// THE GATE, green side: once the floor covers the rejection record, the
/// owner's own create re-proposes the loser and the block validates
/// everywhere — recovery is one finalization latency behind adjudication,
/// owner-scoped.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn settled_rejection_opens_the_gate_and_the_owner_retries() {
    let (mut nodes, shard_id, loser_sig, loser_owner, staged_blocks) =
        stage_live_rejection(None).await;
    let m_block = staged_blocks.last().expect("staged M").clone();
    let m_height = m_block.body.state.block_number;

    // Owner-scoped custody: the owner's buffer holds the loser after
    // validating M; the non-owner live validator's does not.
    deliver_everywhere(&mut nodes, &staged_blocks).await;
    let non_owner = if loser_owner == 0 { 1 } else { 0 };
    assert!(
        nodes[loser_owner]
            .rejected_deploy_buffer
            .lock()
            .expect("buffer lock")
            .contains_sig(&loser_sig)
            .expect("contains_sig"),
        "the owner (sender of the rejected copy's carrier) buffers the retry",
    );
    assert!(
        !nodes[non_owner]
            .rejected_deploy_buffer
            .lock()
            .expect("buffer lock")
            .contains_sig(&loser_sig)
            .expect("contains_sig"),
        "a non-owner validator must not buffer a foreign deploy's retry",
    );

    // Settle: nodes[2] (5/9 stake, self-witnessing majority) advances the
    // floor over M, delivering every round to all.
    let mut gate_open_tip: Option<BlockMessage> = None;
    for round in 0..30i32 {
        let b = nodes[2]
            .add_block_from_deploys(std::slice::from_ref(
                &construct_deploy::basic_deploy_data(
                    100 + round,
                    Some(construct_deploy::DEFAULT_SEC2.clone()),
                    Some(shard_id.clone()),
                )
                .expect("settle marker"),
            ))
            .await
            .expect("settle round");
        for (other, node) in nodes.iter_mut().enumerate() {
            if other != 2 {
                node.process_block(b.clone())
                    .await
                    .expect("settle delivery");
            }
        }
        let dag = nodes[loser_owner].casper.block_dag().await.expect("dag");
        let floor = floor_of_block(
            &dag,
            &nodes[loser_owner].block_store,
            &b.block_hash,
            FtThreshold::from_f32_lossy(0.0),
        )
        .await
        .expect("floor_of_block");
        let covered = floor.hash == m_block.block_hash
            || (floor.block_number >= m_height
                && dag
                    .is_dag_ancestor(&m_block.block_hash, &floor.hash)
                    .expect("ancestor query"));
        if covered {
            gate_open_tip = Some(b);
            break;
        }
    }
    assert!(
        gate_open_tip.is_some(),
        "staging precondition: the floor must come to cover the record \
         within the settle rounds",
    );

    // The owner's own create now re-proposes the loser, and the block
    // validates on the other nodes.
    let retried = nodes[loser_owner]
        .create_block_unsafe(&[])
        .await
        .expect("owner retries through its own create");
    assert!(
        retried
            .body
            .deploys
            .iter()
            .any(|pd| pd.identity_bytes() == loser_sig.as_ref()),
        "with the rejection settled in the floor, the owner's create must \
         re-propose the loser (body sigs: {:?})",
        retried
            .body
            .deploys
            .iter()
            .map(|pd| short(&pd.identity_bytes().to_vec().into()))
            .collect::<Vec<_>>(),
    );
    for (i, node) in nodes.iter_mut().enumerate() {
        if i != loser_owner {
            let verdict = node
                .process_block(retried.clone())
                .await
                .expect("validator processes the gated retry");
            assert!(
                matches!(
                    verdict,
                    Either::Right(casper::rust::block_status::ValidBlock::Valid)
                ),
                "a gate-open retry must validate everywhere; nodes[{}] said {:?}",
                i,
                verdict,
            );
        }
    }
}

/// The floor `node` derives for `block` from the block's own justifications,
/// as validation does.
async fn validation_floor(node: &TestNode, block: &BlockMessage) -> Floor {
    let snapshot = node.casper.get_snapshot().await.expect("snapshot");
    let latest_messages: BTreeMap<Validator, BlockHash> = block
        .justifications
        .iter()
        .map(|j| (j.validator.clone(), j.latest_block_hash.clone()))
        .collect();
    FloorContext::derive(
        &snapshot.dag,
        &node.block_store,
        &block.header.parents_hash_list,
        &latest_messages,
        FtThreshold::from_ppm(
            snapshot
                .on_chain_state
                .shard_conf
                .fault_tolerance_threshold_ppm,
        ),
    )
    .await
    .expect("floor derivation")
    .floor
}

/// THE GATE under floor lag: the floor settles the rejection record and then
/// stalls while a minority validator carries the tip more than a lifespan
/// past it. The retry is still live on the floor clock and its record is
/// settled, so the owner re-proposes it and every validator accepts it.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_settled_rejection_below_the_tip_window_opens_the_gate_while_the_floor_lags() {
    const LIFESPAN: i64 = 8;
    let (mut nodes, _shard_id, loser_sig, loser_owner, staged_blocks) =
        stage_live_rejection(Some(LIFESPAN)).await;
    let m_block = staged_blocks.last().expect("staged M").clone();
    let m_height = m_block.body.state.block_number;
    deliver_everywhere(&mut nodes, &staged_blocks).await;

    let mut settled = false;
    for _ in 0..30 {
        let b = nodes[2]
            .add_block_from_deploys(&[])
            .await
            .expect("settle round");
        for (other, node) in nodes.iter_mut().enumerate() {
            if other != 2 {
                node.process_block(b.clone())
                    .await
                    .expect("settle delivery");
            }
        }
        let dag = nodes[loser_owner].casper.block_dag().await.expect("dag");
        let floor = floor_of_block(
            &dag,
            &nodes[loser_owner].block_store,
            &b.block_hash,
            FtThreshold::from_f32_lossy(0.0),
        )
        .await
        .expect("floor_of_block");
        if floor.hash == m_block.block_hash
            || (floor.block_number >= m_height
                && dag
                    .is_dag_ancestor(&m_block.block_hash, &floor.hash)
                    .expect("ancestor query"))
        {
            settled = true;
            break;
        }
    }
    assert!(settled, "staging: the floor must come to cover the record");

    let minority = if loser_owner == 0 { 1 } else { 0 };
    let mut lag_blocks = Vec::new();
    loop {
        let tip = nodes[minority]
            .casper
            .get_snapshot()
            .await
            .expect("snapshot")
            .max_block_num;
        if tip >= m_height + LIFESPAN {
            break;
        }
        let b = nodes[minority]
            .add_block_from_deploys(&[])
            .await
            .expect("lag round");
        nodes[loser_owner]
            .process_block(b.clone())
            .await
            .expect("lag delivery");
        lag_blocks.push(b);
    }

    let retried = nodes[loser_owner]
        .create_block_unsafe(&[])
        .await
        .expect("owner proposes");
    let floor = validation_floor(&nodes[loser_owner], &retried).await;
    let block_number = retried.body.state.block_number;
    let dag = nodes[loser_owner].casper.block_dag().await.expect("dag");
    assert!(
        floor.hash == m_block.block_hash
            || dag
                .is_dag_ancestor(&m_block.block_hash, &floor.hash)
                .expect("ancestor query"),
        "geometry: the record at {m_height} must be settled in the floor at {}",
        floor.block_number
    );
    assert!(
        floor.block_number - LIFESPAN < 0,
        "geometry: the retry (valid after 0) must be live at floor {} (lifespan {LIFESPAN})",
        floor.block_number
    );
    assert!(
        m_height < block_number - LIFESPAN,
        "geometry: the record at {m_height} must lie below the tip window of block {block_number}"
    );

    assert!(
        retried
            .body
            .deploys
            .iter()
            // Changed by the dev merge of 2026-11-18 (DR-138): a processed deploy is
            // either format, and its identity is the offered deploy id (DR-134).
            // .any(|pd| pd.deploy.sig == loser_sig),
            .any(|pd| pd.identity_bytes() == loser_sig.as_ref()),
        "a settled, floor-live retry must be re-proposed by its owner (floor {}, block {}, \
         record {})",
        floor.block_number,
        block_number,
        m_height
    );
    for b in &lag_blocks {
        if !nodes[2].contains(&b.block_hash) {
            nodes[2]
                .process_block(b.clone())
                .await
                .expect("lag delivery to nodes[2]");
        }
    }
    for (i, node) in nodes.iter_mut().enumerate() {
        if i != loser_owner {
            let verdict = node
                .process_block(retried.clone())
                .await
                .expect("validator processes the retry");
            assert!(
                matches!(
                    verdict,
                    Either::Right(casper::rust::block_status::ValidBlock::Valid)
                ),
                "nodes[{i}] must accept the retry; it said {verdict:?}",
            );
        }
    }
}
