#![cfg(feature = "f1r3lang-ddl")]

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;

use models::rhoapi::Par;
use prost::Message;
use rholang::rust::interpreter::compiler::compiler::Compiler;
use rholang::rust::interpreter::compiler::theory_check::{
    self, TheoryContext, TheoryLookup, CONVERSION_ALLOWANCE_PER_BYTE,
};
use rholang::rust::interpreter::errors::InterpreterError;
use rholang::rust::interpreter::f1r3lang_ddl::{
    elaborate_theory, install_theory, theory_install_outcome, InstalledTheory,
};
use rholang::rust::interpreter::f1r3lang_holes::SortOrder;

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

#[derive(Default)]
struct Calls {
    theory: AtomicUsize,
    sort_order: AtomicUsize,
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
        || Compiler::source_to_adt(source),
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
