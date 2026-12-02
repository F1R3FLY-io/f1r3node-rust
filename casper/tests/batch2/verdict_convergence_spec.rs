// Write-once terminal verdicts must agree across nodes and always land.
//
// Five defect classes from the hunt era, each pinned against the
// settled-verdict register (verdicts read floor facts and recorded
// construction pointers only — never a node's record row at evaluation
// time, whose arrival-order dependence froze contradictory write-once
// verdicts: specimen 87a5d970, one deploy Expired on one node and
// Finalized on four):
//
// 1. Record arrival order must not split terminal verdicts.
// 2. Evidence that can never canonicalize must not strand Pending forever.
// 3. A reinstatement transient must not freeze a premature verdict.
// 4. A terminal verdict must cohere with the canonical state it reports.
// 5. Depth below the tips is not evidence of loss.
use casper::rust::api::deploy_finalization_status::{self};
// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30; removals.tsv rows R9-R11):
// imports whose only users retire. Restore:
// sed -n '16,19p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__verdict_convergence_spec.rs
use prost::bytes::Bytes;
use serial_test::serial;

// Changed by DR-116 (gap G6): the recovery family runs on offered envelopes.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30; removals.tsv rows R9-R11):
// the helper `rejected_sigs`, whose only users retire. Restore:
// sed -n '29,36p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__verdict_convergence_spec.rs

fn short(sig: &Bytes) -> String { hex::encode(&sig[..8.min(sig.len())]) }

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30; removals.tsv rows R9-R11):
// `three_node_network`, whose only users retire, with its fix-P15 note. That note also records that the
// parameters in `three_node_network_with_bonds` were
// `GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(n_validators));` before fix P15.
// Restore:
// sed -n '40,46p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__verdict_convergence_spec.rs

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P15): the bonds that node
// 2 needs to finalize alone on protocol 6. The last finalized block of a protocol-6 node is its state
// floor, which moves only to a block whose execution validators with more than two thirds of the
// bonded stake attest (v6/core.rs `attested_position`). With the default bonds node 2 holds 5 of 9
// units; with these it holds 5 of 7, as window fix F28 set for the private-carrier test.
fn node_two_holds_two_thirds(
    validators: Vec<crypto::rust::public_key::PublicKey>,
) -> std::collections::HashMap<
    crypto::rust::public_key::PublicKey,
    shared::rust::token_amount::TokenAmount,
