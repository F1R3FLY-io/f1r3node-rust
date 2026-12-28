#![cfg(feature = "f1r3lang-ddl")]

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_rholang_codegen::{ground_marker_tag_par, reflected_tag_string};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{EList, EMap, EMethod, EPathMap, ESet, ETuple, Expr, KeyValuePair, Par, Send};
use models::rust::rholang::implicits::GPrivateBuilder;
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::element_ground::{METHOD, NOT_GROUND};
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

fn int(value: i64) -> Par { expr(ExprInstance::GInt(value)) }

fn text(value: &str) -> Par { expr(ExprInstance::GString(value.to_string())) }

fn list(ps: Vec<Par>) -> Par {
    expr(ExprInstance::EListBody(EList {
        ps,
        ..Default::default()
    }))
}

fn tuple(ps: Vec<Par>) -> Par {
    expr(ExprInstance::ETupleBody(ETuple {
        ps,
        ..Default::default()
    }))
}

fn set(ps: Vec<Par>) -> Par {
    expr(ExprInstance::ESetBody(ESet {
        ps,
        ..Default::default()
    }))
}

fn path_map(ps: Vec<Par>) -> Par {
    expr(ExprInstance::EPathmapBody(EPathMap {
        ps,
        ..Default::default()
    }))
}

fn map(kvs: Vec<(Par, Par)>) -> Par {
    expr(ExprInstance::EMapBody(EMap {
        kvs: kvs
            .into_iter()
            .map(|(key, value)| KeyValuePair {
                key: Some(key),
                value: Some(value),
            })
            .collect(),
        ..Default::default()
    }))
}

fn term(theory: &str, marker_of: &str, ground: bool) -> Par {
    list(vec![
        GPrivateBuilder::new_par_from_string(reflected_tag_string(theory, "Leaf")),
        ground_marker_tag_par(marker_of, ground),
        int(7),
    ])
}

fn gnd() -> Par { term("thA", "thA", true) }

fn nog() -> Par { term("thA", "thA", false) }

fn process() -> Par {
    Par::default().with_sends(vec![Send {
        chan: Some(text("elsewhere")),
        data: vec![int(1)],
        ..Default::default()
    }])
}

fn wrap(kind: usize, inner: Par) -> Par {
    match kind {
        0 => list(vec![int(0), inner]),
        1 => tuple(vec![int(0), inner]),
        2 => set(vec![int(0), inner]),
        3 => path_map(vec![int(0), inner]),
        4 => map(vec![(int(0), int(1)), (inner, int(2))]),
        _ => map(vec![(int(0), int(1)), (int(2), inner)]),
    }
}

fn checked(value: Par) -> Par {
    expr(ExprInstance::EMethodBody(EMethod {
        method_name: METHOD.to_string(),
        target: Some(value),
        arguments: Vec::new(),
        ..Default::default()
    }))
}

fn send(channel: &str, datum: Par) -> Par {
    Par::default().with_sends(vec![Send {
        chan: Some(text(channel)),
        data: vec![datum],
        ..Default::default()
    }])
}

#[derive(Debug, PartialEq)]
struct Outcome {
    error: Option<String>,
    spent: i64,
    visits: usize,
    charges: Vec<(String, i64)>,
}

