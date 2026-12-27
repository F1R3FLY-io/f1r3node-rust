//! Support of the N4 suite (`n4.rs` and `n4_v6.rs`). It gives the families of space terms, the
//! network, the payers and the user deploys of space terms. It also gives the steps that create,
//! propose, validate and replay a block, and the reads of the deliveries of a family.
//!
//! The network follows `casper/tests/slashing/equivocation_agreement.rs`. It runs on the test
//! genesis, and each node keeps its own RSpace. A node of this network replays each block that it
//! validates (`validate_block_checkpoint`). The deploys follow
//! `casper/tests/multi_node/search_charge_merge.rs`. `construct_deploy::source_deploy` signs a
//! deploy, and `Casper::deploy` admits it, as `TestNode::create_block` does.

use std::collections::BTreeSet;
use std::time::Duration;

use casper::rust::block_status::{BlockError, ValidBlock};
use casper::rust::casper::Casper;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::signed::Signed;
use models::rhoapi::expr::ExprInstance;
use models::rust::block::state_hash::StateHash;
use models::rust::casper::protocol::casper_message::{BlockMessage, DeployData, Event};
use models::rust::utils::new_gstring_par;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::{GenesisBuilder, GenesisContext};

/// The phlo limit of each N4 deploy. The phlo price is 1, so a deploy precharges `PHLO` from the
/// vault of its payer and costs at most `PHLO`.
pub const PHLO: i64 = 1_000_000;

/// The number of genesis vault keys that pay the N4 deploys. A test makes at most seventeen
/// deploys, so each key pays for at most nine. Each genesis vault holds 9,000,000, so a key holds
/// at least `PHLO` before its ninth deploy.
pub const PAYERS: usize = 2;

/// The time limit of the validation or the replay of a forged block. A validation that does not
/// end within it fails the test.
pub const VALIDATION_TIMEOUT: Duration = Duration::from_secs(600);

/// A durable family of N4: a space with records on `a`, a waiter on `b`, and a touch that takes a
/// record, fires the waiter and stores a record (the stored families of P7).
pub struct Family {
    pub label: &'static str,
    urn: &'static str,
    ctor: &'static str,
    state: &'static str,
    touch: &'static str,
}

/// The eight families of N4, one for each collection kind. The queue and the set stay first,
/// because the concurrent rows and the tampered rows take them by position.
pub const FAMILIES: [Family; 8] = [
    Family {
        label: "queue",
        urn: "rho:space:hashmap:queue",
        ctor: r#""default""#,
        state: r#"a!(1) | a!(2) | a!(3) | for (@2 <- b) { out!(["fired", 2]) }"#,
        touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10) } | b!(2)"#,
    },
    Family {
        label: "set",
        urn: "rho:space:hashmap:set",
        ctor: r#""default""#,
        state: r#"a!(1) | a!(1) | a!(2) | for (@3 <- b) { out!(["fired", 3]) }"#,
        touch: r#"for (@1 <- a) { out!(["take", 1]) | a!(11) } | b!(3)"#,
    },
    Family {
        label: "priorityqueue",
        urn: "rho:space:hashmap:priorityqueue",
        ctor: r#""default""#,
        state: r#"a!(1; priority=1) | a!(2; priority=0) | a!(3) |
for (@z <- b ~ (; priority=0)) { out!(["fired", z]) }"#,
        touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10; priority=1) } | b!(9; priority=0)"#,
    },
    Family {
        label: "vectordb",
        urn: "rho:space:hashmap:vectordb",
        ctor: r#""default"; capacity=16, dimensions=2"#,
        state: r#"a!([1.0, 0.0]) | a!([0.6, 0.8]) |
for (@w <- b ~ ([0.0, 1.0]; threshold=0.9)) { out!(["fired", w]) }"#,
        touch: r#"for (@x <- a ~ ([1.0, 0.0])) { out!(["take", x]) | a!([0.0, 2.0]) } | b!([0.0, 1.0])"#,
    },
    Family {
        label: "pathmap",
        urn: "rho:space:pathmap:bag",
        ctor: r#""default""#,
        state: r#"use space { @[*a, 1]!(5) | @[*a, 2]!(6) } | for (@v <- b) { out!(["fired", v]) }"#,
        touch: r#"for (@v <- a) { out!(["take", v]) } | use space { @[*b, 3]!(7) }"#,
    },
    Family {
        label: "bag",
        urn: "rho:space:hashmap:bag",
        ctor: r#""default""#,
        state: r#"a!(1) | a!(2) | a!(3) | for (@2 <- b) { out!(["fired", 2]) }"#,
        touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10) } | b!(2)"#,
    },
    Family {
        label: "stack",
        urn: "rho:space:hashmap:stack",
        ctor: r#""default""#,
        state: r#"a!(1) | a!(2) | a!(3) | for (@2 <- b) { out!(["fired", 2]) }"#,
        touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10) } | b!(2)"#,
    },
    // A cell holds at most one record and one waiter (specification, rule CL-1), so the state
    // stores one record. The take empties the cell before the touch stores the next record.
    Family {
        label: "cell",
        urn: "rho:space:hashmap:cell",
        ctor: r#""default""#,
        state: r#"a!(1) | for (@2 <- b) { out!(["fired", 2]) }"#,
        touch: r#"for (@x <- a) { out!(["take", x]) | a!(x + 10) } | b!(2)"#,
    },
];

