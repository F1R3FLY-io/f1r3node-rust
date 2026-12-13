//! The normative where form,
//!
//!   {% for( ptrn <- chan where {% cond %}[t1] ){% P %}[t2] %}[s]
//!
//! at the level of the normalized term and of the interpreter.
//!
//! * `){% P %}[t2]` and `){ {% P %}[t2] }` normalize to the same term.
//! * The normalized term does not depend on where things sit in the source.
//! * A sealed guard, today, never lets the receive fire (ignored test).

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par};
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::{RevStacks, WalletOwner};
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::{RhoBoolean, RhoNumber, RhoString, RhoTuple2};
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

fn normalized(source: &str) -> Par {
    Compiler::source_to_adt_with_normalizer_env(source, deployer_env(&ALICE))
        .unwrap_or_else(|error| panic!("`{source}` does not normalize: {error}"))
}

// ---- the two spellings of a sealed continuation ----

#[test]
fn a_sealed_continuation_and_its_block_spelling_normalize_to_equal_terms() {
    for (name, seal) in [
        ("ground seal", "t"),
        ("compound seal", "t (*) u"),
        ("seal with a limit", "t; 100"),
        ("hashed seal", "# { 1 }"),
        ("deployer seal", "d"),
    ] {
        let sealed = format!(
            r#"new d(`rho:system:deployerId`), t, u in {{ for(@x <- @"c"){{% @"o"!(x) %}}[{seal}] }}"#
        );
        let block = format!(
            r#"new d(`rho:system:deployerId`), t, u in {{ for(@x <- @"c"){{ {{% @"o"!(x) %}}[{seal}] }} }}"#
        );
        assert_eq!(normalized(&sealed), normalized(&block), "{name}");
    }
}

#[test]
fn the_full_normative_form_equals_its_block_spelling() {
    let sealed = r#"new t1, t2, s in {
        {% for(@r <- @"c" where {% r == 1 %}[t1]){% @"fired"!(r) %}[t2] %}[s]
    }"#;
    let block = r#"new t1, t2, s in {
        {% for(@r <- @"c" where {% r == 1 %}[t1]){ {% @"fired"!(r) %}[t2] } %}[s]
    }"#;
    assert_eq!(normalized(sealed), normalized(block));
}

#[test]
fn a_sealed_continuation_is_not_an_unsealed_one() {
    // the seal is not dropped: with and without it the terms differ
    let sealed = r#"new t in { for(@x <- @"c"){% @"o"!(x) %}[t] }"#;
    let unsealed = r#"new t in { for(@x <- @"c"){% @"o"!(x) %} }"#;
    assert_ne!(normalized(sealed), normalized(unsealed));
}

// ---- source positions ----

/// The parser's two spellings differ only in source spans. This checks that a
/// span cannot reach the normalized term at all: the same program, re-laid-out
/// so that every span in it changes, normalizes to an equal term. What
/// `source_to_adt` returns is that term and nothing else, so on success a
/// span has nowhere else to go; on failure it appears in the error.
#[test]
fn the_normalized_term_does_not_depend_on_source_positions() {
    for source in [
        r#"new t in { for(@x <- @"c"){% @"o"!(x) %}[t] }"#,
        r#"new t1, t2, s in { {% for(@r <- @"c" where {% r == 1 %}[t1]){% @"f"!(r) %}[t2] %}[s] }"#,
        r#"new a, b in { a!(1, [2, 3], {"k": 4}) | for(@x <- a; @y <- b) { match x { 1 => b!(y) _ => Nil } } }"#,
        r#"new s in { contract s(@x, ret) = { ret!(x + 1) } | new r in { s!(1, *r) | for(@v <- r where v > 0) { Nil } } }"#,
        r#"new d(`rho:system:deployerId`), k in { {% d :: d :: () %}[k] | @"pub"!(bundle0{*k}) }"#,
        r#"new x in { let y = 1 in { x!(y) } | for(z <<- x) { *z } | for(@w <= x) { Nil } }"#,
    ] {
        // Shift everything down and right, and put every token on a line of
        // its own where whitespace is allowed.
        let moved = format!(
            "\n\n\n      // a comment that moves the first line\n      {}\n",
            source
                .replace(" in {", "\n    in\n  {")
                .replace(" | ", "\n      |\n  ")
                .replace(") {", ")\n        {")
        );
        assert_ne!(source, moved.as_str());
        assert_eq!(normalized(source), normalized(&moved), "`{source}`");
    }
}

