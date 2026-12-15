#![cfg(feature = "f1r3lang-ddl")]

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, language_content_commitment, language_tag_label,
    parse_term_template, recorded_install_agrees, reflect_stored_value, theory_install_outcome,
    template_ground_term, InstalledTheory, ParserImageCache, ReflectionAllowance,
    RuntimeTemplatePiece, REFUSED_ELABORATION, UNSUPPORTED_INTRINSIC_PREMISE, UNSUPPORTED_OPTIONS,
    UNSUPPORTED_TOKEN_REGEX, REFUSED_NAME_BOUND, REFUSED_NAME_INVALID, REFUSED_NAME_MISMATCH,
    REFUSED_SOURCE_NOT_UTF8, REFUSED_SOURCE_TOO_LARGE, THEORY_SOURCE_MAX_BYTES,
};
use rholang::rust::interpreter::f1r3lang_theory_store::{
    lookup_theory, StoredTheory, THEORY_NAME_MAX_BYTES,
};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::{
    create_replay_rho_runtime, create_rho_runtime, RhoRuntime, RhoRuntimeImpl,
};
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoByteArray, RhoString, RhoTuple2};
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const MONOID: &str = r#"
Theory Monoid() {
  Types { Elem; }
  Exports { Elem; }
  Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }
  Equations {
    (Mult (Mult x y) z) == (Mult x (Mult y z));
    (Mult x (One)) == x;
    (Mult (One) x) == x;
  }
}
"#;

const MONOID_WITHOUT_UNIT_LAWS: &str = r#"
Theory Monoid() {
  Types { Elem; }
  Exports { Elem; }
  Terms {
    One  . |- "1" : Elem;
    Mult . x:Elem, y:Elem |- "(" x "*" y ")" : Elem;
  }
  Equations {
    (Mult (Mult x y) z) == (Mult x (Mult y z));
  }
}
"#;

const NOT_A_THEORY: &str = "Theory {";

#[derive(Debug, PartialEq)]
enum Outcome {
    Accepted([u8; 32]),
    Refused(String),
}

fn outcome(response: &Par) -> Outcome {
    let (accepted, detail) = RhoTuple2::unapply(response).expect("the response is a pair");
    match RhoBoolean::unapply(&accepted).expect("the first component is a boolean") {
        true => Outcome::Accepted(
            RhoByteArray::unapply(&detail)
                .expect("an accepted install answers with bytes")
                .as_slice()
                .try_into()
                .expect("the hash is 32 bytes"),
        ),
        false => Outcome::Refused(
            RhoString::unapply(&detail).expect("a refused install answers with a reason"),
        ),
    }
}

fn refused(reason: &str) -> Outcome { Outcome::Refused(reason.to_string()) }

fn monoid_hash() -> [u8; 32] {
    language_content_commitment(&elaborate_theory(MONOID).expect("Monoid elaborates"))
}

fn hex(bytes: &[u8]) -> String { bytes.iter().map(|byte| format!("{byte:02x}")).collect() }

fn install_deploy(name: &str, source: &str, out: &str) -> String {
    install_deploy_of(name, &format!("\"{}\".hexToBytes()", hex(source.as_bytes())), out)
}

fn install_deploy_of(name: &str, source_expression: &str, out: &str) -> String {
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", {source_expression}, *ack) | for (@r <- ack) {{ @"{out}"!(r) }}
           }}"#
    )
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
    assert!(result.errors.is_empty(), "deploy errors: {:?}", result.errors);
}

async fn outcomes_at(runtime: &RhoRuntimeImpl, out: &str) -> Vec<Outcome> {
    runtime
        .get_data(&RhoString::create_par(out.to_string()))
        .await
        .iter()
        .map(|datum| outcome(&datum.a.pars[0]))
        .collect()
}

fn cells(runtime: &RhoRuntimeImpl) -> HotStoreCells {
    HotStoreCells(runtime.reducer.space.hot_store().expect("the space has a hot store"))
}

fn stored(runtime: &RhoRuntimeImpl, name: &str) -> Option<StoredTheory> {
    lookup_theory(&cells(runtime), name).expect("the store is well formed")
}

