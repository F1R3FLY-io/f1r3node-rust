use mettail_rholang_runtime::guard_discharge::LoweringOptions;
use mettail_rholang_runtime::lookahead::SPEC_ERR_CHANNEL;
use mettail_rholang_runtime::observation::render_par_text;
use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
use mettail_rholang_runtime::EmptyRegistrySnapshot;
use models::rhoapi::expr::ExprInstance;

use super::*;
use crate::rust::runtime::f1r3lang::{inline_language_install_policy, F1r3langComposition};

const REGEX: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt.rho"
));

const TERM: &str = "nullableCore(nDone(yes))";

async fn activation_service() -> ReplGrpcServiceImpl {
    let mut composition = F1r3langComposition::new(
        Arc::new(EmptyRegistrySnapshot),
        inline_language_install_policy(),
        RholangPreparationPolicy {
            max_source_bytes: 1_000_000,
            max_import_entries: 16,
            max_import_nodes: 4096,
            max_import_payload_bytes: 65_536,
            lowering: LoweringOptions::NO_DISCHARGE,
        },
        100_000_000,
    )
    .expect("public activation composition");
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
    .expect("public activation runtime");
    assert!(composition
        .evaluation
        .lookahead
        .bind_standalone_host(runtime.cost().clone()));
    ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation)
}

struct Outcome {
    success: Vec<Vec<Par>>,
    failure: Vec<Vec<Par>>,
    errors: Vec<String>,
}

async fn lookahead(subject: &str, bound: &str) -> Outcome {
    let service = activation_service().await;
    let source = format!(
        r#"new install(`rho:mettail:install`) in {{
          new loaded, handles, reply in {{
            install!({regex}, *loaded) |
            for (@installed <- loaded) {{
              handles!(installed.get("ok").get("exports_by_name").get("Regex"))
            }} |
            for (regex <- handles) {{
              reply!({subject})[{bound}] |
              for (@success, @failure <- reply) {{
                @"activation.success"!(success) |
                @"activation.failure"!(failure)
              }}
            }}
          }}
        }}"#,
        regex = REGEX,
    );
    let response = public_eval(&service, &source).await;
    assert!(
        !response.output.contains("Errors received"),
        "{}",
        response.output
    );
    Outcome {
        success: traces(&public_values(&service, "activation.success").await),
        failure: traces(&public_values(&service, "activation.failure").await),
        errors: public_values(&service, SPEC_ERR_CHANNEL)
            .await
            .iter()
            .map(render_par_text)
            .collect(),
    }
}

fn traces(values: &[Par]) -> Vec<Vec<Par>> {
    let set = trace_set(values);
    let mut found = Vec::with_capacity(set.len());
    let mut key = Vec::new();
    while let Some(next) = set.next_value_key(&key) {
        let trace = set.leaf_at_encoded_key(&next).expect("trace member");
        found.push(trace_states(&trace).to_vec());
        key = next;
    }
    found
}

fn slot_count(configuration: &Par) -> usize {
    configuration
        .exprs
        .iter()
        .filter(|expr| matches!(expr.expr_instance, Some(ExprInstance::EListBody(_))))
        .count()
}

#[tokio::test]
async fn public_lookahead_activates_latent_flt_after_one_step() {
    let outcome = lookahead(
        &format!(r#"for (_ <- @"step") {{ regex:Computation`{TERM}` }} | @"step"!(0)"#),
        "1",
    )
    .await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.failure.is_empty());
    let [trace] = outcome.success.as_slice() else {
        panic!("one trace, not {}", outcome.success.len());
    };
    assert_eq!(
        trace.len(),
        3,
        "input, saturation, then the configuration after the step"
    );
    assert_eq!(
        slot_count(&trace[1]),
        0,
        "the FLT is latent before the step"
    );
    assert_eq!(slot_count(&trace[2]), 1, "the step activates the FLT");
}

#[tokio::test]
async fn public_lookahead_new_body_flt_active_at_zero_bound() {
    let outcome = lookahead(&format!(r#"new n in {{ regex:Computation`{TERM}` }}"#), "0").await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.failure.is_empty());
    let [trace] = outcome.success.as_slice() else {
        panic!("one trace, not {}", outcome.success.len());
    };
    let saturated = trace.last().expect("the saturated configuration");
    assert_eq!(slot_count(saturated), 1, "the new body activates its FLT");
}

#[tokio::test]
async fn public_lookahead_persistent_receive_one_slot_per_firing() {
    let outcome = lookahead(
        &format!(
            r#"for (_ <= @"tick") {{ regex:Computation`{TERM}` }} | @"tick"!(0) | @"tick"!(1)"#
        ),
        "2",
    )
    .await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.failure.is_empty());
    let twice: Vec<&Vec<Par>> = outcome
        .success
        .iter()
        .filter(|trace| trace.len() == 4)
        .collect();
    assert!(!twice.is_empty(), "a trace fires the receive twice");
    for trace in twice {
        assert_eq!(slot_count(&trace[2]), 1, "the first firing adds one slot");
        assert_eq!(
            slot_count(&trace[3]),
            2,
            "the second firing adds one more slot"
        );
    }
}

#[tokio::test]
async fn public_lookahead_latent_body_host_part_runs() {
    let outcome = lookahead(
        &format!(r#"for (_ <- @"go") {{ regex:Computation`{TERM}` | @"done"!(1) }} | @"go"!(0)"#),
        "1",
    )
    .await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.failure.is_empty());
    let [trace] = outcome.success.as_slice() else {
        panic!("one trace, not {}", outcome.success.len());
    };
    let after = trace.last().expect("the configuration after the step");
    assert_eq!(slot_count(after), 1, "the FLT of the body is a slot");
    assert_eq!(after.sends.len(), 1, "the host part of the body runs");
}

#[tokio::test]
async fn public_lookahead_latent_flt_without_grant_fails() {
    let outcome = lookahead(
        &format!(r#"for (lang <- @"pass") {{ lang:Computation`{TERM}` }} | @"pass"!(*regex)"#),
        "1",
    )
    .await;
    assert!(outcome.errors.is_empty(), "{:?}", outcome.errors);
    assert!(outcome.success.is_empty());
    let [trace] = outcome.failure.as_slice() else {
        panic!("one failure, not {}", outcome.failure.len());
    };
    let (error, states) = trace
        .split_last()
        .expect("a failure entry ends with its error");
    assert!(
        matches!(
            error.exprs.as_slice(),
            [models::rhoapi::Expr {
                expr_instance: Some(ExprInstance::EListBody(pair)),
            }] if pair.ps.len() == 2
        ),
        "the entry ends with the code and the message"
    );
    assert!(
        states
            .iter()
            .all(|configuration| slot_count(configuration) == 0),
        "the refused activation adds no slot"
    );
}
