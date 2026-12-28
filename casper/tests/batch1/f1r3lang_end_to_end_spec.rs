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
        let admitted = nodes[1]
            .casper
            .deploy(signed.clone(), None)
            .expect("admission runs");
        if let rspace_plus_plus::rspace::history::Either::Left(refusal) = admitted {
            panic!("a validator refuses the {what} deploy at admission: {refusal:?}");
        }
    }

    let block1 = nodes[0]
        .add_block_from_deploys(&[install])
        .await
        .expect("the proposer makes the install block");
    assert!(
        !block1.body.deploys[0].is_failed,
        "the install deploy does not fail"
    );
    assert!(
        !nodes[1].contains(&block1.block_hash),
        "the second validator has not seen block 1"
    );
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
    TestNode::sync_all(&mut nodes)
        .await
        .expect("the second validator takes block 1");
    assert!(
        nodes[1].contains(&block1.block_hash),
        "the second validator accepts block 1"
    );

    let block2 = TestNode::propagate_block_at_index(&mut nodes, 0, &[program])
        .await
        .expect("the proposer makes the program block and the network takes it");
    assert!(
        !block2.body.deploys[0].is_failed,
        "the program deploy does not fail: {:?}",
        block2.body.deploys[0].system_deploy_error
    );
    assert!(
        nodes[1].contains(&block2.block_hash),
        "the second validator accepts block 2"
    );
    assert_eq!(
        block2.body.state.pre_state_hash,
        block1.body.state.post_state_hash
    );

    let after_install = &block1.body.state.post_state_hash;
    let after_program = &block2.body.state.post_state_hash;
    for (which, node) in nodes.iter().enumerate() {
        let rm = &node.runtime_manager;
        assert_eq!(
            stored(rm, after_install, "Lambda").await,
            Some(expected.clone()),
            "validator {which}: the theory is bound after block 1"
        );
        assert_eq!(
            stored(rm, &block1.body.state.pre_state_hash, "Lambda").await,
            None
        );
        assert_eq!(data(rm, after_install, "installed").await.len(), 1);

        let yes = vec![RhoBoolean::create_par(true)];
        assert_eq!(
            data(rm, after_program, "fired").await,
            yes,
            "validator {which}"
        );
        assert_eq!(
            data(rm, after_program, "f is the identity, under another name").await,
            yes,
            "validator {which}: a pattern matches up to renaming of bound variables"
        );
        assert_eq!(
            data(rm, after_program, "a is the first projection").await,
            yes
        );
        assert!(
            data(rm, after_program, "a is the second projection")
                .await
                .is_empty(),
            "validator {which}: lam a. lam b. b does not match lam p. lam q. p"
        );

        assert!(
            replays_to_its_post_state(rm, &block1).await,
            "validator {which} replays block 1"
        );
        assert!(
            replays_to_its_post_state(rm, &block2).await,
            "validator {which} replays block 2"
        );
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

mod on_the_v6_executor {
    use std::sync::Arc;

    use casper::rust::genesis::contracts::vault::Vault;
    use casper::rust::genesis::genesis::Genesis;
    use casper::rust::util::construct_deploy;
    use casper::rust::util::rholang::runtime_manager::RuntimeManager;
    use casper::rust::v6::executor::EnvelopeExecutor;
    use casper::rust::v6::genesis_wallets::read_wallet_balance;
    use casper::rust::v6::resource_policy::{ShardResourcePolicy, PROTOCOL_V7};
    use crypto::rust::private_key::PrivateKey;
    use crypto::rust::public_key::PublicKey;
    use crypto::rust::signatures::secp256k1::Secp256k1;
    use crypto::rust::signatures::signatures_alg::SignaturesAlg;
    use crypto::rust::signatures::signed::Signed;
    use models::rust::block::state_hash::StateHash;
    use models::rust::casper::protocol::casper_message::{Cosignature, DeployData};
    use rholang::rust::interpreter::accounting::rev_stack::{wallet_channel_id, WalletOwner};
    use rholang::rust::interpreter::f1r3lang_ddl::theory_install_outcome;
    use rholang::rust::interpreter::rho_type::RhoBoolean;
    use rholang::rust::interpreter::system_processes::BlockData;
    use rholang::rust::interpreter::util::vault_address::VaultAddress;

    use super::{data, install_source, stored, LAMBDA};
    use crate::util::genesis_builder::GenesisBuilder;
    use crate::util::rholang::resources::mk_runtime_manager;

    const LIMIT: i64 = 2_000_000;

    fn sealed_program(seal: &str) -> String {
        r#"new d(`rho:system:deployerId`), c(`rho:system:cosignerId:0`), s : Lambda, sf : Lambda, sa : Lambda in {
  {% s!( Lambda:Term`((lam x. x) (lam p. (lam q. p)))` )
     | for( @Lambda:Term`(${f} ${a})` <- s ){ @"fired"!(true) | sf!(f) | sa!(a) } %}[SEAL]
  | for( @Lambda:Term`(lam y. y)` <- sf ){ @"f is the identity, under another name"!(true) }
  | for( @Lambda:Term`(lam a. (lam b. a))` <- sa ){ @"a is the first projection"!(true) }
  | for( @Lambda:Term`(lam a. (lam b. b))` <- sa ){ @"a is the second projection"!(true) }
}"#
        .replace("SEAL", seal)
    }

    struct Party {
        sk: PrivateKey,
        pk: PublicKey,
        owner: WalletOwner,
    }

    fn party() -> Party {
        let (sk, pk): (PrivateKey, PublicKey) = Secp256k1.new_key_pair();
        let owner = WalletOwner::from_public_key(&pk).unwrap();
        Party { sk, pk, owner }
    }

    async fn shard(funded: &[(&Party, u128)]) -> (Arc<RuntimeManager>, StateHash) {
        let rm = mk_runtime_manager(
            "f1r3lang-e2e-v6",
            Some(Genesis::default_mergeable_tags_arc()),
        )
        .await;
        let (_, _, mut genesis) =
            GenesisBuilder::build_genesis_parameters_with_defaults(None, Some(1));
        genesis.version = PROTOCOL_V7;
        genesis.vaults = funded
            .iter()
            .map(|(p, balance)| Vault {
                vault_address: VaultAddress::from_public_key(&p.pk).unwrap(),
                initial_balance: shared::rust::token_amount::TokenAmount::new((*balance).into())
                    .unwrap(),
            })
            .collect();
        let block = Genesis::create_genesis_block_with_policy(
            &rm,
            &genesis,
            Some(&ShardResourcePolicy::default()),
        )
        .await
        .unwrap();
        (Arc::new(rm), block.body.state.post_state_hash.clone())
    }

    fn envelope(term: &str, ts: i64, who: &Party) -> Signed<DeployData> {
        construct_deploy::source_deploy(
            term.to_string(),
            ts,
            Some(LIMIT),
            Some(shared::rust::token_amount::TokenAmount::new(1u64.into()).unwrap()),
            Some(who.sk.clone()),
            None,
            Some("root".to_string()),
        )
        .unwrap()
    }

    fn cosigned(term: &str, ts: i64, who: &Party, cosigner: &Party) -> Signed<DeployData> {
        let mut data = envelope(term, ts, who).data;
        data.required_cosigners = vec![cosigner.pk.bytes.to_vec()];
        let mut deploy = Signed::create(data, Box::new(Secp256k1), who.sk.clone()).unwrap();
        let cosignature = Cosignature::sign(&deploy, &cosigner.sk, &Secp256k1.name()).unwrap();
        deploy.data.cosignatures.push(cosignature);
        deploy
    }

    fn block_data(number: i64, proposer: &Party) -> BlockData {
        BlockData {
            time_stamp: 1,
            block_number: number,
            sender: proposer.pk.clone(),
            seq_num: number as i32,
        }
    }

    async fn balance(rm: &RuntimeManager, root: &StateHash, who: &Party) -> u64 {
        read_wallet_balance(rm, root, &who.owner)
            .await
            .unwrap()
            .to_u64()
            .unwrap()
    }

    #[tokio::test]
    async fn a_program_with_binder_terms_sealed_with_a_second_wallet_runs_and_replays() {
        runs_and_replays("d (*) c").await;
    }

    #[tokio::test]
    async fn a_program_with_binder_terms_sealed_by_the_cosigner_alone_runs_and_replays() {
        runs_and_replays("c").await;
    }

    async fn runs_and_replays(seal: &str) {
        let (alice, carol, proposer) = (party(), party(), party());
        let (rm, genesis) = shard(&[(&alice, 100_000_000), (&carol, 100_000_000)]).await;
        let executor = EnvelopeExecutor::new(rm.clone(), 2);
        let expected =
            theory_install_outcome("Lambda", LAMBDA.as_bytes()).expect("Lambda elaborates");

        let installed = executor
            .execute(
                &genesis,
                vec![envelope(&install_source("Lambda", LAMBDA), 1, &alice)],
                block_data(1, &proposer),
            )
            .await
            .expect("the install block executes");
        assert_eq!(installed.gate.admitted(), vec![true]);
        assert!(!installed.runs[0].failed, "the install runs");
        let pre = installed.settled_root.clone();
        assert_eq!(stored(&rm, &pre, "Lambda").await, Some(expected));
        let installed_again = executor
            .replay(
                &genesis,
                installed.processed.clone(),
                &installed.gate.entries,
                block_data(1, &proposer),
            )
            .await
            .expect("the install block replays");
        assert_eq!(installed_again.settled_root, installed.settled_root);

        let played = executor
            .execute(
                &pre,
                vec![cosigned(&sealed_program(seal), 2, &alice, &carol)],
                block_data(2, &proposer),
            )
            .await
            .expect("the program block executes");
        assert_eq!(played.gate.admitted(), vec![true]);
        assert_eq!(played.merged, vec![true]);
        assert!(!played.runs[0].failed, "the program runs");

        let committed: Vec<_> = played.gate.entries[0]
            .commitments
            .iter()
            .map(|c| c.wallet.clone())
            .collect();
        assert!(committed.contains(&wallet_channel_id(&alice.owner)));
        assert!(
            committed.contains(&wallet_channel_id(&carol.owner)),
            "the gate reserves the second wallet named by the seal"
        );

        let root = &played.settled_root;
        let yes = vec![RhoBoolean::create_par(true)];
        assert_eq!(data(&rm, root, "fired").await, yes);
        assert_eq!(
            data(&rm, root, "f is the identity, under another name").await,
            yes
        );
        assert_eq!(data(&rm, root, "a is the first projection").await, yes);
        assert!(data(&rm, root, "a is the second projection")
            .await
            .is_empty());

        let spent: u64 = played
            .settlement
            .charges
            .iter()
            .filter(|c| c.wallet == wallet_channel_id(&carol.owner))
            .map(|c| c.comm_rev + c.compute_rev)
            .sum();
        assert!(spent > 0, "the second wallet pays for the region it sealed");
        assert!(played.settlement.is_balanced());
        assert_eq!(
            balance(&rm, root, &carol).await,
            balance(&rm, &pre, &carol).await - spent
        );

        let again = executor
            .replay(
                &pre,
                played.processed.clone(),
                &played.gate.entries,
                block_data(2, &proposer),
            )
            .await
            .expect("the program block replays");
        assert_eq!(again.settled_root, played.settled_root);
        assert_eq!(again.settlement, played.settlement);
    }

    const REGEX: &str = include_str!("../../../rholang/tests/f1r3lang_oslf/regex_nullable.theory");

    const GUARDED_PROGRAM: &str = r#"new t1(`rho:system:cosignerId:0`), dot : RegexNullable, star : RegexNullable in {
  for( @RegexNullable:Pattern`${c}                    ` <- dot where {% c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|> RegexNullable:Computation`nReturn(yes,nNil)`) %}[t1] ){
    @"the guard let the dot through"!(true)
  }
  | for( @RegexNullable:Pattern`${c}                    ` <- star where {% c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|> RegexNullable:Computation`nReturn(yes,nNil)`) %}[t1] ){
    @"the guard let the star through"!(true)
  }
  | dot!( RegexNullable:Pattern`.                    ` )
  | star!( RegexNullable:Pattern`.*                    ` )
}"#;

    fn guard_charges(
        processed: &[models::rust::casper::protocol::casper_message::ProcessedDeploy],
    ) -> Vec<models::rust::casper::protocol::casper_message::GuardChargeEvent> {
        use models::rust::casper::protocol::casper_message::Event;
        processed
            .iter()
            .flat_map(|deploy| deploy.deploy_log.iter())
            .flat_map(|event| match event {
                Event::Produce(produce) => produce.guard_charges.clone(),
                Event::Consume(consume) => consume.guard_charges.clone(),
                Event::Comm(_) => Vec::new(),
            })
            .collect()
    }

    #[tokio::test]
    async fn a_where_condition_of_the_generated_logic_under_a_seal_guards_and_charges_the_seal() {
        let (alice, carol, proposer) = (party(), party(), party());
        let (rm, genesis) = shard(&[(&alice, 100_000_000), (&carol, 100_000_000)]).await;
        let executor = EnvelopeExecutor::new(rm.clone(), 2);

        let installed = executor
            .execute(
                &genesis,
                vec![envelope(&install_source("RegexNullable", REGEX), 1, &alice)],
                block_data(1, &proposer),
            )
            .await
            .expect("the install block executes");
        assert!(!installed.runs[0].failed, "the install runs");
        let pre = installed.settled_root.clone();
        assert!(stored(&rm, &pre, "RegexNullable").await.is_some());

        let played = executor
            .execute(
                &pre,
                vec![cosigned(GUARDED_PROGRAM, 2, &alice, &carol)],
                block_data(2, &proposer),
            )
            .await
            .expect("the program block executes");
        assert_eq!(played.gate.admitted(), vec![true]);
        assert_eq!(played.merged, vec![true]);
        assert!(!played.runs[0].failed, "the program runs");

        let root = &played.settled_root;
        assert_eq!(
            data(&rm, root, "the guard let the star through").await,
            vec![RhoBoolean::create_par(true)],
            "the condition holds on `.*`"
        );
        assert!(
            data(&rm, root, "the guard let the dot through")
                .await
                .is_empty(),
            "the condition does not hold on `.`"
        );

        let committed: Vec<_> = played.gate.entries[0]
            .commitments
            .iter()
            .map(|c| c.wallet.clone())
            .collect();
        assert!(committed.contains(&wallet_channel_id(&alice.owner)));
        assert!(
            !committed.contains(&wallet_channel_id(&carol.owner)),
            "the gate does not commit a wallet named only by a guard's seal"
        );

        let charges = guard_charges(&played.processed);
        assert_eq!(
            charges.len(),
            2,
            "one check for each guarded receive: {charges:?}"
        );
        assert!(charges
            .iter()
            .all(|charge| !charge.starved && charge.phlo > 0));
        let checked: u64 = charges.iter().map(|charge| charge.phlo as u64).sum();
        let carol_wallet = wallet_channel_id(&carol.owner);
        let paid = played
            .settlement
            .debits
            .get(&carol_wallet)
            .copied()
            .unwrap_or_default()
            .to_u64()
            .unwrap();
        assert_eq!(
            paid, checked,
            "the seal's wallet pays for the checks, at price 1"
        );
        assert_eq!(
            balance(&rm, root, &carol).await,
            balance(&rm, &pre, &carol).await - paid
        );

        let again = executor
            .replay(
                &pre,
                played.processed.clone(),
                &played.gate.entries,
                block_data(2, &proposer),
            )
            .await
            .expect("the program block replays");
        assert_eq!(again.settled_root, played.settled_root);
        assert_eq!(again.settlement, played.settlement);
    }
}
