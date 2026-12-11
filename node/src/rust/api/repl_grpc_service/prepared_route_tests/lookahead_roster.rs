use mettail_rholang_runtime::guard_discharge::LoweringOptions;
use mettail_rholang_runtime::lookahead::SPEC_ERR_CHANNEL;
use mettail_rholang_runtime::observation::render_par_text;
use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
use mettail_rholang_runtime::EmptyRegistrySnapshot;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::EPathMap;

use super::*;
use crate::rust::runtime::f1r3lang::{inline_language_install_policy, F1r3langComposition};

const DECLARATION: &str = r#"Module RosterProbe {
  Theory FlagTheory() {
    Types { noadmit Flag; noadmit Holder; }
    Terms {
      On . |- "on" : Flag;
      Off . |- "off" : Flag;
      Box . flag: Flag |- "box" "(" flag ")" : Holder;
      Check . flag: Flag |- "check" "(" flag ")" : Flag;
    }
    Rewrites {
      CheckOn : (Check (On)) ~> (On);
      CheckOff : (Check (Off)) ~> (Off);
      projection Identity : Flag <~> host::Bool {
        OnIdentity : (On) <~> true;
        OffIdentity : (Off) <~> false;
      }
    }
  }
  theory FlagTheory()
}"#;

const HELD: &str = r#"{ @"roster.held"!(keymap, map, zipper) }"#;
const KEY: &str = r#"[[1, 0], *h, "Flag", 0]"#;
const VALUE: &str = r#"[[2, 1], *h, "Flag", 0]"#;
const CURSOR: &str = r#"[[3, 0], *h, "Flag", 0]"#;
const LATENT: &str = r#"{ for (_ <- @"roster.latent") { flag } }"#;

async fn roster_service() -> ReplGrpcServiceImpl {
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
    .expect("public lookahead roster composition");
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
    .expect("public lookahead roster runtime");
    assert!(composition
        .evaluation
        .lookahead
        .bind_standalone_host(runtime.cost().clone()));
    ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation)
}

fn application(requests: &str) -> String {
    format!(
        r#"new install(`rho:mettail:install`) in {{
          new loaded, handles, flags, seed, keys, values, zippers in {{
            install!({declaration}, *loaded) |
            for (@installed <- loaded) {{
              handles!(installed.get("ok").get("exports_by_name").get("FlagTheory"))
            }} |
            for (h <- handles) {{
              flags!(h:Flag`check(on)`) |
              for (@flag <- flags) {{
                seed!(@"roster.tick"!(1))[0] |
                for (@success, @failure <- seed) {{
                  keys!(failure.set(flag, 1)) |
                  values!(failure.set("k", flag)) |
                  zippers!(failure.readZipperAt([flag])) |
                  for (@keymap <- keys) {{
                    for (@map <- values) {{
                      for (@zipper <- zippers) {{ {requests} }}
                    }}
                  }}
                }}
              }}
            }}
          }}
        }}"#,
        declaration = DECLARATION,
    )
}

fn spec_all(subject: &str, claims: &[&str], reply: &str) -> String {
    format!(
        r#"@"^spec-all-v2"!([2, {subject}, [{}]], "{reply}")"#,
        claims.join(", ")
    )
}

async fn rendered_errors(service: &ReplGrpcServiceImpl) -> Vec<String> {
    public_values(service, SPEC_ERR_CHANNEL)
        .await
        .iter()
        .map(render_par_text)
        .collect()
}

fn pathmap(value: &Par) -> &EPathMap {
    assert_eq!(value.exprs.len(), 1, "expected one expression");
    match &value.exprs[0].expr_instance {
        Some(ExprInstance::EPathmapBody(map)) => map,
        other => panic!("expected a PathMap, got {other:?}"),
    }
}

fn only_trace(success: &[Par]) -> Vec<Par> {
    let traces = trace_set(success);
    assert_eq!(traces.len(), 1, "expected one trace");
    let key = traces.next_value_key(&[]).expect("trace key");
    let trace = traces.leaf_at_encoded_key(&key).expect("trace");
    trace_states(&trace).to_vec()
}

