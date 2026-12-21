#![cfg(feature = "f1r3lang-ddl")]

use std::alloc::{GlobalAlloc, Layout, System};
use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;
use shared::rust::perf_counters::{self, Counter};

struct Counting;

unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        perf_counters::count(Counter::AllocCount);
        perf_counters::add(Counter::AllocBytes, layout.size() as u64);
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        perf_counters::count(Counter::AllocCount);
        perf_counters::add(Counter::AllocBytes, size as u64);
        unsafe { System.realloc(pointer, layout, size) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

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

fn install_deploy(name: &str, source: &str) -> String {
    let hex: String = source.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed {name}"!(r) }}
           }}"#
    )
}

struct Run {
    result: EvaluateResult,
    allocs: u64,
    alloc_bytes: u64,
    store_reads: u64,
}

static DEPLOYS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

async fn evaluate(runtime: &RhoRuntimeImpl, source: &str) -> Run {
    let seed = DEPLOYS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let before = perf_counters::snapshot();
    let result = runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "opt-R runtime".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&seed.to_be_bytes()),
        )
        .await
        .expect("evaluation runs");
    let used = perf_counters::snapshot().since(&before);
    Run {
        result,
        allocs: used.get(Counter::AllocCount),
        alloc_bytes: used.get(Counter::AllocBytes),
        store_reads: used.get(Counter::StoreRead),
    }
}

async fn fired(runtime: &RhoRuntimeImpl, channel: &str) -> usize {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .len()
}

fn above(depth: usize, innermost: &str) -> String {
    let mut term = String::new();
    for _ in 0..depth {
        term.push_str("(1*");
    }
    term.push_str(innermost);
    for _ in 0..depth {
        term.push(')');
    }
    term
}

#[tokio::test]
async fn phlo_of_a_send_of_a_term_built_from_a_received_term() {
    with_runtime("opt-r-inuse-", |runtime| async move {
        let installed = evaluate(&runtime, &install_deploy("Monoid", MONOID)).await;
        assert!(installed.result.errors.is_empty(), "{:?}", installed.result.errors);
        for depth in [1, 2, 4, 8, 16, 32, 48] {
            let program = |sent: &str| {
                format!(
                    "new s : Monoid, out : Monoid in {{ s!(Monoid:Elem`1`) | \
                     for(@Monoid:Elem`${{a}}` <- s) {{ out!(Monoid:Elem`{sent}`) }} }}"
                )
            };
            let closed = evaluate(&runtime, &program(&above(depth, "1"))).await;
            let open = evaluate(&runtime, &program(&above(depth, "${a}"))).await;
            assert!(closed.result.errors.is_empty(), "{:?}", closed.result.errors);
            assert!(open.result.errors.is_empty(), "{:?}", open.result.errors);
            println!(
                "\nR-RUN-INUSE depth={depth} phlo_closed={} phlo_with_hole={} \
                 allocs_closed={} allocs_with_hole={} alloc_bytes_closed={} \
                 alloc_bytes_with_hole={} theory_store_reads_closed={} \
                 theory_store_reads_with_hole={}",
                closed.result.cost.value,
                open.result.cost.value,
                closed.allocs,
                open.allocs,
                closed.alloc_bytes,
                open.alloc_bytes,
                closed.store_reads,
                open.store_reads,
            );
        }
    })
    .await;
}

#[tokio::test]
async fn work_of_a_guarded_receive_by_candidates_and_term_size() {
    with_runtime("opt-r-guard-", |runtime| async move {
        let installed = evaluate(&runtime, &install_deploy("Monoid", MONOID)).await;
        assert!(installed.result.errors.is_empty(), "{:?}", installed.result.errors);
        for half in [0usize, 3, 15] {
            for candidates in [1usize, 2, 4, 8, 16] {
                let left = above(half, "1");
                let right = above(half + 1, "1");
                let datum = format!("s!(Monoid:Elem`({left}*{right})`)");
                let sends = vec![datum; candidates].join(" | ");
                let program = |pattern: &str| {
                    format!(
                        "new s : Monoid in {{ {sends} | \
                         for(@Monoid:Elem`{pattern}` <- s) {{ @\"opt-r-fired\"!(true) }} }}"
                    )
                };
                let guarded = evaluate(&runtime, &program("(${f}*${f})")).await;
                let plain = evaluate(&runtime, &program("(${f}*1)")).await;
                assert!(guarded.result.errors.is_empty(), "{:?}", guarded.result.errors);
                assert!(plain.result.errors.is_empty(), "{:?}", plain.result.errors);
                println!(
                    "\nR-RUN-GUARD constructors_per_datum={} candidates={candidates} \
                     phlo_repeated_hole={} phlo_no_guard={} allocs_repeated_hole={} \
                     allocs_no_guard={} alloc_bytes_repeated_hole={} alloc_bytes_no_guard={}",
                    4 * half + 5,
                    guarded.result.cost.value,
                    plain.result.cost.value,
                    guarded.allocs,
                    plain.allocs,
                    guarded.alloc_bytes,
                    plain.alloc_bytes,
                );
            }
        }
        assert_eq!(fired(&runtime, "opt-r-fired").await, 0);
    })
    .await;
}

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

