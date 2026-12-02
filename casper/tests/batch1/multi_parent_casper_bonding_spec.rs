// See casper/src/test/scala/coop/rchain/casper/batch1/MultiParentCasperBondingSpec.scala
//
// End-to-end "should allow bonding" through consensus: a validator that is NOT in the genesis
// bond set signs a bond deploy which a bonded validator carries into a block; once that block
// finalizes, the previously-unbonded validator IS bonded (its stake is in consensus state).
// This exercises the bonding path through the real PoS contract + multi-parent merging.

use std::collections::HashMap;
use std::sync::Arc;

use casper::rust::api::block_api::BlockAPI;
use casper::rust::engine::engine_cell::EngineCell;
use casper::rust::engine::engine_with_casper::EngineWithCasper;
use casper::rust::util::construct_deploy::{DEFAULT_PUB, DEFAULT_SEC};
use crypto::rust::public_key::PublicKey;
use shared::rust::token_amount::TokenAmount;

use crate::helper::bonding_util;
// Changed by DR-134 (DR-66 item 1): offered deploys.
// use casper::rust::util::construct_deploy;
use crate::helper::offered_deploy as construct_deploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::{GenesisBuilder, DEFAULT_VALIDATOR_KEY_PAIRS};

/// Queries the PoS `bondStatus` for `public_key` against `node`'s current state (mirrors the
/// helper in `api::bonded_status_api_test`).
async fn bonded_status(public_key: &PublicKey, node: &TestNode) -> bool {
    let engine = EngineWithCasper::new(node.casper.clone());
    let engine_cell = EngineCell::init();
    engine_cell.set(Arc::new(engine)).await;
    BlockAPI::bond_status(&engine_cell, &public_key.bytes.to_vec())
        .await
        .expect("bondStatus should not fail")
}

#[tokio::test]
async fn multi_parent_casper_should_allow_uint256_bonding() {
    let validator_key_pairs = vec![
        DEFAULT_VALIDATOR_KEY_PAIRS[0].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[1].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[2].clone(),
        (DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
    ];
    let validator_pks: Vec<PublicKey> = validator_key_pairs
        .iter()
        .map(|(_, pk)| pk.clone())
        .collect();
    let bonds: HashMap<PublicKey, TokenAmount> = validator_pks
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, pk)| (pk.clone(), 2 * i as u64 + 1))
        .map(|(key, stake)| {
            (
                key,
                TokenAmount::new(num_bigint::BigInt::from(stake) << 128).unwrap(),
            )
        })
        .collect();

    let mut parameters = GenesisBuilder::build_genesis_parameters(validator_key_pairs, &bonds);
    parameters.2.proof_of_stake.maximum_bond = TokenAmount::max();
    // Changed by the dev merge of 2026-11-18 (DR-138 item 22): the user ruled on
    // 2026-11-23 to widen the cost settlement to the uint256 range of dev, so
    // this test takes the magnitudes of dev again. Before the widening, the
    // settlement read the payer's vault balance in [0, 2^63 - 1] and refused
    // the deploy above it (`supply_reader.rs`), and this test fails: it is the
    // counterexample of item 22. The adaptation that it replaces:
    // // The bonding validator pays for its own bond deploy, so its vault keeps
    // // the offered funding and the bond takes an amount that the vault holds.
    // let amount = TokenAmount::from(1000_u64);
    parameters.2.vaults[0].initial_balance =
        TokenAmount::new(parameters.2.vaults[0].initial_balance.to_bigint() << 128usize).unwrap();
    let amount = TokenAmount::new(num_bigint::BigInt::from(1000) << 128usize).unwrap();
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 4, None, None, None, None)
        .await
        .expect("create 4-node network");
    let shard_id = genesis.genesis_block.shard_id.clone();

    // n4 is unbonded at genesis.
    assert!(
        !bonded_status(&DEFAULT_PUB, &nodes[0]).await,
        "n4 must be UNBONDED at genesis"
    );

    // n4 signs a bond deploy; a bonded validator (node 0) carries it into a block.
    let bond_deploy =
        bonding_util::bonding_deploy(amount.clone(), &DEFAULT_SEC, Some(shard_id.clone()))
            .expect("bond deploy");
    let b1 = nodes[0]
        .add_block_from_deploys(&[bond_deploy])
        .await
        .unwrap();
    for node in nodes.iter_mut().skip(1) {
        let validation = node.process_block(b1.clone()).await.unwrap();
        assert!(
            matches!(
                validation,
                rspace_plus_plus::rspace::history::Either::Right(_)
            ),
            "{validation:?}"
        );
    }

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P19): the state
    // hashes of a protocol-6 block are the root that it attests, the state before its own deploys
    // (v6/validity.rs), so the bond is in the post-state root of b1's record. The record exists once
    // the engines order and execute b1 (v6_network::record_post_root); n4 does not propose, because
    // the genesis does not bond it (v6_network::least_recent_proposer). It was
    // `.compute_bonds(&b1.body.state.post_state_hash)`.
    let b1_root = crate::helper::v6_network::record_post_root(&mut nodes, &b1.block_hash).await;
    for node in &nodes {
        let bonds = node.runtime_manager.compute_bonds(&b1_root).await.unwrap();
        let bonded = bonds
            .iter()
            .find(|bond| bond.validator == DEFAULT_PUB.bytes)
            .unwrap();
        assert_eq!(bonded.stake, amount);
    }

    // Advance the DAG with the bonded genesis validators until b1 (the bond) finalizes.
    for round in 0..4 {
        let d = construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
            .expect("filler deploy");
        let _ = TestNode::propagate_block_at_index(&mut nodes, (round as usize + 1) % 3, &[d])
            .await
            .expect("propagate a filler block");
    }

    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P19): `bond_status`
    // reads the bonds at the state hashes of the last finalized block (block_api.rs `bond_status`). On
    // protocol 6 that block is the state floor, which moves only to a block whose execution validators
    // with more than two thirds of the stake attest (v6/core.rs `attested_position`), and its state
    // hashes are the execution that its proposer attested. The network runs the protocol-6 pipeline
    // until a finalized block attests b1's execution, within a bound.
    let mut rounds = 0;
    while !bonded_status(&DEFAULT_PUB, &nodes[0]).await && rounds < 40 {
        crate::helper::v6_network::pipeline_round(&mut nodes).await;
        rounds += 1;
    }

    // The bond took effect through consensus: n4 is now bonded.
    assert!(
        bonded_status(&DEFAULT_PUB, &nodes[0]).await,
        "n4 must be BONDED after its bond block finalizes"
    );
}

