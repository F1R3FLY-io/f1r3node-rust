use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{EEq, Expr, GDeployerId, GUnforgeable, Par};
use models::rust::rholang::implicits::GPrivateBuilder;
use models::rust::utils::{
    new_boundvar_par, new_elist_par, new_gbool_par, new_gint_par, new_gstring_par,
};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::guard::{unlimited, Decide, Expressions, Verdict};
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
    run_as(runtime, source, &ALICE).await
}

async fn run_as(runtime: &RhoRuntimeImpl, source: &str, deployer: &[u8]) -> Vec<InterpreterError> {
    runtime
        .set_deploy_data(DeployData {
            timestamp: 1,
            deployer_id: PublicKey::from_bytes(deployer),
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
async fn without_recorded_seals_a_guard_sees_a_captured_variable() {
    for (source, expected) in [(CAPTURE_HOLDS, true), (CAPTURE_DOES_NOT_HOLD, false)] {
        let (errors, fired) = fires_with(source, false).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fired, expected);
    }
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

fn tag(name: &str) -> Par {
    GPrivateBuilder::new_par_from_string(format!("mettail.term.f1r3lang-theory:00.{name}"))
}

fn stored_node(elements: Vec<Par>) -> Par {
    new_elist_par(elements, Vec::new(), false, None, Vec::new(), false)
}

fn stored_one() -> Par { stored_node(vec![tag("One"), tag("^gnd")]) }

fn stored_mult(left: Par, right: Par) -> Par {
    stored_node(vec![tag("Mult"), tag("^gnd"), left, right])
}

fn equals(left: Par, right: Par) -> Par {
    Par::default().with_exprs(vec![Expr {
        expr_instance: Some(ExprInstance::EEqBody(EEq {
            p1: Some(left),
            p2: Some(right),
        })),
    }])
}

fn stored_term_cases(values: &Vec<Par>) -> Vec<(String, Par, &Vec<Par>)> {
    let candidate = new_boundvar_par(0, Vec::new(), false);
    let hole = new_boundvar_par(1, Vec::new(), false);
    vec![
        (
            "candidate == [Mult, ^gnd, hole, One]".to_string(),
            equals(candidate.clone(), stored_mult(hole.clone(), stored_one())),
            values,
        ),
        (
            "candidate == [Mult, ^gnd, [Mult, ^gnd, hole, One], One]".to_string(),
            equals(
                candidate,
                stored_mult(stored_mult(hole, stored_one()), stored_one()),
            ),
            values,
        ),
    ]
}

#[tokio::test]
async fn a_guard_costs_what_the_interpreter_charges_for_the_same_expression() {
    let ints = vec![
        new_gint_par(1, Vec::new(), false),
        new_gint_par(2, Vec::new(), false),
    ];
    let strings = vec![
        new_gstring_par("ab".to_string(), Vec::new(), false),
        new_gstring_par("abc".to_string(), Vec::new(), false),
    ];
    let bools = vec![
        new_gbool_par(true, Vec::new(), false),
        new_gbool_par(false, Vec::new(), false),
    ];
    let lists = vec![
        new_elist_par(
            vec![new_gint_par(7, Vec::new(), false)],
            Vec::new(),
            false,
            None,
            Vec::new(),
            false,
        ),
        new_gint_par(7, Vec::new(), false),
    ];
    let stored = vec![stored_one(), stored_mult(stored_one(), stored_one())];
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
        ("[x, 2] == [1, y]", &ints),
        ("[x, y] == [1, 2]", &ints),
        ("(x, y) == (1, 2)", &ints),
        ("(x, y) == (2, 1)", &ints),
        ("[1, [x, [y]]] == [1, [1, [2]]]", &ints),
        ("[1, [x, [y]]] == [1, [1, [3]]]", &ints),
        ("Set(x, y) == Set(2, 1)", &ints),
        ("{x: y} == {1: 2}", &ints),
        ("{\"k\": [x, y]} == {\"k\": [1, 2]}", &ints),
        ("[x, \"abc\"] == [\"ab\", y]", &strings),
        ("x == [y]", &lists),
        ("x != [y, y]", &lists),
    ];
    let cases: Vec<(String, Par, &Vec<Par>)> = cases
        .into_iter()
        .map(|(expression, values)| (expression.to_string(), guard_expression(expression), values))
        .chain(stored_term_cases(&stored))
        .collect();
    for (expression, condition, values) in cases {
        let decision = Expressions::evaluating().decide(&condition, values, &unlimited());
        let (charged, verdict) = reducer_charge(&condition, values).await;
        assert!(verdict.is_some(), "the reducer decides `{expression}`");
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
    let (errors, fired) =
        fires(r#"@"c"!(1) | for(@r <- @"c" where {% r == 1 %}[# { 2 }]) { @"fired"!(true) }"#)
            .await;
    assert!(!errors.is_empty());
    assert!(!fired);
}

#[test]
fn a_guard_with_a_variable_inside_a_collection_holds_when_the_values_agree() {
    let ints = vec![
        new_gint_par(1, Vec::new(), false),
        new_gint_par(2, Vec::new(), false),
    ];
    for (expression, expected) in [
        ("[x, y] == [1, 2]", Verdict::Holds),
        ("[x, y] == [2, 1]", Verdict::DoesNotHold),
        ("(x, [y]) == (1, [2])", Verdict::Holds),
        ("{x: y} == {1: 2}", Verdict::Holds),
        ("Set(x, y) == Set(2, 1)", Verdict::Holds),
    ] {
        let decision =
            Expressions::evaluating().decide(&guard_expression(expression), &ints, &unlimited());
        assert_eq!(decision.verdict, expected, "{expression}");
    }
}

#[test]
fn a_guard_compares_a_candidate_with_a_stored_term_that_has_a_variable_among_its_children() {
    let values = vec![stored_one(), stored_mult(stored_one(), stored_one())];
    let verdicts: Vec<Verdict> = stored_term_cases(&values)
        .into_iter()
        .map(|(_, condition, values)| {
            Expressions::evaluating()
                .decide(&condition, values, &unlimited())
                .verdict
        })
        .collect();
    assert_eq!(verdicts, vec![Verdict::Holds, Verdict::DoesNotHold]);
}

#[tokio::test]
async fn a_sealed_guard_resolves_a_captured_variable_inside_a_list() {
    for (limit, expected) in [(2, true), (3, false)] {
        let source: &'static str = Box::leak(
            format!(
                r#"new t1 in {{ @"l"!({limit}) | for(@lim <- @"l") {{
                    @"c"!([1, 2]) | for(@r <- @"c" where {{% r == [1, lim] %}}[t1]) {{ @"fired"!(true) }}
                }} }}"#
            )
            .into_boxed_str(),
        );
        let (errors, fired) = fires_with(source, true).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(fired, expected, "limit {limit}");
    }
}

