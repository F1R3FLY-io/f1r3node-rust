// See casper/src/test/scala/coop/rchain/casper/api/BondedStatusAPITest.scala

use std::collections::HashMap;
use std::sync::Arc;

use block_storage::rust::dag::block_dag_key_value_storage::InsertMode;
use casper::rust::api::block_api::BlockAPI;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::engine_with_casper::EngineWithCasper;
use casper::rust::util::construct_deploy::{DEFAULT_PUB, DEFAULT_SEC};
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signatures_alg::SignaturesAlg;
use models::rust::block_implicits::get_random_block;
use shared::rust::store::key_value_store::KvStoreError;

use crate::helper::bonding_util;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext, DEFAULT_VALIDATOR_KEY_PAIRS};

struct TestContext {
    genesis: GenesisContext,
}

impl TestContext {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P24): the
    // constructor takes the epoch length, so that the newly-bonded test can use a longer epoch (see
    // that test). The other tests keep epoch length 4. It was `async fn new() -> Self {`.
    async fn new() -> Self { Self::with_epoch_length(4).await }

    async fn with_epoch_length(epoch_length: i32) -> Self {
        // Scala: buildGenesisParameters(
        //   defaultValidatorKeyPairs.take(3) :+ ConstructDeploy.defaultKeyPair,
        //   createBonds(defaultValidatorPks.take(3))
        // )
        // This means:
        // - First 3 validators: random keys from defaultValidatorKeyPairs (bonded)
        // - 4th validator (n4): ConstructDeploy.defaultKeyPair = (DEFAULT_SEC, DEFAULT_PUB)
        //   This matches genesisVaults[0] which has 9,000,000 REV, allowing n4 to pay for bonding

        let validator_key_pairs = vec![
            DEFAULT_VALIDATOR_KEY_PAIRS[0].clone(),
            DEFAULT_VALIDATOR_KEY_PAIRS[1].clone(),
            DEFAULT_VALIDATOR_KEY_PAIRS[2].clone(),
            (DEFAULT_SEC.clone(), DEFAULT_PUB.clone()), // n4 uses DEFAULT keypair to match genesisVaults[0]
        ];

        // Extract public keys for bonds
        let validator_pks: Vec<PublicKey> = validator_key_pairs
            .iter()
            .map(|(_, pk)| pk.clone())
            .collect();

        // Create bonds for first 3 validators only (n4 is unbonded)
        let bonds: HashMap<PublicKey, shared::rust::token_amount::TokenAmount> = validator_pks
            .iter()
            .take(3)
            .enumerate()
            .map(|(i, pk)| (pk.clone(), 2 * i as u64 + 1))
            .map(|(key, stake)| (key, stake.into()))
            .collect();

        let mut parameters = GenesisBuilder::build_genesis_parameters(validator_key_pairs, &bonds);
        // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P24). It was
        // `parameters.2.proof_of_stake.epoch_length = 4;`.
        parameters.2.proof_of_stake.epoch_length = epoch_length;
        let genesis = GenesisBuilder::new()
            .build_genesis_with_parameters(Some(parameters))
            .await
            .expect("Failed to build genesis");

        Self { genesis }
    }
}

/// Creates an EngineCell with EngineWithCasper from a TestNode's casper instance
/// Scala equivalent:
///   val engine = new EngineWithCasper[Task](node.casperEff)
///   Cell.mvarCell[Task, Engine[Task]](engine).flatMap { implicit engineCell => ... }
async fn bonded_status(public_key: &PublicKey, node: &TestNode) -> bool {
    // Create engine and engine_cell (Scala lines 40-41)
    let engine = EngineWithCasper::new(node.casper.clone());
    let engine_cell = EngineCell::init();
    engine_cell.set(Arc::new(engine)).await;

    let public_key_bytes = public_key.bytes.to_vec();
    BlockAPI::bond_status(&engine_cell, &public_key_bytes)
        .await
        .expect("bondStatus should not fail")
}

// Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P24): one line of the
// newly-bonded test's trace. It gives the node's last finalized block, the block that it attests
// (its state hashes are that block's execution on protocol 6), and whether `bond_status` and the
// committee of the last finalized block hold n4.
async fn finalized_view(node: &TestNode, n4_pk: &PublicKey, round: i32) -> String {
    let lfb_hash = node
        .block_dag_storage
        .get_representation()
        .expect("the DAG representation reads")
        .last_finalized_block();
    let lfb = node
        .block_store
        .get(&lfb_hash)
        .expect("the block store reads")
        .expect("the last finalized block is stored");
    format!(
        "round {round}: LFB #{} attests #{}, bonded {}, in committee {}",
        lfb.body.state.block_number,
        crate::helper::v6_network::attested_block_number(node, &lfb),
        bonded_status(n4_pk, node).await,
        lfb.body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == n4_pk.bytes),
    )
}

