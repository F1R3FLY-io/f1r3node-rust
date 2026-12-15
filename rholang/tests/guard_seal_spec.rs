use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{Expr, GDeployerId, GUnforgeable, Par};
use models::rust::utils::{new_gbool_par, new_gint_par, new_gstring_par};
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::guard::{unlimited, Decide, Expressions, Verdict};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::DeployData;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const ALICE: [u8; 65] = [4; 65];

fn deployer_env(key: &[u8]) -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: key.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

async fn run(runtime: &RhoRuntimeImpl, source: &str) -> Vec<InterpreterError> {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(&ALICE),
            deploy_id: vec![1],
            cosigners: vec![],
            phlo_price: 0,
            phlo_limit: 0,
        })
        .await;
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "guard seal spec".to_string()),
            deployer_env(&ALICE),
            Blake2b512Random::create_from_bytes(&[]),
        )
        .await
        .expect("evaluation runs")
        .errors
}

async fn data_at(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|datum| datum.a.pars)
        .collect()
}

async fn fires(source: &'static str) -> (Vec<InterpreterError>, bool) {
    fires_with(source, false).await
}

async fn fires_with(source: &'static str, recorded: bool) -> (Vec<InterpreterError>, bool) {
    let mut outcome = None;
    let slot = &mut outcome;
    with_runtime("guard-seal-", |runtime| async move {
        runtime.set_seal_records(recorded);
        let errors = run(&runtime, source).await;
        let fired = !data_at(&runtime, "fired").await.is_empty();
        *slot = Some((errors, fired));
    })
    .await;
    outcome.expect("the runtime ran")
}

const CAPTURE_HOLDS: &str = r#"@"l"!(1) | for(@lim <- @"l") { @"c"!(1) | for(@r <- @"c" where r == lim) { @"fired"!(true) } }"#;
const CAPTURE_DOES_NOT_HOLD: &str = r#"@"l"!(2) | for(@lim <- @"l") { @"c"!(1) | for(@r <- @"c" where r == lim) { @"fired"!(true) } }"#;

#[tokio::test]
async fn under_recorded_seals_an_unsealed_guard_sees_a_captured_variable() {
    for (source, expected) in [(CAPTURE_HOLDS, true), (CAPTURE_DOES_NOT_HOLD, false)] {
        let (errors, fired) = fires_with(source, true).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fired, expected);
    }
}

#[tokio::test]
async fn a_legacy_runtime_keeps_the_old_reading_of_a_captured_variable() {
    let (errors, fired) = fires_with(CAPTURE_HOLDS, false).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(!fired);
}

