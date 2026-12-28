#![cfg(feature = "f1r3lang-ddl")]

use std::collections::{BTreeMap, HashMap};

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_oslf_image::{CostSchedule, Engine, Literal, Matching, Term};
use mettail_rholang_codegen::{
    encode_dynamic_native_label, ground_marker_tag_par, parse_reflected_tag, reflect_flt_pattern,
    reflect_ground_term_par, DynamicNativeRef, ReflectedCodecBudget,
};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::{GBigRational, GFixedPoint, Par, ReceiveBind};
use models::rust::utils::{
    new_freevar_par, new_gint_par, new_gstring_par, new_receive_par, new_send_par,
};
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::f1r3lang_ddl::{
    category, elaborate_theory, install_theory, reflect_receive_pattern,
    reflect_receive_pattern_with, reflect_stored_value, FltHole, GroundTerm, InstalledTheory,
    ReflectionAllowance, RuntimeTemplatePiece,
};
use rholang::rust::interpreter::f1r3lang_forks::{parse_template, template_term};
use rholang::rust::interpreter::f1r3lang_ground::{
    element_checked, formula_kind, holds_a_bag, is_ground_child, is_scalar, leaf_term, node,
    process_wrapper, scalar, scalar_par, scalar_term, sort_of, term_scalar, written, written_value,
    written_with, FormulaKind, Processes, WrittenScalar, PROCESS_LABEL, REFUSED_BAG,
};
use rholang::rust::interpreter::f1r3lang_oslf::{
    reflect_term, stored_term, stored_term_with, NodeEngine, NodeSchedule,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const LABEL: &str =
    "f1r3lang-theory:abababababababababababababababababababababababababababababababab";

const GENEROUS: ReflectionAllowance = ReflectionAllowance {
    work: 1_000_000,
    bytes: 1_000_000,
};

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

const FRAMES: &str = r#"
Theory Frames() {
  Types {
    noadmit Pattern;
    noadmit NFrames;
    noadmit Flag;
  }
  Terms {
    PEpsilon . |- "()" : Pattern;
    PAny . |- "." : Pattern;
    BFalse . |- "no" : Flag;
    NNil . |- "nNil" : NFrames;
    NAltLeft . p:Pattern, k:NFrames |- "nAltLeft(" p "," k ")" : NFrames;
    NAltRight . b:Flag, k:NFrames |- "nAltRight(" b "," k ")" : NFrames;
    PAlt . p:Pattern, q:Pattern |- p "|" q : Pattern left prefix(10);
    PConcat . p:Pattern, q:Pattern |- p q : Pattern left prefix(20);
    PStar . p:Pattern |- p "*" : Pattern nonassoc prefix(30);
  }
}
"#;

const BINDERS: &str = r#"
Theory Binders() {
  Types { Proc; }
  Exports { Proc; }
  Terms {
    Zero . |- "0" : Proc;
    Mark . p:Proc |- "mark" "(" p ")" : Proc;
    Lam . ^x.p:[Proc -> Proc] |- "lam" x "." p : Proc;
  }
}
"#;

const LITS: &str = r#"
Theory Lits() {
  Types { noadmit Bool = bool; noadmit Level = bool; E; }
  Exports { E; }
  Terms {
    Flag . b:Bool |- "flag(" b ")" : E;
    Mark . l:Level |- "mark(" l ")" : E;
    Both . x:E, y:E |- "(" x "," y ")" : E;
    Off . |- "off" : E;
  }
}
"#;

fn scalars() -> Vec<(&'static str, Par)> {
    vec![
        ("GBool true", scalar_par(ExprInstance::GBool(true))),
        ("GBool false", scalar_par(ExprInstance::GBool(false))),
        ("GInt", scalar_par(ExprInstance::GInt(-7))),
        (
            "GString",
            scalar_par(ExprInstance::GString("ab".to_string())),
        ),
        (
            "GUri",
            scalar_par(ExprInstance::GUri("rho:id:ab".to_string())),
        ),
        (
            "GByteArray",
            scalar_par(ExprInstance::GByteArray(vec![0, 255, 16])),
        ),
        ("g_int32", scalar_par(ExprInstance::GInt32(-7))),
        ("g_uint8", scalar_par(ExprInstance::GUint8(255))),
        ("g_uint16", scalar_par(ExprInstance::GUint16(65_535))),
        ("g_uint32", scalar_par(ExprInstance::GUint32(u32::MAX))),
        ("g_uint64", scalar_par(ExprInstance::GUint64(u64::MAX))),
        (
            "g_big_int",
            scalar_par(ExprInstance::GBigInt(vec![1, 0, 0, 0, 0, 0, 0, 0, 0])),
        ),
        (
            "g_big_rat",
            scalar_par(ExprInstance::GBigRat(GBigRational {
                numerator: vec![1],
                denominator: vec![3],
            })),
        ),
        (
            "g_fixed_point",
            scalar_par(ExprInstance::GFixedPoint(GFixedPoint {
                unscaled: vec![1, 44],
                scale: 2,
            })),
        ),
        (
            "g_double",
            scalar_par(ExprInstance::GDouble(1.5f64.to_bits())),
        ),
        (
            "g_float32",
            scalar_par(ExprInstance::GFloat32(1.5f32.to_bits())),
        ),
    ]
}

fn hex(par: &Par) -> String {
    par.encode_to_vec()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

const TAG_AND_MARKER: &str =
    "0a693a670a650a630a616d65747461696c2e7465726d2e663172336c616e672d7468656f72793a6162616261\
     6261626162616261626162616261626162616261626162616261626162616261626162616261626162616261\
     6261626162616261626162616261622e4c69740a6a3a680a660a640a626d65747461696c2e7465726d2e6631\
     72336c616e672d7468656f72793a616261626162616261626162616261626162616261626162616261626162\
     616261626162616261626162616261626162616261626162616261626162616261622e5e676e64";

const GOLDEN: [(&str, &str, &str); 16] = [
    ("GBool true", "2ae101a201dd01", "0a042a020801"),
    ("GBool false", "2ae101a201dd01", "0a042a020800"),
    ("GInt", "2ae101a201dd01", "0a042a02100d"),
    ("GString", "2ae301a201df01", "0a062a041a026162"),
    ("GUri", "2aea01a201e601", "0a0d2a0b220972686f3a69643a6162"),
    ("GByteArray", "2ae501a201e101", "0a082a06ca010300ff10"),
    (
        "g_int32",
        "2aeb01a201e701",
        "0a0e2a0cc002f9ffffffffffffffff01",
    ),
    ("g_uint8", "2ae301a201df01", "0a062a04d802ff01"),
    ("g_uint16", "2ae401a201e001", "0a072a05d002ffff03"),
    ("g_uint32", "2ae601a201e201", "0a092a07c802ffffffff0f"),
    (
        "g_uint64",
        "2aeb01a201e701",
        "0a0e2a0cb002ffffffffffffffffff01",
    ),
    (
        "g_big_int",
        "2aeb01a201e701",
        "0a0e2a0c9a0209010000000000000000",
    ),
    ("g_big_rat", "2ae801a201e401", "0a0b2a09a202060a0101120103"),
    (
        "g_fixed_point",
        "2ae801a201e401",
        "0a0b2a09aa02060a02012c1002",
    ),
    ("g_double", "2ae901a201e501", "0a0c2a0a9102000000000000f83f"),
    ("g_float32", "2ae501a201e101", "0a082a06bd020000c03f"),
];

#[test]
fn golden_stored_bytes_for_each_scalar() {
    assert_eq!(
        hex(&node(LABEL, "Lit", Vec::new())),
        format!("2adb01a201d701{TAG_AND_MARKER}")
    );
    assert_eq!(GOLDEN.len(), scalars().len());
    for ((name, value), (golden_name, lengths, child)) in scalars().into_iter().zip(GOLDEN) {
        assert_eq!(name, golden_name);
        assert_eq!(
            hex(&node(LABEL, "Lit", vec![value])),
            format!("{lengths}{TAG_AND_MARKER}{child}"),
            "{name}"
        );
    }
}

#[test]
fn every_scalar_is_a_ground_child_and_reads_back_to_the_same_bytes() {
    let ground = ground_marker_tag_par(LABEL, true);
    let not_ground = ground_marker_tag_par(LABEL, false);
    let marker = |par: &Par| match par.exprs[0].expr_instance.as_ref() {
        Some(ExprInstance::EListBody(list)) => list.ps[1].clone(),
        _ => panic!("not a node"),
    };
    let mut all = Vec::new();
    for (name, value) in scalars() {
        assert!(is_scalar(&value), "{name}");
        assert!(is_ground_child(LABEL, &value), "{name}");
        let term = scalar_term(&value).unwrap_or_else(|| panic!("{name} reads"));
        assert_eq!(
            stored_term(LABEL, &value),
            None,
            "{name} alone is not a term"
        );
        assert_eq!(term_scalar(&term), Some(value.clone()), "{name}");

        let stored = node(LABEL, "Lit", vec![value.clone()]);
        assert_eq!(marker(&stored), ground, "{name}");
        let read = stored_term(LABEL, &stored).unwrap_or_else(|| panic!("{name} node reads"));
        assert_eq!(read, Term::Apply("Lit".to_string(), vec![term]), "{name}");
        assert_eq!(written(LABEL, &read), Some(stored.clone()), "{name}");
        all.push(stored);
    }
    let nested = node(LABEL, "Row", all);
    assert_eq!(marker(&nested), ground);
    let read = stored_term(LABEL, &nested).expect("the nested term reads");
    assert_eq!(written(LABEL, &read), Some(nested.clone()));

    let open = node(LABEL, "Lit", vec![models::rust::utils::new_boundvar_par(
        0,
        Vec::new(),
        false,
    )]);
    assert_eq!(marker(&open), not_ground);
    let above = node(LABEL, "Row", vec![
        open,
        scalar_par(ExprInstance::GBool(true)),
    ]);
    assert_eq!(marker(&above), not_ground);
}

#[test]
fn true_and_false_are_different_stored_terms() {
    let stored = |value: bool| node(LABEL, "Flag", vec![scalar_par(ExprInstance::GBool(value))]);
    assert_ne!(stored(true).encode_to_vec(), stored(false).encode_to_vec());
    assert_ne!(
        stored_term(LABEL, &stored(true)),
        stored_term(LABEL, &stored(false))
    );
}

#[test]
fn the_element_check_is_a_call_around_the_holes_variable_with_its_free_variables() {
    let variable = models::rust::utils::new_boundvar_par(3, models::create_bit_vector(&[3]), false);
    let checked = element_checked(variable.clone());
    let [expr] = checked.exprs.as_slice() else {
        panic!("one expression");
    };
    let Some(ExprInstance::EMethodBody(call)) = expr.expr_instance.as_ref() else {
        panic!("a method call");
    };
    assert_eq!(
        call.method_name,
        rholang::rust::interpreter::element_ground::METHOD
    );
    assert_eq!(call.method_name, "^elementGround");
    assert_eq!(call.target.as_ref(), Some(&variable));
    assert!(call.arguments.is_empty());
    assert_eq!(call.locally_free, variable.locally_free);
    assert_eq!(checked.locally_free, variable.locally_free);
    assert!(!is_scalar(&checked) && !is_ground_child(LABEL, &checked));

    let above = node(LABEL, "Box", vec![checked.clone()]);
    assert_eq!(above.locally_free, variable.locally_free);
    assert_eq!(checked.encoded_len(), 50);
}

fn theory(source: &str) -> InstalledTheory {
    install_theory(&elaborate_theory(source).expect("the theory elaborates"))
        .expect("the theory installs")
}

fn parsed(theory: &InstalledTheory, sort: &str, source: &str) -> GroundTerm {
    let sort = category(theory, sort).expect("the sort is a category");
    let pieces = [RuntimeTemplatePiece::Text(source.to_string())];
    let parse = parse_template(theory, sort, &pieces, &[]).expect("the term parses");
    template_term(theory, &parse, &BTreeMap::new(), GENEROUS)
        .expect("the term converts")
        .0
}

#[test]
fn terms_with_no_builtin_are_unchanged_byte_for_byte() {
    let cases: [(&str, &str, &[&str]); 3] = [
        (MONOID, "Elem", &["1", "(1*1)", "((1*1)*(1*(1*1)))"]),
        (FRAMES, "NFrames", &[
            "nNil",
            "nAltLeft(.*|(),nNil)",
            "nAltRight(no,nAltLeft(.,nNil))",
        ]),
        (BINDERS, "Proc", &[
            "0",
            "mark(0)",
            "lam x . x",
            "lam x . lam y . mark(x)",
            "lam x . lam y . y",
        ]),
    ];
    for (source, sort, terms) in cases {
        let theory = theory(source);
        for term in terms {
            let ground = parsed(&theory, sort, term);
            let before = reflect_ground_term_par(&ground, theory.label());
            let now = reflect_stored_value(&theory, &ground);
            assert_eq!(now.encode_to_vec(), before.encode_to_vec(), "{term}");

            let pattern_before = reflect_flt_pattern(&ground, &[], theory.label())
                .expect("the pattern reflects")
                .pattern;
            let pattern_now = reflect_receive_pattern(&theory, &ground, &[])
                .expect("the pattern reflects")
                .pattern;
            assert_eq!(
                pattern_now.encode_to_vec(),
                pattern_before.encode_to_vec(),
                "{term}"
            );

            if let Some(read) = stored_term(theory.label(), &now) {
                assert_eq!(
                    written(theory.label(), &read).map(|par| par.encode_to_vec()),
                    Some(before.encode_to_vec()),
                    "{term}"
                );
            }
        }
    }
    let monoid = theory(MONOID);
    let read = stored_term(
        monoid.label(),
        &reflect_stored_value(&monoid, &parsed(&monoid, "Elem", "(1*1)")),
    );
    assert!(read.is_some(), "a Monoid term reads back");
}

fn label_of(native: DynamicNativeRef<'_>) -> String {
    let mut work = 0;
    let mut cancelled = || false;
    let mut budget = ReflectedCodecBudget::new(&mut work, 1 << 20, 1 << 20, &mut cancelled);
    encode_dynamic_native_label(native, &mut budget).expect("the label is written")
}

#[test]
fn a_native_label_leaf_is_no_longer_read_as_a_value() {
    let lits = theory(LITS);
    let label = lits.label();
    let leaves = [
        label_of(DynamicNativeRef::Boolean(true)),
        label_of(DynamicNativeRef::Boolean(false)),
        label_of(DynamicNativeRef::Text("ab")),
        label_of(DynamicNativeRef::Integer(7)),
    ];
    for leaf in leaves {
        let term = GroundTerm::new("Both", vec![
            GroundTerm::new("Flag", vec![GroundTerm::nullary(leaf.clone())]),
            GroundTerm::nullary("Off"),
        ]);
        let as_mettail_writes_it = reflect_ground_term_par(&term, label);
        assert_eq!(
            reflect_stored_value(&lits, &term),
            as_mettail_writes_it,
            "{leaf}"
        );
        assert_eq!(
            reflect_receive_pattern(&lits, &term, &[])
                .expect("the pattern reflects")
                .pattern,
            as_mettail_writes_it,
            "{leaf}"
        );
    }
}

#[test]
fn a_literal_written_in_a_term_is_a_slot_and_is_stored_as_the_rho_value() {
    let lits = theory(LITS);
    let label = lits.label();
    let sort = category(&lits, "E").expect("the sort is a category");
    for (written, value) in [
        ("true", scalar_par(ExprInstance::GBool(true))),
        ("false", scalar_par(ExprInstance::GBool(false))),
    ] {
        let pieces = [RuntimeTemplatePiece::Text(format!("(flag({written}),off)"))];
        let parse = parse_template(&lits, sort, &pieces, &[]).expect("the term parses");
        assert_eq!(parse.written.len(), 1, "{written}");
        assert_eq!(parse.written[0].kind, "Bool", "{written}");
        assert_eq!(parse.written[0].written, written);
        let (term, _) =
            template_term(&lits, &parse, &BTreeMap::new(), GENEROUS).expect("the term converts");
        let expected = node(label, "Both", vec![
            node(label, "Flag", vec![value.clone()]),
            node(label, "Off", Vec::new()),
        ]);
        let stored = reflect_receive_pattern_with(&lits, &term, &[], &parse.written)
            .expect("the slots are filled");
        assert!(stored.hole_bindings.is_empty(), "{written}");
        assert_eq!(stored.pattern, expected, "{written}");

        let mut wrong = parse.written.clone();
        wrong[0].kind = "Int".to_string();
        let refusal = reflect_receive_pattern_with(&lits, &term, &[], &wrong)
            .expect_err("a value of another kind is refused");
        assert!(
            refusal.contains(written) && refusal.contains("Int"),
            "{refusal}"
        );
    }
}

async fn run(runtime: &RhoRuntimeImpl, source: &str, seed: u8) -> Vec<String> {
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "ground leaves".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&[seed; 32]),
        )
        .await
        .expect("evaluation runs")
        .errors
        .iter()
        .map(|error| format!("{error:?}"))
        .collect()
}