> {
    validators
        .into_iter()
        .enumerate()
        .map(|(index, validator)| match index {
            2 => (validator, 5u64.into()),
            _ => (validator, 1u64.into()),
        })
        .collect()
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P15; S5-C clippy finding of
// 2026-11-30, clippy::type_complexity): the bonds function of a test genesis, the parameter type of
// `GenesisBuilder::build_genesis_parameters_with_defaults`.
type BondsFunction = fn(
    Vec<crypto::rust::public_key::PublicKey>,
) -> std::collections::HashMap<
    crypto::rust::public_key::PublicKey,
    shared::rust::token_amount::TokenAmount,
>;

async fn three_node_network_with_bonds(
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P15; S5-C clippy
    // finding of 2026-11-30, clippy::type_complexity): the parameter names its type by the alias
    // above. It was:
    // bonds: Option<
    //     fn(
    //         Vec<crypto::rust::public_key::PublicKey>,
    //     ) -> std::collections::HashMap<
    //         crypto::rust::public_key::PublicKey,
    //         shared::rust::token_amount::TokenAmount,
    //     >,
    // >,
    bonds: Option<BondsFunction>,
) -> (Vec<TestNode>, String) {
    let n_validators = 3usize;
    let genesis_parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(bonds, Some(n_validators));
    // Changed by DR-116 (gap G6): an offered-funded genesis.
    // let genesis = GenesisBuilder::new()
    let genesis = GenesisBuilder::offered_v6()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    // A FINITE parent depth: the register's Expired/Failed bound derives
    // from `citability_horizon(max_parent_depth)`; under the i32::MAX
    // disabled sentinel those verdicts are never writable (bound = None →
    // Pending by design) and the landing asserts here would fail
    // vacuously.
    let mut nodes =
        TestNode::create_network_with_overrides(genesis, n_validators, ShardOverrides {
            max_parent_depth: Some(10),
            ..Default::default()
        })
        .await
        .expect("create_network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    (nodes, shard_id)
}

/// One node's current verdict for a sig, as the status API reports it.
fn verdict(node: &TestNode, sig: &Bytes) -> String {
    let dag = node
        .block_dag_storage
        .get_representation()
        .expect("dag representation");
    let status =
        deploy_finalization_status::resolve(&dag, &node.block_store, sig, None).expect("resolve");
    format!("{:?}", status.state)
}

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv row R9):
// `in_flight_rejection_must_not_split_terminal_verdicts` and its staging helper `stage_contest`, which
// needs the merge at M to reject one contender with a record. A protocol-6 block carries no rejection
// records (v6/validity.rs). Restore:
// sed -n '118,348p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__verdict_convergence_spec.rs

/// A deploy's verdict comes from state membership, not from its carrier's
/// spine position: a carrier merged only ever as a SECONDARY parent — no
/// spine passes through it — still lands Finalized on every node once the
/// floor covers the merge that applied its chain. This is the fact that
/// makes main-parent choice a pure fork-choice concern: no deploy needs
/// its carrier promoted onto the spine to finalize.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_deploy_finalizes_from_a_carrier_the_spine_never_holds() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P15): node 2 settles
    // alone, so it holds more than two thirds of the stake (`node_two_holds_two_thirds`). It was
    // `let (mut nodes, shard_id) = three_node_network().await;`.
    let (mut nodes, shard_id) =
        three_node_network_with_bonds(Some(node_two_holds_two_thirds)).await;

    // A settled common base.
    let base_marker = construct_deploy::basic_deploy_data(
        150,
        Some(construct_deploy::DEFAULT_SEC2.clone()),
        Some(shard_id.clone()),
    )
    .expect("base marker");
    let base = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&base_marker))
        .await
        .expect("base block");
    for i in [0usize, 2usize] {
        nodes[i]
            .process_block(base.clone())
            .await
            .expect("process base");
    }

    // The carrier B on nodes[0] — a child of the base. nodes[1] has NOT
    // seen it when it mints the sibling S, so B and S race at one height.
    let deploy = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::source_deploy_now_full(
            r#"@"offspine"!("x")"#.to_string(),
            None,
            None,
            Some(construct_deploy::DEFAULT_SEC.clone()),
            Some(0),
            Some(shard_id.clone()),
        )
        .expect("build off-spine deploy")
    };
    let sig: Bytes = deploy.sig.clone();
    let b_block = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .expect("carrier B");
    // Changed by DR-116 (gap G6): the sibling S carries no offer. Under bug
    // 11004 (the global cost-cursor lock) any two offered siblings conflict, so
    // a marker offer in S would reject B's deploy. The marker only filled S.
    // Restored by DR-119 (bug 11004): the DEFAULT_SEC and DEFAULT_SEC2 cohorts
    // share no cost-cursor lock, so S carries dev's marker again.
    let sibling_marker = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::basic_deploy_data(
            151,
            Some(construct_deploy::DEFAULT_SEC2.clone()),
            Some(shard_id.clone()),
        )
        .expect("sibling marker")
    };
    let s_block = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&sibling_marker))
        .await
        .expect("sibling S");
    // let s_block = nodes[1]
    //     .add_block_from_deploys(&[])
    //     .await
    //     .expect("sibling S");

    // Everyone learns both branches; the merge M is FORCED to spine
    // through S (parents[0]) with B on the secondary edge.
    nodes[1]
        .process_block(b_block.clone())
        .await
        .expect("nodes[1] processes B");
    for i in [0usize, 2usize] {
        nodes[i]
            .process_block(s_block.clone())
            .await
            .expect("process S");
    }
    nodes[2]
        .process_block(b_block.clone())
        .await
        .expect("nodes[2] processes B");
    let m_block =
        super::staging::mint_on_parents(&mut nodes[1], vec![s_block.clone(), b_block.clone()], "M")
            .await;
    for i in [0usize, 2usize] {
        nodes[i]
            .process_block(m_block.clone())
            .await
            .expect("process M");
    }

    // Settle rounds on M's spine until every node's verdict lands.
    let mut all_finalized = false;
    let mut last_tip = m_block.block_hash.clone();
    for round in 0..60i32 {
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P14): a
            // marker valid after block 0 expires after the deploy lifespan of 50, and the engine then
            // packages nothing, so node 2's empty block follows its own previous block, which
            // validate.rs's progress rule refuses (a protocol-6 block carries no heartbeat
            // close-block deploy). Each marker is valid after the highest block, so it is in the
            // window of node 2's next block (window fix F19). It was:
            // construct_deploy::basic_deploy_data(
            //     160 + round,
            //     Some(construct_deploy::DEFAULT_SEC2.clone()),
            //     Some(shard_id.clone()),
            // )
            // .expect("settle marker")
            construct_deploy::source_deploy_now(
                format!("@{}!({})", 160 + round, 160 + round),
                Some(construct_deploy::DEFAULT_SEC2.clone()),
                Some(crate::helper::v6_network::highest_block_number(&nodes)),
                Some(shard_id.clone()),
            )
            .expect("settle marker")
        };
        let b = nodes[2]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("settle proposal");
        last_tip = b.block_hash.clone();
        for (other, node) in nodes.iter_mut().enumerate() {
            if other != 2 {
                node.process_block(b.clone())
                    .await
                    .expect("settle delivery");
            }
        }
        // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P15, round 2): the
        // last finalized block of a protocol-6 node follows the execution that the validators attest
        // (v6/core.rs `attested_position`). After each round the engines execute the ordered blocks,
        // so node 2's next block attests that execution (v6_network::settle_round).
        crate::helper::v6_network::settle_round(&nodes).await;

        let sample: Vec<String> = nodes.iter().map(|n| verdict(n, &sig)).collect();
        assert!(
            sample.iter().all(|v| v == "Pending" || v == "Finalized"),
            "round {}: the off-spine carrier's deploy must never earn a \
             non-Finalized terminal — its chain was merge-applied; got {:?}",
            round,
            sample,
        );
        all_finalized = sample.iter().all(|v| v == "Finalized");
        if all_finalized {
            break;
        }
    }

    // The staging held: the spine never passed through B.
    let dag = nodes[1]
        .block_dag_storage
        .get_representation()
        .expect("dag representation");
    assert!(
        dag.is_in_main_chain(&s_block.block_hash, &last_tip)
            .expect("spine check S"),
        "staging: the settled spine must pass through the sibling S"
    );
    assert!(
        !dag.is_in_main_chain(&b_block.block_hash, &last_tip)
            .expect("spine check B"),
        "staging: no spine may pass through the carrier B"
    );
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P15, round 2): the
    // message also names each node's last finalized block number and M's number, which separates a
    // floor that has not passed M from a verdict that stays Pending above it. It was:
    // assert!(
    //     all_finalized,
    //     "the off-spine carrier's deploy must finalize on every node; got {:?}",
    //     nodes.iter().map(|n| verdict(n, &sig)).collect::<Vec<_>>(),
    // );
    let lfb_numbers: Vec<i64> = nodes
        .iter()
        .map(|node| {
            let dag = node
                .block_dag_storage
                .get_representation()
                .expect("dag representation");
            dag.block_number_unsafe(&dag.last_finalized_block())
                .expect("the LFB number reads")
        })
        .collect();
    assert!(
        all_finalized,
        "the off-spine carrier's deploy must finalize on every node; got {:?} (LFB numbers {:?}, \
         M is #{})",
        nodes.iter().map(|n| verdict(n, &sig)).collect::<Vec<_>>(),
        lfb_numbers,
        m_block.body.state.block_number,
    );
}

