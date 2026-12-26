#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use crypto::rust::public_key::PublicKey;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GDeployerId, GUnforgeable, Par, SealOrigin};
use prost::Message;
use rholang::rust::interpreter::accounting::rev_stack::WalletOwner;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::compiler::theory_check::{
    self, TheoryContext, TheoryLookup, WhereParts, CONVERSION_ALLOWANCE_PER_BYTE,
};
use rholang::rust::interpreter::compiler::threads;
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::f1r3lang_ddl::{
    elaborate_theory, install_theory, theory_install_outcome, InstalledTheory,
};
use rholang::rust::interpreter::f1r3lang_holes::SortOrder;
use rholang::rust::interpreter::f1r3lang_oslf::stored_theory_logic;

const SYSTEM_F: &str = r#"
Theory SystemF() {
  Types { Term; Type; }
  Exports { Term; }
  Terms {
    K    . |- "k" : Term;
    Y    . |- "y" : Term;
    Lam  . ^x.body:[Term -> Term] |- "(" "lam" x "." body ")" : Term;
    App  . fun:Term, arg:Term |- fun arg : Term left prefix(20);
    Group . inner:Term |- "(" inner ")" : Term grouping;
    Unit . |- "unit" : Type;
  }
}
"#;

const REGEX: &str = include_str!("f1r3lang_oslf/regex_nullable.theory");

#[derive(Default)]
struct Calls {
    theory: AtomicUsize,
    sort_order: AtomicUsize,
    where_parts: AtomicUsize,
}

struct Regex {
    theory: Arc<InstalledTheory>,
    order: Arc<SortOrder>,
    parts: WhereParts,
    calls: Arc<Calls>,
}

impl Regex {
    fn installed(calls: Arc<Calls>) -> Regex {
        let language = elaborate_theory(REGEX).expect("RegexNullable elaborates");
        let theory = Arc::new(install_theory(&language).expect("RegexNullable installs"));
        let stored = theory_install_outcome("RegexNullable", REGEX.as_bytes())
            .expect("RegexNullable stores");
        let order = Arc::new(SortOrder::of_theory(&stored).expect("it has a sort order"));
        let logic = Arc::new(stored_theory_logic(&stored).expect("it has a logic"));
        Regex {
            parts: WhereParts {
                hash: stored.hash,
                parser: theory.clone(),
                logic,
            },
            theory,
            order,
            calls,
        }
    }
}

impl TheoryLookup for Regex {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
        self.calls.theory.fetch_add(1, Ordering::SeqCst);
        Ok((name == "RegexNullable").then(|| self.theory.clone()))
    }

    fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
        self.calls.sort_order.fetch_add(1, Ordering::SeqCst);
        Ok((name == "RegexNullable").then(|| self.order.clone()))
    }

    fn where_parts(&self, name: &str) -> Result<Option<WhereParts>, String> {
        self.calls.where_parts.fetch_add(1, Ordering::SeqCst);
        Ok((name == "RegexNullable").then(|| WhereParts {
            hash: self.parts.hash,
            parser: self.parts.parser.clone(),
            logic: self.parts.logic.clone(),
        }))
    }
}

fn compile_regex(source: &str, elaborated: bool) -> (Result<Vec<u8>, String>, Vec<String>, usize) {
    let calls = Arc::new(Calls::default());
    let charged = Arc::new(std::sync::Mutex::new(Vec::new()));
    let bodies = charged.clone();
    let result = theory_check::within(
        Some(TheoryContext {
            lookup: Arc::new(Regex::installed(calls.clone())),
            charge: Arc::new(move |body: &str| {
                bodies
                    .lock()
                    .expect("no test panics")
                    .push(body.to_string());
                Ok(())
            }),
            allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
        }),
        || theory_check::with_source(source, || to_adt(source, elaborated)),
    );
    let charged = charged.lock().expect("no test panics").clone();
    (
        result
            .map(|par: Par| par.encode_to_vec())
            .map_err(|error| format!("{error:?}")),
        charged,
        calls.where_parts.load(Ordering::SeqCst),
    )
}

struct Counted {
    theory: Arc<InstalledTheory>,
    order: Arc<SortOrder>,
    calls: Arc<Calls>,
}

impl TheoryLookup for Counted {
    fn theory(&self, name: &str) -> Result<Option<Arc<InstalledTheory>>, String> {
        self.calls.theory.fetch_add(1, Ordering::SeqCst);
        Ok((name == "SystemF").then(|| self.theory.clone()))
    }