async fn sent_on(runtime: &RhoRuntimeImpl, channel: &str) -> Vec<Par> {
    runtime
        .get_data(&RhoString::create_par(channel.to_string()))
        .await
        .into_iter()
        .flat_map(|datum| datum.a.pars)
        .collect()
}

fn send(channel: Par, value: Par) -> Par {
    new_send_par(
        channel,
        vec![value],
        false,
        Vec::new(),
        false,
        Vec::new(),
        false,
    )
}

fn name(text: &str) -> Par { new_gstring_par(text.to_string(), Vec::new(), false) }

#[tokio::test]
async fn a_receive_on_true_does_not_consume_false_and_the_other_way_round() {
    with_runtime("ground-leaves-", |runtime| async move {
        runtime.cost.set(Cost::unsafe_max());
        let lits = theory(LITS);
        let flag = |value: bool| {
            GroundTerm::new("Flag", vec![GroundTerm::nullary(label_of(
                DynamicNativeRef::Boolean(value),
            ))])
        };
        for (round, (stored, wanted)) in
            [(true, false), (false, true), (true, true), (false, false)]
                .into_iter()
                .enumerate()
        {
            let channel = name(&format!("flags {round}"));
            let fired = format!("fired {round}");
            let pattern = reflect_receive_pattern(&lits, &flag(wanted), &[])
                .expect("the pattern reflects")
                .pattern;
            let receive = new_receive_par(
                vec![ReceiveBind {
                    patterns: vec![pattern],
                    source: Some(channel.clone()),
                    remainder: None,
                    free_count: 0,
                    ..Default::default()
                }],
                send(name(&fired), new_gint_par(1, Vec::new(), false)),
                false,
                false,
                0,
                Vec::new(),
                false,
                Vec::new(),
                false,
            );
            let value = reflect_stored_value(&lits, &flag(stored));
            runtime
                .inj(
                    send(channel.clone(), value.clone()).append(receive),
                    Env::new(),
                    Blake2b512Random::create_from_bytes(&[round as u8 + 1; 32]),
                )
                .await
                .expect("the injected term runs");
            let fires = sent_on(&runtime, &fired).await.len();
            let left = runtime.get_data(&channel).await.len();
            if stored == wanted {
                assert_eq!((fires, left), (1, 0), "stored {stored}, pattern {wanted}");
            } else {
                assert_eq!((fires, left), (0, 1), "stored {stored}, pattern {wanted}");
            }
        }
    })
    .await;
}

