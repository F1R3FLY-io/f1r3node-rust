// The recorded state-construction facts are consensus content. A block's
// body carries `applied_from_scope` (the user sigs whose chains its merge
// re-applied onto the base) and `merge_base` (the block whose committed
// state its pre-state derives from; empty where the header derives it) —
// state(B) = state(mergeBase) + appliedFromScope + deploys. The verdict
// plane walks these recorded pointers instead of re-deriving lineage, so
// a block recording facts its validator-recomputed merge did not produce
// must be invalid, the same contract as the rejected records.

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the invalid blocks of the retired checkpoint. Restore:
// git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '10,10p'

use casper::rust::block_status::{BlockError, InvalidBlock};
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the snapshot of the retired helper and the DAG and the floor of the retired merge-facts test.
// Restore:
// git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '13,15p'
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the block assembly and the checkpoint of the retired helper. Restore:
// git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '16,19p'
// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the engine builds the state, header and justifications of the block. It was
// `use models::rust::casper::protocol::casper_message::{Body, F1r3flyState, Header, Justification};`.
use models::rust::casper::protocol::casper_message::Body;
use prost::bytes::Bytes;
// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the block data of the retired checkpoint. Restore:
// git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '22,22p'
use rspace_plus_plus::rspace::history::Either;
use serial_test::serial;

use crate::helper::offered_deploy as construct_deploy;
use crate::helper::offered_deploy::OfferedDeploy;
use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

async fn two_validator_network() -> (Vec<TestNode>, String, Bytes) {
    let n_validators = 2usize;
    let genesis_parameters =
        GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(n_validators));
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(genesis_parameters))
        .await
        .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let genesis_hash = genesis.genesis_block.block_hash.clone();

    let mut nodes = TestNode::create_network(genesis, n_validators, None, None, None, None)
        .await
        .expect("create_network");
    for node in nodes.iter_mut() {
        node.allow_empty_blocks = true;
    }
    (nodes, shard_id, genesis_hash)
}

// Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the production checkpoint of a legacy body refuses offers (compute_state_with_bonds_envelopes:
// "offered envelopes execute in the v6 executor"), and the node runs protocol 6, so the engine of
// the node creates the block, and the tamper applies before the block is signed again. It was:
// sed -n '51,162p' ~/.claude/plans/ca-merge-d123-pre-apply/casper__tests__batch2__state_facts_spec.rs
async fn engine_block_with(
    node: &mut TestNode,
    deploys: Vec<OfferedDeploy>,
    tamper: impl FnOnce(&mut Body),
) -> models::rust::casper::protocol::casper_message::BlockMessage {
    let mut block = node
        .create_block_unsafe(&deploys)
        .await
        .expect("the engine creates the block");
    tamper(&mut block.body);
    node.validator_id_opt
        .clone()
        .expect("validator identity")
        .sign_block(&block)
}

// Retired by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review F5):
// the recorded merge facts of a merge of offered blocks. A protocol-6 block records its main parent
// as its merge base and no applied set (engine.rs create_block; validity.rs check_structure), and
// no shard of this branch builds the legacy merge facts of user deploys: the runtime manager
// refuses body-only deploys (DR-134) and plays no offer (D.1). Restore:
// git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '163,310p'

/// The consensus check, applied-set side: recording a sig the
/// validator-recomputed merge did not apply invalidates the block.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_block_lying_about_its_applied_set_is_invalid() {
    let (mut nodes, shard_id, _genesis_hash) = two_validator_network().await;

    let deploy = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::source_deploy_now_full(
            r#"@"sf_lie_a"!(1)"#.to_string(),
            None,
            None,
            Some(construct_deploy::DEFAULT_SEC.clone()),
            None,
            Some(shard_id.clone()),
        )
        .expect("build deploy")
    };
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
    // F5): the engine of the node creates the block. It was:
    // git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '331,334p'
    let lying_block = engine_block_with(&mut nodes[0], vec![deploy], |body| {
        body.applied_from_scope = vec![Bytes::from(vec![0xAB; 70])];
    })
    .await;

    let verdict = nodes[1]
        .process_block(lying_block)
        .await
        .expect("validator 2 processes the lying block");
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
    // F5): a protocol-6 block carries no merge results (validity.rs check_structure), so the
    // structural check of the receiving engine refuses any applied set. It was:
    // git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '340,345p'
    assert_eq!(
        verdict,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidFormat)),
        "a protocol-6 block that records an applied set must be invalid",
    );
}

/// The consensus check, base side: recording a base the
/// validator-recomputed merge did not derive invalidates the block.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn a_block_lying_about_its_merge_base_is_invalid() {
    let (mut nodes, shard_id, _genesis_hash) = two_validator_network().await;

    let deploy = {
        tokio::time::sleep(tokio::time::Duration::from_millis(2)).await;
        construct_deploy::source_deploy_now_full(
            r#"@"sf_lie_b"!(1)"#.to_string(),
            None,
            None,
            Some(construct_deploy::DEFAULT_SEC.clone()),
            None,
            Some(shard_id.clone()),
        )
        .expect("build deploy")
    };
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
    // F5): the engine of the node creates the block. It was:
    // git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '367,370p'
    let lying_block = engine_block_with(&mut nodes[0], vec![deploy], |body| {
        body.merge_base = Bytes::from(vec![0xCD; 32]);
    })
    .await;

    let verdict = nodes[1]
        .process_block(lying_block)
        .await
        .expect("validator 2 processes the lying block");
    // Changed by the ca-canary merge of 2026-11-28 (D.1, deletion-manifest.md section 1; review
    // F5): the merge base of a protocol-6 block must be its main parent (validity.rs
    // check_structure), so the structural check of the receiving engine refuses another base. It
    // was:
    // git show 14b867d52:casper/tests/batch2/state_facts_spec.rs | sed -n '376,381p'
    assert_eq!(
        verdict,
        Either::Left(BlockError::Invalid(InvalidBlock::InvalidFormat)),
        "a protocol-6 block whose merge base is not its main parent must be invalid",
    );
}
