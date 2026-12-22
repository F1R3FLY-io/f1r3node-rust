#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_rholang_codegen::parse_reflected_tag;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::Par;
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::f1r3lang_ground::{is_ground_child, node};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

fn grounds(sort: &str, carrier: &str) -> String {
    format!(
        r#"
Theory Grounds{sort}() {{
  Types {{ noadmit {sort} = {carrier}; E; }}
  Exports {{ E; }}
  Terms {{
    C . x:{sort} |- "c(" x ")" : E;
    Pair . x:E, y:E |- "(" x "," y ")" : E;
    Off . |- "off" : E;
  }}
}}
"#
    )
}

const CASES: [(&str, &str, &str, &str, &str); 15] = [
    ("Bool", "bool", "true", "1", "Int"),
    ("Int", "i64", "-7", "7i32", "Int32"),
    ("String", "String", "\"ab\"", "7", "Int"),
    (
        "ByteArray",
        "Bytes",
        "\"00ff10\".hexToBytes()",
        "\"00ff10\"",
        "String",
    ),
    ("Int32", "i32", "-7i32", "-7", "Int"),
    ("UInt8", "u8", "255u8", "255u16", "UInt16"),
    ("UInt16", "u16", "65535u16", "65535u32", "UInt32"),
    ("UInt32", "u32", "7u32", "7u64", "UInt64"),
    ("UInt64", "u64", "7u64", "7", "Int"),
    ("BigInt", "BigInt", "7n", "7", "Int"),
    ("BigRat", "BigRat", "3r", "3n", "BigInt"),
    ("FixedPoint", "Fixed", "1.50p2", "3r", "BigRat"),
    ("Float64", "f64", "1.5f64", "1.5f32", "Float32"),
    ("Float32", "f32", "1.5f32", "1.5f64", "Float64"),
    ("Word", "String", "\"ab\"", "true", "Bool"),
];

async fn run(runtime: &RhoRuntimeImpl, source: &str, seed: u8) -> Vec<String> {
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "ground fill".to_string()),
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

fn install_deploy(name: &str, source: &str) -> String {
    let hex: String = source.bytes().map(|byte| format!("{byte:02x}")).collect();
    format!(
        r#"new install(`rho:f1r3lang:theory:install`), ack in {{
             install!("{name}", "{hex}".hexToBytes(), *ack) | for (@r <- ack) {{ @"installed {name}"!(r) }}
           }}"#
    )
}

fn label_of(par: &Par) -> Option<String> {
    let ExprInstance::EListBody(list) = par.exprs.first()?.expr_instance.as_ref()? else {
        return None;
    };
    let [unforgeable] = list.ps.first()?.unforgeables.as_slice() else {
        return None;
    };
    let UnfInstance::GPrivateBody(private) = unforgeable.unf_instance.as_ref()? else {
        return None;
    };
    let text = String::decode(private.id.as_slice()).ok()?;
    parse_reflected_tag(&text).map(|(theory, _)| theory.to_string())
}

async fn terms(runtime: &RhoRuntimeImpl) -> Vec<Par> {
    runtime
        .get_hot_changes()
        .await
        .into_values()
        .flat_map(|row| row.data)
        .flat_map(|datum| datum.a.pars)
        .filter(|par| label_of(par).is_some())
        .map(|par| par.encode_to_vec())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .map(|bytes| Par::decode(bytes.as_slice()).expect("a stored term decodes"))
        .collect()
}

const NOT_READ_BY_TODAYS_PARSER: [&str; 0] = [];

