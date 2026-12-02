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

// Retired by the ca-canary merge of 2026-11-28 (D.1, review F3 (a) and F5): imports whose only user
// retires. Restore:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '13,13p'

// Retired by the ca-canary merge of 2026-11-28 (D.1, review F3 (a) and F5): imports whose only user
// retires. Restore:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '15,18p'
// Changed by the dev merge of 2026-11-18 (DR-138): offered deploys.
// use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::tools::Tools;
// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the post-root
// and the void reason of a protocol-6 record.
use casper::rust::v6::record::ExecutionRecord;
// use crypto::rust::signatures::signed::Signed;
// Retired by the ca-canary merge of 2026-11-28 (D.1, review F3 (a) and F5): imports whose only user
// retires. Restore:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '23,23p'
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GPrivate, GUnforgeable, Par};
// use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData};
use models::rust::casper::protocol::casper_message::BlockMessage;
use num_bigint::BigInt;
use prost::bytes::Bytes;
use rholang::rust::interpreter::rho_type::RhoBigInt;
// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): an import
// whose only user, the payer's address, retires. Restore:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '31,31p'
use rspace_plus_plus::rspace::history::Either;
use serial_test::serial;

use crate::helper::offered_deploy::{self as construct_deploy, OfferedDeploy};
use crate::helper::test_node::TestNode;
// Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the records of
// protocol-6 blocks.
use crate::helper::v6_network::records_of;
use crate::util::genesis_builder::GenesisBuilder;

const RECIPIENT: &str = "1111LAd2PWaHsw84gxarNx99YVK2aZhCThhrPsWTV7cs1BPcvHftP";

// Changed by the dev merge of 2026-11-18 (DR-138): offered deploys.
// fn transfer(payer: &str, timestamp: i64, shard_id: &str) -> Signed<DeployData> {
// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): protocol 6
// refuses a vault transfer and an authorization key (SystemVaultV6.rho:29-31, :39-41). A deployment
// moves REV with `rho:rev:wallet` at its top level, from the deployer id of its signer (decision
// 70; offered_transfer_spec.rs:79-86), so the payer's address retires. It was:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '43,69p'
fn transfer(timestamp: i64, shard_id: &str) -> OfferedDeploy {
    transfer_with_phlo(timestamp, 1_000_000, shard_id)
}