/// When normalization fails, the position is in the error, which is the one
/// place a span is meant to reach.
#[test]
fn a_position_reaches_the_error_message_when_normalization_fails() {
    let at_line_one = r#"new s : SystemF in { Nil }"#;
    let at_line_three = "\n\nnew s : SystemF in { Nil }";
    let message = |source: &str| {
        Compiler::source_to_adt_with_normalizer_env(source, deployer_env(&ALICE))
            .unwrap_err()
            .to_string()
    };
    assert_ne!(message(at_line_one), message(at_line_three));
}

// ---- a sealed guard at run time ----

fn owner(key: &[u8]) -> WalletOwner {
    WalletOwner::from_public_key(&PublicKey::from_bytes(key)).unwrap()
}

fn stacks(runtime: &RhoRuntimeImpl) -> RevStacks {
    RevStacks::over_hot_store(runtime.reducer.space.hot_store().unwrap())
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
            Cost::create(i64::MAX, "sealed guard spec".to_string()),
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

/// What happened when `guard` stood in `for(@r <- c where <guard>){ P }` and
/// a matching datum `1` arrived, with the seal `t1` funded with five units.
struct Outcome {
    errors: Vec<InterpreterError>,
    fired: bool,
    datum_left_on_channel: bool,
    t1_balance: i64,
}

async fn receive_with_guard(guard: &'static str) -> Outcome {
    let mut outcome = None;
    let slot = &mut outcome;
    with_runtime("sealed-guard-", |runtime| async move {
        stacks(&runtime).deposit(&owner(&ALICE), 1_000).unwrap();
        let source = format!(
            r#"new t1 in {{
                t1 :: t1 :: t1 :: t1 :: t1 :: () | @"slot"!(*t1) |
                @"c"!(1) |
                for(@r <- @"c" where {guard}) {{ @"fired"!(true) }}
            }}"#
        );
        let errors = run(&runtime, &source).await;
        let fired = !data_at(&runtime, "fired").await.is_empty();
        let datum_left_on_channel = !data_at(&runtime, "c").await.is_empty();

        let query = r#"new w(`rho:rev:wallet`) in {
            for (@s <<- @"slot") { w!("balance", s, "t1-balance") }
        }"#;
        assert!(run(&runtime, query).await.is_empty());
        let reply = data_at(&runtime, "t1-balance").await;
        let (ok, balance) = RhoTuple2::unapply(&reply[0]).unwrap();
        assert_eq!(RhoBoolean::unapply(&ok), Some(true));
        *slot = Some(Outcome {
            errors,
            fired,
            datum_left_on_channel,
            t1_balance: RhoNumber::unapply(&balance).unwrap(),
        });
    })
    .await;
    outcome.expect("the runtime ran")
}

#[tokio::test]
async fn an_unsealed_guard_that_holds_lets_the_receive_fire() {
    let outcome = receive_with_guard("r == 1").await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.fired);
    assert!(!outcome.datum_left_on_channel);
    assert_eq!(outcome.t1_balance, 5);
}

/// DEFECT, documented and not fixed (2026-12-12, f1r3lang-ca/W-1).
///
/// The normative form seals the guard: `where {% cond %}[t1]`. Today such a
/// receive never fires. With the datum `1` waiting and the guard
/// `{% r == 1 %}[t1]`:
///
/// * evaluation reports no error;
/// * the continuation does not run and the datum stays on the channel;
/// * `t1` is not charged: its balance is 5 before and after.
///
/// A guard has to evaluate to a boolean, and a signed term is a process, so
/// the guard is treated as one that does not hold. This test states the
/// expected behaviour (the receive fires) and is ignored until that is built.
/// It does not assert what `t1` should be charged, which is not yet specified.
#[tokio::test]
#[ignore = "defect: a sealed guard `where {% cond %}[t1]` never lets the receive fire"]
async fn a_sealed_guard_that_holds_lets_the_receive_fire() {
    let outcome = receive_with_guard("{% r == 1 %}[t1]").await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.fired, "the receive did not fire");
    assert!(!outcome.datum_left_on_channel);
}

/// Today's behaviour of the same program, so a change to it is noticed.
#[tokio::test]
async fn today_a_sealed_guard_never_fires_reports_nothing_and_charges_nothing() {
    for guard in ["{% r == 1 %}[t1]", "{% r == 2 %}[t1]"] {
        let outcome = receive_with_guard(guard).await;
        assert!(outcome.errors.is_empty(), "{guard}: {:?}", outcome.errors);
        assert!(!outcome.fired, "{guard}");
        assert!(outcome.datum_left_on_channel, "{guard}");
        assert_eq!(outcome.t1_balance, 5, "{guard}");
    }
}