    fn sort_order(&self, name: &str) -> Result<Option<Arc<SortOrder>>, String> {
        self.calls.sort_order.fetch_add(1, Ordering::SeqCst);
        Ok((name == "SystemF").then(|| self.order.clone()))
    }
}

#[derive(Debug, PartialEq)]
struct Compiled {
    result: Result<Vec<u8>, String>,
    lookups: (usize, usize),
    charged: Vec<String>,
}

fn compile(source: &str) -> Compiled {
    compile_paying(source, usize::MAX)
}

fn compile_paying(source: &str, bodies_paid: usize) -> Compiled {
    compile_as(source, bodies_paid, false)
}

const ALICE: [u8; 65] = [4; 65];

fn deployer() -> HashMap<String, Par> {
    let id = Par::default().with_unforgeables(vec![GUnforgeable {
        unf_instance: Some(UnfInstance::GDeployerIdBody(GDeployerId {
            public_key: ALICE.to_vec(),
        })),
    }]);
    HashMap::from([("rho:system:deployerId".to_string(), id)])
}

fn origin() -> SealOrigin {
    SealOrigin {
        envelope: vec![1; 4],
        signers: vec![WalletOwner::from_public_key(&PublicKey::from_bytes(&ALICE))
            .expect("the key is a key")
            .canonical_bytes()],
        phlo_price: 5,
        phlo_limit: 50_000,
    }
}

fn to_adt(source: &str, elaborated: bool) -> Result<Par, InterpreterError> {
    if elaborated {
        Compiler::source_to_adt_elaborated(source, deployer(), origin())
    } else {
        Compiler::source_to_adt(source)
    }
}

fn compile_as(source: &str, bodies_paid: usize, elaborated: bool) -> Compiled {
    let language = elaborate_theory(SYSTEM_F).expect("SystemF elaborates");
    let theory = Arc::new(install_theory(&language).expect("SystemF installs"));
    let stored = theory_install_outcome("SystemF", SYSTEM_F.as_bytes()).expect("SystemF stores");
    let order = Arc::new(SortOrder::of_theory(&stored).expect("SystemF has a sort order"));
    let calls = Arc::new(Calls::default());
    let charged = Arc::new(std::sync::Mutex::new(Vec::new()));
    let bodies = charged.clone();
    let result = theory_check::within(
        Some(TheoryContext {
            lookup: Arc::new(Counted {
                theory,
                order,
                calls: calls.clone(),
            }),
            charge: Arc::new(move |body: &str| {
                let mut bodies = bodies.lock().expect("no test panics");
                if bodies.len() == bodies_paid {
                    return Err(InterpreterError::OutOfPhlogistonsError);
                }
                bodies.push(body.to_string());
                Ok(())
            }),
            allowance_per_byte: CONVERSION_ALLOWANCE_PER_BYTE,
        }),
        || to_adt(source, elaborated),
    );
    let charged = charged.lock().expect("no test panics").clone();
    Compiled {
        result: result
            .map(|par: Par| par.encode_to_vec())
            .map_err(|error| format!("{error:?}")),
        lookups: (
            calls.theory.load(Ordering::SeqCst),
            calls.sort_order.load(Ordering::SeqCst),
        ),
        charged,
    }
}

fn sends(bodies: &[&str]) -> String {
    let sends: Vec<String> = bodies
        .iter()
        .map(|body| format!("s!(SystemF:Term`{body}`)"))
        .collect();
    format!("new s : SystemF in {{ {} }}", sends.join(" | "))
}

#[test]
fn a_theory_is_read_once_for_a_deploy_however_many_terms_name_it() {
    let bodies: Vec<&str> = ["k", "y", "k y", "(lam x. x) y"]
        .into_iter()
        .cycle()
        .take(64)
        .collect();
    let compiled = compile(&sends(&bodies));
    assert!(compiled.result.is_ok(), "{:?}", compiled.result);
    assert_eq!(compiled.lookups, (1, 1));
    assert_eq!(compiled.charged, bodies);
}

#[test]
fn a_theory_that_is_not_installed_is_asked_for_once() {
    let source = "new s : Missing in { s!(Missing:Term`k`) | s!(Missing:Term`y`) }";
    let compiled = compile(source);
    assert!(compiled.result.is_err());
    assert_eq!(compiled.lookups, (1, 0));
}

fn both(source: &str, bodies_paid: usize) -> (Compiled, usize) {
    both_as(source, bodies_paid, false)
}