#[tokio::test]
async fn bond_status_should_return_true_for_bonded_validator() {
    let ctx = TestContext::new().await;

    let nodes = TestNode::create_network(ctx.genesis.clone(), 3, None, None, None, None)
        .await
        .unwrap();

    let n1_pk = nodes[0]
        .validator_id_opt
        .as_ref()
        .unwrap()
        .public_key
        .clone();
    assert!(
        bonded_status(&n1_pk, &nodes[0]).await,
        "n1 should be bonded"
    );

    let n2_pk = nodes[1]
        .validator_id_opt
        .as_ref()
        .unwrap()
        .public_key
        .clone();
    assert!(
        bonded_status(&n2_pk, &nodes[0]).await,
        "n2 should be bonded"
    );

    let n3_pk = nodes[2]
        .validator_id_opt
        .as_ref()
        .unwrap()
        .public_key
        .clone();
    assert!(
        bonded_status(&n3_pk, &nodes[0]).await,
        "n3 should be bonded"
    );
}

#[tokio::test]
async fn bond_status_should_return_false_for_not_bonded_validators() {
    let ctx = TestContext::new().await;

    let node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();

    let secp256k1 = Secp256k1;
    let (_, public_key) = secp256k1.new_key_pair();

    assert!(
        !bonded_status(&public_key, &node).await,
        "Unbonded validator should return false"
    );
}

/// An advance whose finalization effect failed leaves the bond cache stale;
/// the next finalizer cycle refreshes it even though that cycle does not
/// advance, and admission then rejects the deploy.
#[tokio::test]
async fn failed_finalization_after_lfb_advance_rejects_an_unbonded_deploy() {
    let ctx = TestContext::new().await;
    let node = TestNode::standalone(ctx.genesis.clone()).await.unwrap();
    let storage = &node.casper.block_dag_storage;
    let genesis_hash = ctx.genesis.genesis_block.block_hash.clone();
    let shard_id = ctx.genesis.genesis_block.shard_id.clone();
    let make_block = |number, parents| {
        get_random_block(
            Some(number),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(parents),
            Some(vec![]),
            Some(vec![]),
            None,
            Some(vec![]),
            Some(shard_id.clone()),
            None,
        )
    };
    let late_parent = make_block(1, vec![genesis_hash.clone()]);
    let new_lfb = make_block(2, vec![genesis_hash, late_parent.block_hash.clone()]);
    for block in [&late_parent, &new_lfb] {
        node.casper.block_store.put_block_message(block).unwrap();
    }
    storage.insert(&new_lfb, InsertMode::Normal).unwrap();
    assert!(node.casper.finalized_bond_cache.is_bonded());

    let mut effect_calls = 0;
    let result = storage
        .record_directly_finalized(new_lfb.block_hash.clone(), 1.0, |_| {
            effect_calls += 1;
            async move { Err(KvStoreError::IoError("injected effect failure".to_string())) }
        })
        .await;
    assert!(matches!(result, Err(KvStoreError::IoError(_))));
    assert_eq!(effect_calls, 1);

    let dag = storage.get_representation().unwrap();
    assert_eq!(dag.last_finalized_block(), new_lfb.block_hash);
    assert!(
        node.casper.finalized_bond_cache.is_bonded(),
        "fixture precondition: no cycle has run since the advance"
    );

    node.casper.finalize().await.unwrap();
    assert!(
        !node.casper.finalized_bond_cache.is_bonded(),
        "a cycle that does not advance must still refresh the bond cache"
    );

    let deploy = construct_deploy::basic_deploy_data(4001, None, Some(shard_id.clone())).unwrap();
    let rejected = BlockAPI::deploy_offered(
        &node.engine_cell,
        deploy.envelope.to_proto().unwrap(),
        &None,
        false,
        &shard_id,
    )
    .await
    .unwrap_err();
    assert!(rejected.to_string().contains("validator is not bonded"));
    assert!(!node.deploy_storage.contains_sig(&deploy.sig).unwrap());
}