struct Probe {
    errors: Vec<String>,
    marks: usize,
}

async fn probe(theory: &'static str, source: &'static str, what: &str, body: &str) -> Probe {
    let mark = format!("opt-r-probe-{what}");
    let program = format!("new s : {theory}, c in {{ {} }}", body.replace("MARK", &mark));
    let label = what.to_string();
    with_runtime("opt-r-probe-", |runtime| async move {
        let installed = evaluate(&runtime, &install_deploy(theory, source)).await;
        assert!(installed.result.errors.is_empty(), "{:?}", installed.result.errors);
        let run = evaluate(&runtime, &program).await;
        let found = Probe {
            errors: run.result.errors.iter().map(|error| error.to_string()).collect(),
            marks: fired(&runtime, &mark).await,
        };
        println!(
            "\nR-PROBE what={label} errors={:?} marks={}",
            found
                .errors
                .iter()
                .map(|error| error.chars().take(160).collect::<String>())
                .collect::<Vec<_>>(),
            found.marks
        );
        found
    })
    .await
}

const BOUND: &str = "for(@Monoid:Elem`${a}` <- s) { @\"MARK\"!(true) }";
const HIDDEN: &str = "for(s <- @Nil){ Nil }";
const SENT: &str = "for(x <- @Nil){ Nil }";

#[tokio::test]
async fn a_rho_send_on_a_typed_channel_is_refused() {
    let found = probe("Monoid", MONOID, "direct", "s!(42)").await;
    assert_eq!(found.errors.len(), 1, "{:?}", found.errors);
}

#[tokio::test]
async fn a_binder_inside_a_pattern_does_not_hide_a_typed_channel() {
    let cases = [
        (
            "receive",
            format!("c!({SENT}) | for(@{{{HIDDEN}}} <- c) {{ s!(42) }} | {BOUND}"),
        ),
        (
            "match_case",
            format!("match {{{SENT}}} {{ {{{HIDDEN}}} => {{ s!(42) }} }} | {BOUND}"),
        ),
        (
            "contract_formal",
            format!("contract c(@{{{HIDDEN}}}) = {{ s!(42) }} | c!({SENT}) | {BOUND}"),
        ),
        (
            "new_in_pattern",
            format!(
                "c!(new x in {{ x!(1) }}) | for(@{{new s in {{ s!(1) }}}} <- c) {{ s!(42) }} | {BOUND}"
            ),
        ),
        (
            "match_in_pattern",
            format!(
                "c!(match 1 {{ x => Nil }}) | for(@{{match 1 {{ s => Nil }}}} <- c) {{ s!(42) }} | {BOUND}"
            ),
        ),
        (
            "let_in_pattern",
            format!(
                "c!(let x = Nil in {{ Nil }}) | for(@{{let s = Nil in {{ Nil }}}} <- c) {{ s!(42) }} | {BOUND}"
            ),
        ),
        (
            "contract_in_pattern",
            format!(
                "c!(contract q(x) = {{ Nil }}) | for(@{{contract q(s) = {{ Nil }}}} <- c) {{ s!(42) }} | {BOUND}"
            ),
        ),
    ];
    for (what, body) in cases {
        let found = probe("Monoid", MONOID, what, &body).await;
        assert_eq!(found.errors.len(), 1, "{what}: {:?}", found.errors);
        assert!(
            found.errors[0].contains("rule 2"),
            "{what}: {}",
            found.errors[0]
        );
        assert_eq!(found.marks, 0, "{what}");
    }
}