impl Family {
    /// The public channel that holds the handle and the names `a` and `b`.
    fn stash(&self, scope: &str) -> String { format!("rrs-n4-stash-{scope}-{}", self.label) }

    /// The public channel of the deliveries of the family.
    pub fn deliveries(&self, scope: &str) -> String { format!("rrs-n4-out-{scope}-{}", self.label) }

    /// The deploy that creates the space, its records and its waiter, and stores the handle and
    /// the names on the stash of `scope`.
    pub fn creation(&self, scope: &str) -> String {
        format!(
            r#"new factory(`{urn}`), out in {{
  for (space <- factory!?({ctor})) {{
    for (a <- space!?("gensym")) {{
      for (b <- space!?("gensym")) {{
        @"{stash}"!(*space, *a, *b) | {state}
      }}
    }}
  }} |
  for (@value <= out) {{ @"{channel}"!(value) }}
}}"#,
            urn = self.urn,
            ctor = self.ctor,
            stash = self.stash(scope),
            state = self.state,
            channel = self.deliveries(scope),
        )
    }

    /// The deploy that calls the handle method `config` and touches the stored state.
    pub fn touching(&self, scope: &str) -> String {
        format!(
            r#"new out in {{
  for (space, a, b <<- @"{stash}") {{
    for (@config <- space!?("config")) {{ out!(["config", config]) }} | {touch}
  }} |
  for (@value <= out) {{ @"{channel}"!(value) }}
}}"#,
            stash = self.stash(scope),
            touch = self.touch,
            channel = self.deliveries(scope),
        )
    }
}

/// The tags of the deliveries `[tag, …]` on the public channel `channel` at the state `root`, as
/// `runtime_manager` reads them.
pub async fn tags_at_root(
    runtime_manager: &RuntimeManager,
    root: &StateHash,
    channel: &str,
) -> BTreeSet<String> {
    let data = runtime_manager
        .get_data(
            root.clone(),
            &new_gstring_par(channel.to_string(), Vec::new(), false),
        )
        .await
        .expect("the runtime manager reads the state");
    data.iter()
        .filter_map(|value| match value.exprs.first()?.expr_instance.as_ref()? {
            ExprInstance::EListBody(list) => {
                match list.ps.first()?.exprs.first()?.expr_instance.as_ref()? {
                    ExprInstance::GString(tag) => Some(tag.clone()),
                    _ => None,
                }
            }
            _ => None,
        })
        .collect()
}

/// True when `event` is a COMM in which a receive that is neither persistent nor a peek takes a
/// persistent datum. The N4 terms send no persistent datum. So such a COMM is a space row that
/// reads the persistent config record on `C(sid)`, as the anchor of a space job does (rule R0).
pub fn reads_config_record(event: &Event) -> bool {
    match event {
        Event::Comm(comm) => {
            !comm.consume.persistent
                && comm.peeks.is_empty()
                && comm.produces.iter().any(|produce| produce.persistent)
        }
        Event::Produce(_) | Event::Consume(_) => false,
    }
}

