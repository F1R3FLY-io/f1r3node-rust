use std::collections::BTreeMap;

use mettail_dovetail_runtime::{
    SemanticNormalizationStepReceiptV1, SemanticPremiseReceipt, SemanticTransitionReceipt,
};
use mettail_grammar_core::TheoryRuleProgramId;
use mettail_rholang_codegen::ReflectedCodecBudget;
use mettail_rholang_runtime::guard_discharge::LoweringOptions;
use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
use mettail_rholang_runtime::semantic_wire::{decode_receipt_v1, decode_step_results_v1};
use mettail_rholang_runtime::EmptyRegistrySnapshot;
use models::rhoapi::expr::ExprInstance;

use super::*;
use crate::rust::runtime::f1r3lang::{inline_language_install_policy, F1r3langComposition};

const APPLICATION: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/rewrite_graph_slice.rho"
));

enum Reply {
    Proven(Vec<(Par, SemanticTransitionReceipt)>),
    Refuted { domain: i64, code: i64 },
}

fn expression(value: &Par) -> &ExprInstance {
    assert_eq!(value.exprs.len(), 1, "expected one expression");
    value.exprs[0]
        .expr_instance
        .as_ref()
        .expect("an expression has an instance")
}

fn list(value: &Par) -> &[Par] {
    match expression(value) {
        ExprInstance::EListBody(list) => &list.ps,
        other => panic!("expected a list, got {other:?}"),
    }
}

fn text(value: &Par) -> &str {
    match expression(value) {
        ExprInstance::GString(text) => text,
        other => panic!("expected a string, got {other:?}"),
    }
}

fn integer(value: &Par) -> i64 {
    match expression(value) {
        ExprInstance::GInt(integer) => *integer,
        other => panic!("expected an integer, got {other:?}"),
    }
}

fn receipt(value: &Par) -> SemanticTransitionReceipt {
    let mut work = 0_u64;
    let mut cancel = || false;
    let mut budget = ReflectedCodecBudget::new(&mut work, 1_000_000, 1_000_000, &mut cancel);
    decode_receipt_v1(value, &mut budget).expect("a reply carries a well-formed v1 receipt")
}

fn reply(value: &Par) -> Reply {
    let [version, status, body, _usage] = list(value) else {
        panic!("a reduce reply is [version, status, body, usage]")
    };
    assert_eq!(integer(version), 1, "reply wire version");
    match integer(status) {
        0 => {
            let results = list(body);
            let mut proven = Vec::with_capacity(results.len());
            for result in results {
                let [term, transition] = list(result) else {
                    panic!("a result is [term, receipt]")
                };
                proven.push((term.clone(), receipt(transition)));
            }
            Reply::Proven(proven)
        }
        1 => {
            let [domain, code] = list(body) else {
                panic!("a refuted body is [domain, code]")
            };
            Reply::Refuted {
                domain: integer(domain),
                code: integer(code),
            }
        }
        other => panic!("reply status {other} is neither proven nor refuted"),
    }
}

fn step_reply(value: &Par) -> Vec<(Par, SemanticNormalizationStepReceiptV1)> {
    let [version, status, body, _usage] = list(value) else {
        panic!("a step reply is [version, status, body, usage]")
    };
    assert_eq!(integer(version), 1, "reply wire version");
    assert_eq!(integer(status), 0, "a graph step roster is proven");
    let mut work = 0_u64;
    let mut cancel = || false;
    let mut budget = ReflectedCodecBudget::new(&mut work, 1_000_000, 1_000_000, &mut cancel);
    decode_step_results_v1(body, &mut budget)
        .expect("a proven step body is a list of [term, step receipt] pairs")
        .into_iter()
        .map(|result| (result.term.clone(), result.receipt))
        .collect()
}

async fn graph_service() -> ReplGrpcServiceImpl {
    let mut composition = F1r3langComposition::new(
        Arc::new(EmptyRegistrySnapshot),
        inline_language_install_policy(),
        RholangPreparationPolicy {
            max_source_bytes: 32_768,
            max_import_entries: 16,
            max_import_nodes: 4096,
            max_import_payload_bytes: 65_536,
            lowering: LoweringOptions::NO_DISCHARGE,
        },
        100_000_000,
    )
    .expect("public rewrite graph composition");
    let mut stores = InMemoryStoreManager::new();
    let runtime = create_runtime_from_kv_store_for_epoch(
        EventCodecEpoch::CostV2,
        stores.eval_stores().await.expect("public evaluation store"),
        Arc::new(HashMap::new()),
        false,
        &mut composition.definitions,
        Arc::new(Box::new(composition.evaluation.matcher.clone())),
        ExternalServices::noop(),
    )
    .await
    .expect("public rewrite graph runtime");
    assert!(composition
        .evaluation
        .lookahead
        .bind_standalone_host(runtime.cost().clone()));
    ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation)
}

async fn labelled_outputs(service: &ReplGrpcServiceImpl) -> BTreeMap<String, Par> {
    let data = public_values(service, "OUT").await;
    let mut labelled = BTreeMap::new();
    for datum in &data {
        let [label, value] = list(datum) else {
            panic!("an OUT datum is [label, value]")
        };
        let label = text(label).to_owned();
        assert!(
            labelled.insert(label.clone(), value.clone()).is_none(),
            "duplicate OUT label {label}"
        );
    }
    labelled
}

