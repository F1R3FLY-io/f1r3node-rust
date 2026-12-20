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

#[tokio::test]
async fn probe_a_binder_inside_a_pattern_that_hides_a_typed_channel() {
    with_runtime("opt-r-probe-", |runtime| async move {
        let installed = evaluate(&runtime, &install_deploy("Monoid", MONOID)).await;
        assert!(installed.result.errors.is_empty(), "{:?}", installed.result.errors);
        let direct = evaluate(
            &runtime,
            "new s : Monoid in { s!(42) }",
        )
        .await;
        println!("\nR-PROBE direct_rho_send_on_typed_channel errors={:?}", direct.result.errors);
        let hidden = evaluate(
            &runtime,
            "new s : Monoid, c in { \
               c!(for(x <- @Nil){ Nil }) | \
               for(@{for(s <- @Nil){ Nil }} <- c) { s!(42) } | \
               for(@Monoid:Elem`${a}` <- s) { @\"opt-r-probe-bound\"!(true) } | \
               for(@Monoid:Elem`1` <- s) { @\"opt-r-probe-one\"!(true) } \
             }",
        )
        .await;
        println!(
            "\nR-PROBE hidden errors={:?} hole_alone_bound_rho_data={} closed_pattern_matched_rho_data={}",
            hidden.result.errors,
            fired(&runtime, "opt-r-probe-bound").await,
            fired(&runtime, "opt-r-probe-one").await,
        );
    })
    .await;
}

#[tokio::test]
async fn probe_other_paths_by_which_a_name_might_change_sort() {
    let fires = "for(@Monoid:Elem`${a}` <- s) { @\"MARK\"!(true) }";
    let hidden = "for(s <- @Nil){ Nil }";
    let sent = "for(x <- @Nil){ Nil }";
    let cases: [(&str, String); 8] = [
        (
            "match_case",
            format!("match {{{sent}}} {{ {{{hidden}}} => {{ s!(42) }} }} | {fires}"),
        ),
        (
            "let_pattern",
            format!("let @{{{hidden}}} = {{{sent}}} in {{ s!(42) }} | {fires}"),
        ),
        (
            "contract_formal",
            format!("contract c(@{{{hidden}}}) = {{ s!(42) }} | c!({sent}) | {fires}"),
        ),
        (
            "new_in_pattern",
            format!("c!(new x in {{ x!(1) }}) | for(@{{new s in {{ s!(1) }}}} <- c) {{ s!(42) }} | {fires}"),
        ),
        (
            "match_in_pattern",
            format!(
                "c!(match 1 {{ x => Nil }}) | for(@{{match 1 {{ s => Nil }}}} <- c) {{ s!(42) }} | {fires}"
            ),
        ),
        (
            "join_rebinds_a_hole",
            "s!(Monoid:Elem`1`) | c!(7) | for(@Monoid:Elem`${a}` <- s & a <- c) { @\"MARK\"!(a) }"
                .to_string(),
        ),
        (
            "sequential_receipt_rebinds_a_hole",
            "s!(Monoid:Elem`1`) | c!(7) | for(@Monoid:Elem`${a}` <- s ; @a <- c) { @\"MARK\"!(a) }"
                .to_string(),
        ),
        (
            "condition_beside_a_rho_test",
            "s!(Monoid:Elem`1`) | for(@Monoid:Elem`${a}` <- s where (a matches (true)) and (a == 5)) \
             { @\"MARK\"!(true) }"
                .to_string(),
        ),
    ];
    for (what, body) in cases {
        with_runtime("opt-r-probe2-", |runtime| async move {
            let installed = evaluate(&runtime, &install_deploy("Monoid", MONOID)).await;
            assert!(installed.result.errors.is_empty(), "{:?}", installed.result.errors);
            let mark = format!("opt-r-probe-{what}");
            let source = format!("new s : Monoid, c in {{ {} }}", body.replace("MARK", &mark));
            let run = evaluate(&runtime, &source).await;
            let data = runtime
                .get_data(&RhoString::create_par(mark))
                .await
                .into_iter()
                .flat_map(|datum| datum.a.pars)
                .map(|par| par.exprs.len() + par.unforgeables.len())
                .collect::<Vec<_>>();
            println!(
                "\nR-PROBE2 what={what} errors={:?} marks={}",
                run.result
                    .errors
                    .iter()
                    .map(|error| error.to_string().chars().take(150).collect::<String>())
                    .collect::<Vec<_>>(),
                data.len(),
            );
        })
        .await;
    }
}
