#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_oslf_image::{CostSchedule, Engine, Literal, Matching, Term};
use mettail_rholang_codegen::ground_marker_tag_par;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::{EPathMap, ETuple, GBigRational, GFixedPoint, Par};
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::f1r3lang_ground::{
    cast_constructor, collections_final, is_ground_child, node, process_wrapper, scalar_par,
    scalar_term, sort_of, Processes, LIST_LABEL, MAP_ENTRY_LABEL, MAP_LABEL, PATH_MAP_CONSTRUCTOR,
    PATH_MAP_LABEL, PROCESS_LABEL, SCALAR_SORTS, SET_LABEL, TUPLE_CONSTRUCTOR,
};
use rholang::rust::interpreter::f1r3lang_oslf::{
    reflect_term_with, stored_term_with, NodeEngine, NodeSchedule,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const LABEL: &str =
    "f1r3lang-theory:abababababababababababababababababababababababababababababababab";

async fn rholang_value(runtime: &RhoRuntimeImpl, expression: &str, seed: u16) -> Par {
    let channel = format!("value {seed}");
    let mut random = [0u8; 32];
    random[..2].copy_from_slice(&seed.to_be_bytes());
    let result = runtime
        .evaluate(
            &format!(r#"@"{channel}"!({expression})"#),
            Cost::create(i64::MAX, "collections".to_string()),
            HashMap::new(),
            Blake2b512Random::create_from_bytes(&random),
        )
        .await
        .unwrap_or_else(|error| panic!("{expression}: {error:?}"));
    assert!(
        result.errors.is_empty(),
        "{expression}: {:?}",
        result.errors
    );
    let data = runtime.get_data(&RhoString::create_par(channel)).await;
    data[0].a.pars[0].clone()
}

fn int(value: i64) -> Par { scalar_par(ExprInstance::GInt(value)) }

fn text(value: &str) -> Par { scalar_par(ExprInstance::GString(value.to_string())) }

fn cast(value: Par) -> Par {
    let sort = sort_of(value.exprs[0].expr_instance.as_ref().unwrap()).unwrap();
    node(LABEL, &cast_constructor(sort), vec![value])
}

fn list(elements: Vec<Par>) -> Par { node(LABEL, LIST_LABEL, elements) }

fn set(elements: Vec<Par>) -> Par { node(LABEL, SET_LABEL, elements) }

fn map(entries: Vec<(Par, Par)>) -> Par {
    node(
        LABEL,
        MAP_LABEL,
        entries
            .into_iter()
            .map(|(key, value)| node(LABEL, MAP_ENTRY_LABEL, vec![key, value]))
            .collect(),
    )
}

fn tuple(first: Par, rest: Vec<Par>) -> Par {
    node(LABEL, TUPLE_CONSTRUCTOR, vec![first, list(rest)])
}

fn boxed(child: Par) -> Par { node(LABEL, "Box", vec![child]) }

fn written(child: Par) -> Par { collections_final(LABEL, boxed(child)) }

fn hex(par: &Par) -> String {
    par.encode_to_vec()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn marker(par: &Par) -> Par {
    match par.exprs[0].expr_instance.as_ref() {
        Some(ExprInstance::EListBody(list)) => list.ps[1].clone(),
        _ => panic!("not a node"),
    }
}

fn child(par: &Par) -> Par {
    match par.exprs[0].expr_instance.as_ref() {
        Some(ExprInstance::EListBody(list)) => list.ps[2].clone(),
        _ => panic!("not a node"),
    }
}

fn unit() -> Par { node(LABEL, "Unit", Vec::new()) }

fn vee() -> Par { node(LABEL, "Vee", Vec::new()) }

#[tokio::test]
async fn a_list_and_a_tuple_are_written_as_rholang_stores_them() {
    with_runtime("collections-final-", |runtime| async move {
        let c = |value: i64| cast(int(value));
        let cases: Vec<(&str, Par, &str)> = vec![
            ("tuple (1,)", tuple(c(1), vec![]), "(1,)"),
            ("tuple (1, 2)", tuple(c(1), vec![c(2)]), "(1, 2)"),
            (
                "tuple (1, 2, 3)",
                tuple(c(1), vec![c(2), c(3)]),
                "(1, 2, 3)",
            ),
            ("tuple (1, 2,)", tuple(c(1), vec![c(2)]), "(1, 2)"),
            ("list []", list(vec![]), "[]"),
            ("list [1, 2]", list(vec![c(1), c(2)]), "[1, 2]"),
            (
                "list of lists",
                list(vec![list(vec![c(1)]), list(vec![c(2), c(3)])]),
                "[[1], [2, 3]]",
            ),
            (
                "tuple in a list in a tuple",
                tuple(list(vec![tuple(c(1), vec![cast(text("a"))])]), vec![c(2)]),
                r#"([(1, "a")], 2)"#,
            ),
        ];
        let mut seed = 0;
        for (name, term, expression) in cases {
            seed += 1;
            let expected = rholang_value(&runtime, expression, seed).await;
            let stored = written(term);
            assert_eq!(hex(&child(&stored)), hex(&expected), "{name}");
            assert_eq!(
                marker(&stored),
                ground_marker_tag_par(LABEL, true),
                "{name}"
            );
            assert!(is_ground_child(LABEL, &expected), "{name}");
        }
    })
    .await
}

#[test]
fn a_tuple_whose_first_element_is_a_hole_is_the_rho_tuple_of_the_hole() {
    let hole = models::rust::utils::new_freevar_par(0, Vec::new());
    let stored = written(tuple(hole.clone(), vec![]));
    let expected = scalar_par(ExprInstance::ETupleBody(ETuple {
        ps: vec![hole.clone()],
        connective_used: true,
        ..Default::default()
    }));
    assert_eq!(child(&stored).exprs, expected.exprs);
    assert_eq!(marker(&stored), ground_marker_tag_par(LABEL, false));
}

#[test]
fn a_cast_of_each_kind_is_dropped_and_the_bare_value_is_stored() {
    let values = [
        ExprInstance::GBool(true),
        ExprInstance::GInt(-7),
        ExprInstance::GString("ab".to_string()),
        ExprInstance::GUri("rho:id:ab".to_string()),
        ExprInstance::GByteArray(vec![0, 255]),
        ExprInstance::GInt32(-7),
        ExprInstance::GUint8(255),
        ExprInstance::GUint16(65535),
        ExprInstance::GUint32(7),
        ExprInstance::GUint64(7),
        ExprInstance::GBigInt(vec![1, 0]),
        ExprInstance::GBigRat(GBigRational {
            numerator: vec![1],
            denominator: vec![3],
        }),
        ExprInstance::GFixedPoint(GFixedPoint {
            unscaled: vec![44],
            scale: 2,
        }),
        ExprInstance::GDouble(1.5f64.to_bits()),
        ExprInstance::GFloat32(1.5f32.to_bits()),
    ];
    let mut sorts = Vec::new();
    for instance in values {
        let sort = sort_of(&instance).unwrap();
        sorts.push(sort);
        let value = scalar_par(instance);
        let stored = written(list(vec![cast(value.clone())]));
        assert_eq!(
            child(&stored),
            scalar_par_list(vec![value.clone()]),
            "{sort}"
        );
        let other = SCALAR_SORTS.iter().find(|name| **name != sort).unwrap();
        let wrong = node(LABEL, &cast_constructor(other), vec![value.clone()]);
        let kept = written(list(vec![wrong.clone()]));
        assert_eq!(
            child(&kept),
            scalar_par_list(vec![wrong]),
            "{sort} under {other}"
        );
    }
    assert_eq!(sorts, SCALAR_SORTS);
    assert_eq!(cast_constructor("ByteArray"), "F1r3langByteArray");
}

fn scalar_par_list(ps: Vec<Par>) -> Par {
    scalar_par(ExprInstance::EListBody(models::rhoapi::EList {
        ps,
        ..Default::default()
    }))
}

#[tokio::test]
async fn a_set_and_a_map_are_written_in_rholangs_order_with_one_of_each() {
    with_runtime("collections-final-sets-", |runtime| async move {
        let c = |value: i64| cast(int(value));
        let t = |value: &str| cast(text(value));
        let cases: Vec<(&str, Par, &str)> = vec![
            ("set", set(vec![c(2), c(1)]), "Set(1, 2)"),
            (
                "set with a repeat",
                set(vec![c(2), c(1), c(2)]),
                "Set(1, 2)",
            ),
            ("empty set", set(vec![]), "Set()"),
            (
                "set of lists",
                set(vec![list(vec![c(2)]), list(vec![c(1)])]),
                "Set([1], [2])",
            ),
            (
                "map",
                map(vec![(t("b"), c(1)), (t("a"), c(2))]),
                r#"{"a": 2, "b": 1}"#,
            ),
            (
                "map with a repeated key",
                map(vec![(t("a"), c(1)), (t("a"), c(2))]),
                r#"{"a": 1}"#,
            ),
            (
                "map with a repeated key, other order",
                map(vec![(t("a"), c(2)), (t("a"), c(1))]),
                r#"{"a": 2}"#,
            ),
            ("empty map", map(vec![]), "{}"),
            (
                "map of sets in a list",
                list(vec![map(vec![(t("k"), set(vec![c(3), c(1)]))])]),
                r#"[{"k": Set(1, 3)}]"#,
            ),
        ];
        let mut seed = 100;
        for (name, term, expression) in cases {
            seed += 1;
            let expected = rholang_value(&runtime, expression, seed).await;
            let stored = written(term);
            assert_eq!(hex(&child(&stored)), hex(&expected), "{name}");
            assert_eq!(
                marker(&stored),
                ground_marker_tag_par(LABEL, true),
                "{name}"
            );
        }
    })
    .await
}

#[test]
fn a_path_map_is_made_from_its_constructor_and_from_its_label() {
    let c = |value: i64| cast(int(value));
    let expected = scalar_par(ExprInstance::EPathmapBody(EPathMap {
        ps: vec![int(1), int(2)],
        ..Default::default()
    }));
    let by_constructor = node(LABEL, PATH_MAP_CONSTRUCTOR, vec![list(vec![c(1), c(2)])]);
    let by_label = node(LABEL, PATH_MAP_LABEL, vec![c(1), c(2)]);
    for term in [by_constructor, by_label] {
        let stored = written(term);
        assert_eq!(child(&stored), expected);
        assert_eq!(marker(&stored), ground_marker_tag_par(LABEL, true));
    }
}

#[test]
fn terms_in_a_collection_stay_as_they_are_and_the_marker_follows_them() {
    let stored = written(set(vec![vee(), unit()]));
    assert_eq!(marker(&stored), ground_marker_tag_par(LABEL, true));
    match child(&stored).exprs[0].expr_instance.as_ref() {
        Some(ExprInstance::ESetBody(set)) => {
            assert_eq!(set.ps.len(), 2);
            assert!(set.ps.contains(&unit()) && set.ps.contains(&vee()));
        }
        other => panic!("not a set: {other:?}"),
    }
    let again = collections_final(LABEL, stored.clone());
    assert_eq!(again, stored);

    let open = node(LABEL, "Lit", vec![models::rust::utils::new_boundvar_par(
        0,
        Vec::new(),
        false,
    )]);
    assert_eq!(marker(&open), ground_marker_tag_par(LABEL, false));
    let stored = written(list(vec![unit(), open]));
    assert_eq!(marker(&stored), ground_marker_tag_par(LABEL, false));

    let plain = boxed(unit());
    assert_eq!(collections_final(LABEL, plain.clone()), plain);

    let not_ground = {
        let mut par = unit();
        if let Some(ExprInstance::EListBody(list)) = par.exprs[0].expr_instance.as_mut() {
            list.ps[1] = ground_marker_tag_par(LABEL, false);
        }
        par
    };
    let deep = scalar_par_list(vec![scalar_par_list(vec![not_ground.clone()])]);
    assert!(!is_ground_child(LABEL, &deep));
    assert_eq!(marker(&boxed(deep)), ground_marker_tag_par(LABEL, false));
    let shallow = scalar_par_list(vec![scalar_par_list(vec![unit()])]);
    assert!(is_ground_child(LABEL, &shallow));
    assert_eq!(marker(&boxed(shallow)), ground_marker_tag_par(LABEL, true));
}

fn apply(label: &str, arguments: Vec<Term>) -> Term { Term::Apply(label.to_string(), arguments) }

fn read_cast(value: Par) -> Term {
    let sort = sort_of(value.exprs[0].expr_instance.as_ref().unwrap()).unwrap();
    apply(&cast_constructor(sort), vec![scalar_term(&value).unwrap()])
}

#[tokio::test]
async fn the_reader_gives_each_collection_its_term_with_a_cast_on_each_scalar_and_writes_it_back() {
    with_runtime("collections-reader-", |runtime| async move {
        let one = read_cast(int(1));
        let two = read_cast(int(2));
        let a = read_cast(text("a"));
        let wide = read_cast(scalar_par(ExprInstance::GInt32(7)));
        assert_eq!(
            wide,
            apply("F1r3langInt32", vec![apply("^scalar/Int32", vec![
                Term::Literal(Literal::String("2a03c00207".to_string()))
            ])])
        );
        let listed = |elements: Vec<Term>| apply(LIST_LABEL, elements);
        let cases: Vec<(&str, Term)> = vec![
            ("[1, 2]", listed(vec![one.clone(), two.clone()])),
            ("[]", listed(vec![])),
            ("[7i32]", listed(vec![wide.clone()])),
            (
                "(1,)",
                apply(TUPLE_CONSTRUCTOR, vec![one.clone(), listed(vec![])]),
            ),
            (
                "(1, 2)",
                apply(TUPLE_CONSTRUCTOR, vec![
                    one.clone(),
                    listed(vec![two.clone()]),
                ]),
            ),
            (
                "Set(2, 1)",
                apply(SET_LABEL, vec![one.clone(), two.clone()]),
            ),
            (
                r#"{"a": [1], "b": 2}"#,
                apply(MAP_LABEL, vec![
                    apply(MAP_ENTRY_LABEL, vec![a.clone(), listed(vec![one.clone()])]),
                    apply(MAP_ENTRY_LABEL, vec![read_cast(text("b")), two.clone()]),
                ]),
            ),
            (
                r#"[(1, Set(2)), {"a": 1}]"#,
                listed(vec![
                    apply(TUPLE_CONSTRUCTOR, vec![
                        one.clone(),
                        listed(vec![apply(SET_LABEL, vec![two.clone()])]),
                    ]),
                    apply(MAP_LABEL, vec![apply(MAP_ENTRY_LABEL, vec![
                        a.clone(),
                        one.clone(),
                    ])]),
                ]),
            ),
        ];
        let processes = Processes::default();
        let engine = NodeEngine {
            label: LABEL,
            processes: &processes,
        };
        let schedule = NodeSchedule {
            label: LABEL,
            processes: &processes,
        };
        let mut subjects = Vec::new();
        let mut seed = 200;
        for (expression, expected) in &cases {
            seed += 1;
            let value = rholang_value(&runtime, expression, seed).await;
            let stored = boxed(value);
            let read = stored_term_with(LABEL, &stored, &processes)
                .unwrap_or_else(|| panic!("{expression} reads"));
            assert_eq!(read, apply("Box", vec![expected.clone()]), "{expression}");
            assert_eq!(
                reflect_term_with(LABEL, &read, Some(&processes)).map(|par| hex(&par)),
                Some(hex(&stored)),
                "{expression}"
            );
            assert_eq!(
                schedule.substitution(&read),
                stored.encoded_len() as u64,
                "{expression}"
            );
            subjects.push(read);
        }
        for (index, pattern) in subjects.iter().enumerate() {
            for (other, subject) in subjects.iter().enumerate() {
                let (answer, _) = engine.match_term(pattern, subject, &mut Vec::new(), 1 << 20);
                let expected = if index == other {
                    Matching::Matched
                } else {
                    Matching::Failed
                };
                assert_eq!(
                    answer, expected,
                    "{} against {}",
                    cases[index].0, cases[other].0
                );
            }
            let mut bindings = Vec::new();
            let open = apply("Box", vec![Term::Variable("x".to_string())]);
            assert_eq!(
                engine.match_term(&open, pattern, &mut bindings, 1 << 20).0,
                Matching::Matched
            );
            assert_eq!(
                bindings,
                vec![("x".to_string(), cases[index].1.clone())],
                "{}",
                cases[index].0
            );
            assert_eq!(
                engine.substitute(&open, &bindings).as_ref(),
                Some(pattern),
                "{}",
                cases[index].0
            );
        }

        let subject = &subjects[5];
        let other_order = apply("Box", vec![apply(SET_LABEL, vec![
            two.clone(),
            one.clone(),
        ])]);
        assert_eq!(
            engine
                .match_term(&other_order, subject, &mut Vec::new(), 1 << 20)
                .0,
            Matching::Matched
        );
        let repeated = apply("Box", vec![apply(SET_LABEL, vec![
            two.clone(),
            one.clone(),
            two.clone(),
        ])]);
        assert_eq!(
            engine
                .match_term(&repeated, subject, &mut Vec::new(), 1 << 20)
                .0,
            Matching::Matched
        );
        let smaller = apply("Box", vec![apply(SET_LABEL, vec![one.clone()])]);
        assert_eq!(
            engine
                .match_term(&smaller, subject, &mut Vec::new(), 1 << 20)
                .0,
            Matching::Failed
        );

        let mut bindings = Vec::new();
        let inside = apply("Box", vec![listed(vec![
            Term::Variable("x".to_string()),
            two.clone(),
        ])]);
        assert_eq!(
            engine
                .match_term(&inside, &subjects[0], &mut bindings, 1 << 20)
                .0,
            Matching::Matched
        );
        assert_eq!(bindings, vec![(
            "x".to_string(),
            Term::Literal(Literal::Integer(1))
        )]);
    })
    .await
}

#[test]
fn a_process_in_a_collection_is_stored_bare_and_read_as_a_leaf_with_no_cast() {
    let process = Par::default().with_sends(vec![models::rhoapi::Send {
        chan: Some(text("one")),
        data: vec![int(7)],
        ..Default::default()
    }]);
    let stored = boxed(scalar_par_list(vec![process.clone(), int(1)]));
    let processes = Processes::default();
    let read = stored_term_with(LABEL, &stored, &processes).expect("the term reads");
    let hash = blake3::hash(&process.encode_to_vec()).to_hex().to_string();
    let leaf = apply(PROCESS_LABEL, vec![Term::Literal(Literal::String(hash))]);
    assert_eq!(
        read,
        apply("Box", vec![apply(LIST_LABEL, vec![
            leaf,
            read_cast(int(1))
        ])])
    );
    assert_eq!(processes.len(), 1);
    assert_eq!(
        reflect_term_with(LABEL, &read, Some(&processes)).map(|par| hex(&par)),
        Some(hex(&stored))
    );

    let wrapped = written(list(vec![
        process_wrapper(LABEL, process.clone()),
        cast(int(1)),
    ]));
    assert_eq!(hex(&wrapped), hex(&stored));

    let zipper = scalar_par(ExprInstance::EZipperBody(Default::default()));
    assert_eq!(
        stored_term_with(LABEL, &boxed(scalar_par_list(vec![zipper])), &processes),
        None
    );
}