fn reflected(theory: &InstalledTheory, text: &str) -> Par {
    let elem = category(theory, "Elem").expect("Elem is a category");
    let parse =
        parse_term_template(theory, elem, &[RuntimeTemplatePiece::Text(text.to_string())], &[])
            .expect("the text parses");
    let (term, _) = template_ground_term(theory, &parse, &BTreeMap::new(), ReflectionAllowance {
        work: 1_000_000,
        bytes: 1_000_000,
    })
    .expect("the parse is a ground term");
    reflect_stored_value(theory, &term)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn install_then_look_up() {
    let (leader, _follower) = leader_and_follower().await;
    assert_eq!(stored(&leader, "Monoid"), None);

    run(&leader, &install_deploy("Monoid", MONOID, "out"), 1).await;

    let language = elaborate_theory(MONOID).expect("Monoid elaborates");
    assert_eq!(outcomes_at(&leader, "out").await, vec![Outcome::Accepted(monoid_hash())]);
    assert_eq!(
        stored(&leader, "Monoid"),
        Some(StoredTheory {
            hash: monoid_hash(),
            canonical_value: language.canonical_value.canonical_bytes(),
        })
    );
    assert_eq!(*blake3::hash(&stored(&leader, "Monoid").unwrap().canonical_value).as_bytes(), monoid_hash());
    assert_eq!(stored(&leader, "monoid"), None, "names are case sensitive");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_second_install_under_the_same_name_is_refused() {
    let (leader, _follower) = leader_and_follower().await;
    run(&leader, &install_deploy("Monoid", MONOID, "first"), 1).await;
    let after_first = stored(&leader, "Monoid");

    run(&leader, &install_deploy("Monoid", MONOID, "same-text"), 2).await;
    run(&leader, &install_deploy("Monoid", MONOID_WITHOUT_UNIT_LAWS, "other-text"), 3).await;

    assert_eq!(outcomes_at(&leader, "first").await, vec![Outcome::Accepted(monoid_hash())]);
    assert_eq!(outcomes_at(&leader, "same-text").await, vec![refused(REFUSED_NAME_BOUND)]);
    assert_eq!(outcomes_at(&leader, "other-text").await, vec![refused(REFUSED_NAME_BOUND)]);
    assert_eq!(stored(&leader, "Monoid"), after_first);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_name_must_be_the_declared_name_of_the_theory() {
    let (leader, _follower) = leader_and_follower().await;
    run(&leader, &install_deploy("AlsoMonoid", MONOID, "other-name"), 1).await;
    run(&leader, &install_deploy("Monoid", MONOID, "declared-name"), 2).await;

    assert_eq!(outcomes_at(&leader, "other-name").await, vec![refused(REFUSED_NAME_MISMATCH)]);
    assert_eq!(stored(&leader, "AlsoMonoid"), None);
    assert_eq!(
        outcomes_at(&leader, "declared-name").await,
        vec![Outcome::Accepted(monoid_hash())],
        "a refused install leaves the declared name free"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn two_installs_of_one_name_in_one_deploy_bind_it_once() {
    let (leader, _follower) = leader_and_follower().await;
    let both = format!(
        "{} | {}",
        install_deploy("Monoid", MONOID, "race"),
        install_deploy("Monoid", MONOID_WITHOUT_UNIT_LAWS, "race")
    );
    run(&leader, &both, 1).await;

    let outcomes = outcomes_at(&leader, "race").await;
    assert_eq!(outcomes.len(), 2);
    let accepted: Vec<&Outcome> =
        outcomes.iter().filter(|o| matches!(o, Outcome::Accepted(_))).collect();
    assert_eq!(accepted.len(), 1, "exactly one install binds the name: {outcomes:?}");
    assert!(outcomes.contains(&refused(REFUSED_NAME_BOUND)));
    let Outcome::Accepted(hash) = accepted[0] else { unreachable!() };
    assert_eq!(stored(&leader, "Monoid").expect("bound").hash, *hash);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_source_size_limit_and_the_name_rules_are_enforced() {
    let (leader, _follower) = leader_and_follower().await;
    let at_limit = format!("{MONOID}{}", " ".repeat(THEORY_SOURCE_MAX_BYTES - MONOID.len()));
    let over_limit = format!("{at_limit} ");
    assert_eq!(at_limit.len(), THEORY_SOURCE_MAX_BYTES);

    run(&leader, &install_deploy("Over", &over_limit, "over"), 1).await;
    run(&leader, &install_deploy("Monoid", &at_limit, "at"), 2).await;
    run(&leader, &install_deploy("", MONOID, "empty-name"), 3).await;
    let long_name = "n".repeat(THEORY_NAME_MAX_BYTES + 1);
    run(&leader, &install_deploy(&long_name, MONOID, "long-name"), 4).await;
    run(&leader, &install_deploy("Broken", NOT_A_THEORY, "broken"), 5).await;

    run(&leader, &install_deploy_of("Plain", "\"Theory {\"", "plain-string"), 6).await;
    run(&leader, &install_deploy_of("Bytes", "\"ff\".hexToBytes()", "not-utf8"), 7).await;
    assert_eq!(outcomes_at(&leader, "not-utf8").await, vec![refused(REFUSED_SOURCE_NOT_UTF8)]);
    match outcomes_at(&leader, "plain-string").await.as_slice() {
        [Outcome::Refused(reason)] => assert!(reason.starts_with(REFUSED_ELABORATION), "{reason}"),
        other => panic!("expected one refusal, found {other:?}"),
    }
    assert_eq!(outcomes_at(&leader, "over").await, vec![refused(REFUSED_SOURCE_TOO_LARGE)]);
    assert_eq!(outcomes_at(&leader, "at").await, vec![Outcome::Accepted(monoid_hash())]);
    assert_eq!(outcomes_at(&leader, "empty-name").await, vec![refused(REFUSED_NAME_INVALID)]);
    assert_eq!(outcomes_at(&leader, "long-name").await, vec![refused(REFUSED_NAME_INVALID)]);
    match outcomes_at(&leader, "broken").await.as_slice() {
        [Outcome::Refused(reason)] => assert!(reason.starts_with(REFUSED_ELABORATION), "{reason}"),
        other => panic!("expected one refusal, found {other:?}"),
    }
    assert_eq!(stored(&leader, "Over"), None);
    assert_eq!(stored(&leader, "Broken"), None);
    assert_eq!(stored(&leader, &long_name), None);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn play_equals_replay_and_a_second_node_rebuilds_the_image_from_the_stored_value() {
    let (mut leader, mut follower) = leader_and_follower().await;
    let before = leader.create_checkpoint().await;

    let deploys = [
        install_deploy("Monoid", MONOID, "ok"),
        install_deploy("Monoid", MONOID, "again"),
        install_deploy("Broken", NOT_A_THEORY, "broken"),
        format!(
            "{} | {}",
            install_deploy("Raced", &MONOID.replace("Theory Monoid()", "Theory Raced()"), "race"),
            install_deploy(
                "Raced",
                &MONOID_WITHOUT_UNIT_LAWS.replace("Theory Monoid()", "Theory Raced()"),
                "race"
            )
        ),
    ];
    for (index, term) in deploys.iter().enumerate() {
        run(&leader, term, index as u8 + 1).await;
    }
    let leader_monoid = stored(&leader, "Monoid").expect("bound on the leader");
    let leader_raced = stored(&leader, "Raced").expect("bound on the leader");
    let played = leader.create_checkpoint().await;
    assert_ne!(played.root, before.root);

    follower.reset(&before.root).await.unwrap();
    assert_eq!(stored(&follower, "Monoid"), None, "the follower starts from the state before");
    follower.rig(played.log).await.unwrap();
    for (index, term) in deploys.iter().enumerate() {
        run(&follower, term, index as u8 + 1).await;
    }
    follower.check_replay_data().await.expect("every recorded event was replayed");

    assert_eq!(stored(&follower, "Monoid"), Some(leader_monoid.clone()));
    assert_eq!(stored(&follower, "Raced"), Some(leader_raced));
    assert_eq!(stored(&follower, "Broken"), None);
    assert_eq!(outcomes_at(&follower, "again").await, vec![refused(REFUSED_NAME_BOUND)]);
    let replayed = follower.create_checkpoint().await;
    assert_eq!(replayed.root, played.root, "replay reaches the state root of play");

    let cache = ParserImageCache::new();
    assert_eq!(cache.builds(), 0);
    let rebuilt = cache
        .image_by_name(&cells(&follower), "Monoid")
        .expect("the stored value builds an image")
        .expect("Monoid is bound");
    assert_eq!(cache.builds(), 1);
    let language = elaborate_theory(MONOID).expect("Monoid elaborates");
    let elaborated = install_theory(&language).expect("Monoid installs");
    assert_eq!(rebuilt.label(), language_tag_label(&language));
    for text in ["1", "(1*1)", "((1*1)*(1*(1*1)))"] {
        assert_eq!(reflected(&rebuilt, text), reflected(&elaborated, text), "{text}");
    }
    cache
        .image_by_name(&cells(&follower), "Monoid")
        .expect("the cache answers")
        .expect("Monoid is bound");
    assert_eq!(cache.builds(), 1, "the second request is served from the cache");
    assert!(cache.image_by_name(&cells(&follower), "Broken").unwrap().is_none());
}

fn accepted_record(name: &str, source: &str) -> Vec<Par> {
    let theory = theory_install_outcome(name, source.as_bytes()).expect("the install is accepted");
    vec![
        RhoTuple2::create_par((
            RhoBoolean::create_par(true),
            RhoByteArray::create_par(theory.hash.to_vec()),
        )),
        RhoByteArray::create_par(theory.canonical_value),
    ]
}

fn refused_record(name: &str, source: &str) -> Vec<Par> {
    let reason = theory_install_outcome(name, source.as_bytes()).expect_err("the install is refused");
    vec![RhoTuple2::create_par((RhoBoolean::create_par(false), RhoString::create_par(reason)))]
}

fn agrees(name: &str, source: &str, recorded: &[Par]) -> Result<(), String> {
    recorded_install_agrees(name, source.as_bytes(), recorded)
}

#[test]
fn an_honest_record_agrees() {
    assert_eq!(agrees("Monoid", MONOID, &accepted_record("Monoid", MONOID)), Ok(()));
    assert_eq!(agrees("Broken", NOT_A_THEORY, &refused_record("Broken", NOT_A_THEORY)), Ok(()));
    assert_eq!(agrees("Other", MONOID, &refused_record("Other", MONOID)), Ok(()));
}

#[test]
fn a_valid_language_that_is_not_the_elaboration_of_the_source_is_refused() {
    let other = accepted_record("Monoid", MONOID_WITHOUT_UNIT_LAWS);
    let Outcome::Accepted(other_hash) = outcome(&other[0]) else { unreachable!() };
    assert_ne!(other_hash, monoid_hash());
    let other_bytes = RhoByteArray::unapply(&other[1]).unwrap();
    assert_eq!(*blake3::hash(&other_bytes).as_bytes(), other_hash, "the record is self-consistent");

    let error = agrees("Monoid", MONOID, &other).expect_err("the record is refused");
    assert!(error.contains("recorded hash"), "{error}");

    let true_hash_other_value = vec![accepted_record("Monoid", MONOID)[0].clone(), other[1].clone()];
    let error = agrees("Monoid", MONOID, &true_hash_other_value).expect_err("refused");
    assert!(error.contains("not the elaboration"), "{error}");
}

#[test]
fn a_recorded_value_that_does_not_match_its_hash_is_refused() {
    let recorded = accepted_record("Monoid", MONOID);
    let other = accepted_record("Monoid", MONOID_WITHOUT_UNIT_LAWS);
    let swapped = vec![recorded[0].clone(), other[1].clone()];
    assert!(agrees("Monoid", MONOID, &swapped).is_err());

    let mut bytes = RhoByteArray::unapply(&recorded[1]).unwrap();
    bytes.push(b'n');
    let padded = vec![recorded[0].clone(), RhoByteArray::create_par(bytes)];
    assert!(agrees("Monoid", MONOID, &padded).is_err());
}

#[test]
fn a_recorded_outcome_this_node_does_not_reach_is_refused() {
    assert!(agrees("Monoid", MONOID, &refused_record("Broken", NOT_A_THEORY)).is_err());
    let too_large = " ".repeat(THEORY_SOURCE_MAX_BYTES + 1);
    assert!(agrees("Monoid", MONOID, &refused_record("Big", &too_large)).is_err());
    assert!(agrees("Monoid", MONOID, &refused_record("Other", MONOID)).is_err());
    let accepted = accepted_record("Monoid", MONOID);
    assert!(agrees("Monoid", NOT_A_THEORY, &accepted).is_err());
    assert!(agrees("Other", MONOID, &accepted).is_err());
    assert!(agrees("", MONOID, &accepted).is_err());
}

#[test]
fn the_declared_name_is_part_of_the_canonical_value() {
    let renamed = MONOID.replace("Theory Monoid()", "Theory Monoid2()");
    let monoid = theory_install_outcome("Monoid", MONOID.as_bytes()).unwrap();
    let monoid2 = theory_install_outcome("Monoid2", renamed.as_bytes()).unwrap();
    assert_ne!(monoid.hash, monoid2.hash);
    assert_ne!(monoid.canonical_value, monoid2.canonical_value);
}

fn theory_with(types: &str, terms: &str, after_terms: &str) -> String {
    format!(
        "Theory T() {{\n  Types {{ Elem; {types} }}\n  Exports {{ Elem; }}\n  Terms {{\n{terms}    One . |- \"1\" : Elem;\n    Two . |- \"2\" : Elem;\n  }}\n{after_terms}}}\n"
    )
}

fn refusal(source: &str) -> String {
    theory_install_outcome("T", source.as_bytes()).expect_err("the theory is refused")
}

#[test]
fn a_token_declared_by_a_character_class_is_refused_by_name_and_line() {
    for declaration in ["token Nat ::= [0-9]+;", "token Scalar ::= [A-Za-z0-9\\u{80}-\\u{10FFFF}];"] {
        let source = theory_with("noadmit Nat = BigInt;", &format!("    {declaration}\n"), "");
        let reason = refusal(&source);
        assert!(
            reason.starts_with(&format!("{REFUSED_ELABORATION}: {UNSUPPORTED_TOKEN_REGEX} (5:")),
            "{reason}"
        );
        assert!(reason.contains("; ") && reason.contains("[parse]"), "the frontend's own words follow: {reason}");
    }
}

#[test]
fn a_rewrite_with_an_intrinsic_premise_is_refused_by_name_and_line() {
    let rewrites = "  Rewrites {\n    R(x:Elem):\n      if intrinsic is_one(x) => (b:Flag) then\n      (One) ~> (Two);\n  }\n";
    let reason = refusal(&theory_with("noadmit Flag = bool;", "", rewrites));
    assert!(
        reason.starts_with(&format!("{REFUSED_ELABORATION}: {UNSUPPORTED_INTRINSIC_PREMISE} (10:")),
        "{reason}"
    );
    let plain = "  Rewrites {\n    R: (One) ~> (Two);\n  }\n";
    theory_install_outcome("T", theory_with("", "", plain).as_bytes())
        .expect("a rewrite with no premise installs");
}

#[test]
fn an_options_section_is_refused_and_not_skipped() {
    let options = "  Options {\n    Semantics {\n      Limits {\n        max_term_nodes = 16384;\n      }\n    }\n  }\n";
    let reason = refusal(&theory_with("", "", options));
    assert!(
        reason.starts_with(&format!("{REFUSED_ELABORATION}: {UNSUPPORTED_OPTIONS} (8:3)")),
        "{reason}"
    );
    theory_install_outcome("T", theory_with("", "", "").as_bytes())
        .expect("the same theory with no Options section installs");
}

#[test]
fn another_failure_keeps_the_frontend_diagnostic_alone() {
    let reason = refusal(NOT_A_THEORY);
    assert!(reason.starts_with(&format!("{REFUSED_ELABORATION}: ")), "{reason}");
    assert!(!reason.contains("not supported"), "{reason}");
}
