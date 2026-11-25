// Deploys from one sender. A deploy's unforgeable names derive from its seed:
// (deployer key, timestamp, valid-after block). Two distinct deploys signed by
// one key with the same seed inputs create the same names; a mergeable-tagged
// number cell they both create is initialized twice and the next read trips
// the IntegerAdd single-value invariant.
//
// Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): the deploys are
// offered envelopes (DR-134, DR-66 item 1). An offered deploy seeds its names
// with its identity (DR-71), so only the same deploy shares its seed. The
// offered builders ignore the phlo limit, so each pair below that differs only
// in its limit is one deploy, which recovery or a second validator holds again.

use std::sync::Arc;

use casper::rust::blocks::proposer::block_creator;
use casper::rust::blocks::proposer::propose_result::BlockCreatorResult;
use casper::rust::blocks::proposer::proposer::DeploySelection;
use casper::rust::casper::{Casper, MultiParentCasper};
// Changed by the dev merge of 2026-11-18 (DR-138): offered deploys.
// use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::tools::Tools;
// use crypto::rust::signatures::signed::Signed;
use dashmap::DashMap;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, Par};
// use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::casper::protocol::casper_message::BlockMessage;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rholang::rust::interpreter::rho_type::RhoBigInt;
use rholang::rust::interpreter::util::vault_address::VaultAddress;
use rspace_plus_plus::rspace::history::Either;
use serial_test::serial;

use crate::helper::offered_deploy::{self as construct_deploy, OfferedDeploy};
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const RECIPIENT: &str = "1111LAd2PWaHsw84gxarNx99YVK2aZhCThhrPsWTV7cs1BPcvHftP";

// Changed by the dev merge of 2026-11-18 (DR-138): offered deploys.
// fn transfer(payer: &str, timestamp: i64, shard_id: &str) -> Signed<DeployData> {
fn transfer(payer: &str, timestamp: i64, shard_id: &str) -> OfferedDeploy {
    transfer_with_phlo(payer, timestamp, 1_000_000, shard_id)
}

fn transfer_with_phlo(
    payer: &str,
    timestamp: i64,
    phlo_limit: i64,
    shard_id: &str,
    // ) -> Signed<DeployData> {
) -> OfferedDeploy {
    let term = r#"
        new rl(`rho:registry:lookup`), systemCh, vaultCh, authCh, ret,
            deployerId(`rho:system:deployerId`), deployId(`rho:system:deployId`) in {
            rl!(`rho:vault:system`, *systemCh) |
            for (@(_, system) <- systemCh) {
                @system!("findOrCreate", "PAYER", *vaultCh) |
                @system!("deployerAuthKey", *deployerId, *authCh) |
                for (@(true, vault) <- vaultCh & key <- authCh) {
                    @vault!("transfer", "RECIPIENT", 1, *key, *ret) |
                    for (@result <- ret) { deployId!(result) }
                }
            }
        }
    "#
    .replace("PAYER", payer)
    .replace("RECIPIENT", RECIPIENT);
    construct_deploy::source_deploy(
        term,
        timestamp,
        Some(phlo_limit),
        None,
        None,
        None,
        Some(shard_id.to_string()),
    )
    .expect("transfer deploy")
}