/// A network of `validators` nodes on the test genesis with `validators` validators. Each node
/// keeps its own RSpace, which starts with the genesis state.
pub async fn network(validators: usize) -> (GenesisContext, Vec<TestNode>) {
    let parameters = GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(validators));
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(Some(parameters))
        .await
        .expect("the test genesis builds");
    let nodes =
        TestNode::create_network_with_overrides(genesis.clone(), validators, ShardOverrides {
            own_rspace: true,
            ..Default::default()
        })
        .await
        .expect("the network starts");
    (genesis, nodes)
}

/// The genesis vault key that pays the deploy with the index `index`. The deploys of a test
/// alternate between the first [`PAYERS`] genesis vault keys.
pub fn payer(genesis: &GenesisContext, index: usize) -> &PrivateKey {
    &genesis.genesis_vaults[index % PAYERS].0
}

/// The user deploy of `term` that `signer` signs, with the time stamp `time_stamp` and the phlo
/// limit [`PHLO`], for the shard of `genesis`.
pub fn space_deploy(
    genesis: &GenesisContext,
    signer: &PrivateKey,
    term: &str,
    time_stamp: i64,
) -> Signed<DeployData> {
    shard_space_deploy(&genesis.genesis_block.shard_id, signer, term, time_stamp)
}

/// The user deploy of `term` that `signer` signs, with the time stamp `time_stamp` and the phlo
/// limit [`PHLO`], for the shard `shard_id`.
pub fn shard_space_deploy(
    shard_id: &str,
    signer: &PrivateKey,
    term: &str,
    time_stamp: i64,
) -> Signed<DeployData> {
    construct_deploy::source_deploy(
        term.to_string(),
        time_stamp,
        Some(PHLO),
        None,
        Some(signer.clone()),
        None,
        Some(shard_id.to_string()),
    )
    .expect("the signer signs the deploy")
}

/// Lets `node` admit `deploys` and create a block from its deploy pool. The block is not in the
/// DAG of `node`.
pub async fn create(node: &mut TestNode, deploys: &[Signed<DeployData>]) -> BlockMessage {
    for deploy in deploys {
        let admitted = node
            .casper
            .deploy(deploy.clone(), None)
            .expect("the deploy admission completes");
        assert!(
            matches!(admitted, Either::Right(_)),
            "the node admits the deploy: {admitted:?}"
        );
    }
    node.create_block_unsafe(&[])
        .await
        .expect("the node creates a block")
}

/// Lets `nodes[proposer]` admit `deploys`, create a block, and add the block to its own DAG.
pub async fn propose(
    nodes: &mut [TestNode],
    proposer: usize,
    deploys: &[Signed<DeployData>],
) -> BlockMessage {
    let block = create(&mut nodes[proposer], deploys).await;
    accept(&mut nodes[proposer], &block).await;
    block
}

/// Asserts that `node` validates `block` and adds it to its DAG.
pub async fn accept(node: &mut TestNode, block: &BlockMessage) {
    let status = node
        .process_block(block.clone())
        .await
        .expect("the validation completes");
    assert!(
        matches!(status, Either::Right(ValidBlock::Valid)),
        "the node accepts the block: {status:?}"
    );
}

/// Asserts that the validator `node` replays `block` and accepts it. Before the replay, `node`
/// holds no post-state of `block`. After the replay, it holds that post-state.
pub async fn replay(node: &mut TestNode, block: &BlockMessage) {
    assert!(
        !holds_post_state(node, block),
        "the validator holds no post-state of the block before its replay"
    );
    accept(node, block).await;
    assert!(
        holds_post_state(node, block),
        "the validator holds the post-state of the block after its replay"
    );
}

/// The validation status of `block` on `node`, for a block that must be rejected.
pub async fn rejection(node: &mut TestNode, block: &BlockMessage) -> BlockError {
    match node
        .process_block(block.clone())
        .await
        .expect("the validation completes")
    {
        Either::Left(error) => error,
        Either::Right(_) => panic!("the node accepts a block that it must reject"),
    }
}

/// True when `node` holds the post-state of `block` in its own RSpace.
fn holds_post_state(node: &TestNode, block: &BlockMessage) -> bool {
    node.runtime_manager
        .has_root(&Blake2b256Hash::from_bytes_prost(
            &block.body.state.post_state_hash,
        ))
        .expect("the node reads its history")
}