const RECEIVE_GUARD_WITH_A_VARIABLE_IN_A_LIST: &str =
    r#"@"c"!(1, 2) | for(@a, @b <- @"c" where [a, b] == [1, 2]) { @"fired"!(true) }"#;
const CASE_GUARD_WITH_A_VARIABLE_IN_A_LIST: &str =
    r#"match (1, 2) { (a, b) where [a, b] == [1, 2] => { @"fired"!(true) } _ => { Nil } }"#;

#[tokio::test]
async fn without_recorded_seals_a_guard_with_a_variable_inside_a_collection_holds() {
    for source in [
        RECEIVE_GUARD_WITH_A_VARIABLE_IN_A_LIST,
        CASE_GUARD_WITH_A_VARIABLE_IN_A_LIST,
    ] {
        let (errors, fired) = fires_with(source, false).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert!(fired, "{source}");
    }
}

#[tokio::test]
async fn under_the_new_protocol_a_guard_with_a_variable_inside_a_collection_holds() {
    for source in [
        RECEIVE_GUARD_WITH_A_VARIABLE_IN_A_LIST,
        CASE_GUARD_WITH_A_VARIABLE_IN_A_LIST,
    ] {
        let (errors, fired) = fires_with(source, true).await;
        assert!(errors.is_empty(), "{errors:?}");
        assert!(fired, "{source}");
    }
}

#[test]
fn a_legacy_guard_passes_a_collection_through_and_does_no_work_for_it() {
    let ints = vec![
        new_gint_par(1, Vec::new(), false),
        new_gint_par(2, Vec::new(), false),
    ];
    let condition = guard_expression("[x, y] == [1, 2]");
    let legacy = Expressions::legacy().decide(&condition, &ints, &unlimited());
    let current = Expressions::evaluating().decide(&condition, &ints, &unlimited());
    assert_eq!(legacy.verdict, Verdict::DoesNotHold);
    assert_eq!(current.verdict, Verdict::Holds);
    assert!(legacy.cost.value < current.cost.value);
}

async fn outside_every_seal(source: &'static str, recorded: bool) -> (Vec<InterpreterError>, bool) {
    let mut outcome = None;
    let slot = &mut outcome;
    with_runtime("guard-no-payer-", |runtime| async move {
        runtime.set_seal_records(recorded);
        let errors = run_as(&runtime, source, &[]).await;
        let fired = !data_at(&runtime, "fired").await.is_empty();
        *slot = Some((errors, fired));
    })
    .await;
    outcome.expect("the runtime ran")
}

const GUARDED: &str = r#"@"c"!(1) | for(@r <- @"c" where r == 1) { @"fired"!(true) }"#;
const UNGUARDED: &str = r#"@"c"!(1) | for(@r <- @"c") { @"fired"!(true) }"#;

#[tokio::test]
async fn under_the_new_protocol_a_guarded_receive_outside_every_seal_is_refused_by_name() {
    let (errors, fired) = outside_every_seal(GUARDED, true).await;
    assert!(!fired);
    let text = format!("{errors:?}");
    assert!(text.contains("a guarded receive on"), "{text}");
    assert!(
        text.contains(r#"@{\"c\"}"#) || text.contains("\"c\""),
        "{text}"
    );
    assert!(text.contains("outside every seal"), "{text}");
}

#[tokio::test]
async fn an_unguarded_receive_outside_every_seal_is_not_refused() {
    let (errors, fired) = outside_every_seal(UNGUARDED, true).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(fired);
}

#[tokio::test]
async fn on_a_legacy_runtime_a_guarded_receive_outside_every_seal_is_not_refused() {
    let (errors, fired) = outside_every_seal(GUARDED, false).await;
    assert!(errors.is_empty(), "{errors:?}");
    assert!(fired);
}
