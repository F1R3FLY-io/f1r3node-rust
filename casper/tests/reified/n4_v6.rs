//! N4 under protocol 7: Reified RSpaces under the execution, the record and the replay of the v6
//! executor, and under a network of v6 engines.
//!
//! A `ca-canary` node runs protocol 7 by default (`node/src/main/resources/defaults.conf`). A
//! protocol 7 block holds its deploys unexecuted. Each validator executes the ordered blocks, and
//! it fixes the record of a block when a later block cites that record. A validator whose own
//! record has the digest of the cited record fixes the cited record. Any other validator replays
//! the cited record with rigged replay (`BlockExecutor::replay`).
//!
//! The host RSpace takes matching candidates in a random order (`shuffle_with_index`), and a
//! space picks in that order too (decision 102). So two plays of a block can give two records,
//! and the replay of the record of another validator must give its post-state root.
//!
//! | Test | Property |
//! |---|---|
//! | `n4_v6_space_chain_play_replay` | A `BlockExecutor` executes seventeen blocks of one space deploy each. Eight create the space of each family, eight touch each space, and the last stores a second record in a full cell. Each deploy completes, except the last, which fails. The record of each block survives its encoding, and its replay gives its post-state root. At the last touch, the shard holds the config, a take and a fired waiter of each family. Two forgeries of the first record fail to replay: a changed post-state root, and a removed COMM that reads a config record. |
//! | `n4_v6_space_envelopes_merge` | One block holds the creations of a queue space and a set space, which two genesis vault keys pay. Both deploys complete, because their footprints do not clash. The next block holds two touches of the queue space, which the two keys pay. The first touch completes, and the second is conflicted, because both take records of one space. The record of each block survives its encoding and replays. At the touches, the shard holds the config, a take and a fired waiter of the queue. |
//! | `n4_v6_space_network_agrees` | Three validators propose sixteen space blocks in turn: the creation and the touch of each family. Then they propose empty blocks in turn, until each validator fixes a record of each space block. All validators fix the same post-state roots, and no validator records evidence. Each deploy completes on each validator. At the last touch, each validator reads the config, a take and a fired waiter of each family. |
//!
//! The executor tests run a `BlockExecutor` on the protocol 7 genesis of one validator, as
//! `casper/tests/v6/gated_executor_spec.rs` does. The network test runs three v6 engines on one
//! RSpace store, as `casper/tests/multi_node/v6_order_then_execute.rs` does. Each validator has
//! its own runtime manager and engine, and its engine keeps its records in the DAG storage of its
//! node (`V6Engine::new`). So each engine executes or replays each block itself.
//!
//! The families are those of `support::FAMILIES`. The deploys of a test alternate between two
//! genesis vault keys. Each deploy has a fixed time stamp and the phlo limit `support::PHLO`.

use std::collections::BTreeSet;
use std::sync::Arc;

use casper::rust::genesis::genesis::Genesis;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::{BlockRecord, EnvelopeOutcome, RecordEntry};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::record::ExecutionRecord;
use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::public_key::PublicKey;
use crypto::rust::signatures::signed::Signed;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, DeployData, F1r3flyState, Header, ProcessedDeploy,
};
use prost::bytes::Bytes;

use super::support::{
    payer, reads_config_record, shard_space_deploy, space_deploy, tags_at_root, FAMILIES, PAYERS,
    VALIDATION_TIMEOUT,
};
use crate::helper::test_node::TestNode;
use crate::helper::v6_network::{engine, propose_and_broadcast, v6_genesis_with, wake_until};
use crate::util::genesis_builder::GenesisBuilder;
use crate::util::rholang::resources::mk_runtime_manager;

/// The number of validators of the network test.
const VALIDATORS: usize = 3;

/// The largest number of empty blocks that the network test proposes after its space blocks. Each
/// validator must fix a record of each space block before that number.
const FIX_ROUNDS: usize = 240;

/// The deploy of `examples/reified_rspaces/cell_occupied.rho`. Its second send to the full cell
/// aborts the deploy with `CellOccupied`, an error that depends on the state of the cell.
const CELL_OCCUPIED: &str = r#"new factory(`rho:space:hashmap:cell`) in {
  for (cell <- factory!?("default")) {
    cell!?("produce", "counter", [1]);
    cell!?("produce", "counter", [2]).
  }
}"#;

/// The tags that a family delivers at its touch: the config of the handle, a take and a fired
/// waiter.
fn touched() -> BTreeSet<String> { BTreeSet::from(["config", "fired", "take"].map(String::from)) }