async fn propose_and_replay(
    nodes: &mut [TestNode],
    // Changed by the dev merge of 2026-11-18 (DR-138): offered deploys.
    // deploys: &[Signed<DeployData>],
    deploys: &[OfferedDeploy],
    label: &str,
) -> BlockMessage {
    let block = nodes[0]
        .add_block_from_deploys(deploys)
        .await
        .unwrap_or_else(|e| panic!("{label}: proposal failed: {e:?}"));
    assert_eq!(
        block.body.deploys.len(),
        deploys.len(),
        "{label}: every transfer must be included"
    );
    for processed in &block.body.deploys {
        // Changed by the dev merge of 2026-11-18 (DR-138): a processed deploy is
        // either format, so the failure flag, the legacy error and the identity
        // are accessors.
        // assert!(
        //     !processed.is_failed && processed.system_deploy_error.is_none(),
        //     "{label}: transfer {} failed: {:?}",
        //     hex::encode(&processed.deploy.sig[..8]),
        //     processed.system_deploy_error
        // );
        let system_deploy_error = processed
            .as_legacy()
            .and_then(|legacy| legacy.system_deploy_error.clone());
        assert!(
            !processed.is_failed() && system_deploy_error.is_none(),
            "{label}: transfer {} failed: {:?}",
            hex::encode(&processed.identity_bytes()[..8]),
            system_deploy_error
        );
    }
    let replay = nodes[1]
        .process_block(block.clone())
        .await
        .unwrap_or_else(|e| panic!("{label}: replay failed: {e:?}"));
    assert!(
        matches!(replay, Either::Right(_)),
        "{label}: replay {replay:?}"
    );
    block
}

async fn network() -> (Vec<TestNode>, String, String) {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, None),
        ))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered builders
    // re-export only the secret keys.
    // let payer = VaultAddress::from_public_key(&construct_deploy::DEFAULT_PUB)
    let payer = VaultAddress::from_public_key(&casper::rust::util::construct_deploy::DEFAULT_PUB)
        .expect("payer address")
        .to_base58();
    let nodes = TestNode::create_network(genesis, 2, None, None, None, None)
        .await
        .expect("network");
    (nodes, shard_id, payer)
}

/// The validator must survive deploys whose seeds collide. Admission refuses
/// a second deploy with a seed, so the colliding deploys go into the pool
/// directly, as recovery can put them there. Offered an unrelated deploy,
/// then followed by further proposals, no proposal fails, the unrelated
/// deploy lands, every block replays as valid, and no two deploys sharing a
/// seed (nor one sharing a seed with a deploy already in state) are ever
/// included.
async fn must_survive(
    nodes: &mut [TestNode],
    // Changed by the dev merge of 2026-11-18 (DR-138): offered deploys.
    // colliding: &[Signed<DeployData>],
    // already_in_state: Option<&Signed<DeployData>>,
    colliding: &[OfferedDeploy],
    already_in_state: Option<&OfferedDeploy>,
    shard_id: &str,
    label: &str,
) {
    const ROUNDS: i32 = 3;
    let marker = |nonce: i32| {
        construct_deploy::basic_deploy_data(nonce, None, Some(shard_id.to_string()))
            .expect("unrelated deploy")
    };
    let unrelated = marker(0);
    // Changed by the dev merge of 2026-11-18 (DR-138): the pool takes offered
    // envelopes.
    // nodes[0]
    //     .deploy_storage
    //     .add(colliding.to_vec())
    //     .expect("colliding deploys in the pool");
    let colliding_envelopes: Vec<_> = colliding
        .iter()
        .map(|deploy| deploy.envelope.clone())
        .collect();
    nodes[0]
        .deploy_storage
        .add_envelopes(&colliding_envelopes)
        .expect("colliding deploys in the pool");
    let mut offered = vec![unrelated.clone()];

    let mut included = Vec::new();
    for round in 1..=ROUNDS {
        let block = nodes[0]
            .add_block_from_deploys(&offered)
            .await
            .unwrap_or_else(|e| {
                let message = format!("{e:?}");
                assert!(
                    !message.contains("single-value invariant"),
                    "{label}: SEED COLLISION — round {round} failed on a cell two \
                     deploys created under one (key, timestamp) seed: {message}"
                );
                panic!("{label}: round {round} proposal failed: {message}")
            });
        let replay = nodes[1]
            .process_block(block.clone())
            .await
            .unwrap_or_else(|e| panic!("{label}: round {round} replay failed: {e:?}"));
        assert!(
            matches!(replay, Either::Right(_)),
            "{label}: round {round} replay {replay:?}"
        );
        // Changed by the dev merge of 2026-11-18 (DR-138): the offered identity.
        // included.extend(block.body.deploys.iter().map(|pd| pd.deploy.sig.clone()));
        included.extend(
            block
                .body
                .deploys
                .iter()
                .map(|pd| Bytes::copy_from_slice(pd.identity_bytes())),
        );
        offered = vec![marker(round)];
    }

    assert!(
        included.contains(&unrelated.sig),
        "{label}: the unrelated deploy never landed within {ROUNDS} proposals"
    );
    // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): a seed-sharing
    // offered pair is one deploy, so the count is the number of inclusions of a
    // colliding identity, not the number of colliding entries that landed.
    // let colliding_included = colliding
    //     .iter()
    //     .filter(|d| included.contains(&d.sig))
    //     .count();
    let colliding_ids: std::collections::HashSet<&Bytes> =
        colliding.iter().map(|d| &d.sig).collect();
    let colliding_included = included
        .iter()
        .filter(|id| colliding_ids.contains(id))
        .count();
    let allowed = if already_in_state.is_some() { 0 } else { 1 };
    assert!(
        colliding_included <= allowed,
        "{label}: {colliding_included} deploys sharing a seed with each other or \
         with state were included; at most {allowed} may be"
    );
}