fn install_deploy(name: &str, source: &str) -> String {
    let hex: String = source.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed {name}"!(r) }}
           }}"#
    )
}

fn tag_label(par: &Par) -> Option<String> {
    let [unforgeable] = par.unforgeables.as_slice() else {
        return None;
    };
    let UnfInstance::GPrivateBody(private) = unforgeable.unf_instance.as_ref()? else {
        return None;
    };
    let text = String::decode(private.id.as_slice()).ok()?;
    parse_reflected_tag(&text).map(|(theory, _)| theory.to_string())
}

fn theory_label_in(par: &Par) -> Option<String> {
    let ExprInstance::EListBody(list) = par.exprs.first()?.expr_instance.as_ref()? else {
        return None;
    };
    tag_label(list.ps.first()?)
}

#[tokio::test]
async fn a_term_rebuilt_from_a_hole_of_a_builtin_sort_is_stored_ground() {
    with_runtime("ground-leaves-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Lits", LITS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Lits, out : Lits in { \
             for (@Lits:E`flag(${b})` <- s) { out!(Lits:E`(flag(${b}),off)`) } }",
            2,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");

        let waiting = runtime.get_hot_changes().await;
        let (channel, pattern) = waiting
            .iter()
            .find_map(|(channels, row)| {
                let waiting = row.wks.first()?;
                let pattern = waiting.patterns.first()?.patterns.first()?;
                theory_label_in(pattern).map(|_| (channels[0].clone(), pattern.clone()))
            })
            .expect("the receive waits on the typed channel");
        let label = theory_label_in(&pattern).expect("the pattern carries the theory");

        for (round, value) in [true, false].into_iter().enumerate() {
            let before: Vec<Par> = stored_under(&runtime, &label).await;
            let sent = node(&label, "Flag", vec![scalar_par(ExprInstance::GBool(value))]);
            runtime
                .inj(
                    send(channel.clone(), sent.clone()),
                    Env::new(),
                    Blake2b512Random::create_from_bytes(&[20 + round as u8; 32]),
                )
                .await
                .expect("the send runs");
            let after = stored_under(&runtime, &label).await;
            let built: Vec<&Par> = after.iter().filter(|par| !before.contains(par)).collect();
            if round == 0 {
                let expected = node(&label, "Both", vec![sent, node(&label, "Off", Vec::new())]);
                assert_eq!(built, vec![&expected]);
                assert!(is_ground_child(&label, &expected));
                assert!(stored_term(&label, &expected).is_some());
            } else {
                assert_eq!(
                    built,
                    vec![&sent],
                    "the one receive is spent; the term stays"
                );
            }
        }
    })
    .await;
}

