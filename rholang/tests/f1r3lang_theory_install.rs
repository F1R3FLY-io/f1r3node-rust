#![cfg(feature = "f1r3lang-ddl")]

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::{CellStore, HotStoreCells};
use rholang::rust::interpreter::external_services::ExternalServices;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, language_content_commitment, language_tag_label,
    parse_term_template, play_theory_install, reflect_stored_value, replay_theory_install,
    template_ground_term, InstalledTheory, ParserImageCache, ReflectionAllowance,
    RuntimeTemplatePiece, REFUSED_ELABORATION, REFUSED_NAME_BOUND, REFUSED_NAME_INVALID,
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
use rspace_plus_plus::rspace::internal::Datum;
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

#[derive(Default)]
struct MemoryCells(Mutex<Vec<(Par, Vec<Datum<ListParWithRandom>>)>>);

impl CellStore for MemoryCells {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.0
            .lock()
            .unwrap()
            .iter()
            .find(|(c, _)| c == channel)
            .map(|(_, data)| data.clone())
            .unwrap_or_default()
    }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        let mut cells = self.0.lock().unwrap();
        match cells.iter_mut().find(|(c, _)| c == channel) {
            Some((_, data)) => data.push(datum),
            None => cells.push((channel.clone(), vec![datum])),
        }
    }

    fn remove_datum(
        &self,
        _channel: &Par,
        _index: i32,
    ) -> Result<(), rholang::rust::interpreter::accounting::rev_stack::RevStackError> {
        unreachable!("the theory store removes nothing")
    }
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
async fn the_same_text_under_two_names_is_stored_once_and_bound_twice() {
    let (leader, _follower) = leader_and_follower().await;
    run(&leader, &install_deploy("Monoid", MONOID, "a"), 1).await;
    run(&leader, &install_deploy("AlsoMonoid", MONOID, "b"), 2).await;

    assert_eq!(outcomes_at(&leader, "b").await, vec![Outcome::Accepted(monoid_hash())]);
    assert_eq!(stored(&leader, "Monoid"), stored(&leader, "AlsoMonoid"));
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
    run(&leader, &install_deploy("At", &at_limit, "at"), 2).await;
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
            install_deploy("Raced", MONOID, "race"),
            install_deploy("Raced", MONOID_WITHOUT_UNIT_LAWS, "race")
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

fn honest(name: &str, source: &str) -> Vec<Par> {
    play_theory_install(&MemoryCells::default(), name, source.as_bytes()).expect("the store is sound")
}

fn replay(follower: &MemoryCells, name: &str, source: &str, recorded: &[Par]) -> Result<Vec<Par>, String> {
    replay_theory_install(follower, name, source.as_bytes(), recorded).map_err(|e| e.to_string())
}

#[test]
fn replay_of_an_honest_install_passes() {
    let leader = MemoryCells::default();
    let recorded = play_theory_install(&leader, "Monoid", MONOID.as_bytes()).unwrap();
    assert_eq!(recorded.len(), 2, "an accepted install records the response and the value");
    assert_eq!(outcome(&recorded[0]), Outcome::Accepted(monoid_hash()));

    let follower = MemoryCells::default();
    assert_eq!(replay(&follower, "Monoid", MONOID, &recorded), Ok(recorded.clone()));
    assert_eq!(lookup_theory(&follower, "Monoid"), lookup_theory(&leader, "Monoid"));

    let refusal = play_theory_install(&leader, "Monoid", MONOID.as_bytes()).unwrap();
    assert_eq!(outcome(&refusal[0]), refused(REFUSED_NAME_BOUND));
    assert_eq!(replay(&follower, "Monoid", MONOID, &refusal), Ok(refusal));

    let broken = honest("Broken", NOT_A_THEORY);
    assert_eq!(replay(&follower, "Broken", NOT_A_THEORY, &broken), Ok(broken));
}

#[test]
fn replay_refuses_a_valid_language_that_is_not_the_elaboration_of_the_source() {
    let other = honest("Monoid", MONOID_WITHOUT_UNIT_LAWS);
    assert!(matches!(outcome(&other[0]), Outcome::Accepted(hash) if hash != monoid_hash()));
    let other_bytes = RhoByteArray::unapply(&other[1]).unwrap();
    let Outcome::Accepted(other_hash) = outcome(&other[0]) else { unreachable!() };
    assert_eq!(*blake3::hash(&other_bytes).as_bytes(), other_hash, "the record is self-consistent");

    let follower = MemoryCells::default();
    let error = replay(&follower, "Monoid", MONOID, &other).expect_err("the record is refused");
    assert!(error.contains("recorded hash"), "{error}");
    assert_eq!(lookup_theory(&follower, "Monoid"), Ok(None));

    let true_hash_other_value = vec![honest("Monoid", MONOID)[0].clone(), other[1].clone()];
    let error = replay(&follower, "Monoid", MONOID, &true_hash_other_value).expect_err("refused");
    assert!(error.contains("not the elaboration"), "{error}");
    assert_eq!(lookup_theory(&follower, "Monoid"), Ok(None));
}

#[test]
fn replay_refuses_a_recorded_value_that_does_not_match_its_hash() {
    let recorded = honest("Monoid", MONOID);
    let other = honest("Other", MONOID_WITHOUT_UNIT_LAWS);
    let follower = MemoryCells::default();

    let swapped = vec![recorded[0].clone(), other[1].clone()];
    assert!(replay(&follower, "Monoid", MONOID, &swapped).is_err());

    let mut bytes = RhoByteArray::unapply(&recorded[1]).unwrap();
    bytes.push(b'n');
    let padded = vec![recorded[0].clone(), RhoByteArray::create_par(bytes)];
    assert!(replay(&follower, "Monoid", MONOID, &padded).is_err());
    assert_eq!(lookup_theory(&follower, "Monoid"), Ok(None));

    replay(&follower, "Monoid", MONOID, &recorded).expect("the true record binds");
    assert!(
        replay(&follower, "Monoid", MONOID, &recorded).is_err(),
        "a record that binds a bound name is not a replay of any play"
    );
}

#[test]
fn replay_refuses_a_recorded_outcome_this_node_does_not_reach() {
    let follower = MemoryCells::default();
    let false_failure = honest("Broken", NOT_A_THEORY);
    assert!(replay(&follower, "Monoid", MONOID, &false_failure).is_err());

    let false_size = honest("Big", &" ".repeat(THEORY_SOURCE_MAX_BYTES + 1));
    assert_eq!(outcome(&false_size[0]), refused(REFUSED_SOURCE_TOO_LARGE));
    assert!(replay(&follower, "Monoid", MONOID, &false_size).is_err());

    let accepted = honest("Monoid", MONOID);
    assert!(replay(&follower, "Monoid", NOT_A_THEORY, &accepted).is_err());
    assert!(replay(&follower, "", MONOID, &accepted).is_err());
    assert_eq!(lookup_theory(&follower, "Monoid"), Ok(None));
}