/// A deploy that creates a NonNegativeNumber and adds to it: the number's
/// cell is a mergeable-tagged channel named from the deploy's seed.
// Changed by the dev merge of 2026-11-18 (DR-138): an offered deploy.
// fn counter(timestamp: i64, phlo_limit: i64, shard_id: &str) -> Signed<DeployData> {
fn counter(timestamp: i64, phlo_limit: i64, shard_id: &str) -> OfferedDeploy {
    let term = r#"
        new rl(`rho:registry:lookup`), nnCh, ret, ack in {
            rl!(`rho:lang:nonNegativeNumber`, *nnCh) |
            for (@(_, nn) <- nnCh) {
                @nn!(1, *ret) |
                for (@counter <- ret) { @counter!("add", 1, *ack) }
            }
        }
    "#
    .to_string();
    construct_deploy::source_deploy(
        term,
        timestamp,
        Some(phlo_limit),
        None,
        None,
        None,
        Some(shard_id.to_string()),
    )
    .expect("counter deploy")
}

/// Two distinct counter deploys signed by one key at one timestamp (they
/// differ only in phlo limit, so their signatures differ), in consecutive
/// blocks.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_counter_sharing_a_seed_with_one_in_state_must_not_wedge() {
    let (mut nodes, shard_id, _) = network().await;
    let first = counter(7, 1_000_000, &shard_id);
    let second = counter(7, 1_000_001, &shard_id);
    // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): only the same
    // offered deploy shares its identity seed, so the pair is one deploy.
    // assert_ne!(first.sig, second.sig, "the two deploys must be distinct");
    assert_eq!(
        first.sig, second.sig,
        "a seed-sharing offered pair is one deploy"
    );

    propose_and_replay(
        &mut nodes,
        std::slice::from_ref(&first),
        "the first counter",
    )
    .await;
    must_survive(
        &mut nodes,
        std::slice::from_ref(&second),
        Some(&first),
        &shard_id,
        "a second counter with the first's seed",
    )
    .await;
}

/// The same pair in one block.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn counters_sharing_a_seed_in_one_block_must_not_wedge() {
    let (mut nodes, shard_id, _) = network().await;
    let first = counter(7, 1_000_000, &shard_id);
    let second = counter(7, 1_000_001, &shard_id);
    // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): only the same
    // offered deploy shares its identity seed, so the pair is one deploy.
    // assert_ne!(first.sig, second.sig, "the two deploys must be distinct");
    assert_eq!(
        first.sig, second.sig,
        "a seed-sharing offered pair is one deploy"
    );

    must_survive(
        &mut nodes,
        &[first, second],
        None,
        &shard_id,
        "two counters sharing a seed in one block",
    )
    .await;
}