#[tokio::test]
async fn a_sort_with_a_rholang_carrier_under_another_name_is_the_ground_sort() {
    with_runtime("ground-leaves-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Lits", LITS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Lits, out : Lits in { \
             for (@Lits:E`mark(${l})` <- s) { out!(Lits:E`(mark(${l}),off)`) } }",
            2,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
        let waiting = runtime.get_hot_changes().await;
        let (channel, label) = waiting
            .iter()
            .find_map(|(channels, row)| {
                let pattern = row.wks.first()?.patterns.first()?.patterns.first()?;
                theory_label_in(pattern).map(|label| (channels[0].clone(), label))
            })
            .expect("the receive waits on the typed channel");
        let before = stored_under(&runtime, &label).await;
        let sent = node(&label, "Mark", vec![scalar_par(ExprInstance::GBool(true))]);
        runtime
            .inj(
                send(channel, sent.clone()),
                Env::new(),
                Blake2b512Random::create_from_bytes(&[30; 32]),
            )
            .await
            .expect("the send runs");
        let after = stored_under(&runtime, &label).await;
        let built: Vec<&Par> = after.iter().filter(|par| !before.contains(par)).collect();
        let expected = node(&label, "Both", vec![sent, node(&label, "Off", Vec::new())]);
        assert_eq!(built, vec![&expected]);
        assert!(is_ground_child(&label, &expected));
    })
    .await;
}

fn hole(name: &str) -> GroundTerm { GroundTerm::new("^free", vec![GroundTerm::nullary(name)]) }

fn slot(name: &str, kind: &str, written: &str) -> WrittenScalar {
    WrittenScalar {
        slot: name.to_string(),
        kind: kind.to_string(),
        written: written.to_string(),
    }
}