async fn inject(runtime: &RhoRuntimeImpl, par: &Par, limit: i64) -> Outcome {
    runtime
        .cost
        .set(Cost::create(limit, "element ground check"));
    runtime.cost.clear_log();
    let result = runtime
        .reducer
        .inj(par.clone(), Blake2b512Random::create_from_bytes(&[7]))
        .await;
    let log = runtime.get_cost_log();
    Outcome {
        error: result.err().map(|error| match error {
            InterpreterError::OutOfPhlogistonsError => "out of phlo".to_string(),
            other => other.to_string(),
        }),
        spent: limit - runtime.cost.get().value,
        visits: log
            .iter()
            .filter(|cost| cost.operation == "match steps")
            .count(),
        charges: log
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
    assert_eq!(
        play.visits, replay.visits,
        "play and replay charge the same visits"
    );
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

async fn passes(value: Par, visits: usize) {
    let par = Par {
        sends: [
            send("out", checked(value.clone())).sends,
            send("plain", value).sends,
        ]
        .concat(),
        ..Default::default()
    };
    let run = play_and_replay(&par, AMPLE).await;
    assert_eq!(run.play.error, None);
    assert_eq!(run.play.visits, visits);
    assert_eq!(run.out.len(), 1);
    assert_eq!(
        run.out, run.plain,
        "the value out is the value in, byte for byte"
    );
}

async fn refuses(value: Par, visits: usize) {
    let run = play_and_replay(&send("out", checked(value)), AMPLE).await;
    let error = run.play.error.expect("the deploy fails");
    assert!(error.contains(NOT_GROUND), "{error}");
    assert_eq!(run.play.visits, visits);
    assert!(run.out.is_empty(), "nothing is sent when the check fails");
}

#[tokio::test]
async fn every_kind_of_collection_passes_and_the_value_is_unchanged() {
    for kind in 0..6 {
        passes(wrap(kind, gnd()), if kind < 4 { 2 } else { 4 }).await;
        passes(wrap(kind, int(3)), if kind < 4 { 2 } else { 4 }).await;
        passes(wrap(kind, process()), if kind < 4 { 2 } else { 4 }).await;
    }
    passes(
        list(vec![
            gnd(),
            tuple(vec![int(1), set(vec![gnd()])]),
            map(vec![(gnd(), gnd())]),
        ]),
        8,
    )
    .await;
}

#[tokio::test]
async fn a_term_that_is_not_ground_is_refused_with_the_text() {
    for kind in [0usize, 1, 3] {
        refuses(wrap(kind, nog()), 2).await;
        refuses(wrap(kind, wrap(kind, wrap(kind, nog()))), 6).await;
    }
    refuses(map(vec![(nog(), int(1))]), 1).await;
    refuses(map(vec![(int(1), nog())]), 2).await;
    refuses(
        map(vec![(
            int(1),
            map(vec![(int(2), map(vec![(int(3), nog())]))]),
        )]),
        6,
    )
    .await;
    let in_set = play_and_replay(&send("out", checked(set(vec![int(0), nog()]))), AMPLE).await;
    assert!(in_set.play.error.expect("fails").contains(NOT_GROUND));
    let deep_set = set(vec![set(vec![set(vec![nog()])])]);
    let deep = play_and_replay(&send("out", checked(deep_set)), AMPLE).await;
    assert!(deep.play.error.expect("fails").contains(NOT_GROUND));
    assert_eq!(deep.play.visits, 3);
}

#[tokio::test]
async fn the_value_itself_can_be_a_term() {
    passes(gnd(), 0).await;
    refuses(nog(), 0).await;
    passes(int(5), 0).await;
}

#[tokio::test]
async fn one_match_step_is_charged_for_each_value_below_the_top() {
    for n in [0usize, 1, 9] {
        passes(list((0..n).map(|i| int(i as i64)).collect()), n).await;
    }
    passes(
        list(vec![
            int(1),
            list(vec![int(2), tuple(vec![int(3), int(4)])]),
            gnd(),
        ]),
        7,
    )
    .await;
    passes(map(vec![(int(1), gnd()), (int(2), list(vec![int(3)]))]), 5).await;
    for k in 1..=5usize {
        let mut elements: Vec<Par> = (0..5).map(int).collect();
        elements[k - 1] = nog();
        refuses(list(elements), k).await;
    }
}

#[tokio::test]
async fn nine_visits_are_nine_match_steps_and_one_method_call() {
    let flat = |n: usize| list((0..n).map(|i| int(i as i64)).collect());
    let with = play_and_replay(&send("out", checked(flat(9))), AMPLE).await;
    let steps: i64 = with
        .play
        .charges
        .iter()
        .filter(|(operation, _)| operation == "match steps")
        .map(|(_, value)| *value)
        .sum();
    assert_eq!(steps, 9);
    let calls = with
        .play
        .charges
        .iter()
        .filter(|(operation, _)| operation == "method call")
        .count();
    assert_eq!(calls, 1);
}

#[tokio::test]
async fn out_of_phlo_stops_the_walk_at_that_visit() {
    let value = list((0..6).map(int).collect());
    let par = send("out", checked(value));
    let full = play_and_replay(&par, AMPLE).await;
    assert_eq!(full.play.visits, 6);
    for k in 1..=6usize {
        let mut seen = 0;
        let mut limit = 0;
        for (operation, value) in &full.play.charges {
            if operation == "match steps" {
                seen += 1;
                if seen == k {
                    break;
                }
            }
            limit += value;
        }
        let run = play_and_replay(&par, limit).await;
        assert_eq!(run.play.error.as_deref(), Some("out of phlo"), "k = {k}");
        assert_eq!(run.play.visits, k);
        assert!(run.out.is_empty());
    }
}

#[tokio::test]
async fn the_marker_must_be_of_the_terms_own_theory() {
    passes(list(vec![term("thB", "thB", true)]), 1).await;
    refuses(list(vec![term("thA", "thB", true)]), 1).await;
    refuses(term("thA", "thB", true), 0).await;
}

#[tokio::test]
async fn a_list_that_starts_with_a_name_that_is_not_a_tag_is_walked() {
    let plain = GPrivateBuilder::new_par_from_string("not a tag".to_string());
    passes(list(vec![plain.clone(), int(1), gnd()]), 3).await;
    refuses(list(vec![plain, nog()]), 2).await;
}

#[tokio::test]
async fn a_list_headed_by_a_term_tag_with_a_reserved_label_is_passed_whole() {
    let leaf = list(vec![
        GPrivateBuilder::new_par_from_string(reflected_tag_string("thA", "^dynamic-leaf")),
        nog(),
    ]);
    let marker_first = list(vec![ground_marker_tag_par("thA", false), int(1), nog()]);
    passes(leaf.clone(), 0).await;
    passes(list(vec![int(0), leaf, marker_first, int(1)]), 4).await;
}

#[tokio::test]
async fn the_method_takes_no_argument() {
    let call = expr(ExprInstance::EMethodBody(EMethod {
        method_name: METHOD.to_string(),
        target: Some(int(1)),
        arguments: vec![int(2)],
        ..Default::default()
    }));
    let run = play_and_replay(&send("out", call), AMPLE).await;
    assert!(run.play.error.is_some());
    assert!(run.out.is_empty());
}

#[test]
fn the_name_is_not_one_a_source_program_can_write() {
    let mut letters = METHOD.chars();
    let first = letters.next().expect("a name");
    assert!(!first.is_ascii_alphabetic() && first != '_');
    let parser = rholang_parser::RholangParser::new();
    let source = format!("new out in {{ out!([1].{METHOD}()) }}");
    assert!(!matches!(
        parser.parse(&source),
        validated::Validated::Good(_)
    ));
}
