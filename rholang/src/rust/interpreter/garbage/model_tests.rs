//! Added by the dev merge of 2026-11-18 (DR-138, P-GC): binds
//! `is_scope_trapped` to `formal/rocq/scope_trapped_gc/theories/ScopeTrapped.v`.

use models::rhoapi::cost_signature::Value as CostSignatureValue;
use models::rhoapi::{CostSignature, Par};
use models::rust::utils::bitset_contains;
use proptest::prelude::*;
use rocq::{Name, Term};

use super::is_scope_trapped;
use crate::rust::interpreter::compiler::compiler::Compiler;

/// A transcription of the Rocq model. Each function names its definition.
mod rocq {
    /// Rocq `Name`. The generator uses only the binder, `Var(0)`.
    #[derive(Clone, Debug, PartialEq, Eq)]
    pub enum Name {
        Var(usize),
        Lit(u8),
    }

    /// Rocq `Term`.
    #[derive(Clone, Debug)]
    pub enum Term {
        Nil,
        Send(Name, Name),
        Receive(Name, Box<Term>),
        Par(Box<Term>, Box<Term>),
        New(Box<Term>),
        Signed(Vec<Name>, Box<Term>),
        Stack(Vec<Name>),
        ReceiveSigned(Name, Vec<Name>, Box<Term>),
    }

    /// Rocq `name_mentions_var`.
    pub fn name_mentions_var(x: usize, n: &Name) -> bool { matches!(n, Name::Var(k) if *k == x) }

    /// Rocq `sig_mentions_var`.
    pub fn sig_mentions_var(x: usize, sg: &[Name]) -> bool {
        sg.iter().any(|n| name_mentions_var(x, n))
    }

    /// Rocq `occurs_in_chan`.
    pub fn occurs_in_chan(x: usize, t: &Term) -> bool {
        match t {
            Term::Nil | Term::Stack(_) => false,
            Term::Send(c, _) | Term::Receive(c, _) | Term::ReceiveSigned(c, _, _) => {
                name_mentions_var(x, c)
            }
            Term::Par(l, r) => occurs_in_chan(x, l) || occurs_in_chan(x, r),
            Term::New(b) | Term::Signed(_, b) => occurs_in_chan(x, b),
        }
    }

    /// Rocq `occurs_in_payload`.
    pub fn occurs_in_payload(x: usize, t: &Term) -> bool {
        match t {
            Term::Nil => false,
            Term::Send(_, p) => name_mentions_var(x, p),
            Term::Receive(_, b) | Term::New(b) => occurs_in_payload(x, b),
            Term::Par(l, r) => occurs_in_payload(x, l) || occurs_in_payload(x, r),
            Term::Signed(sg, b) | Term::ReceiveSigned(_, sg, b) => {
                sig_mentions_var(x, sg) || occurs_in_payload(x, b)
            }
            Term::Stack(sg) => sig_mentions_var(x, sg),
        }
    }

    /// Rocq `occurs_in_receive_body`.
    pub fn occurs_in_receive_body(x: usize, t: &Term) -> bool {
        match t {
            Term::Nil | Term::Send(_, _) | Term::Stack(_) => false,
            Term::Receive(_, b) | Term::ReceiveSigned(_, _, b) => {
                occurs_in_chan(x, b) || occurs_in_payload(x, b) || occurs_in_receive_body(x, b)
            }
            Term::Par(l, r) => occurs_in_receive_body(x, l) || occurs_in_receive_body(x, r),
            Term::New(b) | Term::Signed(_, b) => occurs_in_receive_body(x, b),
        }
    }

    /// Rocq `occurs_free`.
    pub fn occurs_free(x: usize, t: &Term) -> bool {
        occurs_in_chan(x, t) || occurs_in_payload(x, t) || occurs_in_receive_body(x, t)
    }

    /// Rocq `check_par`.
    pub fn check_par(x: usize, t: &Term) -> bool {
        match t {
            Term::Nil => true,
            Term::Send(_, p) => !name_mentions_var(x, p),
            Term::Receive(_, b) => !occurs_free(x, b),
            Term::Par(l, r) => check_par(x, l) && check_par(x, r),
            Term::New(b) => check_par(x, b),
            Term::Signed(sg, b) => !sig_mentions_var(x, sg) && check_par(x, b),
            Term::Stack(sg) => !sig_mentions_var(x, sg),
            Term::ReceiveSigned(_, sg, b) => !sig_mentions_var(x, sg) && !occurs_free(x, b),
        }
    }