#[test]
fn a_written_scalar_is_the_value_rholang_makes_of_its_text() {
    let cases: [(&str, &str, ExprInstance); 24] = [
        ("Bool", "true", ExprInstance::GBool(true)),
        ("Bool", "false", ExprInstance::GBool(false)),
        ("Int", "7", ExprInstance::GInt(7)),
        ("Int", "-7", ExprInstance::GInt(-7)),
        ("Int", "7i64", ExprInstance::GInt(7)),
        ("Int", "-9223372036854775808", ExprInstance::GInt(i64::MIN)),
        ("String", r#""ab""#, ExprInstance::GString("ab".to_string())),
        (
            "String",
            r#""a\nb""#,
            ExprInstance::GString(r"a\nb".to_string()),
        ),
        (
            "Uri",
            "`rho:id:ab`",
            ExprInstance::GUri("rho:id:ab".to_string()),
        ),
        ("Int32", "-7i32", ExprInstance::GInt32(-7)),
        ("UInt8", "255u8", ExprInstance::GUint8(255)),
        ("UInt16", "65535u16", ExprInstance::GUint16(65_535)),
        ("UInt32", "4294967295u32", ExprInstance::GUint32(u32::MAX)),
        (
            "UInt64",
            "18446744073709551615u64",
            ExprInstance::GUint64(u64::MAX),
        ),
        ("BigInt", "-129n", ExprInstance::GBigInt(vec![255, 127])),
        (
            "BigInt",
            "18446744073709551616n",
            ExprInstance::GBigInt(vec![1, 0, 0, 0, 0, 0, 0, 0, 0]),
        ),
        (
            "BigRat",
            "-3r",
            ExprInstance::GBigRat(GBigRational {
                numerator: vec![253],
                denominator: vec![1],
            }),
        ),
        (
            "FixedPoint",
            "-1.5p1",
            ExprInstance::GFixedPoint(GFixedPoint {
                unscaled: vec![241],
                scale: 1,
            }),
        ),
        (
            "FixedPoint",
            "1.239p2",
            ExprInstance::GFixedPoint(GFixedPoint {
                unscaled: vec![123],
                scale: 2,
            }),
        ),
        ("Float64", "1.5f64", ExprInstance::GDouble(1.5f64.to_bits())),
        (
            "Float64",
            "-0.0f64",
            ExprInstance::GDouble((-0.0f64).to_bits()),
        ),
        (
            "Float64",
            "1e3f64",
            ExprInstance::GDouble(1000f64.to_bits()),
        ),
        (
            "Float32",
            "1.5f32",
            ExprInstance::GFloat32(1.5f32.to_bits()),
        ),
        (
            "Float32",
            "-1.5e3f32",
            ExprInstance::GFloat32((-1500f32).to_bits()),
        ),
    ];
    for (kind, written, value) in cases {
        assert_eq!(
            written_value(kind, written),
            Ok(scalar_par(value)),
            "{written}"
        );
    }
    for (kind, written, cause) in [
        ("Int32", "7", "rholang reads it as a Int"),
        ("Int", "7i32", "rholang reads it as a Int32"),
        ("Int", "7n", "rholang reads it as a BigInt"),
        ("String", "`ab`", "rholang reads it as a Uri"),
        ("UInt8", "256u8", "out of range for u8"),
        ("Int", "7i16", "Integer width i16 is not supported"),
        ("Int", "9223372036854775808", "rholang does not read it"),
        ("Float32", "1e99f32", "out of range for f32"),
        ("Int", "- 7", "not a ground"),
        ("Int", "7 | 8", "not a ground"),
        ("Int", "x", "not a ground"),
        ("Bool", "true | true", "not a ground"),
    ] {
        let result = written_value(kind, written);
        assert!(
            matches!(&result, Err(why) if why.contains(cause)),
            "{kind} {written}: {result:?}"
        );
    }
}

#[test]
fn a_text_that_makes_rholangs_compiler_panic_is_refused_by_its_text_and_kind() {
    for written in ["1p65536", "1p4000000000"] {
        let result = written_value("FixedPoint", written);
        assert!(
            matches!(&result, Err(why)
                if why.contains(&format!("`{written}`")) && why.contains("FixedPoint")),
            "{result:?}"
        );
    }
    assert_eq!(
        written_value("FixedPoint", "1p2"),
        Ok(scalar_par(ExprInstance::GFixedPoint(GFixedPoint {
            unscaled: vec![100],
            scale: 2,
        }))),
        "the next value on the thread is read as before"
    );
    let lits = theory(LITS);
    let filled =
        reflect_receive_pattern_with(&lits, &GroundTerm::new("Flag", vec![hole("#1")]), &[], &[
            slot("#1", "FixedPoint", "1p65536"),
        ]);
    assert!(
        matches!(&filled, Err(why) if why.contains("`1p65536`") && why.contains("FixedPoint")),
        "{filled:?}"
    );
}

#[test]
fn a_slot_is_filled_with_the_written_value_and_the_term_is_what_a_hole_would_store() {
    let lits = theory(LITS);
    let label = lits.label();
    let flag = |child: GroundTerm| GroundTerm::new("Flag", vec![child]);

    let whole = reflect_receive_pattern_with(
        &lits,
        &GroundTerm::new("Both", vec![flag(hole("#1")), flag(hole("#2"))]),
        &[],
        &[slot("#1", "Bool", "true"), slot("#2", "Int32", "-7i32")],
    )
    .expect("the slots fill");
    assert_eq!((whole.free_count, whole.hole_bindings.len()), (0, 0));
    assert_eq!(
        whole.pattern.encode_to_vec(),
        node(label, "Both", vec![
            node(label, "Flag", vec![scalar_par(ExprInstance::GBool(true))]),
            node(label, "Flag", vec![scalar_par(ExprInstance::GInt32(-7))]),
        ],)
        .encode_to_vec()
    );

    let mixed = reflect_receive_pattern_with(
        &lits,
        &GroundTerm::new("Both", vec![
            GroundTerm::new("Both", vec![hole("a"), flag(hole("#1"))]),
            GroundTerm::new("Both", vec![GroundTerm::nullary("Off"), hole("b")]),
        ]),
        &[FltHole::new("a"), FltHole::new("b")],
        &[slot("#1", "Bool", "false")],
    )
    .expect("the slot fills beside two holes");
    assert_eq!(mixed.free_count, 2);
    assert_eq!(mixed.hole_bindings, vec![
        ("a".to_string(), 0),
        ("b".to_string(), 1)
    ]);
    let elements = |par: &Par| match par.exprs[0].expr_instance.as_ref() {
        Some(ExprInstance::EListBody(list)) => list.ps.clone(),
        _ => panic!("not a list"),
    };
    let top = elements(&mixed.pattern);
    let left = elements(&top[2]);
    let right = elements(&top[3]);
    assert_eq!(left[2], new_freevar_par(0, Vec::new()));
    assert_eq!(
        left[3].encode_to_vec(),
        node(label, "Flag", vec![scalar_par(ExprInstance::GBool(false))]).encode_to_vec()
    );
    assert_eq!(right[3], new_freevar_par(1, Vec::new()));

    for (written, cause) in [
        (vec![slot("#1", "Int32", "7")], "rholang reads it as a Int"),
        (vec![slot("#1", "UInt8", "256u8")], "out of range"),
        (
            vec![slot("#1", "Bool", "true"), slot("#9", "Bool", "true")],
            "is not in the term",
        ),
    ] {
        let result = reflect_receive_pattern_with(&lits, &flag(hole("#1")), &[], &written);
        assert!(
            matches!(&result, Err(why) if why.contains(cause)),
            "{result:?}"
        );
    }
    let twice = reflect_receive_pattern_with(
        &lits,
        &GroundTerm::new("Both", vec![flag(hole("#1")), flag(hole("#1"))]),
        &[],
        &[slot("#1", "Bool", "true")],
    );
    assert!(
        matches!(&twice, Err(why) if why.contains("two places")),
        "{twice:?}"
    );
}

fn elements_of(par: &Par) -> Vec<Par> {
    match par
        .exprs
        .first()
        .and_then(|expr| expr.expr_instance.as_ref())
    {
        Some(ExprInstance::EListBody(list)) => list.ps.clone(),
        _ => panic!("not a list: {par:?}"),
    }
}

fn label_of_tag(par: &Par) -> String {
    let [unforgeable] = par.unforgeables.as_slice() else {
        panic!("not a tag: {par:?}");
    };
    let Some(UnfInstance::GPrivateBody(private)) = unforgeable.unf_instance.as_ref() else {
        panic!("not a tag: {par:?}");
    };
    let text = String::decode(private.id.as_slice()).expect("a tag's text");
    parse_reflected_tag(&text).expect("a tag").1.to_string()
}

#[tokio::test]
async fn a_hole_under_a_binder_is_refused_in_a_pattern_and_in_a_term_in_use() {
    with_runtime("ground-leaves-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Binders", BINDERS), 1)
            .await
            .is_empty());
        for (index, program) in [
            "new s : Binders in { for (@Binders:Proc`lam x . ${b}` <- s) { Nil } }",
            "new s : Binders in { for (@Binders:Proc`lam x . mark(${b})` <- s) { Nil } }",
            "new s : Binders, o : Binders in { \
             for (@Binders:Proc`mark(${b})` <- s) { o!(Binders:Proc`lam x . ${b}`) } }",
        ]
        .into_iter()
        .enumerate()
        {
            let errors = run(&runtime, program, 2 + index as u8).await;
            assert!(
                matches!(errors.as_slice(), [error] if error.contains("is under a binder")),
                "{program}: {errors:?}"
            );
        }
        let errors = run(
            &runtime,
            "new s : Binders, o : Binders in { \
             for (@Binders:Proc`mark(${b})` <- s) { o!(Binders:Proc`mark(${b})`) } }",
            9,
        )
        .await;
        assert!(
            errors.is_empty(),
            "a hole under no binder is taken: {errors:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_term_with_a_bound_variable_that_escapes_it_is_stored_marked_ground() {
    with_runtime("ground-leaves-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Binders", BINDERS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Binders in { s!(Binders:Proc`lam x . lam y . mark(x)`) }",
            2,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
        let stored: Vec<Par> = runtime
            .get_hot_changes()
            .await
            .into_values()
            .flat_map(|row| row.data)
            .flat_map(|datum| datum.a.pars)
            .filter(|par| theory_label_in(par).is_some())
            .collect();
        let [outer] = stored.as_slice() else {
            panic!("one stored term, found {}", stored.len());
        };
        let label = theory_label_in(outer).expect("the theory of the term");
        let ground = ground_marker_tag_par(&label, true);

        let outer = elements_of(outer);
        assert_eq!(label_of_tag(&outer[0]), "Lam");
        assert_eq!(outer[1], ground);
        let inner = elements_of(&outer[3]);
        assert_eq!(label_of_tag(&inner[0]), "Lam");
        assert_eq!(inner[1], ground, "lam y . mark(x), with x bound outside it");
        let mark = elements_of(&inner[3]);
        assert_eq!(label_of_tag(&mark[0]), "Mark");
        assert_eq!(mark[1], ground, "mark(x), with x bound outside it");
        let variable = elements_of(&mark[2]);
        assert_eq!(variable.len(), 1);
        assert_eq!(label_of_tag(&variable[0]), "^dynamic-bound:1");
    })
    .await;
}

