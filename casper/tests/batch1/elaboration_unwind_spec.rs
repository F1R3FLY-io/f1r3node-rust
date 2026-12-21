use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use casper::rust::casper::Casper;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::SystemGate;
use casper::rust::util::rholang::system_deploy_enum::SystemDeployEnum;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::executor::BlockExecutor;
use crypto::rust::signatures::signed::Signed;
use futures::FutureExt;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, DeployData, F1r3flyState, Header, ProcessedDeploy,
};
use prost::bytes::Bytes;
use rholang::rust::interpreter::compiler::normalizer::cost_accounting::elaborate;
use rholang::rust::interpreter::system_processes::BlockData;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const GOOD: &str = r#"@"r17"!(1)"#;
const PANICS: [&str; 2] = [
    "contract q(@s, ...r) = { Nil }",
    "select { s <- @Nil => { Nil } }",
];

fn block(sender: Bytes, shard: &str, deploys: Vec<ProcessedDeploy>) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from_static(b"r17-unwind"),
        header: Header {
            parents_hash_list: vec![],
            timestamp: 1,
            version: 1,
            extra_bytes: Bytes::new(),
            chain_id: Bytes::new(),
        },
        body: Body {
            state: F1r3flyState {
                pre_state_hash: Bytes::new(),
                post_state_hash: Bytes::new(),
                bonds: vec![],
                block_number: 2,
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
        seq_num: 2,
        sig: Bytes::new(),
        sig_algorithm: String::new(),
        shard_id: shard.to_string(),
        extra_bytes: Bytes::new(),
    }
}

fn stranded() -> Option<(bool, usize)> {
    elaborate::current().map(|elaboration| (elaboration.pass, elaboration.origin.signers.len()))
}

#[tokio::test]
async fn a_panicking_deploy_leaves_no_elaboration_for_later_compiles_on_the_thread() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    let shard = genesis.genesis_block.shard_id.clone();
    let root = genesis.genesis_block.body.state.post_state_hash.clone();
    let sender = Bytes::from(genesis.validator_pks()[0].bytes.to_vec());
    let deploy = |source: &str| -> Signed<DeployData> {
        construct_deploy::source_deploy_now(source.to_string(), None, None, Some(shard.clone()))
            .unwrap()
    };
    let block_data = || BlockData {
        time_stamp: 1,
        block_number: 2,
        sender: genesis.validator_pks()[0].clone(),
        seq_num: 2,
    };
    let manager = Arc::new(node.runtime_manager.clone());
    let executor = BlockExecutor::new(manager.clone(), 1);

    macro_rules! later {
        ($label:expr) => {{
            let state = stranded();
            let signed = deploy(GOOD);
            let signature = signed.sig.to_vec();
            let admitted = matches!(
                node.casper.deploy(signed, None).unwrap(),
                Either::Right(id) if id == signature
            );
            let candidate = block(sender.clone(), &shard, vec![ProcessedDeploy::empty(deploy(
                GOOD,
            ))]);
            let gate = AssertUnwindSafe(executor.execute(&root, &candidate))
                .catch_unwind()
                .await
                .map(|result| {
                    result.map(|record| {
                        record
                            .gate()
                            .iter()
                            .map(|entry| (entry.delta, entry.admitted()))
                            .collect::<Vec<_>>()
                    })
                    .map_err(|error| format!("{error:?}").chars().take(160).collect::<String>())
                })
                .map_err(|_| "panicked");
            let exploratory = manager
                .play_exploratory_deploy(
                    "new return in { return!(1) }".to_string(),
                    &root,
                    None,
                    Vec::new(),
                )
                .await
                .map(|(pars, _)| pars.len())
                .map_err(|error| format!("{error:?}").chars().take(200).collect::<String>());
            let played = manager
                .compute_state(
                    &root,
                    vec![deploy(GOOD)],
                    Vec::<SystemDeployEnum>::new(),
                    block_data(),
                    None,
                )
                .await
                .map(|(_, processed, _)| {
                    processed
                        .iter()
                        .map(|p| (p.is_failed, p.cost.cost, p.system_deploy_error.clone()))
                        .collect::<Vec<_>>()
                })
                .map_err(|error| format!("{error:?}").chars().take(200).collect::<String>());
            let proposed = node
                .add_block_from_deploys(&[deploy(GOOD)])
                .await
                .map(|block| {
                    block
                        .body
                        .deploys
                        .iter()
                        .map(|p| (p.is_failed, p.cost.cost))
                        .collect::<Vec<_>>()
                })
                .map_err(|error| format!("{error:?}").chars().take(300).collect::<String>());
            println!(
                "\nR17 {}: stranded={state:?} admitted={admitted} gate={gate:?} \
                 exploratory={exploratory:?} played={played:?} proposed={proposed:?}",
                $label
            );
            (state, admitted, gate, exploratory, played, proposed)
        }};
    }

    let before = later!("before any panic");
    assert_eq!(before.0, None);
    assert!(before.1);
    assert_eq!(before.2, Ok(Ok(vec![(90_000, false)])));
    assert_eq!(before.3, Ok(1));
    assert!(matches!(&before.4, Ok(played) if played.len() == 1 && !played[0].0));
    assert!(matches!(&before.5, Ok(proposed) if proposed.iter().all(|deploy| !deploy.0)));

    for source in PANICS {
        let candidate = block(sender.clone(), &shard, vec![ProcessedDeploy::empty(deploy(
            source,
        ))]);
        let ended = AssertUnwindSafe(executor.execute(&root, &candidate))
            .catch_unwind()
            .await;
        assert!(ended.is_err(), "{source}: the executor returned");
        assert_eq!(stranded(), None, "{source}: after the executor");

        let ended = AssertUnwindSafe(manager.compute_state(
            &root,
            vec![deploy(source)],
            Vec::<SystemDeployEnum>::new(),
            block_data(),
            None,
        ))
        .catch_unwind()
        .await;
        assert!(ended.is_err(), "{source}: the play without seals returned");
        assert_eq!(stranded(), None, "{source}: after the play without seals");

        let ended = AssertUnwindSafe(node.add_block_from_deploys(&[deploy(source)]))
            .catch_unwind()
            .await;
        assert!(ended.is_ok(), "{source}: the proposer panicked");
        assert_eq!(stranded(), None, "{source}: after the proposer");

        let ended = AssertUnwindSafe(manager.compute_state_gated(
            &root,
            vec![deploy(source)],
            Vec::<SystemDeployEnum>::new(),
            block_data(),
            None,
            Some(SystemGate::default()),
        ))
        .catch_unwind()
        .await;
        assert!(ended.is_err(), "{source}: the play with seals returned");
        let after = later!(format!("after the play with seals of {source:?}"));
        assert_eq!(after, before, "{source}");
    }
}
