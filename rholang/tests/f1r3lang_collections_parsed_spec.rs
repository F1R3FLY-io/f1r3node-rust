#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_rholang_codegen::parse_reflected_tag;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::Par;
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::f1r3lang_ground::{
    collections_final, is_ground_child, node, LIST_LABEL, SET_LABEL,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const COLLS: &str = r#"
Theory Colls() {
  Types { E; }
  Exports { E; }
  Terms {
    Z . |- "z" : E;
    W . |- "w" : E;
    X . x:F1r3langTerm |- "x" "(" x ")" : E;
    L . xs:List(E) |- "[" xs.*sep(",") "]" : E;
    S . xs:Set(E) |- "{" xs.*sep(",") "}" : E;
    M . m:Map(String, Int) |- "<" m.*sep(",") ">" : E;
    Any . xs:List(F1r3langTerm) |- "any" "[" xs.*sep(",") "]" : E;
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

async fn rholang_value(runtime: &RhoRuntimeImpl, expression: &str, seed: u8) -> Par {
    let channel = format!("value {seed}");
    let errors = run(runtime, &format!("@\"{channel}\"!({expression})"), seed).await;
    assert!(errors.is_empty(), "{expression}: {errors:?}");
    sent_on(runtime, &channel)
        .await
        .pop()
        .unwrap_or_else(|| panic!("{expression}: the value is stored"))
}

async fn stored_term_of(
    runtime: &RhoRuntimeImpl,
    term: &str,
    seed: u8,
) -> Result<Par, Vec<String>> {
    let before = terms(runtime).await;
    let errors = run(
        runtime,
        &format!("new s : Colls in {{ s!(Colls:E`{term}`) }}"),
        seed,
    )
    .await;
    if !errors.is_empty() {
        return Err(errors);
    }
    let after = terms(runtime).await;
    let mut built: Vec<Par> = after
        .into_iter()
        .filter(|par| !before.contains(par))
        .collect();
    assert_eq!(built.len(), 1, "{term}: one new term is stored");
    Ok(built.remove(0))
}

const AT_THE_ELEMENT_SORT: [(&str, &str, &str); 14] = [
    ("x((1,))", "X", "(1,)"),
    ("x((1, 2))", "X", "(1, 2)"),
    ("x((1, 2, 3))", "X", "(1, 2, 3)"),
    ("x((3, 4,))", "X", "(3, 4)"),
    ("x([1, 2])", "X", "[1, 2]"),
    ("x([])", "X", "[]"),
    ("x([[1], (2, \"a\")])", "X", "[[1], (2, \"a\")]"),
    (
        "x(([7i32], [1.5f64, true]))",
        "X",
        "([7i32], [1.5f64, true])",
    ),
    ("x(7i32)", "X", "7i32"),
    ("x(true)", "X", "true"),
    ("x(\"ab\")", "X", "\"ab\""),
    ("x(1.50p2)", "X", "1.50p2"),
    ("any[1, \"a\", (1, 2)]", "Any", "[1, \"a\", (1, 2)]"),
    ("any[]", "Any", "[]"),
];

#[tokio::test]
async fn a_collection_written_at_the_element_sort_is_stored_as_rholang_stores_the_same_value() {
    with_runtime("collections-parsed-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Colls", COLLS), 1)
            .await
            .is_empty());
        let mut seed = 2u8;
        for (term, constructor, expression) in AT_THE_ELEMENT_SORT {
            let value = rholang_value(&runtime, expression, seed).await;
            seed += 1;
            let stored = stored_term_of(&runtime, term, seed)
                .await
                .unwrap_or_else(|errors| panic!("{term}: {errors:?}"));
            seed += 1;
            let label = label_of(&stored).expect("the term carries its theory");
            let expected = node(&label, constructor, vec![value]);
            assert_eq!(stored.encode_to_vec(), expected.encode_to_vec(), "{term}");
            assert!(is_ground_child(&label, &stored), "{term}: stored ground");
        }
    })
    .await;
}