async fn stored_under(runtime: &RhoRuntimeImpl, label: &str) -> Vec<Par> {
    runtime
        .get_hot_changes()
        .await
        .into_values()
        .flat_map(|row| row.data)
        .flat_map(|datum| datum.a.pars)
        .filter(|par| theory_label_in(par).as_deref() == Some(label))
        .collect()
}

#[test]
fn the_kind_of_a_value_in_a_formula_is_its_sort_and_for_a_fixed_point_its_scale() {
    let kind = |text: &str, sort: &str| formula_kind(&written_value(sort, text).unwrap());
    let plain = |sort| Some(FormulaKind { sort, scale: None });
    let scaled = |scale| {
        Some(FormulaKind {
            sort: "FixedPoint",
            scale: Some(scale),
        })
    };
    assert_eq!(kind("42", "Int"), plain("Int"));
    assert_eq!(kind("42i32", "Int32"), plain("Int32"));
    assert_eq!(kind("1.5f64", "Float64"), plain("Float64"));
    assert_eq!(kind("1.5p1", "FixedPoint"), scaled(1));
    assert_eq!(kind("1.50p2", "FixedPoint"), scaled(2));
    assert_eq!(kind("-7.5p1", "FixedPoint"), scaled(1));
    assert_ne!(kind("1.5p1", "FixedPoint"), kind("1.50p2", "FixedPoint"));
    assert_ne!(kind("42", "Int"), kind("42i32", "Int32"));
    assert_eq!(scaled(2).unwrap().to_string(), "FixedPoint of scale 2");
    assert_eq!(plain("Int").unwrap().to_string(), "Int");
    assert_eq!(formula_kind(&Par::default()), None);
}

