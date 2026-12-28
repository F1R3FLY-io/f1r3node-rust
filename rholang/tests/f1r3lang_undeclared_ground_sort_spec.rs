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

fn mentions(sort: &str) -> String {
    format!(
        r#"
Theory Undeclared{sort}() {{
  Types {{ E; }}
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

const WRITTEN: [(&str, &str, &str); 14] = [
    ("Bool", "true", "1"),
    ("Int", "-7", "7i32"),
    ("String", "\"ab\"", "7"),
    ("Int32", "-7i32", "-7"),
    ("UInt8", "255u8", "255u16"),
    ("UInt16", "65535u16", "65535u32"),
    ("UInt32", "7u32", "7u64"),
    ("UInt64", "7u64", "7"),
    ("BigInt", "7n", "7"),
    ("BigRat", "3r", "3n"),
    ("FixedPoint", "1.50p2", "3r"),
    ("Float64", "1.5f64", "1.5f32"),
    ("Float32", "1.5f32", "1.5f64"),
    ("Uri", "`rho:id:ab`", "7"),
];

const COLLECTIONS: &str = r#"
Theory UndeclaredCollections() {
  Types { E; }
  Exports { E; }
  Terms {
    X . x:F1r3langTerm |- "x" "(" x ")" : E;
    Any . xs:List(F1r3langTerm) |- "any" "[" xs.*sep(",") "]" : E;
    Kv . m:Map(F1r3langTerm, F1r3langTerm) |- "kv" "<" m.*sep(",") ">" : E;
  }
}
"#;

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

async fn written(runtime: &RhoRuntimeImpl, expression: &str, seed: u8) -> Par {
    let channel = format!("written {seed}");
    let errors = run(runtime, &format!("@\"{channel}\"!({expression})"), seed).await;
    assert!(errors.is_empty(), "{expression}: {errors:?}");
    sent_on(runtime, &channel)
        .await
        .pop()
        .unwrap_or_else(|| panic!("{expression}: the written value is stored"))
}

async fn one_new_term(runtime: &RhoRuntimeImpl, before: &[Par], what: &str) -> Par {
    let after = terms(runtime).await;
    let mut built: Vec<Par> = after
        .into_iter()
        .filter(|par| !before.contains(par))
        .collect();
    assert_eq!(built.len(), 1, "{what}: one term is stored");
    built.remove(0)
}

#[tokio::test]
async fn a_ground_sort_that_a_theory_mentions_and_does_not_declare_takes_its_written_scalar() {
    with_runtime("undeclared-ground-sort-", |runtime| async move {
        let mut seed = 1u8;
        for (sort, right, wrong) in WRITTEN {
            let theory = format!("Undeclared{sort}");
            let term = |body: &str| {
                if right.contains('`') {
                    format!("{theory}:E```{body}```")
                } else {
                    format!("{theory}:E`{body}`")
                }
            };
            let installed = run(&runtime, &install_deploy(&theory, &mentions(sort)), seed).await;
            seed += 1;
            assert_eq!(
                installed,
                Vec::<String>::new(),
                "{sort}: the theory installs"
            );
            let value = written(&runtime, right, seed).await;
            seed += 1;

            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!(
                    "new s : {theory} in {{ s!({}) }}",
                    term(&format!("(c({right}),off)"))
                ),
                seed,
            )
            .await;
            seed += 1;
            assert_eq!(errors, Vec::<String>::new(), "{sort}: a closed term");
            let built = one_new_term(&runtime, &before, sort).await;
            let label = label_of(&built).expect("the term carries its theory");
            let expected = node(&label, "Pair", vec![
                node(&label, "C", vec![value.clone()]),
                node(&label, "Off", Vec::new()),
            ]);
            assert_eq!(
                built.encode_to_vec(),
                expected.encode_to_vec(),
                "{sort}: closed term"
            );
            assert!(is_ground_child(&label, &built), "{sort}: stored ground");

            let errors = run(
                &runtime,
                &format!(
                    "new s : {theory} in {{ \
                     for (@{} <- s) {{ @\"hit {sort}\"!(1) }} | \
                     match {right} {{ v => s!({theory}:E`c(${{v}})`) }} }}",
                    term(&format!("c({right})"))
                ),
                seed,
            )
            .await;
            seed += 1;
            assert_eq!(errors, Vec::<String>::new(), "{sort}: a pattern and a hole");
            assert_eq!(
                sent_on(&runtime, &format!("hit {sort}")).await.len(),
                1,
                "{sort}: the pattern matches the value"
            );

            let errors = run(
                &runtime,
                &format!(
                    "new s : {theory} in {{ \
                     for (@{} <- s) {{ @\"miss {sort}\"!(1) }} | \
                     s!({}) }}",
                    term(&format!("(c({right}),off)")),
                    term(&format!("(off,c({right}))"))
                ),
                seed,
            )
            .await;
            seed += 1;
            assert_eq!(errors, Vec::<String>::new(), "{sort}: another term");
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
                "{sort} written as {wrong}: {errors:?}"
            );

            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!(
                    "new s : {theory} in {{ s!({}) }}",
                    term(&format!("lam x.(c({right}),x)"))
                ),
                seed,
            )
            .await;
            seed += 1;
            assert_eq!(errors, Vec::<String>::new(), "{sort}: under a binder");
            let built = one_new_term(&runtime, &before, sort).await;
            assert!(
                holds(&built, &node(&label, "C", vec![value.clone()])),
                "{sort}: the value stands under the binder"
            );
        }
    })
    .await;
}

#[tokio::test]
async fn a_uri_written_in_a_backtick_template_ends_the_template_and_is_refused_by_rholangs_parser()
{
    with_runtime("undeclared-ground-sort-", |runtime| async move {
        let theory = "UndeclaredUri";
        let installed = run(&runtime, &install_deploy(theory, &mentions("Uri")), 1).await;
        assert_eq!(installed, Vec::<String>::new(), "the theory installs");
        let source = format!("new s : {theory} in {{ s!({theory}:E`c(`rho:id:ab`)`) }}");
        let outcome = runtime
            .evaluate(
                &source,
                Cost::create(i64::MAX, "undeclared ground sort".to_string()),
                HashMap::new(),
                Blake2b512Random::create_from_bytes(&[2; 32]),
            )
            .await;
        let refusal = match outcome {
            Ok(result) => format!("{:?}", result.errors),
            Err(error) => format!("{error:?}"),
        };
        assert!(refusal.contains("Parse failed: SyntaxError"), "{refusal}");
        assert!(refusal.contains("flt_open_backtick"), "{refusal}");
    })
    .await;
}

#[tokio::test]
async fn a_byte_array_sort_mentioned_and_not_declared_takes_its_value_through_a_hole() {
    with_runtime("undeclared-ground-sort-", |runtime| async move {
        let theory = "UndeclaredByteArray";
        let installed = run(&runtime, &install_deploy(theory, &mentions("ByteArray")), 1).await;
        assert_eq!(installed, Vec::<String>::new(), "the theory installs");
        let value = written(&runtime, "\"00ff10\".hexToBytes()", 2).await;

        let before = terms(&runtime).await;
        let errors = run(
            &runtime,
            &format!(
                "new s : {theory} in {{ match \"00ff10\".hexToBytes() {{ v => s!({theory}:E`(c(${{v}}),off)`) }} }}"
            ),
            3,
        )
        .await;
        assert_eq!(errors, Vec::<String>::new(), "a value through a hole");
        let built = one_new_term(&runtime, &before, "ByteArray").await;
        let label = label_of(&built).expect("the term carries its theory");
        let expected = node(
            &label,
            "Pair",
            vec![node(&label, "C", vec![value]), node(&label, "Off", Vec::new())],
        );
        assert_eq!(built.encode_to_vec(), expected.encode_to_vec());
        assert!(is_ground_child(&label, &built));

        let before = terms(&runtime).await;
        let errors = run(
            &runtime,
            &format!("new s : {theory} in {{ match \"00ff10\" {{ v => s!({theory}:E`c(${{v}})`) }} }}"),
            4,
        )
        .await;
        assert_eq!(errors.len(), 1, "{errors:?}");
        assert!(
            errors[0].contains("a hole of the scalar kind ByteArray was given a value of the kind String"),
            "{errors:?}"
        );
        assert_eq!(terms(&runtime).await, before, "nothing is stored");
    })
    .await;
}

const WRITTEN_COLLECTIONS: [(&str, &str, &str); 6] = [
    ("x([1, 2])", "X", "[1, 2]"),
    ("x(Set(2, 1))", "X", "Set(1, 2)"),
    ("x({\"a\": 1})", "X", "{\"a\": 1}"),
    ("x((1, 2))", "X", "(1, 2)"),
    ("any[1, \"a\"]", "Any", "[1, \"a\"]"),
    ("kv<\"b\": 1, \"a\": 2>", "Kv", "{\"a\": 2, \"b\": 1}"),
];

#[tokio::test]
async fn the_element_sort_and_the_collections_over_it_are_used_by_a_theory_that_declares_neither() {
    with_runtime("undeclared-ground-sort-", |runtime| async move {
        let theory = "UndeclaredCollections";
        let installed = run(&runtime, &install_deploy(theory, COLLECTIONS), 1).await;
        assert_eq!(installed, Vec::<String>::new(), "the theory installs");
        let mut seed = 2u8;
        for (term, constructor, expression) in WRITTEN_COLLECTIONS {
            let value = written(&runtime, expression, seed).await;
            seed += 1;
            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!("new s : {theory} in {{ s!({theory}:E`{term}`) }}"),
                seed,
            )
            .await;
            seed += 1;
            assert_eq!(errors, Vec::<String>::new(), "{term}");
            let built = one_new_term(&runtime, &before, term).await;
            let label = label_of(&built).expect("the term carries its theory");
            let expected = node(&label, constructor, vec![value]);
            assert_eq!(built.encode_to_vec(), expected.encode_to_vec(), "{term}");
            assert!(is_ground_child(&label, &built), "{term}: stored ground");
        }
    })
    .await;
}
