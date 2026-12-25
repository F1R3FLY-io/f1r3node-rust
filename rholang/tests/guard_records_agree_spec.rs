use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const ALICE: [u8; 65] = [4; 65];

struct Ran {
    sent: Vec<ExprInstance>,
    errors: Vec<String>,
}

fn deployer() -> HashMap<String, Par> {
    let id = Par {
        unforgeables: vec![GUnforgeable {
            unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
                public_key: ALICE.to_vec(),
            })),
        }],
        ..Par::default()
    };
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn ran(runtime: &RhoRuntimeImpl, source: &str, channel: &str, seed: u8) -> Ran {
    let result = runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "today".to_string()),
            deployer(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .expect("the source parses");
    let data = runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await;
    Ran {
        sent: data
            .iter()
            .flat_map(|datum| datum.a.pars.iter())
            .flat_map(|par| par.exprs.iter())
            .filter_map(|expr| expr.expr_instance.clone())
            .collect(),
        errors: result.errors.iter().map(ToString::to_string).collect(),
    }
}


const NAN: &str = "0.0f64 / 0.0f64";
const MAX: &str = "9223372036854775807";

fn received(values: &str, guard: &str) -> String {
    format!("new ch in {{ ch!({values}) | for (@a, @b, @r <- ch where {guard}) {{ FIRED }} }}")
}

fn case(values: &str, guard: &str) -> String {
    format!("match ({values}) {{ (a, b, r) where {guard} => {{ FIRED }} _ => {{ Nil }} }}")
}

fn rows() -> Vec<(String, String)> {
    let mut rows = vec![
        (
            "nested receive, y > x".to_string(),
            "new l, c in { l!(1) | for (@x <- l) { c!(2) | for (@y <- c where y > x) { FIRED } } }".to_string(),
        ),
        (
            "sequence, y > x".to_string(),
            "new l, c in { l!(1) | c!(2) | for (@x <- l; @y <- c where y > x) { FIRED } }".to_string(),
        ),
        (
            "match case value, y > t".to_string(),
            "match 1 { t => new c in { c!(2) | for (@y <- c where y > t) { FIRED } } }".to_string(),
        ),
        (
            "nested receive, y == x".to_string(),
            "new l, c in { l!(2) | for (@x <- l) { c!(2) | for (@y <- c where y == x) { FIRED } } }".to_string(),
        ),
        (
            "own value, y > 2".to_string(),
            "new c in { c!(3) | for (@y <- c where y > 2) { FIRED } }".to_string(),
        ),
    ];
    let nan = format!("{NAN}, 1.5f64, 0");
    let over = format!("{MAX}, 1, 0");
    let guards: Vec<(&str, String, &str)> = vec![
        ("Int order", "1, 2, 0".to_string(), "a < b"),
        ("Float64 order", "1.5f64, 2.5f64, 0".to_string(), "a < b"),
        ("Float64 order under not", "1.5f64, 2.5f64, 0".to_string(), "not (a > b)"),
        ("Float32 order", "1.5f32, 2.5f32, 0".to_string(), "a < b"),
        ("BigInt order", "1n, 2n, 0".to_string(), "a < b"),
        ("String order", "\"a\", \"b\", 0".to_string(), "a < b"),
        ("Int plus", "1, 2, 3".to_string(), "(a + b) == r"),
        ("Int times", "2, 3, 6".to_string(), "(a * b) == r"),
        ("Int32 plus", "1i32, 2i32, 3i32".to_string(), "(a + b) == r"),
        ("UInt8 plus", "1u8, 2u8, 3u8".to_string(), "(a + b) == r"),
        ("BigInt times", "2n, 3n, 6n".to_string(), "(a * b) == r"),
        ("Float64 plus", "1.5f64, 2.5f64, 4.0f64".to_string(), "(a + b) == r"),
        ("list concatenation", "[1], [2], [1, 2]".to_string(), "(a ++ b) == r"),
        ("string concatenation", "\"a\", \"b\", \"ab\"".to_string(), "(a ++ b) == r"),
        ("Int minus", "3, 0, -3".to_string(), "(-a) == r"),
        ("Int32 minus", "3i32, 0, -3i32".to_string(), "(-a) == r"),
        ("Float64 minus", "1.5f64, 0, -1.5f64".to_string(), "(-a) == r"),
        ("NaN equal", nan.clone(), "a == a"),
        ("NaN not equal", nan.clone(), "a != a"),
        ("NaN order under not", nan.clone(), "not (a < b)"),
        ("Int overflow", over.clone(), "(a + b) < 0"),
        ("Int overflow under not", over.clone(), "not ((a + b) > 0)"),
        ("variable in a list", "1, 2, 0".to_string(), "[a, b] == [1, 2]"),
        ("mixed kinds", "1, 2i32, 0".to_string(), "a < b"),
        ("mixed kinds under not", "1, 2i32, 0".to_string(), "not (a < b)"),
    ];
    for (name, values, guard) in &guards {
        rows.push((format!("receive: {name}: {guard}"), received(values, guard)));
    }
    for (name, values, guard) in &guards {
        rows.push((format!("case: {name}: {guard}"), case(values, guard)));
    }
    rows
}