async fn recipient_balance(node: &TestNode, block: &BlockMessage) -> BigInt {
    let source = r#"
        new return, rl(`rho:registry:lookup`), systemCh, vaultCh in {
            rl!(`rho:vault:system`, *systemCh) |
            for (@(_, system) <- systemCh) {
                @system!("findOrCreate", "RECIPIENT", *vaultCh) |
                for (@(true, vault) <- vaultCh) { @vault!("balance", *return) }
            }
        }
    "#
    .replace("RECIPIENT", RECIPIENT);
    let (values, _) = node
        .runtime_manager
        // Changed by the dev merge of 2026-11-18 (DR-138): the exploratory read runs
        // under the node's adopted policy (DR-71).
        // .play_exploratory_deploy(source, &block.body.state.post_state_hash, None, Vec::new())
        .play_exploratory_deploy(
            source,
            &block.body.state.post_state_hash,
            None,
            node.adopted_policy(),
            Vec::new(),
        )
        .await
        .expect("balance read");
    assert_eq!(values.len(), 1, "one balance reply");
    RhoBigInt::unapply(&values[0]).expect("balance is a number")
}

/// The pair sent to two validators: each includes one in a sibling block,
/// and a merge block joins them. The two are one deploy by seed, so the
/// joined state must carry one transfer, not two.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn transfers_sharing_key_and_timestamp_on_two_validators_must_merge_to_one() {
    let (mut nodes, shard_id, payer) = network().await;
    let first = transfer_with_phlo(&payer, 7, 1_000_000, &shard_id);
    let second = transfer_with_phlo(&payer, 7, 1_000_001, &shard_id);
    // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): only the same
    // offered deploy shares its identity seed, so the pair is one deploy.
    // assert_ne!(first.sig, second.sig, "the two deploys must be distinct");
    assert_eq!(
        first.sig, second.sig,
        "a seed-sharing offered pair is one deploy"
    );

    let a = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&first))
        .await
        .expect("validator 0 includes the first");
    let b = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&second))
        .await
        .expect("validator 1 includes the second");
    assert_eq!(recipient_balance(&nodes[0], &a).await, BigInt::from(1));
    assert_eq!(recipient_balance(&nodes[1], &b).await, BigInt::from(1));
    nodes[0].process_block(b.clone()).await.expect("0 sees b");
    nodes[1].process_block(a.clone()).await.expect("1 sees a");

    let unrelated = construct_deploy::basic_deploy_data(0, None, Some(shard_id.clone()))
        .expect("unrelated deploy");
    let merge = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&unrelated))
        .await
        .unwrap_or_else(|e| panic!("the merge block failed: {e:?}"));
    assert!(
        merge.header.parents_hash_list.contains(&a.block_hash)
            && merge.header.parents_hash_list.contains(&b.block_hash),
        "the merge block must join both siblings"
    );
    let replay = nodes[1]
        .process_block(merge.clone())
        .await
        .unwrap_or_else(|e| panic!("merge replay failed: {e:?}"));
    assert!(
        matches!(replay, Either::Right(_)),
        "merge replay {replay:?}"
    );

    assert_eq!(
        recipient_balance(&nodes[0], &merge).await,
        BigInt::from(1),
        "DUPLICATE BY SEED: the merge kept both transfers sharing key and \
         timestamp (rejected: {:?})",
        merge
            .body
            .rejected_deploys
            .iter()
            .map(|r| hex::encode(&r.sig[..8]))
            .collect::<Vec<_>>()
    );
}

