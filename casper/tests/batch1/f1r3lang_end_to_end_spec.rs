use std::collections::HashMap;

use casper::rust::casper::Casper;
use casper::rust::util::construct_deploy;
use casper::rust::util::rholang::runtime_manager::RuntimeManager;
use models::rhoapi::Par;
use models::rust::casper::protocol::casper_message::BlockMessage;
use prost::bytes::Bytes;
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::f1r3lang_ddl::theory_install_outcome;
use rholang::rust::interpreter::f1r3lang_theory_store::{lookup_theory, StoredTheory};
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoString};
use rholang::rust::interpreter::system_processes::BlockData;

use crate::helper::test_node::{ShardOverrides, TestNode};
use crate::util::genesis_builder::GenesisBuilder;

const LAMBDA: &str = r#"
Theory Lambda() {
  Types { Term; }
  Exports { Term; }
  Terms {
    Lam . ^x.b:[Term -> Term] |- "(" "lam" x "." b ")" : Term;
    App . f:Term, a:Term |- "(" f a ")" : Term;
  }
}
"#;

const PROGRAM: &str = r#"new s : Lambda, sf : Lambda, sa : Lambda in {
  s!( Lambda:Term`((lam x. x) (lam p. (lam q. p)))` )
  | for( @Lambda:Term`(${f} ${a})` <- s ){ @"fired"!(true) | sf!(f) | sa!(a) }
  | for( @Lambda:Term`(lam y. y)` <- sf ){ @"f is the identity, under another name"!(true) }
  | for( @Lambda:Term`(lam a. (lam b. a))` <- sa ){ @"a is the first projection"!(true) }
  | for( @Lambda:Term`(lam a. (lam b. b))` <- sa ){ @"a is the second projection"!(true) }
}"#;

fn install_source(name: &str, theory: &str) -> String {
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed"!(r) }}
           }}"#,
        hex::encode(theory.as_bytes())
    )
}

async fn stored(rm: &RuntimeManager, state: &Bytes, name: &str) -> Option<StoredTheory> {
    let runtime = rm.spawn_runtime(state).await.expect("the state is held");
    let cells = HotStoreCells(runtime.reducer.space.hot_store().expect("a hot store"));
    lookup_theory(&cells, name).expect("the store is well formed")
}

async fn data(rm: &RuntimeManager, state: &Bytes, channel: &str) -> Vec<Par> {
    rm.get_data(state.clone(), &RhoString::create_par(channel.to_string()))
        .await
        .expect("the state is held")
}

async fn replays_to_its_post_state(rm: &RuntimeManager, block: &BlockMessage) -> bool {
    let block_data = BlockData::from_block(block);
    let replayed = rm
        .replay_compute_state(
            &block.body.state.pre_state_hash,
            block.body.deploys.clone(),
            block.body.system_deploys.clone(),
            &block_data,
            Some(HashMap::new()),
            false,
        )
        .await
        .expect("the block replays with the recorded costs");
    replayed == block.body.state.post_state_hash
}