async fn application_outputs() -> BTreeMap<String, Par> {
    let service = graph_service().await;
    let response = public_eval(&service, APPLICATION).await;
    assert!(!response.output.contains("Error"), "{}", response.output);
    labelled_outputs(&service).await
}

fn transition_premise(
    premises: &[SemanticPremiseReceipt],
) -> (TheoryRuleProgramId, TheoryRuleProgramId) {
    let [SemanticPremiseReceipt::Transition {
        rule,
        premise: 0,
        child_rule,
    }] = premises
    else {
        panic!("a family step has exactly one transition premise: {premises:?}")
    };
    (*rule, *child_rule)
}

#[tokio::test]
async fn named_rewrite_graph_family_action_uses_public_route() {
    let labelled = application_outputs().await;
    assert_eq!(labelled.keys().map(String::as_str).collect::<Vec<_>>(), [
        "construct app(0,z)",
        "construct app(mark(0),z)",
        "construct app(mark(mark(0)),z)",
        "fst app(mark(0),z)",
        "step R app(mark(0),z)",
        "step R app(mark(mark(0)),z)",
        "unnamed-lift app(mark(0),z)",
        "unnamed-lift app(mark(mark(0)),z)",
    ]);

    let Reply::Proven(lifted) = reply(&labelled["fst app(mark(0),z)"]) else {
        panic!("the family action fst is proven on app(mark(0),z)")
    };
    assert_eq!(lifted.len(), 2, "First and Second each give one step of R");
    let first = &lifted[0].1;
    let mut children = Vec::with_capacity(lifted.len());
    for (term, receipt) in &lifted {
        assert_eq!(term, &labelled["construct app(0,z)"]);
        assert_eq!(receipt.action, first.action);
        assert_eq!(receipt.rule, first.rule);
        assert_eq!(receipt.language_fingerprint, first.language_fingerprint);
        let (rule, child) = transition_premise(&receipt.premises);
        assert_eq!(rule, receipt.rule);
        children.push(child);
    }
    children.sort_unstable();
    children.dedup();
    assert_eq!(
        children.len(),
        2,
        "the two steps come from distinct graph members"
    );

    match reply(&labelled["unnamed-lift app(mark(0),z)"]) {
        Reply::Refuted { domain, code } => assert_eq!((domain, code), (3, 2)),
        Reply::Proven(results) => {
            panic!("a graph member stepped the unnamed relation: {results:?}")
        }
    }

    let Reply::Proven(control) = reply(&labelled["unnamed-lift app(mark(mark(0)),z)"]) else {
        panic!("the unnamed control is proven on app(mark(mark(0)),z)")
    };
    let [(term, receipt)] = control.as_slice() else {
        panic!("Peel is the one unnamed step of mark(mark(0))")
    };
    assert_eq!(term, &labelled["construct app(mark(0),z)"]);
    assert_eq!(receipt.language_fingerprint, first.language_fingerprint);
    assert_ne!(receipt.action, first.action);
    assert_ne!(receipt.rule, first.rule);
    let (rule, child) = transition_premise(&receipt.premises);
    assert_eq!(rule, receipt.rule);
    assert!(
        !children.contains(&child),
        "Peel is not a member of the graph R"
    );
}

#[tokio::test]
async fn named_rewrite_graph_step_uses_public_route() {
    let labelled = application_outputs().await;
    let Reply::Proven(lifted) = reply(&labelled["fst app(mark(0),z)"]) else {
        panic!("the family action fst is proven on app(mark(0),z)")
    };
    let mut from_action = Vec::with_capacity(lifted.len());
    let mut members = Vec::with_capacity(lifted.len());
    for (_, receipt) in &lifted {
        from_action.push((
            receipt.rule,
            &receipt.premises,
            &receipt.input,
            &receipt.output,
        ));
        members.push(transition_premise(&receipt.premises));
    }

    let step = step_reply(&labelled["step R app(mark(0),z)"]);
    let mut from_step = Vec::with_capacity(step.len());
    for (term, receipt) in &step {
        assert_eq!(term, &labelled["construct app(0,z)"]);
        from_step.push((
            receipt.rule,
            &receipt.premises,
            &receipt.before,
            &receipt.after,
        ));
    }
    from_action.sort_unstable();
    from_step.sort_unstable();
    assert_eq!(
        from_step, from_action,
        "the step of R and the family action fst prove the same steps"
    );

    let Reply::Proven(control) = reply(&labelled["unnamed-lift app(mark(mark(0)),z)"]) else {
        panic!("the unnamed control is proven on app(mark(mark(0)),z)")
    };
    let [(_, peel)] = control.as_slice() else {
        panic!("Peel is the one unnamed step of mark(mark(0))")
    };
    let (_, peel_rule) = transition_premise(&peel.premises);
    let control_step = step_reply(&labelled["step R app(mark(mark(0)),z)"]);
    let mut lifted_members = Vec::with_capacity(control_step.len());
    for (term, receipt) in &control_step {
        assert_eq!(term, &labelled["construct app(mark(0),z)"]);
        let premise = transition_premise(&receipt.premises);
        assert_eq!(premise.0, receipt.rule);
        assert_ne!(premise.1, peel_rule, "Peel is not a member of the graph R");
        lifted_members.push(premise);
    }
    members.sort_unstable();
    lifted_members.sort_unstable();
    assert_eq!(
        lifted_members, members,
        "the step of R lifts each member of R once on the control"
    );
}