fn transfer_with_phlo(timestamp: i64, phlo_limit: i64, shard_id: &str) -> OfferedDeploy {
    let term = r#"
        new wallet(`rho:rev:wallet`), ret,
            deployerId(`rho:system:deployerId`), deployId(`rho:system:deployId`) in {
            wallet!("transfer", (*deployerId, "RECIPIENT", 1), *ret) |
            for (@result <- ret) { deployId!(result) }
        }
    "#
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

// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): every
// validator of the genesis is a test node, because an engine fixes the record of a block, where the
// block's effects exist, only once a finalizing stake orders the block: more than half of the
// bonded stake, at a fault tolerance of at least 0.1 (clique_oracle.rs:78-100). The transfers move
// REV from their signer, so the payer's address retires. It was:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '129,147p'
async fn network() -> (Vec<TestNode>, String) {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(2)),
        ))
        .await
        .expect("genesis");
    let shard_id = genesis.genesis_block.shard_id.clone();
    let nodes = TestNode::create_network(genesis, 2, None, None, None, None)
        .await
        .expect("network");
    (nodes, shard_id)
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
    // Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the last
    // block of the run, whose record shows that the engines executed every block.
    let mut last_block = None;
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
        // Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29).
        last_block = Some(block.block_hash.clone());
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
    // Added by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): a
    // protocol-6 validator does not execute a block that it validates, and the engines execute the
    // blocks in their order (v6_order_then_execute.rs
    // validators_agree_on_racing_blocks_without_merging_or_replaying_on_the_consensus_path). Both
    // engines fix the record of the last block without voiding it, at one post-root, so no run of
    // the colliding deploys stopped the executors.
    let last_block = last_block.expect("the run proposes a block in every round");
    let records = records_of(nodes, &last_block).await;
    assert!(
        records.iter().all(|record| {
            record.void_reason().is_none() && record.post_root() == records[0].post_root()
        }),
        "{label}: the engines voided the last block or fixed different roots for it"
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
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // network no longer returns the payer's address. The line was
    // `let (mut nodes, shard_id, _) = network().await;`.
    let (mut nodes, shard_id) = network().await;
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
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // network no longer returns the payer's address. The line was
    // `let (mut nodes, shard_id, _) = network().await;`.
    let (mut nodes, shard_id) = network().await;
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

// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
// pre-state and the post-state of a protocol-6 block are the root that its proposer attests
// (engine.rs `create_block`), and the block's effects exist at the post-root of its record, so the
// caller names the state. The line was
// `async fn recipient_balance(node: &TestNode, block: &BlockMessage) -> BigInt {`.
async fn recipient_balance(node: &TestNode, state: &Bytes) -> BigInt {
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
        // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
        // exploratory dry run, which the retired wrapper `play_exploratory_deploy` called with the
        // same arguments, at the state that the caller names. The lines were
        // `.play_exploratory_deploy(`, `source,` and `&block.body.state.post_state_hash,`.
        .play_exploratory_dry_run(
            source,
            state,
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
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // network no longer returns the payer's address, and a transfer moves REV from its signer. It
    // was:
    // git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '367,369p'
    let (mut nodes, shard_id) = network().await;
    let first = transfer_with_phlo(7, 1_000_000, &shard_id);
    let second = transfer_with_phlo(7, 1_000_001, &shard_id);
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
    // Moved by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the two
    // balance reads follow the merge block, at the post-roots of the siblings' records (below). It
    // was:
    // git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '386,387p'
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

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // pre-state and the post-state of a protocol-6 block are the root that its proposer attests
    // (engine.rs `create_block`). The block's effects exist at the post-root of its record, which
    // the engines fix once a finalizing stake orders the block (v6_network.rs records_of). The
    // order runs the pair in the earlier sibling and refuses the later copy as already included
    // (gate.rs:177), so the post-root of each sibling's record and of the merge block's record
    // carries one transfer. It was:
    // git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '411,422p'
    let merge_record = records_of(&mut nodes, &merge.block_hash).await.remove(0);
    let a_record = records_of(&mut nodes, &a.block_hash).await.remove(0);
    let b_record = records_of(&mut nodes, &b.block_hash).await.remove(1);
    assert_eq!(
        recipient_balance(&nodes[0], a_record.post_root()).await,
        BigInt::from(1)
    );
    assert_eq!(
        recipient_balance(&nodes[1], b_record.post_root()).await,
        BigInt::from(1)
    );
    assert_eq!(
        recipient_balance(&nodes[0], merge_record.post_root()).await,
        BigInt::from(1),
        "DUPLICATE BY SEED: the order kept both transfers sharing key and \
         timestamp (gate verdicts: {:?})",
        a_record
            .gate()
            .iter()
            .chain(b_record.gate())
            .map(|entry| &entry.verdict)
            .collect::<Vec<_>>()
    );
}

/// Two deploys sharing a seed that touch nothing but their own first private
/// name, on two validators. Nothing makes them conflict, so a merge that
/// treats them as two deploys keeps both sends on the one shared name.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn private_sends_sharing_a_seed_on_two_validators_must_merge_to_one() {
    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // network no longer returns the payer's address. The line was
    // `let (mut nodes, shard_id, _payer) = network().await;`.
    let (mut nodes, shard_id) = network().await;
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
    // Added by the ca-canary merge of 2026-11-28 (D.1 scope B; window step 5, fix F25): node 1 takes
    // the merge block before the records, as in
    // `transfers_sharing_key_and_timestamp_on_two_validators_must_merge_to_one`. `records_of`
    // broadcasts the empty blocks that it proposes, and a block of node 0 that cites the merge block
    // is otherwise MissingBlocks on node 1 (v6_network.rs `broadcast`).
    let replay = nodes[1]
        .process_block(merge.clone())
        .await
        .unwrap_or_else(|e| panic!("merge replay failed: {e:?}"));
    assert!(
        matches!(replay, Either::Right(_)),
        "merge replay {replay:?}"
    );

    // Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): the
    // pre-state and the post-state of a protocol-6 block are the root that its proposer attests
    // (engine.rs `create_block`). The block's effects exist at the post-root of its record, which
    // the engines fix once a finalizing stake orders the block (v6_network.rs records_of). The
    // order runs the pair in the earlier sibling and refuses the later copy as already included
    // (gate.rs:177), so the post-root of the merge block's record holds one send on the shared
    // name. It was:
    // git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '512,528p'
    let merge_record = records_of(&mut nodes, &merge.block_hash).await.remove(0);
    let a_record = records_of(&mut nodes, &a.block_hash).await.remove(0);
    let b_record = records_of(&mut nodes, &b.block_hash).await.remove(0);
    let datums = nodes[0]
        .runtime_manager
        .get_data(merge_record.post_root().clone(), &x)
        .await
        .expect("read the shared private name");
    assert_eq!(
        datums.len(),
        1,
        "DUPLICATE BY SEED: the order kept both deploys' sends on their shared \
         private name (gate verdicts: {:?})",
        a_record
            .gate()
            .iter()
            .chain(b_record.gate())
            .map(|entry| &entry.verdict)
            .collect::<Vec<_>>()
    );
}

// Changed by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29; review
// finding 3): two transfers from one sender in one block both write the sender's balance cell. Each
// run of a protocol-6 block runs on the block's pre-state, and the merge keeps a run only when its
// footprint clashes with no run kept before it (executor.rs merge, footprint.rs), so the later
// transfer of the block is conflicted. Each transfer goes in a block of its own, on top of the
// block before it, and the recipient's balance at the post-root of the last block's record shows
// that all six landed. The test was
// `transfers_from_one_sender_in_one_block_and_on_top_of_each_other`. It was:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '531,561p'
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn transfers_from_one_sender_on_top_of_each_other() {
    let (mut nodes, shard_id) = network().await;

    for timestamp in 1..=5 {
        propose_and_replay(
            &mut nodes,
            &[transfer(timestamp, &shard_id)],
            "a transfer on top of the sender's previous block",
        )
        .await;
    }
    let last = propose_and_replay(
        &mut nodes,
        &[transfer(6, &shard_id)],
        "a transfer on top of the sender's previous block",
    )
    .await;
    let record = records_of(&mut nodes, &last.block_hash).await.remove(0);
    assert_eq!(
        recipient_balance(&nodes[0], record.post_root()).await,
        BigInt::from(6),
        "every transfer from the sender lands"
    );
}

// Retired by the ca-canary merge of 2026-11-28 (D.1; the user's ruling of 2026-11-29): `share` and
// `deploys_sharing_a_seed_rejected_by_one_merge_still_land_once`, whose only user `share` is. The
// test needs a merge that rejects a deploy so that recovery lands it again. A protocol-6 block
// carries no merge rejection (engine.rs create_block: `rejected_deploys: vec![]`), and its blocks
// run in one order in which a later copy of a deploy is refused as already included (gate.rs
// AlreadyIncluded). The amended
// `transfers_sharing_key_and_timestamp_on_two_validators_must_merge_to_one`,
// `private_sends_sharing_a_seed_on_two_validators_must_merge_to_one` and
// close_charge_spec::an_envelope_with_a_prior_status_is_refused_at_no_charge_and_replay_needs_the_same_prior
// check that the pair runs once. Restore:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '563,691p'

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F3 (a)
// and F5): `a_deploy_failing_the_checkpoint_on_its_own_is_quarantined`, which drives the branch's
// creator of offered blocks (`create_with_adopted_policy`) through its checkpoint, its quarantine
// and its already-applied filter. That creator retires. A protocol-6 block is built without a
// checkpoint (engine.rs `create_block`), its runs happen in the executor, and a later copy of an
// included offer is refused at no charge
// (close_charge_spec::an_envelope_with_a_prior_status_is_refused_at_no_charge_and_replay_needs_the_same_prior).
// Restore:
// git show 14b867d52:casper/tests/batch2/same_sender_transfer_spec.rs | sed -n '693,796p'