#[tokio::test]
async fn a_value_through_a_hole_is_tested_and_stored_as_the_written_value() {
    with_runtime("ground-fill-", |runtime| async move {
        let mut seed = 1u8;
        let mut not_read = Vec::new();
        for (sort, carrier, right, wrong, found) in CASES {
            let theory = format!("Grounds{sort}");
            let installed = run(&runtime, &install_deploy(&theory, &grounds(sort, carrier)), seed).await;
            seed += 1;
            assert!(installed.is_empty(), "{sort}: {installed:?}");
            let written = run(&runtime, &format!("@\"written {sort}\"!({right})"), seed).await;
            assert!(written.is_empty(), "{sort}: {written:?}");
            seed += 1;
            let value = sent_on(&runtime, &format!("written {sort}"))
                .await
                .pop()
                .unwrap_or_else(|| panic!("{sort}: the written value is stored"));

            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!(
                    "new s : {theory} in {{ match {right} {{ v => s!({theory}:E`(c(${{v}}),off)`) }} }}"
                ),
                seed,
            )
            .await;
            seed += 1;
            if errors.iter().any(|error| error.contains("does not parse")) {
                not_read.push(sort);
                continue;
            }
            assert!(errors.is_empty(), "{sort}: {errors:?}");
            let after = terms(&runtime).await;
            let built: Vec<&Par> = after.iter().filter(|par| !before.contains(par)).collect();
            let [built] = built.as_slice() else {
                panic!("{sort}: one term is stored, got {}", built.len());
            };
            let label = label_of(built).expect("the term carries its theory");
            let expected = node(
                &label,
                "Pair",
                vec![
                    node(&label, "C", vec![value]),
                    node(&label, "Off", Vec::new()),
                ],
            );
            assert_eq!(
                built.encode_to_vec(),
                expected.encode_to_vec(),
                "{sort}: the bytes through the hole are the bytes of the written value"
            );
            assert!(is_ground_child(&label, built), "{sort}: stored ground");

            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!("new s : {theory} in {{ match {wrong} {{ v => s!({theory}:E`c(${{v}})`) }} }}"),
                seed,
            )
            .await;
            seed += 1;
            assert_eq!(errors.len(), 1, "{sort} given {wrong}: {errors:?}");
            let kind = if sort == "Word" { "String" } else { sort };
            assert!(
                errors[0].contains(&format!(
                    "a hole of the scalar kind {kind} was given a value of the kind {found}"
                )),
                "{sort} given {wrong}: {errors:?}"
            );
            assert_eq!(terms(&runtime).await, before, "{sort} given {wrong}: nothing is stored");
        }
        assert_eq!(not_read, NOT_READ_BY_TODAYS_PARSER);
    })
    .await;
}

