#![cfg(feature = "f1r3lang-ddl")]

use std::collections::HashMap;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use mettail_rholang_codegen::{ground_marker_tag_par, parse_reflected_tag};
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::g_unforgeable::UnfInstance;
use models::rhoapi::Par;
use models::rust::utils::new_send_par;
use prost::Message;
use rholang::rust::interpreter::accounting::costs::Cost;
use rholang::rust::interpreter::env::Env;
use rholang::rust::interpreter::f1r3lang_ground::{
    collections_final, node, LIST_LABEL, MAP_ENTRY_LABEL, MAP_LABEL, SET_LABEL,
};
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};
use rholang::rust::interpreter::test_utils::resources::with_runtime;

const SETS: &str = r#"
Theory Sets() {
  Types { E; }
  Exports { E; }
  Terms {
    Unit . |- "u" : E;
    Vee . |- "v" : E;
    Wrap . e:E |- "w" "(" e ")" : E;
    Some . es:Set(E) |- "{" es.*sep(",") "}" : E;
    Rows . es:List(E) |- "[" es.*sep(",") "]" : E;
    Pairs . m:Map(E, E) |- "<" m.*sep(",") ">" : E;
  }
}
"#;

async fn run(runtime: &RhoRuntimeImpl, source: &str, seed: u8) -> Vec<String> {
    runtime
        .evaluate(
            source,
            Cost::create(i64::MAX, "hole in a set".to_string()),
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

async fn waiting(runtime: &RhoRuntimeImpl) -> (Par, String) {
    let changes = runtime.get_hot_changes().await;
    changes
        .iter()
        .find_map(|(channels, row)| {
            let waiting = row.wks.first()?;
            let pattern = waiting.patterns.first()?.patterns.first()?;
            theory_label_in(pattern).map(|label| (channels[0].clone(), label))
        })
        .expect("the receive waits on the typed channel")
}

async fn built_by_sending(
    runtime: &RhoRuntimeImpl,
    channel: Par,
    label: &str,
    sent: Par,
) -> Vec<Par> {
    let before = stored_under(runtime, label).await;
    runtime
        .inj(
            new_send_par(
                channel,
                vec![sent],
                false,
                Vec::new(),
                false,
                Vec::new(),
                false,
            ),
            Env::new(),
            Blake2b512Random::create_from_bytes(&[20; 32]),
        )
        .await
        .expect("the send runs");
    stored_under(runtime, label)
        .await
        .into_iter()
        .filter(|par| !before.contains(par))
        .collect()
}

fn unit(label: &str) -> Par { node(label, "Unit", Vec::new()) }

fn vee(label: &str) -> Par { node(label, "Vee", Vec::new()) }

fn some(label: &str, elements: Vec<Par>) -> Par {
    collections_final(
        label,
        node(label, "Some", vec![node(label, SET_LABEL, elements)]),
    )
}

#[tokio::test]
async fn a_term_built_with_a_hole_inside_a_set_is_the_set_with_the_value_and_is_marked_ground() {
    with_runtime("hole-in-a-set-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Sets", SETS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Sets, out : Sets in { \
             for (@Sets:E`w(${x})` <- s) { out!(Sets:E`{${x},v}`) } }",
            2,
        )
        .await;
        assert_eq!(errors, Vec::<String>::new());
        let (channel, label) = waiting(&runtime).await;
        let sent = node(&label, "Wrap", vec![unit(&label)]);
        let built = built_by_sending(&runtime, channel, &label, sent).await;
        let expected = some(&label, vec![unit(&label), vee(&label)]);
        assert_eq!(
            match expected.exprs[0].expr_instance.as_ref() {
                Some(ExprInstance::EListBody(list)) => list.ps[1].clone(),
                _ => unreachable!(),
            },
            ground_marker_tag_par(&label, true)
        );
        assert_eq!(built, vec![expected]);
    })
    .await;
}

#[tokio::test]
async fn a_receive_pattern_with_a_hole_inside_a_set_binds_the_hole_when_the_receive_is_under_another(
) {
    with_runtime("hole-in-a-set-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Sets", SETS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Sets, out : Sets in { \
             @\"go\"!(0) | for (@y <- @\"go\") { \
             for (@Sets:E`{${x},v}` <- s) { out!(Sets:E`w(${x})`) } } }",
            2,
        )
        .await;
        assert_eq!(errors, Vec::<String>::new());
        let (channel, label) = waiting(&runtime).await;
        let sent = some(&label, vec![unit(&label), vee(&label)]);
        let built = built_by_sending(&runtime, channel, &label, sent).await;
        assert_eq!(built, vec![node(&label, "Wrap", vec![unit(&label)])]);
    })
    .await;
}

