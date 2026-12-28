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
Theory Written{sort}() {{
  Types {{ noadmit {sort} = {carrier}; E; }}
  Exports {{ E; }}
  Terms {{
    C . x:{sort} |- "c(" x ")" : E;
    Pair . x:E, y:E |- "(" x "," y ")" : E;
    Off . |- "off" : E;
    Lam . ^x.p:[E -> E] |- "lam" x "." p : E;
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

fn holds(par: &Par, value: &Par) -> bool {
    if par == value {
        return true;
    }
    match par
        .exprs
        .first()
        .and_then(|expr| expr.expr_instance.as_ref())
    {
        Some(ExprInstance::EListBody(list)) => list.ps.iter().any(|element| holds(element, value)),
        _ => false,
    }
}

#[tokio::test]
async fn a_scalar_written_in_a_term_is_stored_as_the_value_rholang_makes_of_it() {
    with_runtime("written-scalar-", |runtime| async move {
        let mut seed = 1u8;
        let mut kinds = 0;
        for (sort, carrier, right, wrong, found) in CASES {
            if sort == "ByteArray" {
                continue;
            }
            kinds += 1;
            let theory = format!("Written{sort}");
            let installed = run(
                &runtime,
                &install_deploy(&theory, &grounds(sort, carrier)),
                seed,
            )
            .await;
            seed += 1;
            assert!(installed.is_empty(), "{sort}: {installed:?}");
            let written = run(&runtime, &format!("@\"written {sort}\"!({right})"), seed).await;
            seed += 1;
            assert!(written.is_empty(), "{sort}: {written:?}");
            let value = sent_on(&runtime, &format!("written {sort}"))
                .await
                .pop()
                .unwrap_or_else(|| panic!("{sort}: the written value is stored"));

            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!("new s : {theory} in {{ s!({theory}:E`(c({right}),off)`) }}"),
                seed,
            )
            .await;
            seed += 1;
            assert!(errors.is_empty(), "{sort}: {errors:?}");
            let after = terms(&runtime).await;
            let built: Vec<&Par> = after.iter().filter(|par| !before.contains(par)).collect();
            let [built] = built.as_slice() else {
                panic!("{sort}: one term is stored, got {}", built.len());
            };
            let label = label_of(built).expect("the term carries its theory");
            let expected = node(&label, "Pair", vec![
                node(&label, "C", vec![value.clone()]),
                node(&label, "Off", Vec::new()),
            ]);
            assert_eq!(
                built.encode_to_vec(),
                expected.encode_to_vec(),
                "{sort}: closed term"
            );
            assert!(is_ground_child(&label, built), "{sort}: stored ground");

            let errors = run(
                &runtime,
                &format!(
                    "new s : {theory} in {{ \
                     for (@{theory}:E`c({right})` <- s) {{ @\"hit {sort}\"!(1) }} | \
                     match {right} {{ v => s!({theory}:E`c(${{v}})`) }} }}"
                ),
                seed,
            )
            .await;
            seed += 1;
            assert!(errors.is_empty(), "{sort}: {errors:?}");
            assert_eq!(
                sent_on(&runtime, &format!("hit {sort}")).await.len(),
                1,
                "{sort}: the pattern matches the value"
            );

            let errors = run(
                &runtime,
                &format!(
                    "new s : {theory} in {{ \
                     for (@{theory}:E`(c({right}),off)` <- s) {{ @\"miss {sort}\"!(1) }} | \
                     s!({theory}:E`(off,c({right}))`) }}"
                ),
                seed,
            )
            .await;
            seed += 1;
            assert!(errors.is_empty(), "{sort}: {errors:?}");
            assert!(
                sent_on(&runtime, &format!("miss {sort}")).await.is_empty(),
                "{sort}: another term does not match"
            );

            let errors = run(
                &runtime,
                &format!("new s : {theory} in {{ s!({theory}:E`c({wrong})`) }}"),
                seed,
            )
            .await;
            seed += 1;
            assert_eq!(errors.len(), 1, "{sort} written as {wrong}: {errors:?}");
            assert!(
                errors[0].contains("does not parse"),
                "{sort} written as {wrong} ({found}): {errors:?}"
            );

            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!("new s : {theory} in {{ s!({theory}:E`lam x.(c({right}),x)`) }}"),
                seed,
            )
            .await;
            seed += 1;
            assert!(errors.is_empty(), "{sort} under a binder: {errors:?}");
            let after = terms(&runtime).await;
            let built: Vec<&Par> = after.iter().filter(|par| !before.contains(par)).collect();
            let [built] = built.as_slice() else {
                panic!(
                    "{sort} under a binder: one term is stored, got {}",
                    built.len()
                );
            };
            assert!(
                holds(built, &node(&label, "C", vec![value.clone()])),
                "{sort}: the value stands under the binder"
            );
        }
        assert_eq!(kinds, 14);
    })
    .await;
}