fn apply(label: &str, arguments: Vec<Term>) -> Term { Term::Apply(label.to_string(), arguments) }

fn text(value: &str) -> Term { Term::Literal(Literal::String(value.to_string())) }

#[test]
fn each_of_the_twelve_kinds_reads_as_its_label_over_the_hex_of_its_stored_bytes() {
    let mut labels = Vec::new();
    for (name, value) in scalars() {
        let term = scalar_term(&value).unwrap_or_else(|| panic!("{name} reads"));
        match scalar(&value).unwrap() {
            ExprInstance::GBool(_) | ExprInstance::GInt(_) | ExprInstance::GString(_) => {
                assert!(matches!(term, Term::Literal(_)), "{name}");
            }
            instance => {
                let kind = sort_of(instance).unwrap();
                assert_eq!(
                    term,
                    apply(&format!("^scalar/{kind}"), vec![text(&hex(&value))]),
                    "{name}"
                );
                labels.push(kind);
            }
        }
        assert_eq!(term_scalar(&term), Some(value), "{name}");
    }
    labels.sort_unstable();
    labels.dedup();
    assert_eq!(labels, [
        "BigInt",
        "BigRat",
        "ByteArray",
        "FixedPoint",
        "Float32",
        "Float64",
        "Int32",
        "UInt16",
        "UInt32",
        "UInt64",
        "UInt8",
        "Uri"
    ]);

    let read = |instance: ExprInstance| scalar_term(&scalar_par(instance)).unwrap();
    assert_eq!(
        read(ExprInstance::GInt32(42)),
        apply("^scalar/Int32", vec![text("2a03c0022a")])
    );
    assert_ne!(read(ExprInstance::GInt(42)), read(ExprInstance::GInt32(42)));
    assert_ne!(
        read(ExprInstance::GUint8(42)),
        read(ExprInstance::GUint16(42))
    );
    assert_ne!(
        read(ExprInstance::GDouble(0.0f64.to_bits())),
        read(ExprInstance::GDouble((-0.0f64).to_bits()))
    );
    assert_eq!(
        read(ExprInstance::GDouble((-0.0f64).to_bits())),
        apply("^scalar/Float64", vec![text("2a0a91020000000000000080")])
    );

    let refused = [
        apply("^scalar/UInt8", vec![text("2a03c0022a")]),
        apply("^scalar/Int32", vec![text("2A03C0022A")]),
        apply("^scalar/Int32", vec![text("2a03c0022a00")]),
        apply("^scalar/Int32", vec![text("zz")]),
        apply("^scalar/Int32", vec![]),
        apply("^scalar/Int32", vec![
            text("2a03c0022a"),
            text("2a03c0022a"),
        ]),
        apply("^scalar/Bool", vec![text(&hex(&scalar_par(
            ExprInstance::GBool(true),
        )))]),
        apply("^scalar/Int", vec![text(&hex(&scalar_par(
            ExprInstance::GInt(42),
        )))]),
        apply("^scalar/Nothing", vec![text("2a03c0022a")]),
    ];
    for term in refused {
        assert_eq!(term_scalar(&term), None, "{term}");
        assert_eq!(
            written(LABEL, &apply("Lit", vec![term.clone()])),
            None,
            "{term}"
        );
    }
}

#[test]
fn the_engine_matches_a_leaf_of_each_kind_on_the_equal_value_and_on_no_other() {
    let processes = Processes::default();
    let engine = NodeEngine {
        label: LABEL,
        processes: &processes,
    };
    let schedule = NodeSchedule {
        label: LABEL,
        processes: &processes,
    };
    let mut values = scalars();
    values.push(("zero", scalar_par(ExprInstance::GDouble(0.0f64.to_bits()))));
    values.push((
        "minus zero",
        scalar_par(ExprInstance::GDouble((-0.0f64).to_bits())),
    ));
    values.push(("42", scalar_par(ExprInstance::GInt(42))));
    values.push(("42i32", scalar_par(ExprInstance::GInt32(42))));
    values.push(("42u8", scalar_par(ExprInstance::GUint8(42))));
    let stored: Vec<Par> = values
        .iter()
        .map(|(_, value)| node(LABEL, "Lit", vec![value.clone()]))
        .collect();
    let (mut matched, mut failed) = (0, 0);
    for (index, (name, value)) in values.iter().enumerate() {
        let leaf = scalar_term(value).unwrap();
        let pattern = apply("Lit", vec![leaf.clone()]);
        for (other, (other_name, _)) in values.iter().enumerate() {
            let subject = stored_term(LABEL, &stored[other]).unwrap();
            let mut bindings = Vec::new();
            let (answer, _) = engine.match_term(&pattern, &subject, &mut bindings, 1 << 20);
            if other == index {
                assert_eq!(answer, Matching::Matched, "{name}");
                matched += 1;
            } else {
                assert_eq!(answer, Matching::Failed, "{name} against {other_name}");
                failed += 1;
            }
        }

        let subject = stored_term(LABEL, &stored[index]).unwrap();
        assert_eq!(
            reflect_term(LABEL, &subject),
            Some(stored[index].clone()),
            "{name}"
        );
        let mut bindings = Vec::new();
        let open = apply("Lit", vec![Term::Variable("x".to_string())]);
        let (answer, _) = engine.match_term(&open, &subject, &mut bindings, 1 << 20);
        assert_eq!(answer, Matching::Matched, "{name}");
        assert_eq!(bindings, vec![("x".to_string(), leaf.clone())], "{name}");

        let reduct = engine
            .substitute(
                &apply("Row", vec![Term::Variable("x".to_string()), open.clone()]),
                &bindings,
            )
            .unwrap_or_else(|| panic!("{name} is substituted"));
        assert_eq!(
            reduct,
            apply("Row", vec![leaf.clone(), subject.clone()]),
            "{name}"
        );
        let row = node(LABEL, "Row", vec![value.clone(), stored[index].clone()]);
        assert_eq!(
            schedule.substitution(&reduct),
            row.encoded_len() as u64,
            "{name}"
        );
        assert_eq!(
            engine.substitute(&Term::Variable("x".to_string()), &bindings),
            Some(leaf),
            "{name}"
        );
    }
    assert_eq!(
        (matched, failed),
        (values.len(), values.len() * (values.len() - 1))
    );
}