#[tokio::test]
async fn a_receive_pattern_with_a_hole_inside_a_set_binds_the_hole_at_the_top_level() {
    with_runtime("hole-in-a-set-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Sets", SETS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Sets, out : Sets in { \
             for (@Sets:E`{${x},v}` <- s) { out!(Sets:E`w(${x})`) } }",
            2,
        )
        .await;
        assert_eq!(errors, Vec::<String>::new());
        let (channel, label) = waiting(&runtime).await;
        let sent = some(&label, vec![unit(&label), vee(&label)]);
        let built = built_by_sending(&runtime, channel, &label, sent).await;
        assert_eq!(built, vec![node(&label, "Wrap", vec![unit(&label)])]);
    })
    .await;
}

fn rows(label: &str, elements: Vec<Par>) -> Par {
    collections_final(
        label,
        node(label, "Rows", vec![node(label, LIST_LABEL, elements)]),
    )
}

#[tokio::test]
async fn control_a_hole_inside_a_list_is_built_and_is_matched_under_another_receive() {
    with_runtime("hole-in-a-list-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Sets", SETS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Sets, out : Sets in { \
             @\"go\"!(0) | for (@y <- @\"go\") { \
             for (@Sets:E`[${x},v]` <- s) { out!(Sets:E`[v,${x},${x}]`) } } }",
            2,
        )
        .await;
        assert_eq!(errors, Vec::<String>::new());
        let (channel, label) = waiting(&runtime).await;
        let sent = rows(&label, vec![unit(&label), vee(&label)]);
        let built = built_by_sending(&runtime, channel, &label, sent).await;
        let expected = rows(&label, vec![vee(&label), unit(&label), unit(&label)]);
        assert_eq!(built, vec![expected.clone()]);
        assert_eq!(
            match expected.exprs[0].expr_instance.as_ref() {
                Some(ExprInstance::EListBody(list)) => list.ps[1].clone(),
                _ => unreachable!(),
            },
            ground_marker_tag_par(&label, true)
        );
    })
    .await;
}

fn pairs(label: &str, entries: Vec<(Par, Par)>) -> Par {
    let entries = entries
        .into_iter()
        .map(|(key, value)| node(label, MAP_ENTRY_LABEL, vec![key, value]))
        .collect();
    collections_final(
        label,
        node(label, "Pairs", vec![node(label, MAP_LABEL, entries)]),
    )
}

fn marker_of(par: &Par) -> Par {
    match par.exprs[0].expr_instance.as_ref() {
        Some(ExprInstance::EListBody(list)) => list.ps[1].clone(),
        _ => unreachable!(),
    }
}

#[tokio::test]
async fn a_hole_as_a_map_key_in_a_pattern_binds_the_key_and_a_map_is_built_with_holes() {
    with_runtime("hole-in-a-map-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Sets", SETS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Sets, out : Sets in { \
             @\"go\"!(0) | for (@y <- @\"go\") { \
             for (@Sets:E`<${k}: v>` <- s) { out!(Sets:E`<${k}: ${k}, v: w(${k})>`) } } }",
            2,
        )
        .await;
        assert_eq!(errors, Vec::<String>::new());
        let (channel, label) = waiting(&runtime).await;
        let sent = pairs(&label, vec![(unit(&label), vee(&label))]);
        let built = built_by_sending(&runtime, channel, &label, sent).await;
        let expected = pairs(&label, vec![
            (unit(&label), unit(&label)),
            (vee(&label), node(&label, "Wrap", vec![unit(&label)])),
        ]);
        assert_eq!(marker_of(&expected), ground_marker_tag_par(&label, true));
        assert_eq!(built, vec![expected]);
    })
    .await;
}

#[tokio::test]
async fn a_map_pattern_with_a_hole_as_its_key_does_not_match_a_map_with_another_value() {
    with_runtime("hole-in-a-map-", |runtime| async move {
        assert!(run(&runtime, &install_deploy("Sets", SETS), 1)
            .await
            .is_empty());
        let errors = run(
            &runtime,
            "new s : Sets, out : Sets in { \
             for (@Sets:E`<${k}: v>` <- s) { out!(Sets:E`w(${k})`) } }",
            2,
        )
        .await;
        assert_eq!(errors, Vec::<String>::new());
        let (channel, label) = waiting(&runtime).await;
        let sent = pairs(&label, vec![(unit(&label), unit(&label))]);
        let built = built_by_sending(&runtime, channel, &label, sent.clone()).await;
        assert_eq!(
            built,
            vec![sent],
            "the receive does not fire; the sent term stays"
        );
    })
    .await;
}