// Bonding through consensus IS implemented in the Rust port: a bond deploy propagated
// through the network makes the validator bonded (the "Scala ignore" from PR #288 is stale —
// this test passes against the current PoS + multi-parent merging).
#[tokio::test]
async fn bond_status_should_return_true_for_newly_bonded_validator() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P24): the test
    // checks the state between n4's bond and n4's entry into the committee: `bond_status` is true,
    // the committee of the last finalized block does not hold n4, and n4's node refuses a deploy.
    // On protocol 6 both reads use one root, the execution that the proposer of the last finalized
    // block attested (block_api.rs `bond_status` reads `post_state_hash`; v6/validators.rs
    // `floor_committee` filters the PoS bonds at that root by the active set; v6/validity.rs: the
    // state hashes are the attested root). The close of b1 moves the bond into `allBonds`
    // (PoSV6.rhox `settlePendingBonds`), and the close of the first block of the next epoch makes n4
    // active (PoSV6.rhox `blockNumber / epochLength`), so the state exists only at a finalized root
    // from b1 to the block before that epoch. With epoch length 4 that is b1 to b3. The engine fixes
    // a block only from a record that a later ordered block carries, and it fixes all consecutive
    // cited blocks in one step (v6/core.rs `next_action`). Node 0 proposed b1 and b4 and carries both
    // records in its next block (v6/core.rs `records_to_cite`), so the executed prefix of a node can
    // pass from the genesis to b4 in one step, and in round 4 no last finalized block attested a
    // root from b1 to b3 (the check after the loop failed). With epoch length 12 the state exists
    // from b1 to b11. The trace records each round. It was `let ctx = TestContext::new().await;`.
    let ctx = TestContext::with_epoch_length(12).await;

    let mut nodes = TestNode::create_network(ctx.genesis.clone(), 4, None, None, None, None)
        .await
        .unwrap();

    let mut produce_deploys = Vec::new();
    for i in 0..3 {
        tokio::time::sleep(tokio::time::Duration::from_millis(1)).await;
        let deploy = construct_deploy::basic_deploy_data(
            i,
            None,
            Some(ctx.genesis.genesis_block.shard_id.clone()),
        )
        .unwrap();
        produce_deploys.push(deploy);
    }

    tokio::time::sleep(tokio::time::Duration::from_millis(1)).await;
    let n4_private_key = nodes[3]
        .validator_id_opt
        .as_ref()
        .unwrap()
        .private_key
        .clone();
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P23): on protocol 6
    // the last finalized block moves only when validators with more than two thirds of the
    // committee's stake attest, and the committee counts the stake of an active validator that has
    // not attested yet (v6/core.rs `attested_position`). With epoch length 4, n4 is active from the
    // first boundary after b1, and with a bond of 1000 against the 9 units of the three running
    // validators, n4's silence stopped the last finalized block at that boundary, so bond_status
    // never read b1's state (round 3: `n4 should be bonded now (b1 finalized)` after 40 rounds).
    // n4 bonds 1 unit, under a third of the stake, as window fix F28 set stakes for the
    // private-carrier test, and stays silent as before. It was `1000,`.
    let bond_deploy = bonding_util::bonding_deploy(
        1,
        &n4_private_key,
        Some(ctx.genesis.genesis_block.shard_id.clone()),
    )
    .unwrap();

    let n4_pk = nodes[3]
        .validator_id_opt
        .as_ref()
        .unwrap()
        .public_key
        .clone();

    // Scala line 81: n4 is not bonded initially
    assert!(
        !bonded_status(&n4_pk, &nodes[0]).await,
        "n4 should not be bonded initially"
    );

    let _b1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[bond_deploy])
        .await
        .unwrap();

    let _b2 = TestNode::propagate_block_at_index(&mut nodes, 1, &[produce_deploys[0].clone()])
        .await
        .unwrap();

    assert!(
        !bonded_status(&n4_pk, &nodes[0]).await,
        "n4 should not be bonded yet (b1 not finalized)"
    );

    let _b3 = TestNode::propagate_block_at_index(&mut nodes, 2, &[produce_deploys[1].clone()])
        .await
        .unwrap();

    let _b4 = TestNode::propagate_block_at_index(&mut nodes, 0, &[produce_deploys[2].clone()])
        .await
        .unwrap();

    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P19): `bond_status`
    // reads the bonds at the state hashes of the last finalized block (block_api.rs `bond_status`). On
    // protocol 6 that block is the state floor, which moves only to a block whose execution validators
    // with more than two thirds of the stake attest (v6/core.rs `attested_position`), and its state
    // hashes are the execution that its proposer attested (v6/validity.rs). The network runs the
    // protocol-6 pipeline, within a bound, until node 0 and n4's node finalize a block that attests
    // b1's execution. n4 does not propose (v6_network::least_recent_proposer).
    // Changed in round 5 (fix P24): each round adds a line to the trace. It was:
    // let mut rounds = 0;
    // while !(bonded_status(&n4_pk, &nodes[0]).await && bonded_status(&n4_pk, &nodes[3]).await)
    //     && rounds < 40
    // {
    //     crate::helper::v6_network::pipeline_round(&mut nodes).await;
    //     rounds += 1;
    // }
    let mut trace: Vec<String> = Vec::with_capacity(80);
    let mut rounds = 0;
    while !(bonded_status(&n4_pk, &nodes[0]).await && bonded_status(&n4_pk, &nodes[3]).await)
        && rounds < 40
    {
        crate::helper::v6_network::pipeline_round(&mut nodes).await;
        rounds += 1;
        trace.push(finalized_view(&nodes[3], &n4_pk, rounds).await);
    }

    assert!(
        bonded_status(&n4_pk, &nodes[0]).await,
        "n4 should be bonded now (b1 finalized)"
    );

    assert!(bonded_status(&n4_pk, &nodes[3]).await);
    let finalized = nodes[3].casper.finalize().await.unwrap();
    // Changed in round 5 (fix P24): the message gives the trace. It was:
    // assert!(!finalized
    //     .body
    //     .state
    //     .bonds
    //     .iter()
    //     .any(|bond| bond.validator == n4_pk.bytes));
    assert!(
        !finalized
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == n4_pk.bytes),
        "n4 must be bonded at the last finalized root and not yet in its committee; trace: {trace:?}"
    );

    let shard_id = &ctx.genesis.genesis_block.shard_id;
    let deploy = construct_deploy::basic_deploy_data(1001, None, Some(shard_id.clone())).unwrap();
    let rejected = BlockAPI::deploy_offered(
        &nodes[3].engine_cell,
        deploy.envelope.to_proto().unwrap(),
        &None,
        false,
        shard_id,
    )
    .await
    .unwrap_err();
    assert!(rejected.to_string().contains("validator is not bonded"));
    assert!(!nodes[3].deploy_storage.contains_sig(&deploy.sig).unwrap());

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P19): on protocol 6
    // the committee of the last finalized block is the committee at the execution that its proposer
    // attested (v6/validators.rs `floor_committee`), so n4 enters it once a finalized block attests
    // the epoch boundary that activates n4. Each round settles the protocol-6 pipeline
    // (v6_network::settle_round), within a bound of 40 rounds, and each filler is valid after the
    // highest block, so it stays in the deploy window of its block (window fix F19). It was:
    // for round in 0..8 {
    //     let filler =
    //         construct_deploy::basic_deploy_data(2000 + round, None, Some(shard_id.clone()))
    //             .unwrap();
    //     TestNode::propagate_block_at_index(&mut nodes, round as usize % 3, &[filler])
    //         .await
    //         .unwrap();
    for round in 0..40 {
        let filler = construct_deploy::source_deploy_now(
            format!("@{}!({})", 2000 + round, 2000 + round),
            None,
            Some(crate::helper::v6_network::highest_block_number(&nodes)),
            Some(shard_id.clone()),
        )
        .expect("the filler signs");
        TestNode::propagate_block_at_index(&mut nodes, round as usize % 3, &[filler])
            .await
            .unwrap();
        crate::helper::v6_network::settle_round(&nodes).await;
        // Added in round 5 (fix P24): the trace continues the round numbers of the loop above.
        trace.push(finalized_view(&nodes[3], &n4_pk, rounds + 1 + round).await);
        bonded_status(&n4_pk, &nodes[3]).await;
        let finalized = nodes[3].casper.finalize().await.unwrap();
        if finalized
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == n4_pk.bytes)
        {
            break;
        }
    }

    let finalized = nodes[3].casper.finalize().await.unwrap();
    // Changed in round 5 (fix P24): the message gives the trace. It was:
    // assert!(finalized
    //     .body
    //     .state
    //     .bonds
    //     .iter()
    //     .any(|bond| bond.validator == n4_pk.bytes));
    assert!(
        finalized
            .body
            .state
            .bonds
            .iter()
            .any(|bond| bond.validator == n4_pk.bytes),
        "n4 must enter the committee of the last finalized block after the epoch boundary; \
         trace: {trace:?}"
    );
    // Added in round 5 (fix P24): the trace of a passing run, for the margin of the epoch length.
    eprintln!("newly bonded validator trace: {trace:?}");
    assert!(nodes[3].casper.finalized_bond_cache.is_bonded());

    let accepted = BlockAPI::deploy_offered(
        &nodes[3].engine_cell,
        deploy.envelope.to_proto().unwrap(),
        &None,
        false,
        shard_id,
    )
    .await;
    assert!(accepted.is_ok(), "{accepted:?}");
    assert!(nodes[3].deploy_storage.contains_sig(&deploy.sig).unwrap());
}
