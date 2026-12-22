#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    recorded_install_agrees, theory_install_outcome, ParserImageCache, CONFLICTS_SHOWN,
    REFUSED_GRAMMAR,
};
use rholang::rust::interpreter::f1r3lang_theory_store::lookup_theory;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoByteArray, RhoString, RhoTuple2};
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const MONOID: &str = r#"Theory Monoid() { Types { Elem; } Exports { Elem; } Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem; } }"#;
const LAMBDA: &str = r#"Theory Lambda() { Types { Term; } Exports { Term; } Terms {
    Lam . ^x.b:[Term -> Term] |- "(" "lam" x "." b ")" : Term;
    App . f:Term, a:Term |- "(" f a ")" : Term; } }"#;
const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");
const OVERLOADED: &str = include_str!("f1r3lang_oslf/overloaded.theory");
const WITHHELD: &str = include_str!("f1r3lang_oslf/withheld.theory");
const SYSTEM_F: &str = include_str!("f1r3lang_parse_bound/juxtaposition_system_f.theory");
const UNDECLARED: &str = "fun arg : Term;";
const TWICE: &str = r#"Theory Twice() { Types { E; A; B; } Exports { E; } Terms {
    FromA . a:A |- a : E left prefix(10);
    FromB . b:B |- b : E left prefix(20);
    OneA  . |- "x" : A;
    OneB  . |- "x" : B; } }"#;
const TIE: &str = r#"Theory Tie() { Types { E; } Exports { E; } Terms {
    V   . |- "v" : E;
    Neg . x:E |- "-" x : E nonassoc prefix(40);
    Sub . x:E, y:E |- x "-" y : E left prefix(10);
    Jux . x:E, y:E |- x y : E left prefix(20); } }"#;

fn system_f_declared() -> String {
    assert!(SYSTEM_F.contains(UNDECLARED));
    SYSTEM_F.replace(UNDECLARED, "fun arg : Term left prefix(20);")
}

fn refusal(name: &str, source: &str) -> String {
    theory_install_outcome(name, source.as_bytes()).expect_err("the install is refused")
}

#[test]
fn every_theory_we_have_is_admitted_as_written_but_undeclared_juxtaposition() {
    for (name, source) in [
        ("Monoid", MONOID.to_string()),
        ("Lambda", LAMBDA.to_string()),
        ("RegexNullable", REGEX.to_string()),
        ("Overloaded", OVERLOADED.to_string()),
        ("Withheld", WITHHELD.to_string()),
        ("SystemF", system_f_declared()),
    ] {
        let stored = theory_install_outcome(name, source.as_bytes())
            .unwrap_or_else(|reason| panic!("{name} is refused: {reason}"));
        ParserImageCache::new()
            .image(&stored)
            .unwrap_or_else(|reason| panic!("{name} has no image: {reason}"));
    }
}

#[test]
fn undeclared_juxtaposition_is_refused_naming_the_production_and_the_fix() {
    let reason = refusal("SystemF", SYSTEM_F);
    println!("{reason}");
    assert!(
        reason.starts_with(&format!(
            "{REFUSED_GRAMMAR}: the grammar is not LALR(1), with 5 conflicts: shift-reduce \
             conflict in state 12 on `(`, between reducing App and shifting: App has no \
             declared associativity and binding power; "
        )),
        "{reason}"
    );
    assert!(reason.ends_with("; and 1 more"), "{reason}");
    assert_eq!(
        reason.matches("shift-reduce conflict").count(),
        CONFLICTS_SHOWN
    );
    assert_eq!(
        refusal("SystemF", SYSTEM_F),
        reason,
        "the reason is the same every time"
    );
}

#[test]
fn a_reduce_reduce_conflict_and_a_tie_are_refused_whatever_is_declared() {
    let twice = refusal("Twice", TWICE);
    assert!(
        twice.contains("reduce-reduce conflict in state")
            && twice.contains("between OneA and OneB; no declaration resolves it"),
        "{twice}"
    );
    let tie = refusal("Tie", TIE);
    assert!(
        tie.contains(
            "the shift serves Sub and Jux, which differ in binding power or associativity"
        ),
        "{tie}"
    );
}

#[test]
fn a_grammar_past_the_cap_is_refused_by_name() {
    let productions: String = (0..400)
        .map(|index| {
            format!(
                "    P{index} . |- \"p{index}\" {}: Big;\n",
                "\"x\" ".repeat(11)
            )
        })
        .collect();
    let source = format!(
        "Theory Big() {{ Types {{ Big; }} Exports {{ Big; }} Terms {{\n{productions} }} }}"
    );
    let start = std::time::Instant::now();
    assert_eq!(
        refusal("Big", &source),
        format!("{REFUSED_GRAMMAR}: the grammar's automaton has more than 4096 states")
    );
    println!("refused in {:?}", start.elapsed());
}

#[test]
fn a_grammar_past_the_cap_on_set_unions_is_refused_by_name() {
    let operators = |count: usize| {
        let lines: String = (0..count)
            .map(|index| {
                format!(
                    "    Op{index} . x:E, y:E |- x \"o{index}\" y : E left prefix({});\n",
                    10 + index
                )
            })
            .collect();
        format!(
            "Theory Ops() {{ Types {{ E; }} Exports {{ E; }} Terms {{\n    V . |- \"v\" : E;\n{lines} }} }}"
        )
    };
    assert!(theory_install_outcome("Ops", operators(30).as_bytes()).is_ok());
    let start = std::time::Instant::now();
    assert_eq!(
        refusal("Ops", &operators(178)),
        format!("{REFUSED_GRAMMAR}: the grammar's automaton has more than 1048576 set unions")
    );
    println!("refused in {:?}", start.elapsed());
}

