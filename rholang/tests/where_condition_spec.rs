#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicI64, Ordering};
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::Par;
use models::rhoapi::{BindPattern, ListParWithRandom, TaggedContinuation};
use rholang::rust::interpreter::accounting::costs::parsing_cost;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::accounting::rev_stack::HotStoreCells;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::compiler::theory_check::{
    self, InstalledTheories, TheoryContext, CONVERSION_ALLOWANCE_PER_BYTE,
};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::f1r3lang_oslf::{recognise, Guards, LogicImages};
use rholang::rust::interpreter::guard::{candidate, Decide, Verdict};
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::rho_runtime::RhoRuntime;
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::{create_runtimes, replay_charged};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

const PHLO: i64 = 100_000_000;

fn install() -> String {
    let hex: String = REGEX.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("RegexNullable", "{hex}".hexToBytes(), *ack) |
             for (@r <- ack) {{ @"installed"!(r) }}
           }}"#
    )
}

struct Played {
    results: Vec<EvaluateResult>,
    counts: Vec<usize>,
}

async fn play_and_replay(deploys: &[&str], channels: &[&str]) -> Played {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (mut leader, mut follower, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let installing = install();
    let mut results = Vec::new();
    for (index, term) in std::iter::once(installing.as_str())
        .chain(deploys.iter().copied())
        .enumerate()
    {
        let rand = Blake2b512Random::create_from_bytes(&[9, index as u8]);
        let played = leader
            .evaluate(
                term,
                Cost::create(PHLO, "play"),
                HashMap::new(),
                rand.clone(),
            )
            .await
            .expect("the deploy plays");
        let log = leader.take_event_log().await;
        let replayed = replay_charged(
            &mut follower,
            log,
            term,
            Cost::create(PHLO, "replay"),
            HashMap::new(),
            rand,
        )
        .await
        .unwrap_or_else(|error| panic!("replaying deploy {index} failed: {error:?}"));
        follower
            .check_replay_data()
            .await
            .unwrap_or_else(|error| panic!("deploy {index}: recorded events left over: {error:?}"));
        follower.take_event_log().await;
        assert_eq!(
            played.cost.value, replayed.cost.value,
            "deploy {index}: cost in play and in replay"
        );
        let shown = |result: &EvaluateResult| {
            result
                .errors
                .iter()
                .map(ToString::to_string)
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&played), shown(&replayed), "deploy {index}: errors");
        if index > 0 {
            results.push(played);
        } else {
            assert!(played.errors.is_empty(), "{:?}", played.errors);
        }
    }
    let mut counts = Vec::new();
    for channel in channels {
        let name = RhoString::create_par(channel.to_string());
        let on_leader: Vec<Par> = leader
            .get_data(&name)
            .await
            .into_iter()
            .flat_map(|datum| datum.a.pars)
            .collect();
        let on_follower: Vec<Par> = follower
            .get_data(&name)
            .await
            .into_iter()
            .flat_map(|datum| datum.a.pars)
            .collect();
        assert_eq!(on_leader, on_follower, "data on {channel}");
        counts.push(on_leader.len());
    }
    assert_eq!(
        leader.create_checkpoint().await.root,
        follower.create_checkpoint().await.root,
        "state root in play and in replay"
    );
    Played { results, counts }
}

fn enabled(pattern: &str, mark: &str) -> String {
    format!(
        r#"new s : RegexNullable in {{
             s!(RegexNullable:Pattern`{pattern}`) |
             for (@RegexNullable:Pattern`${{c}}` <- s
                  where c matches (<|RegexNullable:Computation`nEval(${{[]}},nNil)`|> true)) {{
               @"{mark}"!(true)
             }}
           }}"#
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_receive_with_a_modal_condition_fires_exactly_when_the_condition_holds() {
    let (steps, stuck) = (enabled(".", "steps"), enabled(".?", "stuck"));
    let played = play_and_replay(&[&steps, &stuck], &["steps", "stuck"]).await;
    for result in &played.results {
        assert!(result.errors.is_empty(), "{:?}", result.errors);
    }
    assert_eq!(played.counts, vec![1, 0]);
}