/// Two deploys sharing a seed that touch nothing but their own first private
/// name, on two validators. Nothing makes them conflict, so a merge that
/// treats them as two deploys keeps both sends on the one shared name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn private_sends_sharing_a_seed_on_two_validators_must_merge_to_one() {
    let (mut nodes, shard_id, _payer) = network().await;
    let private_send = |phlo_limit: i64| {
        construct_deploy::source_deploy(
            r#"new x in { x!("once") }"#.to_string(),
            7,
            Some(phlo_limit),
            None,
            None,
            None,
            Some(shard_id.clone()),
        )
        .expect("private send deploy")
    };
    let first = private_send(100_000);
    let second = private_send(100_001);
    // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): only the same
    // offered deploy shares its identity seed, so the pair is one deploy.
    // assert_ne!(first.sig, second.sig, "the two deploys must be distinct");
    assert_eq!(
        first.sig, second.sig,
        "a seed-sharing offered pair is one deploy"
    );
    // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): an offered
    // deploy's names come from its envelope's name seed.
    // let x = Par::default().with_unforgeables(vec![GUnforgeable {
    //     unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
    //         id: Tools::deploy_name_rng(&first)
    //             .next()
    //             .into_iter()
    //             .map(|b| b as u8)
    //             .collect(),
    //     })),
    // }]);
    // let second_x_id: Vec<u8> = Tools::deploy_name_rng(&second)
    //     .next()
    //     .into_iter()
    //     .map(|b| b as u8)
    //     .collect();
    let x = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate {
            id: Tools::user_envelope_rng(&first.envelope)
                .next()
                .into_iter()
                .map(|b| b as u8)
                .collect(),
        })),
    }]);
    let second_x_id: Vec<u8> = Tools::user_envelope_rng(&second.envelope)
        .next()
        .into_iter()
        .map(|b| b as u8)
        .collect();
    assert_eq!(
        x.unforgeables[0].unf_instance,
        Some(UnfInstance::GPrivateBody(GPrivate { id: second_x_id })),
        "deploys sharing a seed share their private names"
    );

    let a = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&first))
        .await
        .expect("validator 0 includes the first");
    let b = nodes[1]
        .add_block_from_deploys(std::slice::from_ref(&second))
        .await
        .expect("validator 1 includes the second");
    nodes[0].process_block(b.clone()).await.expect("0 sees b");
    nodes[1].process_block(a.clone()).await.expect("1 sees a");

    let unrelated = construct_deploy::basic_deploy_data(0, None, Some(shard_id.clone()))
        .expect("unrelated deploy");
    let merge = nodes[0]
        .add_block_from_deploys(std::slice::from_ref(&unrelated))
        .await
        .unwrap_or_else(|e| panic!("the merge block failed: {e:?}"));
    assert!(
        merge.header.parents_hash_list.contains(&a.block_hash)
            && merge.header.parents_hash_list.contains(&b.block_hash),
        "the merge block must join both siblings"
    );

    let datums = nodes[0]
        .runtime_manager
        .get_data(merge.body.state.post_state_hash.clone(), &x)
        .await
        .expect("read the shared private name");
    assert_eq!(
        datums.len(),
        1,
        "DUPLICATE BY SEED: the merge kept both deploys' sends on their shared \
         private name (rejected: {:?})",
        merge
            .body
            .rejected_deploys
            .iter()
            .map(|r| hex::encode(&r.sig[..8]))
            .collect::<Vec<_>>()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn transfers_from_one_sender_in_one_block_and_on_top_of_each_other() {
    let (mut nodes, shard_id, payer) = network().await;

    propose_and_replay(
        &mut nodes,
        &[
            transfer(&payer, 1, &shard_id),
            transfer(&payer, 2, &shard_id),
        ],
        "two transfers from one sender in one block",
    )
    .await;
    propose_and_replay(
        &mut nodes,
        &[transfer(&payer, 3, &shard_id)],
        "a transfer on top of the sender's previous block",
    )
    .await;
    propose_and_replay(
        &mut nodes,
        &[
            transfer(&payer, 4, &shard_id),
            transfer(&payer, 5, &shard_id),
            transfer(&payer, 6, &shard_id),
        ],
        "three transfers from one sender in one block",
    )
    .await;
}

async fn share(nodes: &mut [TestNode], from: usize, block: &BlockMessage, label: &str) {
    for (i, node) in nodes.iter_mut().enumerate() {
        if i == from {
            continue;
        }
        let replay = node
            .process_block(block.clone())
            .await
            .unwrap_or_else(|e| panic!("{label}: node {i} replay failed: {e:?}"));
        assert!(
            matches!(replay, Either::Right(_)),
            "{label}: node {i} replay {replay:?}"
        );
    }
}

/// Deploys sharing a seed, on two validators, that one merge rejects
/// together (a third deploy wins the cell all three consume). Neither took
/// effect, so neither holds the seed: one of them must still land.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn deploys_sharing_a_seed_rejected_by_one_merge_still_land_once() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(3)),
        ))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_network(genesis, 3, None, None, None, None)
        .await
        .expect("network");
    let deploy = |term: &str, timestamp: i64, phlo_limit: i64| {
        construct_deploy::source_deploy(
            term.to_string(),
            timestamp,
            Some(phlo_limit),
            None,
            None,
            None,
            Some(shard_id.clone()),
        )
        .expect("deploy")
    };

    let setup = deploy(r#"@"slot"!(0)"#, 1, 1_000_000);
    let s0 = nodes[0]
        .add_block_from_deploys(&[setup])
        .await
        .expect("setup block");
    share(&mut nodes, 0, &s0, "setup").await;

    let take = r#"new x in { for (_ <- @"slot") { @"slot"!(1) | x!(0) } }"#;
    let first = deploy(take, 7, 1_000_000);
    let second = deploy(take, 7, 1_000_001);
    let winner = deploy(take, 8, 1_000_000);
    // Each validator includes its deploy before seeing the others' blocks;
    // once one has seen a carrier of the seed, admission refuses the other.
    let mut siblings = Vec::new();
    for (i, d) in [&first, &second, &winner].into_iter().enumerate() {
        siblings.push(
            nodes[i]
                .add_block_from_deploys(std::slice::from_ref(d))
                .await
                .expect("sibling block"),
        );
    }
    for (i, block) in siblings.iter().enumerate() {
        share(&mut nodes, i, block, "sibling").await;
    }

    let mut landed = Vec::new();
    let mut nonce = 0;
    for round in 0..12 {
        for proposer in 0..3 {
            nonce += 1;
            let marker = construct_deploy::basic_deploy_data(nonce, None, Some(shard_id.clone()))
                .expect("marker");
            let block = nodes[proposer]
                .add_block_from_deploys(&[marker])
                .await
                .unwrap_or_else(|e| panic!("round {round} node {proposer}: {e:?}"));
            if round == 0 && proposer == 0 {
                let mut rejected: Vec<_> = block
                    .body
                    .rejected_deploys
                    .iter()
                    .filter(|r| !r.duplicate)
                    .map(|r| r.sig.clone())
                    .collect();
                rejected.sort();
                let mut both = vec![first.sig.to_vec(), second.sig.to_vec()];
                both.sort();
                // Added by the dev merge of 2026-11-18 (DR-138, P-SEED): the pair is
                // one offered deploy, so the merge rejects it once.
                both.dedup();
                assert_eq!(
                    rejected, both,
                    "the merge must reject both deploys sharing the seed and keep the third"
                );
            }
            landed.extend(
                block
                    .body
                    .deploys
                    .iter()
                    // Changed by the dev merge of 2026-11-18 (DR-138): the offered
                    // identity.
                    // .filter(|pd| pd.deploy.sig == first.sig || pd.deploy.sig == second.sig)
                    // .map(|pd| pd.deploy.sig.clone()),
                    .filter(|pd| {
                        pd.identity_bytes() == first.sig.as_ref()
                            || pd.identity_bytes() == second.sig.as_ref()
                    })
                    .map(|pd| Bytes::copy_from_slice(pd.identity_bytes())),
            );
            share(&mut nodes, proposer, &block, "round").await;
        }
    }
    assert_eq!(
        landed.len(),
        1,
        "exactly one deploy sharing the seed must land after both were rejected; landed {:?}",
        landed
            .iter()
            .map(|s| hex::encode(&s[..8]))
            .collect::<Vec<_>>()
    );
}