    /// Rocq `check_par_pre_fix`: the classifier before DR-138 P-GC.
    pub fn check_par_pre_fix(x: usize, t: &Term) -> bool {
        match t {
            Term::Nil | Term::Signed(_, _) | Term::Stack(_) => true,
            Term::Send(_, p) => !name_mentions_var(x, p),
            Term::Receive(_, b) | Term::ReceiveSigned(_, _, b) => !occurs_free(x, b),
            Term::Par(l, r) => check_par_pre_fix(x, l) && check_par_pre_fix(x, r),
            Term::New(b) => check_par_pre_fix(x, b),
        }
    }
}

fn channel(n: &Name) -> String {
    match n {
        Name::Var(_) => "x".to_string(),
        Name::Lit(i) => format!("@\"l{i}\""),
    }
}

fn datum(n: &Name) -> String {
    match n {
        Name::Var(_) => "*x".to_string(),
        Name::Lit(i) => format!("\"l{i}\""),
    }
}

fn atom(n: &Name) -> String {
    match n {
        Name::Var(_) => "x".to_string(),
        Name::Lit(i) => format!("l{i}"),
    }
}

fn signature(sg: &[Name]) -> String { sg.iter().map(atom).collect::<Vec<_>>().join(" (*) ") }

/// Rholang source of a model term, in the scope of `new x`.
fn render(t: &Term) -> String {
    match t {
        Term::Nil => "Nil".to_string(),
        Term::Send(c, p) => format!("{}!({})", channel(c), datum(p)),
        Term::Receive(c, b) => format!("for (y <- {}) {{ {} }}", channel(c), render(b)),
        Term::Par(l, r) => format!("{{ {} }} | {{ {} }}", render(l), render(r)),
        Term::New(b) => format!("new z in {{ {} }}", render(b)),
        Term::Signed(sg, b) => format!("{{% {} %}}[ {} ]", render(b), signature(sg)),
        Term::Stack(sg) => {
            format!(
                "{} :: ()",
                sg.iter().map(atom).collect::<Vec<_>>().join(" :: ")
            )
        }
        Term::ReceiveSigned(c, sg, b) => format!(
            "for ({{% y <- {} %}}[ {} ]) {{ {} }}",
            channel(c),
            signature(sg),
            render(b)
        ),
    }
}

fn compile(source: &str) -> (Par, usize) {
    let program = Compiler::source_to_adt(source)
        .unwrap_or_else(|error| panic!("the source compiles: {source}: {error:?}"));
    let [new] = program.news.as_slice() else {
        panic!("the program is one new: {source}");
    };
    let bind_count = usize::try_from(new.bind_count).expect("a non-negative bind count");
    (new.p.clone().expect("a new has a body"), bind_count - 1)
}

fn compile_term(t: &Term) -> (String, Par, usize) {
    let source = format!("new x in {{ {} }}", render(t));
    let (body, binder) = compile(&source);
    (source, body, binder)
}

fn name() -> impl Strategy<Value = Name> {
    prop_oneof![Just(Name::Var(0)), (0_u8..2).prop_map(Name::Lit)]
}

fn signature_atoms() -> impl Strategy<Value = Vec<Name>> {
    prop::sample::subsequence(vec![Name::Var(0), Name::Lit(0), Name::Lit(1)], 1..=3)
}