/// A protocol 7 shard without a network: a `BlockExecutor` on a runtime manager that holds the
/// genesis state, and the keys of the genesis.
struct Shard {
    runtime_manager: Arc<RuntimeManager>,
    executor: BlockExecutor,
    genesis_root: StateHash,
    shard_id: String,
    payers: Vec<PrivateKey>,
    proposer: PublicKey,
}

impl Shard {
    /// The protocol 7 genesis of one validator, with the default genesis vaults and the default
    /// resource policy, as `shard` of `casper/tests/v6/gated_executor_spec.rs` makes it.
    async fn new() -> Self {
        let (validators, vaults, mut genesis) =
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
        genesis.version = PROTOCOL_V7;
        let runtime_manager =
            mk_runtime_manager("rrs-n4-v6", Some(Genesis::default_mergeable_tags_arc())).await;
        let block = Genesis::create_genesis_block_with_policy(
            &runtime_manager,
            &genesis,
            Some(&ShardResourcePolicy::default()),
        )
        .await
        .expect("the protocol 7 genesis builds");
        let runtime_manager = Arc::new(runtime_manager);
        Shard {
            executor: BlockExecutor::new(Arc::clone(&runtime_manager), 2),
            runtime_manager,
            genesis_root: block.body.state.post_state_hash.clone(),
            shard_id: genesis.shard_id.clone(),
            payers: vaults
                .into_iter()
                .take(PAYERS)
                .map(|(key, _)| key)
                .collect(),
            proposer: validators
                .into_iter()
                .next()
                .expect("the genesis has a validator")
                .1,
        }
    }

    /// The user deploy of `term` with the index `index` and the time stamp `time_stamp`. The
    /// deploys alternate between the first [`PAYERS`] genesis vault keys.
    fn deploy(&self, index: usize, term: &str, time_stamp: i64) -> Signed<DeployData> {
        shard_space_deploy(
            &self.shard_id,
            &self.payers[index % PAYERS],
            term,
            time_stamp,
        )
    }

    /// The block `number` of the validator that holds `deploys`. A protocol 7 block holds its
    /// deploys unexecuted, so the block records no state.
    fn block(&self, number: i64, deploys: &[Signed<DeployData>]) -> BlockMessage {
        BlockMessage {
            block_hash: Bytes::from(format!("rrs-n4-v6-block-{number}").into_bytes()),
            header: Header {
                parents_hash_list: vec![],
                timestamp: number,
                version: 1,
                extra_bytes: Bytes::new(),
                chain_id: Bytes::new(),
            },
            body: Body {
                state: F1r3flyState {
                    pre_state_hash: Bytes::new(),
                    post_state_hash: Bytes::new(),
                    bonds: vec![],
                    block_number: number,
                },
                deploys: deploys
                    .iter()
                    .cloned()
                    .map(ProcessedDeploy::empty)
                    .collect(),
                rejected_deploys: vec![],
                system_deploys: vec![],
                extra_bytes: Bytes::new(),
                applied_from_scope: vec![],
                merge_base: Bytes::new(),
                v6: None,
            },
            justifications: vec![],
            sender: self.proposer.bytes.clone(),
            seq_num: i32::try_from(number).expect("the block number fits a sequence number"),
            sig: Bytes::new(),
            sig_algorithm: String::new(),
            shard_id: self.shard_id.clone(),
            extra_bytes: Bytes::new(),
        }
    }

    /// Executes `block` at `pre_root` and returns its record. Asserts that the record survives its
    /// encoding, and that the replay of the decoded record gives its post-state root.
    async fn play(&self, pre_root: &StateHash, block: &BlockMessage, label: &str) -> BlockRecord {
        let record = self
            .executor
            .execute(pre_root, block)
            .await
            .unwrap_or_else(|error| panic!("{label}: the block executes: {error:?}"));
        let decoded = BlockRecord::decode(&record.encode())
            .unwrap_or_else(|error| panic!("{label}: the record decodes: {error}"));
        assert_eq!(decoded, record, "{label}: the record survives its encoding");
        let replayed = self
            .executor
            .replay(&decoded, block)
            .await
            .unwrap_or_else(|error| panic!("{label}: the record replays: {error:?}"));
        assert_eq!(
            &replayed,
            record.post_root(),
            "{label}: the replay gives the post-state root"
        );
        record
    }
}

