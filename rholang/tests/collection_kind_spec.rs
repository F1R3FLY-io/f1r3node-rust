#![cfg(feature = "f1r3lang-ddl")]

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    EList, EMap, EMethod, EPathMap, ESet, ETuple, EZipper, Expr, GPrivate, GUnforgeable,
    KeyValuePair, Par, Send,
};
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::collection_kind::{
    not_a_kind, not_of_kind, COLLECTION_KINDS, METHOD,
};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::create_runtimes;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const AMPLE: i64 = 10_000_000;

fn expr(instance: ExprInstance) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(instance),
    }])
}

fn text(value: &str) -> Par { expr(ExprInstance::GString(value.to_string())) }

fn int(value: i64) -> Par { expr(ExprInstance::GInt(value)) }

fn one_of_each() -> Vec<(&'static str, &'static str, Par)> {
    let path_map = EPathMap {
        ps: vec![int(1)],
        ..Default::default()
    };
    vec![
        (
            "List",
            "a list",
            expr(ExprInstance::EListBody(EList {
                ps: vec![int(1), int(2)],
                ..Default::default()
            })),
        ),
        (
            "Tuple",
            "a tuple",
            expr(ExprInstance::ETupleBody(ETuple {
                ps: vec![int(1), int(2)],
                ..Default::default()
            })),
        ),
        (
            "Set",
            "a set",
            expr(ExprInstance::ESetBody(ESet {
                ps: vec![int(1), int(2)],
                ..Default::default()
            })),
        ),
        (
            "Map",
            "a map",
            expr(ExprInstance::EMapBody(EMap {
                kvs: vec![KeyValuePair {
                    key: Some(int(1)),
                    value: Some(int(2)),
                }],
                ..Default::default()
            })),
        ),
        (
            "PathMap",
            "a path map",
            expr(ExprInstance::EPathmapBody(path_map.clone())),
        ),
        (
            "Zipper",
            "a zipper",
            expr(ExprInstance::EZipperBody(EZipper {
                pathmap: Some(path_map),
                ..Default::default()
            })),
        ),
    ]
}

fn call(value: Par, arguments: Vec<Par>) -> Par {
    expr(ExprInstance::EMethodBody(EMethod {
        method_name: METHOD.to_string(),
        target: Some(value),
        arguments,
        ..Default::default()
    }))
}

fn tested(value: Par, kind: &str) -> Par { call(value, vec![text(kind)]) }

fn send(channel: &str, datum: Par) -> Par {
    Par::default().with_sends(vec![Send {
        chan: Some(text(channel)),
        data: vec![datum],
        ..Default::default()
    }])
}

#[derive(Debug)]
struct Outcome {
    error: Option<String>,
    spent: i64,
    charges: Vec<(String, i64)>,
}

impl Outcome {
    fn made(&self, operation: &str) -> Vec<i64> {
        self.charges
            .iter()
            .filter(|(name, _)| name == operation)
            .map(|(_, value)| *value)
            .collect()
    }
}

async fn inject(runtime: &RhoRuntimeImpl, par: &Par, limit: i64) -> Outcome {
    runtime.cost.set(Cost::create(limit, "collection kind"));
    runtime.cost.clear_log();
    let result = runtime
        .reducer
        .inj(par.clone(), Blake2b512Random::create_from_bytes(&[7]))
        .await;
    Outcome {
        error: result.err().map(|error| match error {
            InterpreterError::OutOfPhlogistonsError => "out of phlo".to_string(),
            other => other.to_string(),
        }),
        spent: limit - runtime.cost.get().value,
        charges: runtime
            .get_cost_log()
            .iter()
            .map(|cost| (cost.operation.to_string(), cost.value))
            .collect(),
    }
}