async fn verdicts(recorded: bool) -> Vec<(String, bool, Vec<String>)> {
    let mut out = Vec::new();
    let slot = &mut out;
    with_runtime("guard-records-agree-", |runtime| async move {
        runtime.set_seal_records(recorded);
        runtime
            .set_deploy_data(DeployData {
                timestamp: 1,
                deployer_id: PublicKey::from_bytes(&ALICE),
                deploy_id: vec![1],
                cosigners: vec![],
                phlo_price: 1,
                phlo_limit: 1_000_000,
            })
            .await;
        for (index, (name, source)) in rows().into_iter().enumerate() {
            let channel = format!("fired-{index}");
            let source = source.replace("FIRED", &format!("@\"{channel}\"!(true)"));
            let ran = ran(&runtime, &source, &channel, index as u8 + 1).await;
            slot.push((name, !ran.sent.is_empty(), ran.errors));
        }
    })
    .await;
    out
}

const RECEIVE_ROWS_THAT_DIFFER: [&str; 14] = [
    "receive: Float64 order: a < b",
    "receive: Float64 order under not: not (a > b)",
    "receive: Float32 order: a < b",
    "receive: BigInt order: a < b",
    "receive: Int32 plus: (a + b) == r",
    "receive: UInt8 plus: (a + b) == r",
    "receive: BigInt times: (a * b) == r",
    "receive: Float64 plus: (a + b) == r",
    "receive: list concatenation: (a ++ b) == r",
    "receive: string concatenation: (a ++ b) == r",
    "receive: Int32 minus: (-a) == r",
    "receive: Float64 minus: (-a) == r",
    "receive: NaN not equal: a != a",
    "receive: variable in a list: [a, b] == [1, 2]",
];

#[tokio::test]
async fn a_guard_gives_one_verdict_with_seal_records_on_and_off_but_for_the_pinned_receive_rows() {
    let on = verdicts(true).await;
    let off = verdicts(false).await;
    assert_eq!(on.len(), off.len());
    let mut differ = Vec::new();
    for ((name, with, errors_with), (_, without, errors_without)) in on.iter().zip(off.iter()) {
        assert!(errors_with.is_empty(), "{name}: {errors_with:?}");
        assert!(errors_without.is_empty(), "{name}: {errors_without:?}");
        if with != without {
            differ.push(name.as_str());
        }
    }
    assert_eq!(differ, RECEIVE_ROWS_THAT_DIFFER);
}

#[tokio::test]
async fn a_guard_that_uses_an_earlier_value_holds_with_seal_records_off() {
    let off = verdicts(false).await;
    for (name, fired, _) in off.iter().take(5) {
        assert!(*fired, "{name}");
    }
}
