use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use casper::rust::casper::{Casper, DeployError};
use casper::rust::util::construct_deploy;
use casper::rust::v6::backend::ExecutionBackend;
use casper::rust::v6::executor::BlockExecutor;
use crypto::rust::signatures::signed::Signed;
use futures::FutureExt;
use models::rust::casper::protocol::casper_message::{
    BlockMessage, Body, DeployData, F1r3flyState, Header, ProcessedDeploy,
};
use prost::bytes::Bytes;
use rholang::rust::interpreter::compiler::normalizer::cost_accounting::elaborate;
use rholang::rust::interpreter::compiler::theory_check;
use rspace_plus_plus::rspace::history::Either;

use crate::helper::test_node::TestNode;
use crate::util::genesis_builder::GenesisBuilder;

const MONOID: &str = r#"
Theory Monoid() {
  Types { Elem; }
  Exports { Elem; }
  Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }
}
"#;

const INSTALLED: &str = "new s : Monoid in { s!(Monoid:Elem`(1*(1*1))`) }";
const NOT_INSTALLED: &str = "new s : NotInstalled in { Nil }";
const DECLARES_ONLY: &str = "new s : Monoid in { Nil }";
const PANICS: [&str; 2] = [
    "contract q(@s, ...r) = { Nil }",
    "select { s <- @Nil => { Nil } }",
];

fn install_source(name: &str, theory: &str) -> String {
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed"!(r) }}
           }}"#,
        hex::encode(theory.as_bytes())
    )
}

fn block(sender: Bytes, shard: &str, deploys: Vec<ProcessedDeploy>) -> BlockMessage {
    BlockMessage {
        block_hash: Bytes::from_static(b"r16-unwind"),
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

#[tokio::test]
async fn typed_deploys_are_admitted_and_gated_the_same_after_a_panicking_one_on_the_thread() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .unwrap();
    let mut node = TestNode::standalone(genesis.clone()).await.unwrap();
    let shard = genesis.genesis_block.shard_id.clone();
    let deploy = |source: &str| -> Signed<DeployData> {
        construct_deploy::source_deploy_now(source.to_string(), None, None, Some(shard.clone()))
            .unwrap()
    };

    let install = node
        .add_block_from_deploys(&[deploy(&install_source("Monoid", MONOID))])
        .await
        .expect("the install block");
    assert!(!install.body.deploys[0].is_failed, "the install does not fail");
    let with_monoid = install.body.state.post_state_hash.clone();

    let manager = Arc::new(node.runtime_manager.clone());
    let executor = BlockExecutor::new(manager.clone(), 1);
    let candidate = block(
        install.sender.clone(),
        &shard,
        vec![
            ProcessedDeploy::empty(deploy(INSTALLED)),
            ProcessedDeploy::empty(deploy(NOT_INSTALLED)),
            ProcessedDeploy::empty(deploy(DECLARES_ONLY)),
        ],
    );
    let admitted = |signed: Signed<DeployData>| {
        let signature = signed.sig.to_vec();
        matches!(node.casper.deploy(signed, None).unwrap(), Either::Right(id) if id == signature)
    };

    assert!(!theory_check::is_active());
    assert!(admitted(deploy(INSTALLED)));
    assert!(admitted(deploy(NOT_INSTALLED)));
    let before = executor
        .execute(&with_monoid, &candidate)
        .await
        .expect("the block executes")
        .gate()
        .to_vec();
    assert_eq!(before.len(), 3);

    for source in PANICS {
        let attempt =
            manager.play_exploratory_deploy(source.to_string(), &with_monoid, None, Vec::new());
        let ended = AssertUnwindSafe(attempt).catch_unwind().await;
        assert!(ended.is_err(), "{source}: the exploratory deploy returned");
        let active = theory_check::is_active();
        let elaboration_left_set = elaborate::current().is_some();

        assert!(matches!(
            node.casper.deploy(deploy(source), None).unwrap(),
            Either::Left(DeployError::ParsingError(_))
        ));

        let installed_admitted = admitted(deploy(INSTALLED));
        let not_installed_admitted = admitted(deploy(NOT_INSTALLED));
        let after = executor
            .execute(&with_monoid, &candidate)
            .await
            .map(|record| record.gate().to_vec());
        println!(
            "\nR16 source={source:?} active_after_the_panic={active} \
             elaboration_left_set={elaboration_left_set} \
             installed_admitted={installed_admitted} not_installed_admitted={not_installed_admitted} \
             gate_before={:?} gate_after={:?}",
            before
                .iter()
                .map(|entry| (entry.delta, entry.admitted()))
                .collect::<Vec<_>>(),
            after.as_ref().map(|entries| entries
                .iter()
                .map(|entry| (entry.delta, entry.admitted()))
                .collect::<Vec<_>>()),
        );

        assert!(!active, "{source}: the theory check is still active");
        assert!(installed_admitted, "{source}");
        assert!(not_installed_admitted, "{source}");
        assert_eq!(after.expect("the block executes"), before, "{source}");
    }
}
