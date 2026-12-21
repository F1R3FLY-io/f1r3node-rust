use std::sync::Arc;

use casper::rust::util::construct_deploy::{self, DEFAULT_SEC};
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::block_record::EnvelopeOutcome;
use casper::rust::v6::executor::BlockExecutor;
use casper::rust::v6::inclusion::{GateScreen, InclusionScreen};
use casper::rust::v6::record::ExecutionRecord;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, F1r3flyState, Header, ProcessedDeploy,
};
use prost::bytes::Bytes;
use shared::rust::perf_counters::{self, Counter};

use crate::util::rholang::resources::with_runtime_manager;

static ONE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn envelope(term: &str, ts: i64) -> ProcessedDeploy {
    ProcessedDeploy::empty(
        construct_deploy::source_deploy(
            term.to_string(),
            ts,
            Some(2_000_000),
            Some(0.into()),
            Some(DEFAULT_SEC.clone()),
            None,
            Some("root".to_string()),
        )
        .unwrap(),
    )
}

fn block(sender: Bytes, number: i64, deploys: Vec<ProcessedDeploy>) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from(format!("opt-s-block-{number}").into_bytes()),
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
            deploys,
            rejected_deploys: vec![],
            system_deploys: vec![],
            extra_bytes: Bytes::new(),
            applied_from_scope: vec![],
            merge_base: Bytes::new(),
            v6: None,
        },
        justifications: vec![],
        sender,
        seq_num: number as i32,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: "root".to_string(),
        extra_bytes: Bytes::new(),
    }
}

fn compiles_since(earlier: &perf_counters::Snapshot) -> u64 {
    perf_counters::snapshot()
        .since(earlier)
        .get(Counter::SourceCompile)
}

struct Compiles {
    screen: u64,
    propose: u64,
    validate: u64,
}

async fn one_block(
    executor: &BlockExecutor,
    screen: &GateScreen,
    pre_root: &Bytes,
    b: &BlockMessage,
) -> (Compiles, Bytes) {
    let start = perf_counters::snapshot();
    let refused = screen
        .refused(pre_root, 0, &b.body.deploys)
        .await
        .expect("the screen runs");
    assert!(refused.is_empty(), "{refused:?}");
    let screened = compiles_since(&start);

    let start = perf_counters::snapshot();
    let record = executor
        .execute(pre_root, b)
        .await
        .expect("the block executes");
    let proposed = compiles_since(&start);
    assert!(
        record
            .executed()
            .iter()
            .all(|e| e.outcome == EnvelopeOutcome::Completed),
        "{:?}",
        record
            .executed()
            .iter()
            .map(|e| e.outcome)
            .collect::<Vec<_>>()
    );

    let start = perf_counters::snapshot();
    let post = executor
        .replay(&record, b)
        .await
        .expect("the record replays");
    let validated = compiles_since(&start);
    assert_eq!(&post, record.post_root());
    (
        Compiles {
            screen: screened,
            propose: proposed,
            validate: validated,
        },
        post,
    )
}

fn print(name: &str, deploys: usize, compiles: &Compiles) {
    println!(
        "S-BLOCK {name} deploys={deploys}: source_compile screen={} propose={} validate={}",
        compiles.screen, compiles.propose, compiles.validate
    );
}

#[tokio::test]
async fn s_block_plain_deploys_compiles_per_side() {
    let _alone = ONE_AT_A_TIME.lock().await;
    with_runtime_manager(|runtime_manager, context, genesis| async move {
        let runtime_manager = Arc::new(runtime_manager);
        let executor = BlockExecutor::new(runtime_manager.clone(), 2);
        let screen = GateScreen::new(runtime_manager);
        let sender = context.validator_key_pairs[0].1.bytes.clone();
        let mut root = genesis.body.state.post_state_hash.clone();
        for (number, deploys) in [(1i64, 0usize), (2, 1), (3, 4), (4, 16)] {
            let envelopes = (0..deploys)
                .map(|i| {
                    envelope(
                        &format!("new x in {{ x!({i}) | for (_ <- x) {{ Nil }} }}"),
                        number * 1_000 + i as i64,
                    )
                })
                .collect();
            let b = block(sender.clone(), number, envelopes);
            let (compiles, post) = one_block(&executor, &screen, &root, &b).await;
            print("plain", deploys, &compiles);
            if perf_counters::enabled() {
                let n = deploys as u64;
                assert_eq!(
                    (compiles.screen, compiles.propose, compiles.validate),
                    (n, 3 * n + 1, 3 * n + 1)
                );
            }
            root = post;
        }
    })
    .await
    .unwrap();
}

#[cfg(feature = "f1r3lang-ddl")]
#[tokio::test]
async fn s_block_deploys_with_terms_compiles_per_side() {
    const SYSTEM_F: &str = r#"
Theory SystemF() {
  Types { Term; Type; }
  Exports { Term; }
  Terms {
    K    . |- "k" : Term;
    Y    . |- "y" : Term;
    App  . fun:Term, arg:Term |- fun arg : Term;
    Unit . |- "unit" : Type;
  }
}
"#;
    let _alone = ONE_AT_A_TIME.lock().await;
    with_runtime_manager(|runtime_manager, context, genesis| async move {
        let runtime_manager = Arc::new(runtime_manager);
        let executor = BlockExecutor::new(runtime_manager.clone(), 2);
        let screen = GateScreen::new(runtime_manager);
        let sender = context.validator_key_pairs[0].1.bytes.clone();
        let root = genesis.body.state.post_state_hash.clone();
        let install = format!(
            r#"new install(`rho:f1r3lang:theory:install`), ack in {{
                 install!("SystemF", "{}".hexToBytes(), *ack) | for (@_ <- ack) {{ Nil }}
               }}"#,
            hex::encode(SYSTEM_F.as_bytes())
        );
        let b = block(sender.clone(), 1, vec![envelope(&install, 1)]);
        let (compiles, mut root) = one_block(&executor, &screen, &root, &b).await;
        print("install", 1, &compiles);
        for (number, deploys) in [(2i64, 1usize), (3, 4), (4, 16)] {
            let envelopes = (0..deploys)
                .map(|i| {
                    envelope(
                        "new s : SystemF in { s!(SystemF:Term`k y`) | for (@SystemF:Term`${f} ${a}` <- s) { Nil } }",
                        number * 1_000 + i as i64,
                    )
                })
                .collect();
            let b = block(sender.clone(), number, envelopes);
            let (compiles, post) = one_block(&executor, &screen, &root, &b).await;
            print("terms", deploys, &compiles);
            if perf_counters::enabled() {
                let n = deploys as u64;
                assert_eq!(
                    (compiles.screen, compiles.propose, compiles.validate),
                    (2 * n, 5 * n + 1, 5 * n + 1)
                );
            }
            root = post;
        }
    })
    .await
    .unwrap();
}