#[test]
fn a_process_leaf_reads_as_the_hash_of_its_bytes_and_is_written_back_from_the_table() {
    let process = |text: &str| {
        Par::default().with_sends(vec![models::rhoapi::Send {
            chan: Some(scalar_par(ExprInstance::GString(text.to_string()))),
            data: vec![scalar_par(ExprInstance::GInt(7))],
            ..Default::default()
        }])
    };
    let one = process("one");
    let stored = node(LABEL, "Run", vec![process_wrapper(LABEL, one.clone())]);
    assert_eq!(elements_of(&stored)[1], ground_marker_tag_par(LABEL, true));

    let processes = Processes::default();
    let read = stored_term_with(LABEL, &stored, &processes).expect("the term reads");
    let hash = blake3::hash(&one.encode_to_vec()).to_hex().to_string();
    assert_eq!(hash.len(), 64);
    assert_eq!(
        read,
        apply("Run", vec![apply(PROCESS_LABEL, vec![text(&hash)])])
    );
    assert_eq!(processes.len(), 1);
    assert_eq!(processes.kept(&hash), Some(one.clone()));
    assert_eq!(
        leaf_term(LABEL, &process_wrapper(LABEL, one.clone()), &processes),
        Some(apply(PROCESS_LABEL, vec![text(&hash)]))
    );
    assert_eq!(processes.len(), 1);

    assert_eq!(
        written_with(LABEL, &read, Some(&processes)),
        Some(stored.clone())
    );
    assert_eq!(written(LABEL, &read), None);
    assert_eq!(
        written_with(LABEL, &read, Some(&Processes::default())),
        None
    );
    assert_eq!(stored_term(LABEL, &stored), Some(read.clone()));

    let engine = NodeEngine {
        label: LABEL,
        processes: &processes,
    };
    let schedule = NodeSchedule {
        label: LABEL,
        processes: &processes,
    };
    let mut bindings = Vec::new();
    assert_eq!(
        engine.match_term(&read, &read, &mut bindings, 1 << 20).0,
        Matching::Matched
    );
    let other = node(LABEL, "Run", vec![process_wrapper(LABEL, process("other"))]);
    let other = stored_term_with(LABEL, &other, &processes).expect("the other term reads");
    assert_eq!(processes.len(), 2);
    assert_eq!(
        engine.match_term(&read, &other, &mut bindings, 1 << 20).0,
        Matching::Failed
    );

    let open = apply("Run", vec![Term::Variable("p".to_string())]);
    assert_eq!(
        engine.match_term(&open, &read, &mut bindings, 1 << 20).0,
        Matching::Matched
    );
    assert_eq!(bindings, vec![(
        "p".to_string(),
        apply(PROCESS_LABEL, vec![text(&hash)])
    )]);
    let reduct = engine
        .substitute(&open, &bindings)
        .expect("the process is substituted");
    assert_eq!(reduct, read);
    assert_eq!(schedule.substitution(&reduct), stored.encoded_len() as u64);

    let unknown = Processes::default();
    let blind = NodeEngine {
        label: LABEL,
        processes: &unknown,
    };
    assert_eq!(
        blind.match_term(&read, &read, &mut Vec::new(), 1 << 20).0,
        Matching::Matched
    );
    assert_eq!(
        blind.match_term(&read, &other, &mut Vec::new(), 1 << 20).0,
        Matching::Failed
    );
}

const BAGS: &str = r#"
Theory Bags() {
  Types { E; }
  Exports { E; }
  Terms {
    Unit . |- "u" : E;
    Many . es:HashBag(E) |- "{" es.*sep(",") "}" : E;
    Rows . es:List(E) |- "[" es.*sep(",") "]" : E;
  }
}
"#;

#[test]
fn a_term_that_holds_a_bag_is_refused_by_name() {
    let bags = match elaborate_theory(BAGS).and_then(|language| install_theory(&language)) {
        Ok(theory) => theory,
        Err(refusal) => panic!("the theory installs: {refusal}"),
    };
    let sort = category(&bags, "E").expect("the sort is a category");
    let convert = |source: &str| {
        let pieces = [RuntimeTemplatePiece::Text(source.to_string())];
        let parse = parse_template(&bags, sort, &pieces, &[])?;
        template_term(&bags, &parse, &BTreeMap::new(), GENEROUS).map(|(term, _)| term)
    };
    assert!(convert("u").is_ok());
    let rows = convert("[u,u]").expect("a list converts");
    assert!(!holds_a_bag(&rows));
    assert_eq!(convert("{u,u}"), Err(REFUSED_BAG.to_string()));
    assert_eq!(convert("[u,{u}]"), Err(REFUSED_BAG.to_string()));
    assert_eq!(convert("{}"), Err(REFUSED_BAG.to_string()));
}