fn both_as(source: &str, bodies_paid: usize, elaborated: bool) -> (Compiled, usize) {
    let serial = threads::with(1, || compile_as(source, bodies_paid, elaborated));
    let before = theory_check::terms_taken_from_readers();
    let concurrent = threads::with(4, || {
        threads::with_each(2, || compile_as(source, bodies_paid, elaborated))
    });
    let taken = theory_check::terms_taken_from_readers() - before;
    assert_eq!(concurrent.result, serial.result);
    assert_eq!(concurrent.charged, serial.charged);
    (serial, taken)
}

const BODIES: [&str; 6] = [
    "k",
    "y",
    "k y",
    "(lam x. x) y",
    "(lam x. (lam z. (x z))) (lam w. w)",
    "(k)",
];

fn mixed(terms: usize, spoil: &[(usize, &str)]) -> String {
    let mut parts = Vec::new();
    for index in 0..terms {
        let body = spoil
            .iter()
            .find(|(at, _)| *at == index)
            .map(|(_, body)| *body)
            .unwrap_or(BODIES[index % BODIES.len()]);
        parts.push(match index % 4 {
            0 => format!("s!(SystemF:Term`{body}`)"),
            1 => format!("for (@SystemF:Term`{body}` <- s) {{ Nil }}"),
            2 => format!("for (@SystemF:Term`${{f{index}}} y` <- s) {{ s!(SystemF:Term`${{f{index}}} ({body})`) }}"),
            _ => format!("let t{index} = SystemF:Term`{body}` in {{ Nil }}"),
        });
    }
    format!("new s : SystemF in {{ {} }}", parts.join(" | "))
}

#[test]
fn terms_read_by_several_readers_compile_to_the_bytes_one_reader_gives() {
    for terms in [16, 64, 200] {
        let (compiled, taken) = both(&mixed(terms, &[]), usize::MAX);
        assert!(compiled.result.is_ok(), "{:?}", compiled.result);
        assert_eq!(taken, compiled.charged.len());
        assert_eq!(compiled.lookups, (1, 1));
    }
}

#[test]
fn of_two_failing_terms_the_refusal_is_the_one_a_single_reader_reports() {
    for spoil in [
        vec![(20, "k )"), (40, "(lam x")],
        vec![(41, "(lam x"), (17, ". k")],
        vec![(3, "k ("), (2, "free")],
        vec![(60, ""), (63, "k )")],
    ] {
        let (compiled, _) = both(&mixed(64, &spoil), usize::MAX);
        let first = spoil
            .iter()
            .map(|(at, _)| *at)
            .min()
            .expect("two are spoiled");
        let body = spoil
            .iter()
            .find(|(at, _)| *at == first)
            .map(|(_, body)| *body)
            .expect("the first is one of them");
        let refusal = compiled.result.expect_err("a spoiled term is refused");
        assert!(
            refusal.contains("does not parse") || refusal.contains("free"),
            "{refusal}"
        );
        assert_eq!(
            compiled
                .charged
                .last()
                .map(String::as_str)
                .map(|last| last.contains(body)),
            Some(true),
            "{refusal}"
        );
    }
}

#[test]
fn a_deploy_that_cannot_pay_for_a_body_stops_at_the_body_a_single_reader_stops_at() {
    let source = mixed(64, &[(40, "k )")]);
    for paid in [0, 1, 17, 50] {
        let (compiled, _) = both(&source, paid);
        assert_eq!(compiled.charged.len(), paid);
        assert_eq!(
            compiled.result,
            Err(format!("{:?}", InterpreterError::OutOfPhlogistonsError))
        );
    }
    let (compiled, _) = both(&source, 51);
    assert_eq!(compiled.charged.len(), 51);
    assert!(compiled
        .result
        .expect_err("the spoiled term is refused")
        .contains("does not parse"));
}

fn cells(width: usize, shared: bool, guard: &str) -> String {
    let send = "s!(SystemF:Term`(lam x. x) (k y)`)";
    let receive = format!("for (@SystemF:Term`${{c}}` <- s{guard}) {{ Nil }}");
    if shared {
        let all = (0..width)
            .map(|_| send)
            .chain((0..width).map(|_| receive.as_str()))
            .collect::<Vec<_>>()
            .join(" |\n");
        format!("new s : SystemF in {{\n{all}\n}}")
    } else {
        (0..width)
            .map(|_| format!("new s : SystemF in {{ {send} | {receive} }}"))
            .collect::<Vec<_>>()
            .join(" |\n")
    }
}

