// Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): the proposer's deploy-pool
// copy is released when the finalizer writes the deploy's terminal verdict. On protocol 6 the
// register writes Finalized on the cycle whose LFB reaches the position of the first Included
// status of the envelope, because the engine executed every position up to the LFB and validators
// attest it. So the carrier's own finality releases the copy, while the carrier can still be above
// the floor of the LFB, and inclusion alone does not release it. The lines were:
// // The proposer's deploy-pool copy is released when the finalizer writes the
// // deploy's terminal verdict, which happens on the advance that puts the
// // carrier's effect on the state lineage of the adopted LFB's floor. Neither
// // inclusion nor the carrier's own finality releases it: a co-finalized
// // sibling can still win the merge above both.

// Added by the ca-canary merge of 2026-12-01 (DR-142, decision 1): the state of the verdict that
// releases the pool copy.
use block_storage::rust::dag::deploy_lifecycle_types::TerminalState;
use casper::rust::finality::floor::floor_of_block;
use casper::rust::safety::clique_oracle::FtThreshold;
use prost::bytes::Bytes;
use serial_test::serial;

// Changed by DR-116 (gap G6): the recovery family runs on offered envelopes.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

/// The threshold `TestNode` builds its shard conf with; the floor is a
/// function of it, so the test must derive the floor with the same value the
/// nodes used.
fn test_ftt() -> FtThreshold { FtThreshold::from_ppm(100_000) }

fn pool_holds(node: &TestNode, sig: &Bytes) -> bool {
    // Changed by DR-116 (gap G6): the identity lookup covers both deploy formats.
    // node.deploy_storage
    //     .lock()
    //     .read_all()
    //     .expect("read deploy pool")
    //     .iter()
    //     .any(|d| d.sig == *sig)
    node.deploy_storage
        .contains_sig(sig)
        .expect("read deploy pool")
}

async fn network_with_carrier(cell: &str) -> (Vec<TestNode>, construct_deploy::OfferedDeploy) {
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

    let mut nodes = TestNode::create_network(genesis, n_validators, None, None, None, None)
        .await
        .expect("create_network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }

    let deploy = construct_deploy::source_deploy_now_full(
        format!(r#"@"{cell}"!(1)"#),
        None,
        None,
        Some(construct_deploy::DEFAULT_SEC.clone()),
        Some(0),
        Some(shard_id),
    )
    .expect("build carrier deploy");

    let carrier = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&deploy))
        .await
        .expect("validator 1 proposes the carrier");
    for node in nodes.iter_mut().skip(1) {
        node.process_block(carrier.clone())
            .await
            .expect("deliver the carrier");
    }
    (nodes, deploy)
}

/// Advance one proposal at a time and stop at the first finalizer cycle that
/// leaves the carrier finalized and, when `until_covered`, also covered by the
/// floor of the LFB. Returns whether that floor covered the carrier at that
/// moment.
async fn finalize_until_carrier_is_finalized(
    nodes: &mut [TestNode],
    deploy_sig: &Bytes,
    until_covered: bool,
) -> bool {
    for _ in 0..16 {
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P14): validate.rs's
        // progress rule refuses an empty block whose parents are all ancestors of its sender's
        // previous block, and a protocol-6 block carries no heartbeat close-block deploy, so node 0
        // could not follow its own carrier. The node that proposed least recently proposes each
        // empty block (v6_network::least_recent_proposer), so its parents hold a block that its own
        // previous block does not reach, also across calls. It was
        // `for proposer in 0..nodes.len() {`.
        for _ in 0..nodes.len() {
            let proposer = crate::helper::v6_network::least_recent_proposer(nodes);
            let block = nodes[proposer]
                .add_block_from_deploys(&[])
                .await
                .expect("empty proposal");
            for (i, node) in nodes.iter_mut().enumerate() {
                if i != proposer {
                    node.process_block(block.clone())
                        .await
                        .expect("deliver empty proposal");
                }
            }
            let lfb = nodes[0].casper.finalize().await.expect("finalizer cycle");
            let dag = nodes[0]
                .block_dag_storage
                .get_representation()
                .expect("dag representation");
            let carrier_hash = dag
                .deploy_canonical_appearance(deploy_sig)
                .expect("appearance")
                .expect("the carrier is indexed");
            if dag.is_finalized(&carrier_hash).unwrap() {
                let floor =
                    floor_of_block(&dag, &nodes[0].block_store, &lfb.block_hash, test_ftt())
                        .await
                        .expect("floor of the LFB");
                let covered = carrier_hash == floor.hash
                    || dag
                        .is_dag_ancestor(&carrier_hash, &floor.hash)
                        .expect("ancestry");
                if covered || !until_covered {
                    return covered;
                }
            }
        }
    }
    panic!(
        "fixture precondition: the carrier must reach finality within the driven \
         rounds, or this test is not observing the window it is about"
    );
}

// Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): on protocol 6 the cycle that
// finalizes the carrier writes its Finalized verdict and releases the pool copy, while the carrier
// is still above the floor of the LFB, so the new name says what the test checks. It was
// `async fn a_finalized_carrier_keeps_its_pool_copy_until_the_floor_covers_it() {`.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_finalized_carrier_releases_its_pool_copy_before_the_floor_covers_it() {
    let (mut nodes, deploy) = network_with_carrier("fe_cell").await;
    let sig: Bytes = deploy.sig.clone();

    assert!(
        pool_holds(&nodes[0], &sig),
        "inclusion alone must not release the pool copy: the owner keeps it \
         until the deploy has a terminal verdict",
    );

    let floor_covers_carrier = finalize_until_carrier_is_finalized(&mut nodes, &sig, false).await;
    assert!(
        !floor_covers_carrier,
        "fixture precondition: the carrier must still be ABOVE the floor when \
         it first finalizes — that is the window this test is about",
    );
    // Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): in this window the LFB
    // covers the carrier, so its position is at or above the position of the first Included status
    // of the envelope. The cycle wrote the Finalized verdict (deploy_lifecycle.rs `status_answer`),
    // and `release_settled` removed the pool copy in the same cycle. It was:
    // assert!(
    //     pool_holds(&nodes[0], &sig),
    //     "a finalized carrier above the floor has no verdict yet, so its pool \
    //      copy stays",
    // );
    let verdict = nodes[0]
        .block_dag_storage
        .get_representation()
        .expect("dag representation")
        .deploy_terminal(&sig)
        .expect("verdict read")
        .map(|record| record.state);
    assert_eq!(
        verdict,
        Some(TerminalState::Finalized),
        "the cycle whose LFB first covers the carrier writes the Finalized \
         verdict, although the floor is still below the carrier",
    );
    assert!(
        !pool_holds(&nodes[0], &sig),
        "the Finalized verdict releases the pool copy of a carrier that is \
         still above the floor",
    );

    finalize_until_carrier_is_finalized(&mut nodes, &sig, true).await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-142, decision 1): the copy was released when
    // the LFB first covered the carrier, and it stays released after the floor covers the carrier.
    // The message was:
    // "the cycle whose LFB floor covers the carrier writes the verdict and \
    //  releases the pool copy",
    assert!(
        !pool_holds(&nodes[0], &sig),
        "the pool copy stays released after the floor of the LFB covers the \
         carrier",
    );
}

/// The release keeps no state: a pool copy that outlived its verdict (a
/// failed removal, or a crash between the verdict write and the release) is
/// removed by the next cycle, even one that does not advance the LFB.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_pool_copy_left_behind_its_verdict_is_released_by_the_next_cycle() {
    let (mut nodes, deploy) = network_with_carrier("fe_cell2").await;
    let sig: Bytes = deploy.sig.clone();

    finalize_until_carrier_is_finalized(&mut nodes, &sig, true).await;
    assert!(
        !pool_holds(&nodes[0], &sig),
        "fixture precondition: released"
    );

    nodes[0]
        .deploy_storage
        .add_envelope_if_absent(&deploy.envelope)
        .expect("leave a copy behind");
    assert!(pool_holds(&nodes[0], &sig));

    nodes[0].casper.finalize().await.expect("finalizer cycle");
    assert!(
        !pool_holds(&nodes[0], &sig),
        "the next cycle must release a copy whose sig already has a terminal verdict"
    );
}