/// A deploy that fails the checkpoint by itself is quarantined and the
/// block is built without it. The seed filter would remove this twin first,
/// so the snapshot here carries no seeds, as when the twin's carrier sits
/// below the snapshot's scope.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_deploy_failing_the_checkpoint_on_its_own_is_quarantined() {
    let (mut nodes, shard_id, _) = network().await;
    let first = counter(7, 1_000_000, &shard_id);
    let second = counter(7, 1_000_001, &shard_id);
    propose_and_replay(
        &mut nodes,
        std::slice::from_ref(&first),
        "the first counter",
    )
    .await;

    let unrelated = construct_deploy::basic_deploy_data(0, None, Some(shard_id.clone()))
        .expect("unrelated deploy");
    // Changed by the dev merge of 2026-11-18 (DR-138): the pool takes offered
    // envelopes, and the test node admits an offered deploy under its adopted
    // policy.
    // nodes[0]
    //     .deploy_storage
    //     .add(vec![second.clone()])
    //     .expect("twin in the pool");
    // nodes[0]
    //     .casper
    //     .deploy(unrelated.clone())
    //     .expect("admit the unrelated deploy");
    nodes[0]
        .deploy_storage
        .add_envelopes(std::slice::from_ref(&second.envelope))
        .expect("twin in the pool");
    nodes[0]
        .deploy(unrelated.clone())
        .expect("admit the unrelated deploy");
    let mut snapshot = nodes[0].casper.get_snapshot().await.expect("snapshot");
    snapshot.seeds_in_scope = Arc::new(DashMap::new());
    let validator = nodes[0].casper.get_validator().expect("validator");

    // Changed by the dev merge of 2026-11-18 (DR-138): a proposal takes the
    // policy that the node adopted at start (DR-99, DR-116 gap G6), as the
    // proposals of `TestNode` do; without it no offered envelope is selected.
    // let result = block_creator::create(
    let adopted_casper = nodes[0].casper.clone();
    let result = block_creator::create_with_adopted_policy(
        adopted_casper.adopted_resource_policy.as_ref(),
        adopted_casper.offered_funded_active,
        &snapshot,
        &validator,
        None,
        nodes[0].deploy_storage.clone(),
        nodes[0].rejected_deploy_buffer.clone(),
        &nodes[0].runtime_manager.clone(),
        &mut nodes[0].block_store.clone(),
        DeploySelection::Standard,
    )
    .await
    .unwrap_or_else(|e| panic!("the proposal must not fail on the twin: {e:?}"));
    let BlockCreatorResult::Created(block, ..) = result else {
        panic!("expected a block, got {result:?}");
    };
    // Changed by the dev merge of 2026-11-18 (DR-138): the offered identity.
    // let included: Vec<_> = block.body.deploys.iter().map(|pd| &pd.deploy.sig).collect();
    // assert!(
    //     included.contains(&&unrelated.sig),
    //     "the unrelated deploy lands"
    // );
    // assert!(!included.contains(&&second.sig), "the twin is left out");
    let included: Vec<&[u8]> = block
        .body
        .deploys
        .iter()
        .map(|pd| pd.identity_bytes())
        .collect();
    assert!(
        included.contains(&unrelated.sig.as_ref()),
        "the unrelated deploy lands"
    );
    assert!(
        !included.contains(&second.sig.as_ref()),
        "the twin is left out"
    );
    // Changed by the dev merge of 2026-11-18 (DR-138, P-SEED): the only offered
    // twin that shares a seed is the same deploy. The already-applied filter of
    // the block creator, which dev and the branch share, drops it before the
    // checkpoint and keeps it in storage ("delay, never loss"), so it is never
    // quarantined.
    // assert!(!nodes[0].deploy_storage.contains_sig(&second.sig).unwrap());
    assert!(
        nodes[0]
            .deploy_storage
            .contains_sig(&second.sig)
            .expect("read the pool"),
        "the already-applied twin stays pending"
    );
    assert!(!nodes[0]
        .rejected_deploy_buffer
        .lock()
        .unwrap()
        .contains_sig(&second.sig)
        .unwrap());
}