/// RED 2 class (85f52810 shape): a sig whose only evidence can never
/// become canonical must still reach SOME terminal verdict once every
/// horizon has passed — it must not strand Pending forever.
///
/// The owner proposes a carrier that is NEVER delivered and then stays
/// silent: the deploy exists in exactly one node's DAG, on a branch the
/// shard's floors never touch. Once the floor passes the contestability
/// bound (window end + citability horizon on a small-mpd shard), nothing
/// can ever apply or re-include the sig, and the owner's register must
/// write Expired — the one verdict a dead private branch can earn.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn private_carrier_must_not_strand_the_verdict_pending_forever() {
    let n_validators = 3usize;
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F28): the last
    // finalized block of a protocol-6 node is its state floor, which moves only to a block whose
    // execution validators with more than two thirds of the bonded stake attest (v6/core.rs
    // `attested_position`). Node 2 is the only node that proposes after the carrier, and with the
    // default bonds 1, 3 and 5 it holds 5 of 9 units, so no node's floor moves and the verdict stays
    // Pending. Node 2 holds 5 of 7 units here, and the nodes keep the roles of the test. It was:
    // GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(n_validators));
    fn node_two_finalizes(
        validators: Vec<crypto::rust::public_key::PublicKey>,
    ) -> std::collections::HashMap<
        crypto::rust::public_key::PublicKey,
        shared::rust::token_amount::TokenAmount,
    > {
        validators
            .into_iter()
            .enumerate()
            .map(|(index, validator)| match index {
                2 => (validator, 5u64.into()),
                _ => (validator, 1u64.into()),
            })
            .collect()
    }
    let genesis_parameters = GenesisBuilder::build_genesis_parameters_with_defaults(
        Some(node_two_finalizes),
        Some(n_validators),
    );
    // Changed by DR-116 (gap G6): an offered-funded genesis.
    // let genesis = GenesisBuilder::new()
    let genesis = GenesisBuilder::offered_v6()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes =
        TestNode::create_network_with_overrides(genesis, n_validators, ShardOverrides {
            max_parent_depth: Some(5),
            deploy_lifespan: Some(10),
            ..Default::default()
        })
        .await
        .expect("create_network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let private_deploy = construct_deploy::source_deploy_now_full(
        r#"@"stranded"!(1)"#.to_string(),
        None,
        None,
        Some(construct_deploy::DEFAULT_SEC.clone()),
        Some(0),
        Some(shard_id.clone()),
    )
    .expect("build private deploy");
    let private_sig: Bytes = private_deploy.sig.clone();
    nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&private_deploy))
        .await
        .expect("owner proposes the private carrier");

    // The shard advances without the carrier; the owner ingests every
    // round, so its register observes the floor passing the bound
    // (window_end 10 + horizon 5, small margins for floor lag).
    for round in 0..40i32 {
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F21): each
        // marker is valid after node 2's highest block, one below the DAG's `latest_block_number`,
        // which is the next block number. A marker valid after block 0 expires at
        // block 10 of this shard (deploy lifespan 10), node 2's block is then empty, and an empty
        // protocol-6 block is never the heartbeat block that validate.rs exempts, so the block,
        // whose only parent is node 2's own last block, fails its progress rule (InvalidParents).
        // It was:
        // let marker = {
        //     tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        //     construct_deploy::basic_deploy_data(
        //         700 + round,
        //         Some(construct_deploy::DEFAULT_SEC2.clone()),
        //         Some(shard_id.clone()),
        //     )
        //     .expect("horizon marker")
        // };
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            let valid_after = nodes[2]
                .block_dag_storage
                .get_representation()
                .expect("the DAG representation reads")
                .latest_block_number()
                - 1;
            construct_deploy::source_deploy_now(
                format!("@{}!({})", 700 + round, 700 + round),
                Some(construct_deploy::DEFAULT_SEC2.clone()),
                Some(valid_after),
                Some(shard_id.clone()),
            )
            .expect("horizon marker")
        };
        let b = nodes[2]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("horizon round");
        for (other, node) in nodes.iter_mut().enumerate() {
            if other != 2 {
                node.process_block(b.clone())
                    .await
                    .expect("horizon delivery");
            }
        }
        if verdict(&nodes[0], &private_sig) != "Pending" {
            break;
        }
    }
    assert_eq!(
        verdict(&nodes[0], &private_sig),
        "Expired",
        "stranded: the owner's register never terminalized {} although the \
         validity window is long closed and the carrier is long past the \
         citability horizon — nothing can ever apply it again",
        short(&private_sig),
    );
}

