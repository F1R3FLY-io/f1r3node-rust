// Added by the ca-canary merge of 2026-11-25 (DR-139 item 15; step 5, round 2 finding 1): a replay
// that fails because this node lacks a block or a root is a `Fault`. The engine returns it from
// `tick`, applies nothing, reports no evidence, and replays the record again on the next wake. A
// replay that differs from the record still reports an invalid record (design section 6).
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use casper::rust::errors::CasperError;
use casper::rust::util::construct_deploy::DEFAULT_SEC;
use casper::rust::v6::backend::{ExecutionBackend, ReplayFailureV6};
use casper::rust::v6::block_record::BlockRecord;
use casper::rust::v6::body::StateHash;
use casper::rust::v6::core::CoreParams;
use casper::rust::v6::engine::V6Parts;
use casper::rust::v6::evidence::{InvalidRecordReason, MemoryEvidenceSink, Offence};
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::inclusion::GateScreen;
use casper::rust::v6::record::{ExecutionRecord, Prior};
use casper::rust::v6::validators::AttestedRootValidators;
use casper::rust::v6::validity::Limits;
use casper::rust::v6::V6Engine;
use models::rust::casper::protocol::casper_message::BlockMessage;
use models::rust::deploy_id::DeployIdV6;
use shared::rust::store::key_value_store::MissingBlockContext;

use crate::helper::offered_deploy;
use crate::helper::test_node::TestNode;
use crate::helper::v6_network::{broadcast, engine, propose, propose_and_broadcast, v6_genesis};

#[derive(Clone, Copy)]
enum Answer {
    Recorded,
    Differs,
}

struct ScriptedReplay {
    inner: BlockExecutor,
    faults: AtomicUsize,
    answer: Answer,
    replays: AtomicUsize,
}

#[async_trait::async_trait]
impl ExecutionBackend for ScriptedReplay {
    type Record = BlockRecord;

    async fn execute(
        &self,
        pre_root: &StateHash,
        block: &BlockMessage,
    ) -> Result<BlockRecord, CasperError> {
        self.inner.execute(pre_root, block).await
    }

    async fn replay(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
    ) -> Result<StateHash, CasperError> {
        self.inner.replay(record, block).await
    }

    async fn replay_after(
        &self,
        record: &BlockRecord,
        block: &BlockMessage,
        _prior: &Prior,
    ) -> Result<StateHash, ReplayFailureV6> {
        self.replays.fetch_add(1, Ordering::SeqCst);
        let faulted = self
            .faults
            .fetch_update(Ordering::SeqCst, Ordering::SeqCst, |left| {
                left.checked_sub(1)
            })
            .is_ok();
        match (faulted, self.answer) {
            (true, _) => Err(ReplayFailureV6::classify(CasperError::BlockNotHeld(
                block.block_hash.clone(),
                MissingBlockContext::new("a scripted replay"),
            ))),
            (false, Answer::Recorded) => Ok(record.post_root().clone()),
            (false, Answer::Differs) => Err(ReplayFailureV6::Differs(
                "a scripted replay difference".to_string(),
            )),
        }
    }
}