/// Issue #149: after a new bond finalizes and the DAG crosses an epoch
/// boundary, the finalized block's `bonds` field (what `/api/last-finalized-block`
/// exposes, `= floor_committee(floor_state) = compute_bonds ∩ getActiveValidators`)
/// must include the newly bonded validator. The bond reaches `allBonds`
/// immediately, but `activeValidators` is only refreshed by the epoch-boundary
/// close-block; if that refresh is lost to merge adjudication of sibling
/// close-block state, the new validator never enters the committee and never
/// appears in the LFB `bonds` map, no matter how many epoch boundaries pass.
///
/// This is a deterministic guard, not a reproduction: on current `dev` this
/// shape PASSES (the bond enters the committee), matching the #341 finding that
/// the deterministic boundary shape alone does not trigger the #149 loss. It
/// locks the happy path; a green run is not evidence that #149 cannot occur.
#[tokio::test]
async fn a_new_bond_enters_the_lfb_committee_after_an_epoch_boundary() {
    const EPOCH_LENGTH: i32 = 4;
    const MERGE_ROUNDS: i32 = 3;
    const TAIL_ROUNDS: i32 = 4;
    const SIBLING_DEPLOY_BASE: i32 = 100;
    const TAIL_DEPLOY_BASE: i32 = 300;

    let validator_key_pairs = vec![
        DEFAULT_VALIDATOR_KEY_PAIRS[0].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[1].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[2].clone(),
        (DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
    ];
    let validator_pks: Vec<PublicKey> = validator_key_pairs
        .iter()
        .map(|(_, pk)| pk.clone())
        .collect();
    let bonds: HashMap<PublicKey, TokenAmount> = validator_pks
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, pk)| (pk.clone(), 2 * i as u64 + 1))
        .map(|(key, stake)| (key, stake.into()))
        .collect();

    let mut parameters = GenesisBuilder::build_genesis_parameters(validator_key_pairs, &bonds);
    parameters.2.proof_of_stake.epoch_length = EPOCH_LENGTH;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 4, None, None, None, None)
        .await
        .expect("create 4-node network");
    let shard_id = genesis.genesis_block.shard_id.clone();

    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P23): on protocol 6
    // the last finalized block moves only when validators with more than two thirds of the
    // committee's stake attest, and the committee counts the stake of an active validator that has
    // not attested yet (v6/core.rs `attested_position`). With epoch length 4, n4 is active from the
    // first boundary after its bond, and with a bond of 1000 against the 9 units of the three running
    // validators, n4's silence stopped the last finalized block at that boundary (round 3:
    // `precondition: n4's bond must be in PoS allBonds at the finalized state`). n4 bonds 1 unit,
    // under a third of the stake, as window fix F28 set stakes for the private-carrier test, and
    // stays silent as before. It was
    // `let bond_deploy = bonding_util::bonding_deploy(1000, &DEFAULT_SEC, Some(shard_id.clone()))`.
    let bond_deploy =
        bonding_util::bonding_deploy(1, &DEFAULT_SEC, Some(shard_id.clone())).expect("bond deploy");
    let _b1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[bond_deploy])
        .await
        .expect("propagate the bond block");

    // Drive the DAG past epoch boundaries #4 and #8, alternating sibling+merge
    // rounds so a multi-parent merge must adjudicate sibling close-block epoch
    // transitions at each boundary.
    for round in 0..MERGE_ROUNDS {
        let d1 = construct_deploy::basic_deploy_data(
            SIBLING_DEPLOY_BASE + round * 3,
            None,
            Some(shard_id.clone()),
        )
        .expect("sibling deploy 1");
        let d2 = construct_deploy::basic_deploy_data(
            SIBLING_DEPLOY_BASE + 1 + round * 3,
            None,
            Some(shard_id.clone()),
        )
        .expect("sibling deploy 2");
        let d3 = construct_deploy::basic_deploy_data(
            SIBLING_DEPLOY_BASE + 2 + round * 3,
            None,
            Some(shard_id.clone()),
        )
        .expect("merge deploy");
        let _s1 = nodes[0]
            .add_block_from_deploys(&[d1])
            .await
            .expect("sibling block 1");
        let _s2 = nodes[1]
            .add_block_from_deploys(&[d2])
            .await
            .expect("sibling block 2");
        {
            let mut refs: Vec<&mut TestNode> = nodes.iter_mut().collect();
            TestNode::propagate(&mut refs)
                .await
                .expect("propagate siblings");
        }
        let _m = TestNode::propagate_block_at_index(&mut nodes, 2, &[d3])
            .await
            .expect("propagate the merge block");
    }

    for round in 0..TAIL_ROUNDS {
        let d = construct_deploy::basic_deploy_data(
            TAIL_DEPLOY_BASE + round,
            None,
            Some(shard_id.clone()),
        )
        .expect("tail filler deploy");
        let _ = TestNode::propagate_block_at_index(&mut nodes, (round as usize + 1) % 3, &[d])
            .await
            .expect("propagate a tail filler block");
    }

    let n4_pk = DEFAULT_PUB.bytes.to_vec();

    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P19): on protocol 6
    // the last finalized block is the state floor, which follows the attested execution (v6/core.rs
    // `attested_position`), and a block's state hashes and committee are those of the execution
    // that its proposer attested (v6/validity.rs, v6/validators.rs `floor_committee`). The network
    // runs the protocol-6 pipeline, within a bound, until the last finalized block attests a block
    // at or above the second epoch boundary (#8), so that its state has passed the boundaries that
    // the walk above crossed.
    // Added in round 3 (fix P19): the sibling blocks above reach the other nodes only through the
    // network queues, and `TestNode::propagate_block` ignores a refusal for a missing dependency, so a
    // node can lack blocks that the proposer holds. Each protocol-6 round broadcasts its block to
    // every node (v6_network::broadcast), so every node first receives every block. Round 2 failed at
    // the first broadcast with `block rejected: Left(MissingBlocks)`.
    TestNode::sync_all(&mut nodes)
        .await
        .expect("full pairwise sync before the protocol-6 rounds");
    let mut rounds = 0;
    loop {
        let lfb = nodes[0]
            .casper
            .finalize()
            .await
            .expect("last finalized block");
        if crate::helper::v6_network::attested_block_number(&nodes[0], &lfb)
            >= 2 * EPOCH_LENGTH as i64
            || rounds >= 40
        {
            break;
        }
        crate::helper::v6_network::pipeline_round(&mut nodes).await;
        rounds += 1;
    }

    // Sanity: the bond reached PoS `allBonds` (compute_bonds over the LFB state).
    let lfb = nodes[0]
        .casper
        .finalize()
        .await
        .expect("last finalized block");
    let lfb_state = &lfb.body.state.post_state_hash;
    assert!(
        lfb.body.state.block_number >= EPOCH_LENGTH as i64,
        "precondition: LFB #{} must be past the first epoch boundary (#{})",
        lfb.body.state.block_number,
        EPOCH_LENGTH
    );
    let all_bonds = nodes[0]
        .runtime_manager
        .compute_bonds(lfb_state)
        .await
        .expect("compute_bonds");
    assert!(
        all_bonds.iter().any(|b| b.validator == n4_pk),
        "precondition: n4's bond must be in PoS allBonds at the finalized state"
    );
    let active = nodes[0]
        .runtime_manager
        .get_active_validators(lfb_state)
        .await
        .expect("get_active_validators");
    assert!(
        active.iter().any(|v| v == &n4_pk),
        "n4 must be in getActiveValidators at the finalized state after crossing \
         epoch boundaries (LFB #{})",
        lfb.body.state.block_number
    );

    // The actual issue-#149 assertion: the finalized block's `bonds` field
    // (the LFB committee) must include n4.
    assert!(
        lfb.body.state.bonds.iter().any(|b| b.validator == n4_pk),
        "issue #149: n4 must appear in the finalized block's bonds field \
         after crossing epoch boundaries (LFB #{}, bonds has {} entries)",
        lfb.body.state.block_number,
        lfb.body.state.bonds.len()
    );

    // The merge proposer (node 2) must finalize the same committee view.
    let lfb_n2 = nodes[2]
        .casper
        .finalize()
        .await
        .expect("last finalized block on node 2");
    assert_eq!(
        lfb.block_hash, lfb_n2.block_hash,
        "LFB must converge across nodes: node 0 vs node 2 (merge proposer)"
    );
    assert!(
        lfb_n2.body.state.bonds.iter().any(|b| b.validator == n4_pk),
        "n4 must appear in the finalized block's bonds field on node 2"
    );
}