fn returns_yes(pattern: &str, mark: &str) -> String {
    format!(
        r#"new s : RegexNullable in {{
             s!(RegexNullable:Pattern`{pattern}`) |
             for (@RegexNullable:Pattern`${{c}}` <- s
                  where c matches (<|RegexNullable:Computation`nEval(${{[]}},nNil)`|>
                                   RegexNullable:Computation`nReturn(yes,nNil)`)) {{
               @"{mark}"!(true)
             }}
           }}"#
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_body_of_the_modality_decides() {
    let (star, any) = (returns_yes(".*", "star"), returns_yes(".", "any"));
    let played = play_and_replay(&[&star, &any], &["star", "any"]).await;
    for result in &played.results {
        assert!(result.errors.is_empty(), "{:?}", result.errors);
    }
    assert_eq!(played.counts, vec![1, 0]);
}

fn with_frames(frames: &str, first: bool, mark: &str) -> String {
    let (patterns, data) = if first {
        (
            "@RegexNullable:Pattern`${p}`, @RegexNullable:NFrames`${k}`",
            format!("RegexNullable:Pattern`.*`, RegexNullable:NFrames`{frames}`"),
        )
    } else {
        (
            "@RegexNullable:NFrames`${k}`, @RegexNullable:Pattern`${p}`",
            format!("RegexNullable:NFrames`{frames}`, RegexNullable:Pattern`.*`"),
        )
    };
    format!(
        r#"new s : RegexNullable in {{
             s!({data}) |
             for ({patterns} <- s
                  where p matches (<|RegexNullable:Computation`nEval(${{[]}},${{k}})`|>
                                   RegexNullable:Computation`nReturn(yes,nAltLeft(.,nNil))`)) {{
               @"{mark}"!(true)
             }}
           }}"#
    )
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_value_the_receive_binds_is_taken_by_its_place_among_the_bound() {
    let deploys = [
        with_frames("nAltLeft(.,nNil)", true, "same first"),
        with_frames("nNil", true, "other first"),
        with_frames("nAltLeft(.,nNil)", false, "same second"),
        with_frames("nNil", false, "other second"),
    ];
    let sources: Vec<&str> = deploys.iter().map(String::as_str).collect();
    let played = play_and_replay(
        &sources,
        &["same first", "other first", "same second", "other second"],
    )
    .await;
    for result in &played.results {
        assert!(result.errors.is_empty(), "{:?}", result.errors);
    }
    assert_eq!(played.counts, vec![1, 0, 1, 0]);
}

fn theory_error(result: &EvaluateResult) -> (String, String) {
    match result.errors.as_slice() {
        [InterpreterError::TheoryError {
            theory,
            problem,
            source_span,
            ..
        }] => {
            assert_eq!(theory, "RegexNullable", "{problem}");
            (problem.clone(), source_span.to_string())
        }
        other => panic!("not one theory error: {other:?}"),
    }
}