async fn network_with_records() -> Vec<TestNode> {
    let genesis = v6_genesis().await;
    let shard_id = genesis.genesis_block.shard_id.clone();
    let mut nodes = TestNode::create_v6_network(genesis, 3)
        .await
        .expect("a protocol-6 network");
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("the clock is after the epoch")
        .as_millis();
    let offer = offered_deploy::source_deploy(
        "new x in { x!(1) | for (_ <- x) { Nil } }".to_string(),
        i64::try_from(now).expect("the time fits an i64"),
        None,
        None,
        Some(DEFAULT_SEC.clone()),
        None,
        Some(shard_id),
    )
    .expect("an owner-direct offer");
    let id = DeployIdV6::try_from(offer.sig.to_vec()).expect("an offered deploy id has 32 bytes");
    let admitted = nodes[0].deploy(offer.clone()).expect("deploy admission");
    assert!(
        matches!(
            admitted,
            rspace_plus_plus::rspace::history::Either::Right(_)
        ),
        "the node admits the offer: {admitted:?}"
    );
    assert!(
        nodes[0]
            .deploy_storage
            .contains_envelope_id(&id)
            .expect("the pool reads"),
        "the pool holds the offer under its DeployIdV6"
    );
    let ordered = propose(&nodes[0], &[]).await;
    assert_eq!(
        ordered.body.deploys.len(),
        1,
        "the proposer orders the offer; its recorded rejection: {:?}",
        nodes[0]
            .deploy_storage
            .envelope_rejection(&id)
            .map(|rejection| rejection.reason)
    );
    broadcast(&mut nodes, &ordered).await;
    // Changed by the ca-canary merge of 2026-11-30 (d123-plan.rev2 risk R3 and section 8.1): the
    // record of the ordered block exists only in a later block, and node 0's engine applies it only
    // after node 0's order floor covers that block. So the fixture proposes in the same rotation
    // until node 0's engine holds the record, within the 120 rounds of the record wait of
    // 3c5d4fe4c (v6_order_then_execute.rs). The diagnostic run of 2026-11-30 measured 8 rounds:
    // after 7 the floor was one block below the first block that carries the record. It was:
    // for round in 1..8 {
    //     propose_and_broadcast(&mut nodes, round % 3, &[]).await;
    //     for node in &nodes {
    //         engine(node).wake();
    //     }
    //     tokio::time::sleep(Duration::from_millis(300)).await;
    // }
    let mut round = 0;
    while engine(&nodes[0]).record(&ordered.block_hash).is_none() {
        assert!(
            round < 120,
            "the ordered block was never fixed with a record"
        );
        round += 1;
        propose_and_broadcast(&mut nodes, round % 3, &[]).await;
        for node in &nodes {
            engine(node).wake();
        }
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    nodes
}

fn scripted(node: &TestNode, faults: usize, answer: Answer) -> Arc<ScriptedReplay> {
    Arc::new(ScriptedReplay {
        inner: BlockExecutor::new(Arc::new(node.runtime_manager.clone()), 2),
        faults: AtomicUsize::new(faults),
        answer,
        replays: AtomicUsize::new(0),
    })
}

fn replaying_engine(node: &TestNode, backend: Arc<ScriptedReplay>) -> Arc<V6Engine> {
    let runtime_manager = Arc::new(node.runtime_manager.clone());
    V6Engine::with_parts(
        &node.genesis,
        V6Parts {
            backend,
            validators: Arc::new(AttestedRootValidators::new(runtime_manager.clone())),
            evidence: Arc::new(MemoryEvidenceSink::new()),
            inclusion: Arc::new(GateScreen::new(runtime_manager)),
            store: None,
            limits: Limits::default(),
            params: CoreParams {
                max_speculation: 0,
                ..CoreParams::default()
            },
            lag_threshold: casper::rust::v6::lag::DEFAULT_LAG_THRESHOLD,
            conservation: None,
        },
        node.block_store.clone(),
        node.block_dag_storage.clone(),
        node.deploy_storage.clone(),
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_availability_fault_in_replay_retries_and_reports_no_evidence() {
    let nodes = network_with_records().await;
    let backend = scripted(&nodes[0], 1, Answer::Recorded);
    let fresh = replaying_engine(&nodes[0], backend.clone());
    let mut faults = Vec::with_capacity(1);
    for _ in 0..400 {
        match fresh.tick().await {
            Ok(true) => {}
            Ok(false) => break,
            Err(error) => faults.push(error),
        }
    }
    assert_eq!(faults.len(), 1, "one scripted fault: {faults:?}");
    assert!(faults[0].is_availability(), "{}", faults[0]);
    assert!(
        backend.replays.load(Ordering::SeqCst) >= 2,
        "the record of the faulted replay is replayed again"
    );
    assert!(
        fresh.canonical_len() > 1,
        "the record is applied after the retry"
    );
    let evidence = fresh.evidence();
    assert!(evidence.is_empty(), "{evidence:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_replay_difference_still_reports_invalid_record() {
    let nodes = network_with_records().await;
    let backend = scripted(&nodes[0], 0, Answer::Differs);
    let fresh = replaying_engine(&nodes[0], backend.clone());
    for _ in 0..400 {
        if !fresh
            .tick()
            .await
            .expect("a replay difference is not a fault of this node")
        {
            break;
        }
    }
    assert!(backend.replays.load(Ordering::SeqCst) >= 1);
    let evidence = fresh.evidence();
    assert!(
        evidence
            .iter()
            .any(|found| matches!(&found.offence, Offence::InvalidRecord {
                reason: InvalidRecordReason::Replay,
                ..
            })),
        "{evidence:?}"
    );
}