/// Asserts that the envelopes of `record` have the outcomes `expected`, in the order of the block.
fn assert_outcomes(record: &BlockRecord, expected: &[EnvelopeOutcome], label: &str) {
    let outcomes: Vec<EnvelopeOutcome> = record
        .executed()
        .into_iter()
        .map(|envelope| envelope.outcome)
        .collect();
    assert_eq!(outcomes, expected, "{label}: the outcomes of the envelopes");
}

/// `record` with the post-state root `post_root` and the entries `entries`. Every other part of
/// the record stays: the target, the roots before and after the user phase, the system deploys,
/// the gate, the settlement and the phlo of the close.
fn forged(record: &BlockRecord, post_root: StateHash, entries: Vec<RecordEntry>) -> BlockRecord {
    let forged = BlockRecord::new(
        record.target().clone(),
        record.pre_root().clone(),
        record.mid_root().clone(),
        post_root,
        entries,
        record.system_deploys().to_vec(),
    )
    .and_then(|forged| forged.with_gate(record.gate().to_vec()))
    .expect("the forgery is a well-formed record");
    let forged = match record.settlement() {
        Some(settlement) => forged.with_settlement(settlement.clone()),
        None => forged,
    };
    forged.with_close_phlo(record.close_phlo())
}

/// Asserts that the replay of `record` for `block` fails within [`VALIDATION_TIMEOUT`].
async fn assert_replay_fails(
    shard: &Shard,
    record: &BlockRecord,
    block: &BlockMessage,
    label: &str,
) {
    let replayed = tokio::time::timeout(VALIDATION_TIMEOUT, shard.executor.replay(record, block))
        .await
        .unwrap_or_else(|_| panic!("{label}: the replay completes"));
    assert!(
        replayed.is_err(),
        "{label}: the forged record replays to {replayed:?}"
    );
}

/// N4 under protocol 7: the play, the record and the replay of a chain of space blocks, and the
/// replay of two forged records.
#[serial_test::serial]
#[tokio::test]
async fn n4_v6_space_chain_play_replay() {
    let shard = Shard::new().await;
    let creations = FAMILIES
        .iter()
        .map(|family| (family.label, family.creation("v6-chain")));
    let touches = FAMILIES
        .iter()
        .map(|family| (family.label, family.touching("v6-chain")));
    let mut chain = Vec::with_capacity(2 * FAMILIES.len());
    let mut root = shard.genesis_root.clone();
    for (index, (number, (label, term))) in (1i64..).zip(creations.chain(touches)).enumerate() {
        let label = format!("block {number} {label}");
        let block = shard.block(number, &[shard.deploy(index, &term, number)]);
        let record = shard.play(&root, &block, &label).await;
        assert_outcomes(&record, &[EnvelopeOutcome::Completed], &label);
        root = record.post_root().clone();
        chain.push((block, record));
    }
    for family in &FAMILIES {
        assert_eq!(
            tags_at_root(
                &shard.runtime_manager,
                &root,
                &family.deliveries("v6-chain")
            )
            .await,
            touched(),
            "{}: the deliveries of the chain",
            family.label
        );
    }

    let index = chain.len();
    let number = i64::try_from(index + 1).expect("the block number fits");
    let full_cell = shard.block(number, &[shard.deploy(index, CELL_OCCUPIED, number)]);
    let record = shard.play(&root, &full_cell, "the full cell").await;
    assert_outcomes(&record, &[EnvelopeOutcome::Exhausted], "the full cell");

    let (block, record) = &chain[0];
    assert_eq!(
        &forged(
            record,
            record.post_root().clone(),
            record.entries().to_vec()
        ),
        record,
        "the forgery keeps every other part of the record"
    );
    let mut post_root = record.post_root().to_vec();
    post_root[0] ^= 0x01;
    let changed_root = forged(record, post_root.into(), record.entries().to_vec());
    assert_replay_fails(&shard, &changed_root, block, "a changed post-state root").await;
    let mut entries = record.entries().to_vec();
    let user_log = &mut entries[0].executed.user_log;
    let row = user_log
        .iter()
        .position(reads_config_record)
        .expect("the user log holds a COMM that reads the config record of a space");
    user_log.remove(row);
    let removed_comm = forged(record, record.post_root().clone(), entries);
    assert_replay_fails(
        &shard,
        &removed_comm,
        block,
        "a removed COMM of a space row",
    )
    .await;
    assert_eq!(
        &shard
            .executor
            .replay(record, block)
            .await
            .expect("the true record replays"),
        record.post_root(),
        "the true record replays to its post-state root"
    );
}