fn slice(source: &str, span: &str) -> String {
    let numbers: Vec<usize> = span
        .split(|c: char| !c.is_ascii_digit())
        .filter(|part| !part.is_empty())
        .map(|part| part.parse().unwrap())
        .collect();
    let [line, from, end_line, to] = numbers[..] else {
        panic!("span {span}");
    };
    assert_eq!(line, end_line, "a span on one line: {span}");
    source.lines().nth(line - 1).unwrap()[from - 1..to - 1].to_string()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_condition_that_cannot_be_served_is_a_deploy_error_with_its_span() {
    let receive = |patterns: &str, guard: &str| {
        format!("new s : RegexNullable in {{\n for ({patterns} <- s\n where {guard}) {{ Nil }} }}")
    };
    let alone = "@RegexNullable:Pattern`${c}`";
    let cases = [
        (
            receive(alone, "c matches (<||> true) and 1 == 1"),
            "mixed guard",
            "c matches (<||> true) and 1 == 1",
        ),
        (
            receive(alone, "c matches <||> true and not RegexNullable:Pattern`.`"),
            "mixed guard",
            "c matches <||> true and not RegexNullable:Pattern`.`",
        ),
        (
            receive(
                "@RegexNullable:Pattern`${c}`, @RegexNullable:NFrames`nAltRight(${d},nAltRight(${d},nNil))`",
                "c matches (<||> true)",
            ),
            "repeated hole with a where-condition",
            "c matches (<||> true)",
        ),
        (
            receive(alone, "c matches (RegexNullable:Nope`.`)"),
            "where-condition:",
            "RegexNullable:Nope`.`",
        ),
        (
            receive(
                alone,
                "c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`; 1/2|> true)",
            ),
            "has no thresholds",
            "c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`; 1/2|> true)",
        ),
        (
            receive(alone, "c matches (not (1 + 1))"),
            "where-condition:",
            "1 + 1",
        ),
    ];
    let sources: Vec<&str> = cases.iter().map(|(source, _, _)| source.as_str()).collect();
    let played = play_and_replay(&sources, &[]).await;
    for ((source, problem, at), result) in cases.iter().zip(&played.results) {
        let (found, span) = theory_error(result);
        assert!(found.contains(problem), "{source}\n {found}");
        assert_eq!(slice(source, &span), *at, "{source}\n {found} at {span}");
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_expression_guard_over_terms_is_still_an_expression() {
    let source = r#"new s : RegexNullable in {
        s!(RegexNullable:Pattern`.`) | s!(RegexNullable:Pattern`.*`) |
        for (@RegexNullable:Pattern`${c}` <- s where c == RegexNullable:Pattern`.*`) {
          @"equal"!(true)
        }
      }"#;
    let played = play_and_replay(&[source], &["equal"]).await;
    assert!(
        played.results[0].errors.is_empty(),
        "{:?}",
        played.results[0].errors
    );
    assert_eq!(played.counts, vec![1]);
}

struct Decided {
    verdict: Verdict,
    cost: i64,
    charged: i64,
    written: usize,
}

async fn decided(sources: &[String]) -> Vec<Decided> {
    let mut kvm = InMemoryStoreManager::new();
    let store = kvm.r_space_stores().await.unwrap();
    let (leader, _follower, _) = create_runtimes(store, false, &mut Vec::new()).await;
    let installed = leader
        .evaluate(
            &install(),
            Cost::create(PHLO, "install"),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[9, 0]),
        )
        .await
        .expect("the install plays");
    assert!(installed.errors.is_empty(), "{:?}", installed.errors);
    let cells = || HotStoreCells(leader.reducer.space.hot_store().expect("a hot store"));
    let images = LogicImages::new();
    let mut outcomes = Vec::new();
    for source in sources {
        let charged = Arc::new(AtomicI64::new(0));
        let counter = charged.clone();
        let compiled = theory_check::within(
            Some(TheoryContext {
                lookup: Arc::new(InstalledTheories(cells())),
                charge: Arc::new(move |body: &str| {
                    counter.fetch_add(parsing_cost(body).value, Ordering::Relaxed);
                    Ok(())
                }),
                allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
            }),
            || Compiler::source_to_adt_with_normalizer_env(source, HashMap::new()),
        )
        .unwrap_or_else(|error| panic!("{source}\n does not compile: {error}"));
        let body = compiled.news[0].p.as_ref().expect("a body");
        let (send, receive) = (&body.sends[0], &body.receives[0]);
        let bind = &receive.binds[0];
        let matched = Matcher
            .get(
                &BindPattern {
                    patterns: bind.patterns.clone(),
                    remainder: bind.remainder.clone(),
                    free_count: bind.free_count,
                },
                &ListParWithRandom {
                    pars: send.data.clone(),
                    ..Default::default()
                },
            )
            .unwrap_or_else(|| panic!("{source}\n the data does not match the pattern"));
        let condition = receive.condition.clone().expect("a condition");
        let written = recognise(&condition).expect("a where-guard").written.len();
        let continuation = TaggedContinuation {
            guard: Some(condition.clone()),
            ..Default::default()
        };
        let store = cells();
        let decision = Guards::of_continuation(&continuation, &store, &images).decide(
            &condition,
            &candidate(&[matched]),
            &Cost::create(1_000_000, "budget"),
        );
        outcomes.push(Decided {
            verdict: decision.verdict,
            cost: decision.cost.value,
            charged: charged.load(Ordering::Relaxed),
            written,
        });
    }
    outcomes
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_compiled_guard_holds_exactly_when_the_condition_holds() {
    let sources = [
        enabled(".", "steps"),
        enabled(".?", "stuck"),
        returns_yes(".*", "star"),
        returns_yes(".", "any"),
        with_frames("nAltLeft(.,nNil)", true, "same first"),
        with_frames("nNil", true, "other first"),
        with_frames("nAltLeft(.,nNil)", false, "same second"),
        with_frames("nNil", false, "other second"),
    ];
    let outcomes = decided(&sources).await;
    let verdicts: Vec<Verdict> = outcomes.iter().map(|outcome| outcome.verdict).collect();
    use Verdict::{DoesNotHold, Holds};
    assert_eq!(
        verdicts,
        vec![
            Holds,
            DoesNotHold,
            Holds,
            DoesNotHold,
            Holds,
            DoesNotHold,
            Holds,
            DoesNotHold
        ]
    );
    for outcome in &outcomes {
        assert!(outcome.cost > 0);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_written_condition_is_charged_at_the_parsing_rate() {
    let with_condition = enabled(".", "steps");
    let without = with_condition.replace(
        "where c matches (<|RegexNullable:Computation`nEval(${[]},nNil)`|> true)",
        "",
    );
    assert_ne!(with_condition, without);
    let outcome = decided(std::slice::from_ref(&with_condition))
        .await
        .remove(0);
    let bodies = ".".len() + "${c}".len();
    assert!(outcome.written > 0);
    assert_eq!(outcome.charged, (bodies + outcome.written) as i64);

    let played = play_and_replay(&[&with_condition, &without], &[]).await;
    for result in &played.results {
        assert!(result.errors.is_empty(), "{:?}", result.errors);
    }
    let source_bytes = (with_condition.len() - without.len()) as i64;
    assert!(
        played.results[0].cost.value
            >= played.results[1].cost.value + outcome.written as i64 + source_bytes,
        "{} {} {}",
        played.results[0].cost.value,
        played.results[1].cost.value,
        outcome.written
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn the_subject_may_be_a_hole_inside_a_larger_pattern() {
    let receive = |pattern: &str, mark: &str| {
        format!(
            r#"new s : RegexNullable in {{
                 s!(RegexNullable:Computation`nEval({pattern},nNil)`) |
                 for (@RegexNullable:Computation`nEval(${{p}},nNil)` <- s
                      where p matches (<|RegexNullable:Computation`nEval(${{[]}},nNil)`|>
                                       RegexNullable:Computation`nReturn(yes,nNil)`)) {{
                   @"{mark}"!(true)
                 }}
               }}"#
        )
    };
    let (star, any) = (receive(".*", "inner star"), receive(".", "inner any"));
    let played = play_and_replay(&[&star, &any], &["inner star", "inner any"]).await;
    for result in &played.results {
        assert!(result.errors.is_empty(), "{:?}", result.errors);
    }
    assert_eq!(played.counts, vec![1, 0]);
}