/// B2 of the #341 TDD plan: a finalized bond survives epoch-boundary
/// merges.
///
/// The default test genesis sets a huge PoS epoch length precisely to
/// avoid the epoch change in the PoS close-block method, "which causes
/// block merge conflicts" (util/genesis_builder.rs). That avoidance is the
/// #341 blind spot: in production every epoch boundary runs that code, and
/// the preflight loses a freshly-bonded validator's bond around one. This
/// test walks straight into it: a small epoch length, a bond that
/// finalizes before the boundary, and sibling blocks at each boundary so a
/// multi-parent merge must adjudicate two close-block epoch changes.
#[tokio::test]
async fn a_finalized_bond_survives_an_epoch_boundary_merge() {
    let validator_key_pairs = vec![
        DEFAULT_VALIDATOR_KEY_PAIRS[0].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[1].clone(),
        DEFAULT_VALIDATOR_KEY_PAIRS[2].clone(),
        (DEFAULT_SEC.clone(), DEFAULT_PUB.clone()),
    ];
    let validator_pks: Vec<PublicKey> = validator_key_pairs
        .iter()
        .map(|(_, pk)| pk.clone())
        .collect();
    let bonds: HashMap<PublicKey, TokenAmount> = validator_pks
        .iter()
        .take(3)
        .enumerate()
        .map(|(i, pk)| (pk.clone(), 2 * i as u64 + 1))
        .map(|(key, stake)| (key, stake.into()))
        .collect();

    let mut parameters = GenesisBuilder::build_genesis_parameters(validator_key_pairs, &bonds);
    // Small epoch: boundaries at block numbers 4, 8, 12 — inside the walk
    // below, not beyond it.
    parameters.2.proof_of_stake.epoch_length = 4;
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("Failed to build genesis");

    let mut nodes = TestNode::create_network(genesis.clone(), 4, None, None, None, None)
        .await
        .expect("create 4-node network");
    let shard_id = genesis.genesis_block.shard_id.clone();

    // n4 bonds in block #1.
    // Changed by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P23): as in
    // `a_new_bond_enters_the_lfb_committee_after_an_epoch_boundary`, a silent n4 with 1000 against 9
    // units stopped the last finalized block at the boundary that activates n4 (v6/core.rs
    // `attested_position`; round 3: `n4 must be BONDED once its bond block finalizes` after 40
    // rounds). n4 bonds 1 unit, under a third of the stake. It was
    // `let bond_deploy = bonding_util::bonding_deploy(1000, &DEFAULT_SEC, Some(shard_id.clone()))`.
    let bond_deploy =
        bonding_util::bonding_deploy(1, &DEFAULT_SEC, Some(shard_id.clone())).expect("bond deploy");
    let _b1 = TestNode::propagate_block_at_index(&mut nodes, 0, &[bond_deploy])
        .await
        .expect("propagate the bond block");

    // Finalize the bond with filler rounds (blocks #2..#5, crossing the
    // first boundary at #4).
    for round in 0..4 {
        let d = construct_deploy::basic_deploy_data(round, None, Some(shard_id.clone()))
            .expect("filler deploy");
        let _ = TestNode::propagate_block_at_index(&mut nodes, (round as usize + 1) % 3, &[d])
            .await
            .expect("propagate a filler block");
    }
    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; post-window, fix P19): `bond_status`
    // reads the state hashes of the last finalized block, which on protocol 6 is the state floor and
    // holds the execution that its proposer attested (v6/core.rs `attested_position`,
    // v6/validity.rs). The network runs the protocol-6 pipeline until a finalized block attests the
    // bond's execution, within a bound.
    let mut rounds = 0;
    while !bonded_status(&DEFAULT_PUB, &nodes[0]).await && rounds < 40 {
        crate::helper::v6_network::pipeline_round(&mut nodes).await;
        rounds += 1;
    }
    assert!(
        bonded_status(&DEFAULT_PUB, &nodes[0]).await,
        "n4 must be BONDED once its bond block finalizes"
    );

    // Three rounds of {two sibling blocks, sync, merge block}: each round
    // advances the height by two, so the walk covers the #8 and #12
    // boundaries with multi-parent merges of sibling close-block state.
    for round in 0..3i32 {
        let d1 = construct_deploy::basic_deploy_data(100 + round * 3, None, Some(shard_id.clone()))
            .expect("sibling deploy 1");
        let d2 = construct_deploy::basic_deploy_data(101 + round * 3, None, Some(shard_id.clone()))
            .expect("sibling deploy 2");
        let d3 = construct_deploy::basic_deploy_data(102 + round * 3, None, Some(shard_id.clone()))
            .expect("merge deploy");
        // Siblings: node 0 and node 1 each build on their own view.
        let _s1 = nodes[0]
            .add_block_from_deploys(&[d1])
            .await
            .expect("sibling block 1");
        let _s2 = nodes[1]
            .add_block_from_deploys(&[d2])
            .await
            .expect("sibling block 2");
        {
            let mut refs: Vec<&mut TestNode> = nodes.iter_mut().collect();
            TestNode::propagate(&mut refs)
                .await
                .expect("propagate siblings");
        }
        // Node 2 merges both siblings.
        let _m = TestNode::propagate_block_at_index(&mut nodes, 2, &[d3])
            .await
            .expect("propagate the merge block");
    }

    // Finalize the boundary merges.
    for round in 0..4i32 {
        let d = construct_deploy::basic_deploy_data(200 + round, None, Some(shard_id.clone()))
            .expect("tail filler deploy");
        let _ = TestNode::propagate_block_at_index(&mut nodes, (round as usize + 1) % 3, &[d])
            .await
            .expect("propagate a tail filler block");
    }

    assert!(
        bonded_status(&DEFAULT_PUB, &nodes[0]).await,
        "n4's finalized bond must survive epoch-boundary merges (issue #341)"
    );
}