#[tokio::test]
async fn other_paths_by_which_a_name_might_change_sort() {
    let let_pattern = probe(
        "Monoid",
        MONOID,
        "let_pattern",
        &format!("let @{{{HIDDEN}}} = {{{SENT}}} in {{ s!(42) }} | {BOUND}"),
    )
    .await;
    assert!(let_pattern.errors[0].contains("UnexpectedQuote"));
    assert_eq!(let_pattern.marks, 0);

    let join = probe(
        "Monoid",
        MONOID,
        "join_rebinds_a_hole",
        "s!(Monoid:Elem`1`) | c!(7) | for(@Monoid:Elem`${a}` <- s & a <- c) { @\"MARK\"!(a) }",
    )
    .await;
    assert!(join.errors[0].contains("used twice as a binder"));
    assert_eq!(join.marks, 0);

    let sequential = probe(
        "Monoid",
        MONOID,
        "sequential_receipt_rebinds_a_hole",
        "s!(Monoid:Elem`1`) | c!(7) | for(@Monoid:Elem`${a}` <- s ; @a <- c) { @\"MARK\"!(a) }",
    )
    .await;
    assert!(sequential.errors.is_empty(), "{:?}", sequential.errors);
    assert_eq!(sequential.marks, 1);

    let mixed = probe(
        "Monoid",
        MONOID,
        "condition_beside_a_rho_test",
        "s!(Monoid:Elem`1`) | for(@Monoid:Elem`${a}` <- s where (a matches (true)) and (a == 5)) \
         { @\"MARK\"!(true) }",
    )
    .await;
    assert!(mixed.errors[0].contains("mixed guard"));
    assert_eq!(mixed.marks, 0);

    let reference = probe(
        "Monoid",
        MONOID,
        "var_ref_to_an_inner_binder",
        "for(@{new s in { for(@{=s} <- @Nil) { Nil } }} <- c) { Nil }",
    )
    .await;
    println!("\nR-PROBE-NOTE var_ref_to_an_inner_binder errors={}", reference.errors.len());
}

#[tokio::test]
async fn a_modality_in_a_guard_whose_body_mentions_a_typed_channel() {
    let listener = "for(@RegexNullable:Pattern`${a}` <- s) { @\"MARK\"!(true) }";
    let context = "RegexNullable:Computation`nEval(${[]},nNil)`";
    let cases = [
        (
            "bare_modality_on_a_typed_receive",
            format!("for(@RegexNullable:Pattern`${{p}}` <- s where <||> (s!(42))) {{ Nil }} | {listener}"),
        ),
        (
            "modality_under_matches_on_a_typed_receive",
            format!(
                "for(@RegexNullable:Pattern`${{p}}` <- s where p matches (<||> (s!(42)))) {{ Nil }} | {listener}"
            ),
        ),
        (
            "bare_modality_on_a_rho_receive",
            format!("c!(1) | for(@x <- c where <||> (s!(42))) {{ Nil }} | {listener}"),
        ),
        (
            "modality_with_a_context_on_a_rho_receive",
            format!("c!(1) | for(@x <- c where <|{context}|> (s!(42))) {{ Nil }} | {listener}"),
        ),
        (
            "modality_naming_the_channel_on_a_rho_receive",
            format!("c!(1) | for(@x <- c where <||> *s) {{ Nil }} | {listener}"),
        ),
    ];
    for (what, body) in cases {
        let found = probe("RegexNullable", REGEX, what, &body).await;
        assert_eq!(found.marks, 0, "{what}");
    }
}

#[test]
fn a_parser_panic_during_evaluation_leaves_the_theory_check_active_on_its_thread() {
    use futures::FutureExt;
    use rholang::rust::interpreter::compiler::compiler::Compiler;
    use rholang::rust::interpreter::compiler::theory_check;
    use rholang::rust::interpreter::errors::InterpreterError;

    const TYPED: &str = "new s : Monoid in { s!(Monoid:Elem`1`) }";
    const UNKNOWN: &str = "new s : NotInstalled in { Nil }";

    let on_its_own_thread = std::thread::spawn(|| {
        let reactor = tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime");
        reactor.block_on(with_runtime("opt-r-leak-", |runtime| async move {
            let installed = evaluate(&runtime, &install_deploy("Monoid", MONOID)).await;
            assert!(installed.result.errors.is_empty(), "{:?}", installed.result.errors);

            assert!(!theory_check::is_active());
            assert!(matches!(
                Compiler::source_to_adt(TYPED),
                Err(InterpreterError::TypedChannelNotYetChecked { .. })
            ));

            let attempt = runtime.evaluate(
                "select { s <- @Nil => { Nil } }",
                Cost::create(1_000_000, "opt-R leak".to_string()),
                HashMap::new(),
                Blake2b512Random::create_from_bytes(&[1]),
            );
            assert!(std::panic::AssertUnwindSafe(attempt)
                .catch_unwind()
                .await
                .is_err());

            let active = theory_check::is_active();
            let typed = Compiler::source_to_adt(TYPED);
            let unknown = Compiler::source_to_adt(UNKNOWN);
            println!(
                "\nR-LEAK active_after_the_panic={active} typed_compiles={} unknown_theory={:?}",
                typed.is_ok(),
                unknown.as_ref().err().map(|error| error.to_string())
            );
            assert!(active);
            assert!(typed.is_ok());
            assert!(!matches!(
                unknown,
                Err(InterpreterError::TypedChannelNotYetChecked { .. })
            ));
        }));
    });
    on_its_own_thread.join().expect("the thread ends");
}