#[test]
fn the_branches_of_a_wide_par_normalized_on_several_threads_give_the_bytes_one_thread_gives() {
    for elaborated in [false, true] {
        for shared in [false, true] {
            for guard in ["", " where true"] {
                for width in [8, 64, 257] {
                    let source = cells(width, shared, guard);
                    let before = threads::branches_normalized_on_other_threads();
                    let (compiled, _) = both_as(&source, usize::MAX, elaborated);
                    let elsewhere = threads::branches_normalized_on_other_threads() - before;
                    assert!(compiled.result.is_ok(), "{:?}", compiled.result);
                    assert_eq!(compiled.charged.len(), 2 * width);
                    assert!(elsewhere >= width / 2, "{elsewhere} of {width}");
                }
            }
        }
    }
}

#[test]
fn a_refusal_or_an_unpaid_body_in_a_wide_par_is_the_one_a_single_thread_reports() {
    for elaborated in [false, true] {
        for (spoiled, paid) in [
            (5, usize::MAX),
            (100, usize::MAX),
            (255, usize::MAX),
            (100, 99),
            (100, 150),
            (100, 300),
            (300, 20),
        ] {
            let mut branches: Vec<String> = (0..256)
                .map(|index| {
                    format!(
                        "new s : SystemF in {{ s!(SystemF:Term`{}`) | for (@SystemF:Term`${{c}}` \
                         <- s) {{ Nil }} }}",
                        BODIES[index % BODIES.len()]
                    )
                })
                .collect();
            if spoiled < branches.len() {
                branches[spoiled] = "new s : SystemF in { s!(SystemF:Term`k )`) }".to_string();
                branches[spoiled + 9 * (255 - spoiled) / 10] =
                    "new s : SystemF.Kind in { Nil }".to_string();
            }
            let (compiled, _) = both_as(&branches.join(" |\n"), paid, elaborated);
            assert!(compiled.result.is_err());
        }
    }
}

#[test]
fn a_par_4096_wide_under_elaboration_compiles_on_a_2_mib_stack() {
    let source = (0..4096)
        .map(|_| "new s in { s!(7) | for (@c <- s) { Nil } }")
        .collect::<Vec<_>>()
        .join(" |\n");
    let compiled = std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let serial = threads::with(1, || to_adt(&source, true)).map(|par| par.encode_to_vec());
            let concurrent =
                threads::with(4, || to_adt(&source, true)).map(|par| par.encode_to_vec());
            (serial.is_ok(), serial.ok() == concurrent.ok())
        })
        .expect("a thread starts")
        .join()
        .expect("the compile does not overflow its stack");
    assert_eq!(compiled, (true, true));
}

fn sources_under(directory: &std::path::Path, found: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(directory) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name();
        if path.is_dir() {
            if name != "target" && name != ".git" && name != "node_modules" {
                sources_under(&path, found);
            }
        } else if path
            .extension()
            .is_some_and(|extension| extension == "rho" || extension == "rhox")
        {
            found.push(path);
        }
    }
}

#[test]
fn every_rholang_source_of_the_repository_compiles_to_the_same_bytes_on_several_threads() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("the package is in the repository");
    let mut sources = Vec::new();
    sources_under(root, &mut sources);
    sources.sort();
    assert!(sources.len() >= 200, "{}", sources.len());
    let bytes = |compile: &dyn Fn() -> Result<Par, InterpreterError>| match std::panic::catch_unwind(
        std::panic::AssertUnwindSafe(compile),
    ) {
        Ok(compiled) => compiled
            .map(|par| par.encode_to_vec())
            .map_err(|error| format!("{error:?}")),
        Err(_) => Err("the compiler panics".to_string()),
    };
    let before = threads::branches_normalized_on_other_threads();
    let mut compiled = 0;
    for path in &sources {
        let Ok(source) = std::fs::read_to_string(path) else {
            continue;
        };
        for elaborated in [false, true] {
            let serial = bytes(&|| threads::with(1, || to_adt(&source, elaborated)));
            let concurrent = bytes(&|| {
                threads::with(4, || threads::with_each(1, || to_adt(&source, elaborated)))
            });
            assert_eq!(concurrent, serial, "{}", path.display());
            compiled += usize::from(serial.is_ok());
        }
    }
    assert!(compiled >= 200, "{compiled}");
    assert!(threads::branches_normalized_on_other_threads() - before >= 200);
}