#[tokio::test]
async fn public_lookahead_accepts_host_only_pathmap() {
    let service = roster_service().await;
    let response = public_eval(
        &service,
        r#"new first, keys, values, zippers, reply in {
            first!(@"roster.tick"!(1))[0] |
            for (@success, @failure <- first) {
              keys!(failure.set(5, 6)) |
              values!(failure.set("k", 3)) |
              zippers!(failure.readZipperAt([0])) |
              for (@keymap <- keys) {
                for (@map <- values) {
                  for (@zipper <- zippers) {
                    reply!(@"roster.host"!(keymap, map, zipper))[*] |
                    for (@hostSuccess, @hostFailure <- reply) {
                      @"roster.host.success"!(hostSuccess) |
                      @"roster.host.failure"!(hostFailure)
                    }
                  }
                }
              }
            }
        }"#,
    )
    .await;
    assert!(!response.output.contains("Error"), "{}", response.output);
    assert!(rendered_errors(&service).await.is_empty());
    let states = only_trace(&public_values(&service, "roster.host.success").await);
    assert_eq!(states.len(), 2);
    let host = states.last().expect("final state");
    assert_eq!(host.sends.len(), 1);
    let data = &host.sends[0].data;
    assert_eq!(data.len(), 3);
    assert_eq!(pathmap(&data[0]).len(), 1);
    assert_eq!(pathmap(&data[1]).len(), 1);
    assert!(matches!(
        data[2]
            .exprs
            .first()
            .and_then(|expr| expr.expr_instance.as_ref()),
        Some(ExprInstance::EZipperBody(_))
    ));
    let failure = public_values(&service, "roster.host.failure").await;
    assert_eq!(trace_set(&failure).len(), 0);
    assert!(public_values(&service, "roster.host").await.is_empty());
}