async fn stored(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Vec<u8>> {
    runtime
        .get_data(&text(channel))
        .await
        .into_iter()
        .flat_map(|datum| datum.a.pars)
        .map(|par| par.encode_to_vec())
        .collect()
}

struct Run {
    play: Outcome,
    out: Vec<Vec<u8>>,
    plain: Vec<Vec<u8>>,
}

async fn play_and_replay(par: &Par, limit: i64) -> Run {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut play_rt, replay_rt, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let play = inject(&play_rt, par, limit).await;
    let out = stored(&play_rt, "out").await;
    let plain = stored(&play_rt, "plain").await;
    let log = play_rt.take_event_log().await;
    replay_rt.rig(log).await.expect("rig");
    let replay = inject(&replay_rt, par, limit).await;
    assert_eq!(
        play.error, replay.error,
        "play and replay give the same error"
    );
    assert_eq!(play.spent, replay.spent, "play and replay spend the same");
    let mut played = play.charges.clone();
    let mut replayed = replay.charges.clone();
    played.sort();
    replayed.sort();
    assert_eq!(played, replayed, "play and replay make the same charges");
    if play.error.is_none() {
        replay_rt
            .check_replay_data()
            .await
            .expect("replay uses the whole log");
        assert_eq!(out, stored(&replay_rt, "out").await);
    }
    Run { play, out, plain }
}

async fn passes(value: Par, kind: &str) {
    let par = Par {
        sends: [
            send("out", tested(value.clone(), kind)).sends,
            send("plain", value.clone()).sends,
        ]
        .concat(),
        ..Default::default()
    };
    let run = play_and_replay(&par, AMPLE).await;
    assert_eq!(run.play.error, None, "{kind}");
    assert_eq!(run.out.len(), 1);
    assert_eq!(
        run.out, run.plain,
        "{kind}: the value out is the value in, byte for byte"
    );
    assert_eq!(run.play.made("method call"), vec![10], "{kind}");
    assert_eq!(run.play.made("match steps"), vec![1], "{kind}");
    let without = play_and_replay(&send("plain", value.clone()), AMPLE).await;
    let with = play_and_replay(&send("plain", tested(value, kind)), AMPLE).await;
    assert_eq!(
        with.play.spent - without.play.spent,
        11,
        "{kind}: the test costs 11 phlo"
    );
}

async fn refuses(value: Par, kind: &str, message: String) {
    let run = play_and_replay(&send("out", tested(value, kind)), AMPLE).await;
    let error = run.play.error.clone().expect("the deploy fails");
    assert!(error.contains(&message), "{error} does not hold {message}");
    assert!(run.out.is_empty(), "nothing is sent when the test fails");
    assert_eq!(run.play.made("method call"), vec![10]);
    assert_eq!(run.play.made("match steps"), vec![1]);
}

#[tokio::test]
async fn each_of_the_six_kinds_passes_unchanged_for_eleven_phlo() {
    let samples = one_of_each();
    let names: Vec<&str> = samples.iter().map(|(kind, _, _)| *kind).collect();
    assert_eq!(names, COLLECTION_KINDS.to_vec());
    for (kind, _, value) in samples {
        passes(value, kind).await;
    }
}

#[tokio::test]
async fn a_collection_of_another_kind_is_refused_and_both_are_named() {
    let samples = one_of_each();
    for (kind, what, value) in &samples {
        for expected in COLLECTION_KINDS {
            if expected != *kind {
                refuses(value.clone(), expected, not_of_kind(expected, what)).await;
                assert!(not_of_kind(expected, what).contains(expected));
            }
        }
    }
}

#[tokio::test]
async fn what_is_not_a_collection_is_refused_and_named() {
    let name = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
    }]);
    refuses(
        int(1),
        "List",
        not_of_kind("List", "a value of the kind Int"),
    )
    .await;
    refuses(
        text("Set"),
        "Set",
        not_of_kind("Set", "a value of the kind String"),
    )
    .await;
    refuses(name, "Map", not_of_kind("Map", "an unforgeable name")).await;
    refuses(
        Par::default(),
        "Tuple",
        not_of_kind("Tuple", "the empty process"),
    )
    .await;
}

#[tokio::test]
async fn the_elements_are_not_looked_at_and_cost_nothing() {
    let name = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
    }]);
    let inner = expr(ExprInstance::ESetBody(ESet {
        ps: vec![name.clone(), int(3)],
        ..Default::default()
    }));
    let long = expr(ExprInstance::EListBody(EList {
        ps: std::iter::repeat_n(inner, 50).chain([name]).collect(),
        ..Default::default()
    }));
    passes(long.clone(), "List").await;
    refuses(long, "Set", not_of_kind("Set", "a list")).await;
}

