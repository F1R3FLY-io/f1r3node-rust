use std::collections::BTreeMap;

use mettail_dovetail_runtime::{SemanticPremiseReceipt, SemanticTransitionReceipt};
use mettail_grammar_core::TheoryRuleProgramId;
use mettail_rholang_codegen::ReflectedCodecBudget;
use mettail_rholang_runtime::guard_discharge::LoweringOptions;
use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
use mettail_rholang_runtime::semantic_wire::decode_receipt_v1;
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

fn transition_premise(
    receipt: &SemanticTransitionReceipt,
) -> (TheoryRuleProgramId, TheoryRuleProgramId) {
    let [SemanticPremiseReceipt::Transition {
        rule,
        premise: 0,
        child_rule,
    }] = receipt.premises.as_slice()
    else {
        panic!(
            "a family step has exactly one transition premise: {:?}",
            receipt.premises
        )
    };
    (*rule, *child_rule)
}

#[tokio::test]
async fn named_rewrite_graph_family_action_uses_public_route() {
    let service = graph_service().await;
    let response = public_eval(&service, APPLICATION).await;
    assert!(!response.output.contains("Error"), "{}", response.output);
    let labelled = labelled_outputs(&service).await;
    assert_eq!(labelled.keys().map(String::as_str).collect::<Vec<_>>(), [
        "construct app(0,z)",
        "construct app(mark(0),z)",
        "construct app(mark(mark(0)),z)",
        "fst app(mark(0),z)",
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
        let (rule, child) = transition_premise(receipt);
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
    let (rule, child) = transition_premise(receipt);
    assert_eq!(rule, receipt.rule);
    assert!(
        !children.contains(&child),
        "Peel is not a member of the graph R"
    );
}