#[tokio::test]
async fn a_collection_field_of_the_theory_is_stored_as_the_rho_collection_of_its_terms() {
    with_runtime("collections-parsed-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Colls", COLLS), 1)
            .await
            .is_empty());
        let list = stored_term_of(&runtime, "[z, w, z]", 2)
            .await
            .expect("the list is stored");
        let label = label_of(&list).expect("the term carries its theory");
        let z = node(&label, "Z", Vec::new());
        let w = node(&label, "W", Vec::new());
        let rows = collections_final(
            &label,
            node(&label, "L", vec![node(&label, LIST_LABEL, vec![
                z.clone(),
                w.clone(),
                z.clone(),
            ])]),
        );
        assert_eq!(list, rows);
        assert!(is_ground_child(&label, &list));

        let set = stored_term_of(&runtime, "{w, z, w}", 3)
            .await
            .expect("the set is stored");
        let expected = collections_final(
            &label,
            node(&label, "S", vec![node(&label, SET_LABEL, vec![
                z.clone(),
                w.clone(),
            ])]),
        );
        assert_eq!(set, expected);
        assert!(is_ground_child(&label, &set));
        let before = terms(&runtime).await;
        assert!(run(&runtime, "new s : Colls in { s!(Colls:E`{z, w}`) }", 4)
            .await
            .is_empty());
        assert_eq!(
            terms(&runtime).await,
            before,
            "the same set in another order is the same term"
        );
    })
    .await;
}

#[tokio::test]
async fn a_term_of_the_theory_is_not_written_at_the_element_sort() {
    with_runtime("collections-parsed-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Colls", COLLS), 1)
            .await
            .is_empty());
        for term in ["x(z)", "x([z])", "any[1, z]"] {
            let errors = stored_term_of(&runtime, term, 2).await.expect_err(term);
            assert!(errors[0].contains("does not parse"), "{term}: {errors:?}");
        }
    })
    .await;
}

const SETS_AND_MAPS: [(&str, &str, &str); 9] = [
    ("x(Set(2, 1))", "X", "Set(1, 2)"),
    ("x(Set(2, 1, 2))", "X", "Set(1, 2)"),
    ("x(Set())", "X", "Set()"),
    ("x({\"b\": 1, \"a\": 2})", "X", "{\"a\": 2, \"b\": 1}"),
    ("x({\"a\": 1, \"a\": 2})", "X", "{\"a\": 1}"),
    ("x({})", "X", "{}"),
    ("x([Set(1), {1: (2,)}])", "X", "[Set(1), {1: (2,)}]"),
    ("<\"b\": 1, \"a\": 2>", "M", "{\"a\": 2, \"b\": 1}"),
    ("<\"a\": 1, \"a\": 2>", "M", "{\"a\": 1}"),
];

#[tokio::test]
async fn a_set_and_a_map_with_written_scalars_are_stored_as_rholang_stores_the_same_value() {
    with_runtime("collections-parsed-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Colls", COLLS), 1)
            .await
            .is_empty());
        let mut seed = 2u8;
        let mut seen: Vec<Vec<u8>> = Vec::new();
        for (term, constructor, expression) in SETS_AND_MAPS {
            let value = rholang_value(&runtime, expression, seed).await;
            seed += 1;
            let before = terms(&runtime).await;
            let errors = run(
                &runtime,
                &format!("new s : Colls in {{ s!(Colls:E`{term}`) }}"),
                seed,
            )
            .await;
            seed += 1;
            assert!(errors.is_empty(), "{term}: {errors:?}");
            let after = terms(&runtime).await;
            let label = label_of(&after[0]).expect("the term carries its theory");
            let expected = node(&label, constructor, vec![value]);
            let bytes = expected.encode_to_vec();
            assert!(
                after.iter().any(|par| par.encode_to_vec() == bytes),
                "{term}: the stored term is the node over rholang's value"
            );
            let new = after.iter().filter(|par| !before.contains(par)).count();
            assert_eq!(
                new,
                usize::from(!seen.contains(&bytes)),
                "{term}: one term, or one seen before"
            );
            seen.push(bytes);
            assert!(is_ground_child(&label, &expected), "{term}: stored ground");
        }
    })
    .await;
}