fn guard_expression(expression: &str) -> Par {
    let source = format!(r#"for(@x, @y <- @"c") {{ @"o"!({expression}) }}"#);
    let term = Compiler::source_to_adt(&source).expect("the source normalizes");
    let body = term.receives[0].body.clone().expect("a body");
    body.sends[0].data[0].clone()
}

async fn reducer_charge(condition: &Par, values: &[Par]) -> (i64, Option<bool>) {
    let mut outcome = None;
    let slot = &mut outcome;
    let condition = condition.clone();
    let values = values.to_vec();
    with_runtime("guard-cost-", |runtime| async move {
        let start = Cost::create(i64::MAX / 2, "differential");
        runtime.reducer.cost.set(start.clone());
        let mut env = Env::new();
        for value in values {
            env = env.put(value);
        }
        let result = runtime.reducer.eval_expr(&condition, &env).ok();
        let spent = start.value - runtime.reducer.cost.get().value;
        let verdict = result.and_then(|par| match par.exprs.as_slice() {
            [Expr {
                expr_instance: Some(ExprInstance::GBool(b)),
            }] => Some(*b),
            _ => None,
        });
        *slot = Some((spent, verdict));
    })
    .await;
    outcome.expect("the runtime ran")
}

#[tokio::test]
async fn a_guard_costs_what_the_interpreter_charges_for_the_same_expression() {
    let ints = vec![new_gint_par(1, Vec::new(), false), new_gint_par(2, Vec::new(), false)];
    let strings = vec![
        new_gstring_par("ab".to_string(), Vec::new(), false),
        new_gstring_par("abc".to_string(), Vec::new(), false),
    ];
    let bools = vec![new_gbool_par(true, Vec::new(), false), new_gbool_par(false, Vec::new(), false)];
    let cases: Vec<(&str, &Vec<Par>)> = vec![
        ("x == 1", &ints),
        ("x != y", &ints),
        ("x < y", &ints),
        ("x >= y", &ints),
        ("x <= 5 and y > 2", &ints),
        ("x == 1 or y == 1", &ints),
        ("x + y * 2 - 1 > 3 or x == y", &ints),
        ("not (x == y)", &ints),
        ("y / 2 == 1", &ints),
        ("y % 2 == 0", &ints),
        ("-x < y", &ints),
        ("x < y", &strings),
        ("x == \"ab\"", &strings),
        ("x and not y", &bools),
        ("x > y", &bools),
        ("x == [1, 2, [3]]", &ints),
        ("true", &ints),
    ];
    for (expression, values) in cases {
        let condition = guard_expression(expression);
        let decision = Expressions.decide(&condition, values, &unlimited());
        let (charged, verdict) = reducer_charge(&condition, values).await;
        assert_eq!(decision.cost.value, charged, "cost of `{expression}`");
        assert_eq!(
            decision.verdict == Verdict::Holds,
            verdict == Some(true),
            "verdict of `{expression}`"
        );
    }
}

#[tokio::test]
async fn a_sealed_guard_fires_exactly_when_its_condition_holds() {
    for (datum, expected) in [(1, true), (2, false)] {
        let source: &'static str = Box::leak(
            format!(
                r#"new t1 in {{ @"c"!({datum}) | for(@r <- @"c" where {{% r == 1 %}}[t1]) {{ @"fired"!(true) }} }}"#
            )
            .into_boxed_str(),
        );
        let (errors, fired) = fires(source).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fired, expected, "datum {datum}");
    }
}

#[tokio::test]
async fn a_sealed_guard_sees_a_captured_variable() {
    for (limit, expected) in [(1, true), (2, false)] {
        let source: &'static str = Box::leak(
            format!(
                r#"new t1 in {{ @"l"!({limit}) | for(@lim <- @"l") {{
                    @"c"!(1) | for(@r <- @"c" where {{% r == lim %}}[t1]) {{ @"fired"!(true) }}
                }} }}"#
            )
            .into_boxed_str(),
        );
        let (errors, fired) = fires(source).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fired, expected, "limit {limit}");
    }
}

#[tokio::test]
async fn a_sealed_guard_fires_whichever_side_arrives_second() {
    let (errors, fired) = fires(
        r#"new t1 in { for(@r <- @"c" where {% r == 1 %}[t1]) { @"fired"!(true) } | for(_ <- @"go") { @"c"!(1) } | @"go"!(Nil) }"#,
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(fired);
}

#[tokio::test]
async fn the_full_normative_form_fires_when_its_condition_holds() {
    let (errors, fired) = fires(
        r#"new t1, t2, s in {
            @"c"!(1) |
            {% for(@r <- @"c" where {% r == 1 %}[t1]){% @"fired"!(r) %}[t2] %}[s]
        }"#,
    )
    .await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(fired);
}

#[tokio::test]
async fn a_sealed_guard_whose_seal_is_not_admissible_is_refused_when_the_receive_is_issued() {
    let (errors, fired) = fires(
        r#"@"c"!(1) | for(@r <- @"c" where {% r == 1 %}[# { 2 }]) { @"fired"!(true) }"#,
    )
    .await;
    assert!(!errors.is_empty());
    assert!(!fired);
}