#[tokio::test]
async fn a_theory_installed_in_one_block_types_a_channel_in_a_later_block_on_two_validators() {
    let genesis = GenesisBuilder::new()
        .build_genesis_with_parameters(None)
        .await
        .expect("genesis builds");
    let mut nodes = TestNode::create_network_with_overrides(genesis.clone(), 2, ShardOverrides {
        own_rspace: true,
        ..Default::default()
    })
    .await
    .unwrap();
    let shard_id = genesis.genesis_block.shard_id.clone();
    let deploy = |source: String| {
        construct_deploy::source_deploy_now(source, None, None, Some(shard_id.clone())).unwrap()
    };
    let expected = theory_install_outcome("Lambda", LAMBDA.as_bytes()).expect("Lambda elaborates");

    let install = deploy(install_source("Lambda", LAMBDA));
    let program = deploy(PROGRAM.to_string());
    for (what, signed) in [("install", &install), ("program", &program)] {
        let admitted = nodes[1].casper.deploy(signed.clone(), None).expect("admission runs");
        if let rspace_plus_plus::rspace::history::Either::Left(refusal) = admitted {
            panic!("a validator refuses the {what} deploy at admission: {refusal:?}");
        }
    }

    let block1 = nodes[0]
        .add_block_from_deploys(&[install])
        .await
        .expect("the proposer makes the install block");
    assert!(!block1.body.deploys[0].is_failed, "the install deploy does not fail");
    assert!(!nodes[1].contains(&block1.block_hash), "the second validator has not seen block 1");
    let installed = RhoString::create_par("installed".to_string());
    let proposer_read = nodes[0]
        .runtime_manager
        .get_data(block1.body.state.post_state_hash.clone(), &installed)
        .await
        .expect("the proposer holds the state after block 1");
    assert_eq!(proposer_read.len(), 1);
    assert!(
        nodes[1]
            .runtime_manager
            .get_data(block1.body.state.post_state_hash.clone(), &installed)
            .await
            .is_err(),
        "the second validator's store does not hold a state that only the proposer has computed"
    );
    TestNode::sync_all(&mut nodes).await.expect("the second validator takes block 1");
    assert!(nodes[1].contains(&block1.block_hash), "the second validator accepts block 1");

    let block2 = TestNode::propagate_block_at_index(&mut nodes, 0, &[program])
        .await
        .expect("the proposer makes the program block and the network takes it");
    assert!(
        !block2.body.deploys[0].is_failed,
        "the program deploy does not fail: {:?}",
        block2.body.deploys[0].system_deploy_error
    );
    assert!(nodes[1].contains(&block2.block_hash), "the second validator accepts block 2");
    assert_eq!(block2.body.state.pre_state_hash, block1.body.state.post_state_hash);

    let after_install = &block1.body.state.post_state_hash;
    let after_program = &block2.body.state.post_state_hash;
    for (which, node) in nodes.iter().enumerate() {
        let rm = &node.runtime_manager;
        assert_eq!(
            stored(rm, after_install, "Lambda").await,
            Some(expected.clone()),
            "validator {which}: the theory is bound after block 1"
        );
        assert_eq!(stored(rm, &block1.body.state.pre_state_hash, "Lambda").await, None);
        assert_eq!(data(rm, after_install, "installed").await.len(), 1);

        let yes = vec![RhoBoolean::create_par(true)];
        assert_eq!(data(rm, after_program, "fired").await, yes, "validator {which}");
        assert_eq!(
            data(rm, after_program, "f is the identity, under another name").await,
            yes,
            "validator {which}: a pattern matches up to renaming of bound variables"
        );
        assert_eq!(data(rm, after_program, "a is the first projection").await, yes);
        assert!(
            data(rm, after_program, "a is the second projection").await.is_empty(),
            "validator {which}: lam a. lam b. b does not match lam p. lam q. p"
        );

        assert!(replays_to_its_post_state(rm, &block1).await, "validator {which} replays block 1");
        assert!(replays_to_its_post_state(rm, &block2).await, "validator {which} replays block 2");
    }
    println!(
        "install deploy cost {}; program deploy cost {}",
        block1.body.deploys[0].cost.cost, block2.body.deploys[0].cost.cost
    );
}

#[test]
fn the_compiler_alone_refuses_the_program_which_is_why_admission_must_not_ask_it() {
    use casper::rust::util::rholang::interpreter_util::mk_term;
    use rholang::rust::interpreter::errors::InterpreterError;
    assert!(matches!(
        mk_term(PROGRAM, HashMap::new()),
        Err(InterpreterError::TypedChannelNotYetChecked { .. })
    ));
    assert!(mk_term("new s in { s!(1) | for (@x <- s) { Nil } }", HashMap::new()).is_ok());
}