#[tokio::test]
async fn public_lookahead_claims_flts_in_keys_values_and_cursors_as_inert_data() {
    let service = roster_service().await;
    let requests = [
        r#"@"roster.flag"!(flag)"#.to_owned(),
        r#"@"roster.keymap"!(keymap)"#.to_owned(),
        r#"@"roster.map"!(map)"#.to_owned(),
        r#"@"roster.zipper"!(zipper)"#.to_owned(),
        spec_all(HELD, &[KEY, VALUE, CURSOR], "roster.inert"),
        spec_all("flag", &[r#"[[], *h, "Flag", 0]"#], "roster.root"),
    ]
    .join(" | ");
    let response = public_eval(&service, &application(&requests)).await;
    assert!(!response.output.contains("Error"), "{}", response.output);
    assert!(rendered_errors(&service).await.is_empty());
    let flag = public_values(&service, "roster.flag").await;
    assert_eq!(flag.len(), 1);
    let keymap = public_values(&service, "roster.keymap").await;
    assert_eq!(keymap.len(), 1);
    let map = public_values(&service, "roster.map").await;
    assert_eq!(map.len(), 1);
    let zipper = public_values(&service, "roster.zipper").await;
    assert_eq!(zipper.len(), 1);

    let inert = public_values(&service, "roster.inert").await;
    assert_eq!(inert.len(), 2, "one success and one failure PathMap");
    let states = only_trace(&inert[..1]);
    assert_eq!(states.len(), 2, "no step reduces an inert occurrence");
    let held = states.last().expect("final state");
    assert_eq!(held.sends.len(), 1);
    let data = &held.sends[0].data;
    assert_eq!(data.len(), 3);
    assert_eq!(data[0], keymap[0]);
    assert_eq!(data[1], map[0]);
    let values = pathmap(&data[1]);
    let key = values.next_value_key(&[]).expect("map key");
    assert_eq!(values.leaf_at_encoded_key(&key), Some(flag[0].clone()));
    assert_eq!(data[2], zipper[0]);
    assert_eq!(trace_set(&inert[1..]).len(), 0);
    assert!(public_values(&service, "roster.held").await.is_empty());

    let root = public_values(&service, "roster.root").await;
    assert_eq!(root.len(), 2, "one success and one failure PathMap");
    let states = only_trace(&root[..1]);
    assert_eq!(states.first(), Some(&flag[0]));
    assert_ne!(states.first(), states.last(), "a root slot reduces");
    assert_eq!(trace_set(&root[1..]).len(), 0);
}

#[tokio::test]
async fn public_lookahead_refuses_a_partial_claim_roster() {
    let service = roster_service().await;
    let requests = [
        spec_all(HELD, &[VALUE, CURSOR], "roster.partial.key"),
        spec_all(HELD, &[KEY, CURSOR], "roster.partial.value"),
        spec_all(HELD, &[KEY, VALUE], "roster.partial.cursor"),
    ]
    .join(" | ");
    let response = public_eval(&service, &application(&requests)).await;
    assert!(
        !response.output.starts_with("Error:"),
        "{}",
        response.output
    );
    let errors = rendered_errors(&service).await;
    assert_eq!(errors.len(), 3, "{errors:?}");
    for error in &errors {
        assert!(
            error.contains("do not cover the exact installed occurrence roster"),
            "{error}"
        );
    }
    for reply in [
        "roster.partial.key",
        "roster.partial.value",
        "roster.partial.cursor",
        "roster.held",
    ] {
        assert!(public_values(&service, reply).await.is_empty(), "{reply}");
    }
}

#[tokio::test]
async fn public_lookahead_refuses_unclaimed_key_flt_without_reply() {
    let service = roster_service().await;
    let requests = [
        r#"@"^spec-all"!({ @"roster.held"!(keymap) }, "roster.legacy.key")"#,
        r#"@"^spec-all"!({ @"roster.held"!(map) }, "roster.legacy.value")"#,
        r#"@"^spec-all"!({ @"roster.held"!(zipper) }, "roster.legacy.cursor")"#,
    ]
    .join(" | ");
    let response = public_eval(&service, &application(&requests)).await;
    assert!(
        !response.output.starts_with("Error:"),
        "{}",
        response.output
    );
    let errors = rendered_errors(&service).await;
    assert_eq!(errors.len(), 3, "{errors:?}");
    for error in &errors {
        assert!(
            error.contains("legacy lookahead request cannot authorize an installed FLT"),
            "{error}"
        );
    }
    for reply in [
        "roster.legacy.key",
        "roster.legacy.value",
        "roster.legacy.cursor",
        "roster.held",
    ] {
        assert!(public_values(&service, reply).await.is_empty(), "{reply}");
    }
}

#[tokio::test]
async fn public_lookahead_keeps_a_claimed_latent_flt_inert() {
    let service = roster_service().await;
    let requests = [
        spec_all(
            LATENT,
            &[r#"[[2], *h, "Flag", 0]"#],
            "roster.latent.claimed",
        ),
        spec_all(LATENT, &[], "roster.latent.unclaimed"),
    ]
    .join(" | ");
    let response = public_eval(&service, &application(&requests)).await;
    assert!(
        !response.output.starts_with("Error:"),
        "{}",
        response.output
    );
    let errors = rendered_errors(&service).await;
    assert_eq!(errors.len(), 1, "{errors:?}");
    assert!(
        errors[0].contains("do not cover the exact installed occurrence roster"),
        "{errors:?}"
    );
    let claimed = public_values(&service, "roster.latent.claimed").await;
    assert_eq!(claimed.len(), 2, "one success and one failure PathMap");
    let states = only_trace(&claimed[..1]);
    assert_eq!(
        states.len(),
        2,
        "no step reduces an inert latent occurrence"
    );
    assert_eq!(trace_set(&claimed[1..]).len(), 0);
    assert!(public_values(&service, "roster.latent.unclaimed")
        .await
        .is_empty());
}