/// N4 under protocol 7: space deploys of one block merge when their footprints do not clash.
#[serial_test::serial]
#[tokio::test]
async fn n4_v6_space_envelopes_merge() {
    let shard = Shard::new().await;
    let [queue, set, ..] = &FAMILIES;
    let creations = shard.block(1, &[
        shard.deploy(0, &queue.creation("v6-merge"), 1),
        shard.deploy(1, &set.creation("v6-merge"), 2),
    ]);
    let created = shard
        .play(&shard.genesis_root, &creations, "the creations")
        .await;
    assert_outcomes(
        &created,
        &[EnvelopeOutcome::Completed, EnvelopeOutcome::Completed],
        "the creations",
    );
    let touches = shard.block(2, &[
        shard.deploy(0, &queue.touching("v6-merge"), 3),
        shard.deploy(1, &queue.touching("v6-merge"), 4),
    ]);
    let touch_record = shard
        .play(created.post_root(), &touches, "the touches")
        .await;
    assert_outcomes(
        &touch_record,
        &[EnvelopeOutcome::Completed, EnvelopeOutcome::Conflicted],
        "the touches",
    );
    assert_eq!(
        tags_at_root(
            &shard.runtime_manager,
            touch_record.post_root(),
            &queue.deliveries("v6-merge")
        )
        .await,
        touched(),
        "the deliveries of the queue"
    );
}

/// N4 under protocol 7: three validators propose space blocks in turn and fix the same records.
#[serial_test::serial]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn n4_v6_space_network_agrees() {
    let genesis = v6_genesis_with(Some(VALIDATORS)).await;
    let mut nodes = TestNode::create_v6_network(genesis.clone(), VALIDATORS)
        .await
        .expect("the network starts");
    let creations = FAMILIES
        .iter()
        .map(|family| (family.label, family.creation("v6-network")));
    let touches = FAMILIES
        .iter()
        .map(|family| (family.label, family.touching("v6-network")));
    let mut space_blocks = Vec::with_capacity(2 * FAMILIES.len());
    for (index, (stamp, (label, term))) in (1i64..).zip(creations.chain(touches)).enumerate() {
        let label = format!("block {stamp} {label}");
        let deploy = space_deploy(&genesis, payer(&genesis, index), &term, stamp);
        let block = propose_and_broadcast(
            &mut nodes,
            index % VALIDATORS,
            std::slice::from_ref(&deploy),
        )
        .await;
        assert!(
            matches!(block.body.deploys.as_slice(), [processed] if processed.deploy.sig == deploy.sig),
            "{label}: the block holds the deploy"
        );
        space_blocks.push((label, block.block_hash.clone()));
    }
    let fixed = |node: &TestNode| {
        space_blocks
            .iter()
            .all(|(_, block)| engine(node).executed(block).is_some())
    };
    let mut rounds = 0;
    while !wake_until(&nodes, 5, &fixed).await {
        assert!(
            rounds < FIX_ROUNDS,
            "each validator fixes a record of each space block"
        );
        let proposer = (space_blocks.len() + rounds) % VALIDATORS;
        propose_and_broadcast(&mut nodes, proposer, &[]).await;
        rounds += 1;
    }
    for (label, block) in &space_blocks {
        let root = engine(&nodes[0]).executed(block);
        for (index, node) in nodes.iter().enumerate() {
            assert_eq!(
                engine(node).executed(block),
                root,
                "{label}: validator {index} fixes the root of validator 0"
            );
            let record = engine(node)
                .record(block)
                .unwrap_or_else(|| panic!("{label}: validator {index} keeps the record"));
            assert_outcomes(
                &record,
                &[EnvelopeOutcome::Completed],
                &format!("{label} at validator {index}"),
            );
        }
    }
    for (index, node) in nodes.iter().enumerate() {
        assert!(
            engine(node).evidence().is_empty(),
            "validator {index} records no evidence"
        );
    }
    let (_, last) = space_blocks.last().expect("the network has space blocks");
    for (index, node) in nodes.iter().enumerate() {
        let root = engine(node)
            .executed(last)
            .expect("the validator fixes the last space block");
        for family in &FAMILIES {
            assert_eq!(
                tags_at_root(
                    &node.runtime_manager,
                    &root,
                    &family.deliveries("v6-network")
                )
                .await,
                touched(),
                "{}: the deliveries at validator {index}",
                family.label
            );
        }
    }
}