#[tokio::test]
async fn a_stored_term_is_refused_as_a_list_and_its_theory_is_named() {
    use mettail_rholang_codegen::{ground_marker_tag_par, reflected_tag_string};
    use models::rust::rholang::implicits::GPrivateBuilder;

    let tag =
        |label: &str| GPrivateBuilder::new_par_from_string(reflected_tag_string("thA", label));
    let list = |ps: Vec<Par>| {
        expr(ExprInstance::EListBody(EList {
            ps,
            ..Default::default()
        }))
    };
    let message = not_of_kind("List", "a term of thA");
    assert_eq!(
        message,
        "a hole of the collection kind List was given a term of thA"
    );
    for term in [
        list(vec![tag("One"), ground_marker_tag_par("thA", true)]),
        list(vec![
            tag("One"),
            ground_marker_tag_par("thA", false),
            int(1),
        ]),
        list(vec![tag("^dynamic-leaf"), int(1)]),
    ] {
        refuses(term, "List", message.clone()).await;
    }
}

#[tokio::test]
async fn a_list_whose_first_element_is_an_ordinary_name_passes() {
    use mettail_rholang_codegen::reflected_tag_string;
    use models::rust::rholang::implicits::GPrivateBuilder;

    let name = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1, 2, 3] })),
    }]);
    let list = |ps: Vec<Par>| {
        expr(ExprInstance::EListBody(EList {
            ps,
            ..Default::default()
        }))
    };
    passes(list(vec![name.clone(), int(1)]), "List").await;
    passes(list(vec![name]), "List").await;
    let tag = GPrivateBuilder::new_par_from_string(reflected_tag_string("thA", "One"));
    passes(list(vec![int(1), tag]), "List").await;
}

#[tokio::test]
async fn the_argument_is_one_name_of_a_kind() {
    let value = one_of_each()[0].2.clone();
    for arguments in [Vec::new(), vec![text("List"), text("List")]] {
        let run = play_and_replay(&send("out", call(value.clone(), arguments)), AMPLE).await;
        assert!(run.play.error.is_some());
        assert!(run.out.is_empty());
        assert!(run.play.made("match steps").is_empty());
    }
    for argument in [int(2), text("list"), text("Int")] {
        let run = play_and_replay(&send("out", call(value.clone(), vec![argument])), AMPLE).await;
        assert!(run.play.error.expect("fails").contains(&not_a_kind()));
        assert!(run.out.is_empty());
    }
}

#[tokio::test]
async fn out_of_phlo_at_the_match_step_stops_before_the_value_is_looked_at() {
    let list = one_of_each()[0].2.clone();
    for kind in ["List", "Set"] {
        let par = send("out", tested(list.clone(), kind));
        let full = play_and_replay(&par, AMPLE).await;
        let mut limit = 0;
        for (operation, value) in &full.play.charges {
            if operation == "match steps" {
                break;
            }
            limit += value;
        }
        let run = play_and_replay(&par, limit).await;
        assert_eq!(run.play.error.as_deref(), Some("out of phlo"), "{kind}");
        assert_eq!(run.play.made("match steps"), vec![1]);
        assert!(run.out.is_empty());
    }
}

#[test]
fn the_name_is_not_one_a_source_program_can_write() {
    let good = "new out in { out!([1].length()) }";
    {
        let parser = rholang_parser::RholangParser::new();
        assert!(matches!(parser.parse(good), validated::Validated::Good(_)));
    }
    let first = METHOD.chars().next().expect("a name");
    assert!(!first.is_ascii_alphabetic() && first != '_');
    for source in [
        format!("new out in {{ out!([1].{METHOD}(\"List\")) }}"),
        format!("new out in {{ out!([1] . {METHOD} (\"List\")) }}"),
        format!("new out in {{ for (@x <- out) {{ out!(x.{METHOD}(\"List\")) }} }}"),
    ] {
        let parser = rholang_parser::RholangParser::new();
        assert!(
            !matches!(parser.parse(&source), validated::Validated::Good(_)),
            "{source}"
        );
    }
}