// Retired by the ca-canary merge of 2026-11-28 (the user's ruling of 2026-11-30, "Remove all 18"; removals.tsv rows R10-R11):
// `verdict_must_not_freeze_during_reinstatement_transient`, `terminal_verdict_must_cohere_with_canonical_state`
// and the helpers `string_datums` and `finish_race_assert`, whose only users retire. Both tests stage a
// merge that rejects one contender with a record, which a protocol-6 block does not carry
// (v6/validity.rs). Restore:
// sed -n '687,1073p' ~/.claude/plans/ca-merge-post-window-pre-removal/casper__tests__batch2__verdict_convergence_spec.rs

/// RED 3 (38237bb7 shape, regression guard if green): a deep, uncontested,
/// finalized win must report Finalized on every node and must NEVER be
/// Expired — depth below the tips is not evidence of loss.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn deep_uncontested_win_must_finalize_never_expire() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P15): node 2 drives
    // the chain alone, so it holds more than two thirds of the stake (`node_two_holds_two_thirds`). It
    // was `let (mut nodes, shard_id) = three_node_network().await;`.
    let (mut nodes, shard_id) =
        three_node_network_with_bonds(Some(node_two_holds_two_thirds)).await;

    let lone = construct_deploy::source_deploy_now_full(
        r#"@"deepwin"!("landed")"#.to_string(),
        None,
        None,
        Some(construct_deploy::DEFAULT_SEC.clone()),
        Some(0),
        Some(shard_id.clone()),
    )
    .expect("build lone deploy");
    let lone_sig: Bytes = lone.sig.clone();
    let w_block = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&lone))
        .await
        .expect("carrier block W");
    for i in [1usize, 2usize] {
        nodes[i]
            .process_block(w_block.clone())
            .await
            .expect("process W");
    }

    // Drive the chain deep past the carrier: the majority validator mints,
    // everyone ingests. At every observation point the verdict must never
    // read Expired, and it must reach Finalized on all nodes.
    for round in 0..100i32 {
        let marker = {
            tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
            // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P14): a
            // marker valid after block 0 expires after the deploy lifespan of 50, and the engine then
            // packages nothing, so node 2's empty block follows its own previous block, which
            // validate.rs's progress rule refuses (a protocol-6 block carries no heartbeat
            // close-block deploy). Each marker is valid after the highest block, so it is in the
            // window of node 2's next block (window fix F19). It was:
            // construct_deploy::basic_deploy_data(
            //     500 + round,
            //     Some(construct_deploy::DEFAULT_SEC2.clone()),
            //     Some(shard_id.clone()),
            // )
            // .expect("depth marker")
            construct_deploy::source_deploy_now(
                format!("@{}!({})", 500 + round, 500 + round),
                Some(construct_deploy::DEFAULT_SEC2.clone()),
                Some(crate::helper::v6_network::highest_block_number(&nodes)),
                Some(shard_id.clone()),
            )
            .expect("depth marker")
        };
        let b = nodes[2]
            .add_block_from_deploys(std::slice::from_ref(&marker))
            .await
            .expect("depth round");
        for (other, node) in nodes.iter_mut().enumerate() {
            if other != 2 {
                node.process_block(b.clone()).await.expect("depth delivery");
            }
        }
        for (i, node) in nodes.iter().enumerate() {
            let v = verdict(node, &lone_sig);
            assert_ne!(
                v, "Expired",
                "round {}: nodes[{}] expired a finalized uncontested win — \
                 depth below the tips treated as loss (38237bb7 class)",
                round, i,
            );
        }
        let all_finalized = nodes.iter().all(|n| verdict(n, &lone_sig) == "Finalized");
        if all_finalized && round > 40 {
            break;
        }
    }
    let final_verdicts: Vec<String> = nodes.iter().map(|n| verdict(n, &lone_sig)).collect();
    assert!(
        final_verdicts.iter().all(|v| v == "Finalized"),
        "a deep uncontested win must reach Finalized on every node; got {:?}",
        final_verdicts,
    );
}