#[tokio::test]
async fn a_variable_bound_by_a_pattern_hole_at_a_ground_sort_is_the_rho_value() {
    with_runtime("ground-fill-", |runtime| async move {
        let installed = run(
            &runtime,
            &install_deploy("GroundsInt", &grounds("Int", "i64")),
            1,
        )
        .await;
        assert!(installed.is_empty(), "{installed:?}");
        let errors = run(
            &runtime,
            "new s : GroundsInt in { \
             for (@GroundsInt:E`c(${a:Int})` <- s) { @\"sum\"!(a + 1) } | \
             match 6 { v => s!(GroundsInt:E`c(${v})`) } }",
            2,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
        let sums = sent_on(&runtime, "sum").await;
        let written = run(&runtime, "@\"seven\"!(7)", 3).await;
        assert!(written.is_empty(), "{written:?}");
        assert_eq!(sums, sent_on(&runtime, "seven").await);
        assert_eq!(sums.len(), 1);
    })
    .await;
}

#[tokio::test]
async fn a_pattern_hole_with_no_written_sort_binds_a_rho_value_at_a_ground_sort() {
    with_runtime("ground-fill-", |runtime| async move {
        for (seed, sort, carrier) in [(1u8, "Int", "i64"), (2, "Word", "String")] {
            let installed = run(
                &runtime,
                &install_deploy(&format!("Grounds{sort}"), &grounds(sort, carrier)),
                seed,
            )
            .await;
            assert!(installed.is_empty(), "{installed:?}");
        }
        let errors = run(
            &runtime,
            "new s : GroundsInt, w : GroundsWord in { \
             for (@GroundsInt:E`c(${a})` <- s) { @\"sum\"!(a + 1) } | \
             for (@GroundsWord:E`c(${b})` <- w) { @\"word\"!(b ++ \"c\") } | \
             match [6, \"ab\"] { [v, x] => s!(GroundsInt:E`c(${v})`) | w!(GroundsWord:E`c(${x})`) } }",
            3,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
        let written = run(&runtime, "@\"seven\"!(7) | @\"abc\"!(\"abc\")", 4).await;
        assert!(written.is_empty(), "{written:?}");
        let sums = sent_on(&runtime, "sum").await;
        assert_eq!(sums.len(), 1);
        assert_eq!(sums, sent_on(&runtime, "seven").await);
        let words = sent_on(&runtime, "word").await;
        assert_eq!(words.len(), 1);
        assert_eq!(words, sent_on(&runtime, "abc").await);

        let refused = run(
            &runtime,
            "new s : GroundsInt in { for (@GroundsInt:E`(${x},off)` <- s) { @\"out\"!(x) } }",
            5,
        )
        .await;
        assert_eq!(refused.len(), 1, "{refused:?}");
        assert!(
            refused[0].contains("variable `x` is bound to a term of theory GroundsInt"),
            "{refused:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_scalar_beside_an_unforgeable_name_is_refused_as_a_process() {
    with_runtime("ground-fill-", |runtime| async move {
        let installed = run(
            &runtime,
            &install_deploy("GroundsString", &grounds("String", "String")),
            1,
        )
        .await;
        assert!(installed.is_empty(), "{installed:?}");
        let before = terms(&runtime).await;
        let errors = run(
            &runtime,
            "new s : GroundsString, u in { \
             match { \"ab\" | *u } { v => s!(GroundsString:E`c(${v})`) } }",
            2,
        )
        .await;
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].contains("a hole of the scalar kind String was given a process"),
            "{errors:?}"
        );
        assert_eq!(terms(&runtime).await, before);
    })
    .await;
}

#[tokio::test]
async fn a_numeric_alias_is_the_scalar_of_its_carrier() {
    with_runtime("ground-fill-", |runtime| async move {
        let installed = run(
            &runtime,
            &install_deploy("GroundsSmall", &grounds("Small", "i32")),
            1,
        )
        .await;
        assert!(installed.is_empty(), "{installed:?}");
        let errors = run(
            &runtime,
            "new s : GroundsSmall in { \
             for (@GroundsSmall:E`c(${a})` <- s) { @\"small\"!(a + 1i32) } | \
             match 7i32 { v => s!(GroundsSmall:E`c(${v})`) } }",
            2,
        )
        .await;
        assert!(errors.is_empty(), "{errors:?}");
        let written = run(&runtime, "@\"eight\"!(8i32)", 3).await;
        assert!(written.is_empty(), "{written:?}");
        let sums = sent_on(&runtime, "small").await;
        assert_eq!(sums.len(), 1);
        assert_eq!(sums, sent_on(&runtime, "eight").await);
        let wrong = run(
            &runtime,
            "new s : GroundsSmall in { match 7 { v => s!(GroundsSmall:E`c(${v})`) } }",
            4,
        )
        .await;
        assert_eq!(wrong.len(), 1, "{wrong:?}");
        assert!(
            wrong[0].contains("a hole of the scalar kind Int32 was given a value of the kind Int"),
            "{wrong:?}"
        );
    })
    .await;
}

#[tokio::test]
async fn a_comparison_in_a_guard_is_refused_at_compile_for_its_kinds() {
    with_runtime("ground-fill-", |runtime| async move {
        for (seed, sort, carrier) in [(1u8, "Int", "i64"), (2, "ByteArray", "Bytes")] {
            let installed = run(
                &runtime,
                &install_deploy(&format!("Grounds{sort}"), &grounds(sort, carrier)),
                seed,
            )
            .await;
            assert!(installed.is_empty(), "{installed:?}");
        }
        let guarded = |theory: &str, guard: &str| {
            format!(
                "new s : {theory} in {{ for (@{theory}:E`c(${{a}})` <- s where {guard}) {{ Nil }} }}"
            )
        };
        for (theory, guard, problem) in [
            (
                "GroundsInt",
                "a == 5i32",
                "a comparison has the kind Int on one side and the kind Int32 on the other; both \
                 sides of a comparison are of the same kind",
            ),
            (
                "GroundsInt",
                "a < 5 and not (a != 7u8)",
                "a comparison has the kind Int on one side and the kind UInt8 on the other; both \
                 sides of a comparison are of the same kind",
            ),
            (
                "GroundsInt",
                "a < 5 or 1.5p1 < 1.25p2",
                "a comparison has the kind FixedPoint of scale 1 on one side and the kind \
                 FixedPoint of scale 2 on the other; both sides of a comparison are of the same \
                 kind",
            ),
            (
                "GroundsInt",
                "a < 5 and `rho:a` <= `rho:b`",
                "`<=` does not order values of the kind Uri; only == and != compare them",
            ),
            (
                "GroundsByteArray",
                "a > a",
                "`>` does not order values of the kind ByteArray; only == and != compare them",
            ),
        ] {
            let errors = run(&runtime, &guarded(theory, guard), 9).await;
            assert_eq!(errors.len(), 1, "{guard}: {errors:?}");
            assert!(errors[0].contains(problem), "{guard}: {errors:?}");
        }
        for (theory, guard) in [
            ("GroundsInt", "a < 5"),
            ("GroundsInt", "a + 1 < 5 and a != 7"),
            ("GroundsInt", "1.5p2 < 1.25p2 or `rho:a` == `rho:b`"),
            ("GroundsByteArray", "a == a"),
        ] {
            let errors = run(&runtime, &guarded(theory, guard), 9).await;
            assert!(errors.is_empty(), "{guard}: {errors:?}");
        }
    })
    .await;
}