fn record(name: &str, source: &str) -> Vec<Par> {
    match theory_install_outcome(name, source.as_bytes()) {
        Ok(theory) => vec![
            RhoTuple2::create_par((
                RhoBoolean::create_par(true),
                RhoByteArray::create_par(theory.hash.to_vec()),
            )),
            RhoByteArray::create_par(theory.canonical_value),
        ],
        Err(reason) => {
            vec![RhoTuple2::create_par((
                RhoBoolean::create_par(false),
                RhoString::create_par(reason),
            ))]
        }
    }
}

#[test]
fn replay_checks_admission_again() {
    let refused = record("SystemF", SYSTEM_F);
    assert_eq!(
        recorded_install_agrees("SystemF", SYSTEM_F.as_bytes(), &refused),
        Ok(())
    );

    let declared = system_f_declared();
    let accepted = record("SystemF", &declared);
    assert_eq!(
        recorded_install_agrees("SystemF", declared.as_bytes(), &accepted),
        Ok(())
    );

    let claims_acceptance = recorded_install_agrees("SystemF", SYSTEM_F.as_bytes(), &accepted)
        .expect_err("a block that records the undeclared theory as accepted does not replay");
    println!("{claims_acceptance}");
    let another_reason = vec![RhoTuple2::create_par((
        RhoBoolean::create_par(false),
        RhoString::create_par(format!("{REFUSED_GRAMMAR}: something else")),
    ))];
    assert!(recorded_install_agrees("SystemF", SYSTEM_F.as_bytes(), &another_reason).is_err());
}

async fn leader_and_follower() -> (RhoRuntimeImpl, RhoRuntimeImpl) {
    let mut kvm = InMemoryStoreManager::new();
    let stores = kvm.r_space_stores().await.unwrap();
    let (space, replay) =
        RSpace::<Par, BindPattern, ListParWithRandom, TaggedContinuation>::create_with_replay(
            stores,
            Arc::new(Box::new(Matcher)),
        )
        .unwrap();
    let leader = create_rho_runtime(
        space,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the leader runtime starts");
    let follower = create_replay_rho_runtime(
        replay,
        Arc::new(HashMap::new()),
        true,
        &mut Vec::new(),
        ExternalServices::noop(),
    )
    .await
    .expect("the follower runtime starts");
    leader.cost.set(Cost::unsafe_max());
    follower.cost.set(Cost::unsafe_max());
    (leader, follower)
}

fn install_deploy(name: &str, source: &str, out: &str) -> String {
    let hex: String = source.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"{out}"!(r) }}
           }}"#
    )
}

async fn run(runtime: &RhoRuntimeImpl, term: &str, seed: u8) {
    let result = runtime
        .evaluate(
            term,
            Cost::unsafe_max(),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .expect("the deploy evaluates");
    assert!(
        result.errors.is_empty(),
        "deploy errors: {:?}",
        result.errors
    );
}

async fn answer(runtime: &RhoRuntimeImpl, out: &str) -> (bool, Option<String>) {
    let data = runtime
        .get_data(&RhoString::create_par(out.to_string()))
        .await;
    assert_eq!(data.len(), 1, "one answer at {out}");
    let (accepted, detail) = RhoTuple2::unapply(&data[0].a.pars[0]).expect("a pair");
    (
        RhoBoolean::unapply(&accepted).expect("a boolean"),
        RhoString::unapply(&detail),
    )
}

fn bound(runtime: &RhoRuntimeImpl, name: &str) -> bool {
    let cells = HotStoreCells(runtime.reducer.space.hot_store().expect("a hot store"));
    lookup_theory(&cells, name)
        .expect("the store is well formed")
        .is_some()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn through_a_deploy_the_ack_is_false_with_the_reason_and_replay_agrees() {
    let (mut leader, mut follower) = leader_and_follower().await;
    let before = leader.create_checkpoint().await;
    let declared = system_f_declared();
    let deploys = [
        install_deploy("SystemF", SYSTEM_F, "undeclared"),
        install_deploy("SystemF", &declared, "declared"),
        install_deploy("Twice", TWICE, "twice"),
    ];
    for (index, term) in deploys.iter().enumerate() {
        run(&leader, term, index as u8 + 1).await;
        if index == 0 {
            assert!(!bound(&leader, "SystemF"), "a refused theory is not bound");
        }
    }
    let (accepted, reason) = answer(&leader, "undeclared").await;
    assert!(!accepted);
    assert_eq!(reason, Some(refusal("SystemF", SYSTEM_F)));
    assert_eq!(answer(&leader, "declared").await, (true, None));
    assert!(
        bound(&leader, "SystemF"),
        "the declared theory is bound under the same name"
    );
    let (accepted, reason) = answer(&leader, "twice").await;
    assert!(!accepted && reason.is_some_and(|reason| reason.starts_with(REFUSED_GRAMMAR)));
    assert!(!bound(&leader, "Twice"));
    let played = leader.create_checkpoint().await;

    follower.reset(&before.root).await.unwrap();
    follower.rig(played.log).await.unwrap();
    for (index, term) in deploys.iter().enumerate() {
        run(&follower, term, index as u8 + 1).await;
    }
    follower
        .check_replay_data()
        .await
        .expect("every recorded event was replayed");
    assert!(bound(&follower, "SystemF") && !bound(&follower, "Twice"));
    assert_eq!(follower.create_checkpoint().await.root, played.root);
}
