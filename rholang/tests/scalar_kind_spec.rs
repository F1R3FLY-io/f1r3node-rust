#![cfg(feature = "f1r3lang-ddl")]

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_grammar_core::ScalarKind;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{
    EList, EMethod, Expr, GBigRational, GFixedPoint, GPrivate, GUnforgeable, Par, Send,
};
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::f1r3lang_ground::SCALAR_SORTS;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::scalar_kind::{kind_of_sort, not_a_kind, not_of_kind, METHOD};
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

fn one_of_each() -> Vec<(&'static str, Par)> {
    vec![
        ("Bool", expr(ExprInstance::GBool(false))),
        ("Int", expr(ExprInstance::GInt(-7))),
        ("String", text("Int")),
        ("Uri", expr(ExprInstance::GUri("rho:id:x".to_string()))),
        ("ByteArray", expr(ExprInstance::GByteArray(vec![0, 255]))),
        ("Int32", expr(ExprInstance::GInt32(-7))),
        ("UInt8", expr(ExprInstance::GUint8(7))),
        ("UInt16", expr(ExprInstance::GUint16(7))),
        ("UInt32", expr(ExprInstance::GUint32(7))),
        ("UInt64", expr(ExprInstance::GUint64(7))),
        ("BigInt", expr(ExprInstance::GBigInt(vec![7]))),
        (
            "BigRat",
            expr(ExprInstance::GBigRat(GBigRational {
                numerator: vec![7],
                denominator: vec![2],
            })),
        ),
        (
            "FixedPoint",
            expr(ExprInstance::GFixedPoint(GFixedPoint {
                unscaled: vec![7],
                scale: 3,
            })),
        ),
        ("Float64", expr(ExprInstance::GDouble(1.5f64.to_bits()))),
        ("Float32", expr(ExprInstance::GFloat32(1.5f32.to_bits()))),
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
    runtime.cost.set(Cost::create(limit, "scalar kind"));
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
async fn each_of_the_fifteen_kinds_passes_unchanged_for_eleven_phlo() {
    let samples = one_of_each();
    let names: Vec<&str> = samples.iter().map(|(kind, _)| *kind).collect();
    assert_eq!(names, SCALAR_SORTS.to_vec());
    for (kind, value) in samples {
        passes(value, kind).await;
    }
}

#[tokio::test]
async fn a_value_of_another_kind_is_refused_and_both_kinds_are_named() {
    let samples = one_of_each();
    for (index, (kind, value)) in samples.iter().enumerate() {
        let (expected, _) = &samples[(index + 1) % samples.len()];
        let found = format!("a value of the kind {kind}");
        refuses(value.clone(), expected, not_of_kind(expected, &found)).await;
        assert!(not_of_kind(expected, &found).contains(expected));
        assert!(not_of_kind(expected, &found).contains(kind));
    }
    let int = expr(ExprInstance::GInt(1));
    for expected in ["Int32", "UInt8", "UInt16", "UInt32", "UInt64", "BigInt"] {
        refuses(
            int.clone(),
            expected,
            not_of_kind(expected, "a value of the kind Int"),
        )
        .await;
    }
}

#[tokio::test]
async fn what_is_not_a_scalar_is_refused_and_named() {
    let list = expr(ExprInstance::EListBody(EList {
        ps: vec![expr(ExprInstance::GInt(1))],
        ..Default::default()
    }));
    let name = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GPrivateBody(GPrivate { id: vec![1] })),
    }]);
    refuses(list, "Int", not_of_kind("Int", "a list")).await;
    refuses(name, "String", not_of_kind("String", "an unforgeable name")).await;
    refuses(
        Par::default(),
        "Bool",
        not_of_kind("Bool", "the empty process"),
    )
    .await;
}

#[tokio::test]
async fn a_sort_of_another_name_tests_as_the_kind_its_category_holds() {
    use ScalarKind::*;
    let kinds = [
        Bool, Int, String, Uri, ByteArray, Int32, UInt8, UInt16, UInt32, UInt64, BigInt, BigRat,
        FixedPoint, Float64, Float32,
    ];
    let samples = one_of_each();
    for (index, scalar) in kinds.into_iter().enumerate() {
        let kind = kind_of_sort("Level", Some(scalar)).expect("a sort with a scalar kind");
        let (name, value) = &samples[index];
        assert_eq!(kind, *name);
        passes(value.clone(), kind).await;
        let (other_name, other) = &samples[(index + 1) % samples.len()];
        refuses(
            other.clone(),
            kind,
            not_of_kind(kind, &format!("a value of the kind {other_name}")),
        )
        .await;
    }
    assert_eq!(kind_of_sort("Level", None), None);
    refuses(expr(ExprInstance::GBool(true)), "Level", not_a_kind()).await;
}

#[tokio::test]
async fn the_argument_is_one_name_of_a_kind() {
    let value = expr(ExprInstance::GInt(1));
    for arguments in [Vec::new(), vec![text("Int"), text("Int")]] {
        let run = play_and_replay(&send("out", call(value.clone(), arguments)), AMPLE).await;
        assert!(run.play.error.is_some());
        assert!(run.out.is_empty());
        assert!(run.play.made("match steps").is_empty());
    }
    let not_text = call(value.clone(), vec![expr(ExprInstance::GInt(2))]);
    let run = play_and_replay(&send("out", not_text), AMPLE).await;
    assert!(run.play.error.expect("fails").contains(&not_a_kind()));
    assert!(run.out.is_empty());
}

#[tokio::test]
async fn out_of_phlo_at_the_match_step_stops_before_the_value_is_looked_at() {
    for (value, kind) in [
        (expr(ExprInstance::GInt(1)), "Int"),
        (expr(ExprInstance::GInt(1)), "Bool"),
    ] {
        let par = send("out", tested(value, kind));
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
fn neither_name_is_one_a_source_program_can_write() {
    use rholang::rust::interpreter::element_ground::METHOD as ELEMENT_GROUND;

    let good = "new out in { out!([1].length()) }";
    {
        let parser = rholang_parser::RholangParser::new();
        assert!(matches!(parser.parse(good), validated::Validated::Good(_)));
    }
    for name in [METHOD, ELEMENT_GROUND] {
        let first = name.chars().next().expect("a name");
        assert!(!first.is_ascii_alphabetic() && first != '_', "{name}");
        for source in [
            format!("new out in {{ out!([1].{name}()) }}"),
            format!("new out in {{ out!(1.{name}(\"Int\")) }}"),
            format!("new out in {{ out!([1] . {name} ()) }}"),
            format!("new out in {{ for (@x <- out) {{ out!(x.{name}(\"Int\")) }} }}"),
        ] {
            let parser = rholang_parser::RholangParser::new();
            assert!(
                !matches!(parser.parse(&source), validated::Validated::Good(_)),
                "{source}"
            );
        }
    }
}