fn term() -> impl Strategy<Value = Term> {
    let leaf = prop_oneof![
        Just(Term::Nil),
        (name(), name()).prop_map(|(c, p)| Term::Send(c, p)),
        signature_atoms().prop_map(Term::Stack),
    ];
    leaf.prop_recursive(3, 24, 2, |inner| {
        prop_oneof![
            (name(), inner.clone()).prop_map(|(c, b)| Term::Receive(c, Box::new(b))),
            (inner.clone(), inner.clone()).prop_map(|(l, r)| Term::Par(Box::new(l), Box::new(r))),
            inner.clone().prop_map(|b| Term::New(Box::new(b))),
            (signature_atoms(), inner.clone()).prop_map(|(sg, b)| Term::Signed(sg, Box::new(b))),
            (name(), signature_atoms(), inner).prop_map(|(c, sg, b)| Term::ReceiveSigned(
                c,
                sg,
                Box::new(b)
            )),
        ]
    })
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    /// Premise S1, with the cost forms: the cached bit of the binder equals
    /// Rocq `occurs_free`.
    #[test]
    fn cached_free_bits_match_rocq_occurs_free(term in term()) {
        let (source, body, binder) = compile_term(&term);
        prop_assert_eq!(
            bitset_contains(&body.locally_free, binder), rocq::occurs_free(0, &term), "{}", source
        );
    }

    /// The Rust walk equals Rocq `check_par` wherever the binder occurs. Where
    /// it does not occur, Rocq accepts (`check_par_not_free`), and the guard
    /// may refuse: a safe false negative.
    #[test]
    fn is_scope_trapped_matches_rocq_check_par(term in term()) {
        let (source, body, binder) = compile_term(&term);
        match rocq::occurs_free(0, &term) {
            true => prop_assert_eq!(
                is_scope_trapped(binder, &body), rocq::check_par(0, &term), "{}", source
            ),
            false => prop_assert!(rocq::check_par(0, &term), "{}", source),
        }
    }

    /// Rocq `check_par_refines_pre_fix`, on the transcription.
    #[test]
    fn rocq_check_par_refines_the_pre_fix_walk(term in term()) {
        prop_assert!(!rocq::check_par(0, &term) || rocq::check_par_pre_fix(0, &term));
    }
}

/// Premise of the cases `Signed`, `Stack` and `ReceiveSigned`: each signature
/// names the binder by its index in the enclosing scope. The nested case
/// tells an index from a level: inside `new x`, the outer `w` has index 1 and
/// level 0, and `x` has index 0 and level 1.
#[test]
fn signatures_name_the_binder_by_its_index_in_the_enclosing_scope() {
    let level = |binder: usize| CostSignature {
        value: Some(CostSignatureValue::BoundLevel(
            i32::try_from(binder).expect("a small index"),
        )),
    };
    let (body, binder) = compile(r#"new x in { {% Nil %}[ x ] }"#);
    assert_eq!(body.cost_signed_terms[0].signature, Some(level(binder)));
    let (body, binder) = compile(r#"new x in { x :: () }"#);
    assert_eq!(body.cost_stacks[0].cells, vec![level(binder)]);
    let (body, binder) = compile(r#"new x in { for ({% y <- @"in" %}[ x ]) { Nil } }"#);
    assert_eq!(
        body.receives[0].binds[0].cost_signature,
        Some(level(binder))
    );
    let (body, binder) = compile(r#"new x in { {% Nil %}[ # { @"out"!(*x) } ] }"#);
    let Some(CostSignature {
        value: Some(CostSignatureValue::Quote(quoted)),
    }) = &body.cost_signed_terms[0].signature
    else {
        panic!("a quote signature");
    };
    assert!(bitset_contains(&quoted.locally_free, binder));
    let (outer, _) = compile(r#"new w in { new x in { {% Nil %}[ x ] | {% Nil %}[ w ] } }"#);
    let [inner] = outer.news.as_slice() else {
        panic!("the outer body is one new");
    };
    let body = inner.p.as_ref().expect("a new has a body");
    let mut signatures: Vec<_> = body
        .cost_signed_terms
        .iter()
        .map(|term| term.signature.clone())
        .collect();
    signatures.sort_by_key(|signature| format!("{signature:?}"));
    assert_eq!(signatures, vec![Some(level(0)), Some(level(1))]);
    assert!(bitset_contains(&body.locally_free, 0));
    assert!(bitset_contains(&body.locally_free, 1));
}

/// Negative control: the witnesses of Rocq `pre_fix_counterexamples` (with
/// f = l0). The walk before DR-138 P-GC accepts each; Rocq and Rust refuse
/// each now. Without a cost-form check, `is_scope_trapped_matches_rocq_check_par`
/// fails on these shapes.
#[test]
fn the_rocq_counterexamples_are_refused() {
    for witness in [
        Term::Signed(
            vec![Name::Lit(0)],
            Box::new(Term::Send(Name::Lit(0), Name::Var(0))),
        ),
        Term::Signed(
            vec![Name::Var(0)],
            Box::new(Term::Send(Name::Lit(0), Name::Lit(0))),
        ),
        Term::ReceiveSigned(Name::Lit(0), vec![Name::Var(0)], Box::new(Term::Nil)),
        Term::Stack(vec![Name::Var(0)]),
    ] {
        let (source, body, binder) = compile_term(&witness);
        assert!(rocq::check_par_pre_fix(0, &witness), "{source}");
        assert!(!rocq::check_par(0, &witness), "{source}");
        assert!(!is_scope_trapped(binder, &body), "{source}");
    }
}