fn guarded(width: usize, conditions: &[&str]) -> String {
    (0..width)
        .map(|index| {
            format!(
                "new s : RegexNullable in {{ s!(RegexNullable:Pattern`.`) | for \
                 (@RegexNullable:Pattern`${{c}}` <- s where c matches ({})) {{ Nil }} }}",
                conditions[index % conditions.len()]
            )
        })
        .collect::<Vec<_>>()
        .join(" |\n")
}

#[test]
fn where_conditions_read_ahead_compile_to_the_bytes_one_thread_gives() {
    let any = "RegexNullable:Pattern`.`";
    let wild = "RegexNullable:Pattern`${_}`";
    let both = "RegexNullable:Pattern`.` or RegexNullable:Pattern`()`";
    let spoiled = "RegexNullable:Pattern`. )`";
    let bound = "RegexNullable:Pattern`${c}`";
    for elaborated in [false, true] {
        for (conditions, compiles) in [
            (vec![any], true),
            (vec![any, wild, both], true),
            (vec![any, bound], true),
            (vec![any, any, any, spoiled, wild], false),
        ] {
            for width in [16, 64] {
                let source = guarded(width, &conditions);
                let serial = threads::with(1, || compile_regex(&source, elaborated));
                let before = threads::branches_normalized_on_other_threads();
                let concurrent = threads::with(4, || {
                    threads::with_each(2, || compile_regex(&source, elaborated))
                });
                let elsewhere = threads::branches_normalized_on_other_threads() - before;
                assert_eq!(concurrent.0, serial.0);
                assert_eq!(concurrent.1, serial.1);
                assert_eq!(serial.0.is_ok(), compiles, "{:?}", serial.0);
                assert_eq!(concurrent.2, 1);
                if compiles {
                    assert_eq!(elsewhere, width - width / 4, "{conditions:?} {width}");
                }
            }
        }
    }
}

#[test]
fn compiles_started_inside_the_pool_finish_and_give_the_bytes_one_thread_gives() {
    let source = cells(64, false, "");
    let serial = threads::with(1, || compile_as(&source, usize::MAX, true));
    let inside: Vec<Compiled> = threads::in_pool(|| {
        use rayon::prelude::*;
        (0..12)
            .into_par_iter()
            .map(|_| {
                threads::with(4, || {
                    threads::with_each(1, || compile_as(&source, usize::MAX, true))
                })
            })
            .collect()
    })
    .expect("the machine has two cores or the pool is set to two threads");
    assert_eq!(inside.len(), 12);
    for compiled in inside {
        assert_eq!(compiled.result, serial.result);
        assert_eq!(compiled.charged, serial.charged);
    }
}

#[test]
fn a_par_in_the_body_of_a_receive_keeps_its_reach_back_conditions_on_pool_threads() {
    let inner = [
        "for (@RegexNullable:Pattern`${d}` <- t where d matches (RegexNullable:Pattern`${c}*`)) \
         { Nil }",
        "for (@RegexNullable:Pattern`${d}` <- t where c matches (RegexNullable:Pattern`${_}*`)) \
         { Nil }",
        "for (@RegexNullable:Pattern`${d}` <- t where c matches (RegexNullable:Pattern`${d}*`)) \
         { Nil }",
        "new x in { for (@RegexNullable:Pattern`${d}` <- t where d matches \
         (RegexNullable:Pattern`${c}`)) { Nil } }",
    ];
    for elaborated in [false, true] {
        for width in [16, 64] {
            let body = (0..width)
                .map(|index| inner[index % inner.len()])
                .collect::<Vec<_>>()
                .join(" |\n");
            let source = format!(
                "new s : RegexNullable, t : RegexNullable in {{ for \
                 (@RegexNullable:Pattern`${{c}}` <- s) {{\n{body}\n}} }}"
            );
            let serial = threads::with(1, || compile_regex(&source, elaborated));
            let before = threads::branches_normalized_on_other_threads();
            let concurrent = threads::with(4, || {
                threads::with_each(2, || compile_regex(&source, elaborated))
            });
            let elsewhere = threads::branches_normalized_on_other_threads() - before;
            assert!(serial.0.is_ok(), "{:?}", serial.0);
            assert_eq!(concurrent.0, serial.0);
            assert_eq!(concurrent.1, serial.1);
            assert_eq!(elsewhere, width - width / 4, "{width}");
        }
    }
}
