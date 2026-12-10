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

const FLAG: &str = r#"Module FlagProbe {
  Theory FlagTheory() {
    Types { noadmit Flag; }
    Terms {
      On . |- "on" : Flag;
      Off . |- "off" : Flag;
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

const LAMP: &str = r#"Module LampProbe {
  Theory LampTheory() {
    Types { noadmit Lamp; }
    Terms {
      Lit . |- "lit" : Lamp;
      Dark . |- "dark" : Lamp;
      Flip . lamp: Lamp |- "flip" "(" lamp ")" : Lamp;
    }
    Rewrites {
      FlipLit : (Flip (Lit)) ~> (Dark);
      FlipDark : (Flip (Dark)) ~> (Lit);
      projection Shine : Lamp <~> host::Bool {
        LitShine : (Lit) <~> true;
        DarkShine : (Dark) <~> false;
      }
    }
  }
  theory LampTheory()
}"#;

async fn slots_service() -> ReplGrpcServiceImpl {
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
    .expect("public multi-slot composition");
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
    .expect("public multi-slot runtime");
    assert!(composition
        .evaluation
        .lookahead
        .bind_standalone_host(runtime.cost().clone()));
    ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation)
}

async fn rendered_errors(service: &ReplGrpcServiceImpl) -> Vec<String> {
    public_values(service, SPEC_ERR_CHANNEL)
        .await
        .iter()
        .map(render_par_text)
        .collect()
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

fn list(value: &Par) -> &[Par] {
    assert_eq!(value.exprs.len(), 1, "expected one list");
    match &value.exprs[0].expr_instance {
        Some(ExprInstance::EListBody(list)) => &list.ps,
        other => panic!("expected a list, got {other:?}"),
    }
}

fn marker(node: &Par) -> (Vec<Par>, Vec<u8>) {
    let fields = list(node);
    assert_eq!(fields.len(), 6, "a guest proof marker has six fields");
    let owner = match fields[2]
        .exprs
        .first()
        .and_then(|expr| expr.expr_instance.as_ref())
    {
        Some(ExprInstance::GByteArray(owner)) => owner.clone(),
        other => panic!("expected the owner fingerprint, got {other:?}"),
    };
    (list(&fields[1]).to_vec(), owner)
}

fn locator(index: i64) -> Vec<Par> {
    vec![
        models::rust::utils::new_gstring_par("expr".into(), Vec::new(), false),
        models::rust::utils::new_gint_par(index, Vec::new(), false),
    ]
}

#[tokio::test]
async fn public_lookahead_two_regex_slots_every_interleaving() {
    let service = slots_service().await;
    let source = format!(
        r#"new install(`rho:mettail:install`) in {{
          new loaded, handles, reply in {{
            install!({regex}, *loaded) |
            for (@installed <- loaded) {{
              handles!(installed.get("ok").get("exports_by_name").get("Regex"))
            }} |
            for (regex <- handles) {{
              reply!(regex:Computation`nullableCore(nDone(yes))` | regex:Computation`nullableCore(nDone(no))`)[*] |
              for (@success, @failure <- reply) {{
                @"slots.success"!(success) |
                @"slots.failure"!(failure)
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
    assert!(rendered_errors(&service).await.is_empty());
    let traces = traces(&public_values(&service, "slots.success").await);
    assert_eq!(
        traces.len(),
        2,
        "each order of the two guest steps is one trace"
    );
    let mut first_steps = Vec::with_capacity(traces.len());
    for trace in &traces {
        assert_eq!(
            trace.len(),
            6,
            "input, saturation, then two proof and configuration pairs"
        );
        assert_eq!(trace[..2], traces[0][..2]);
        assert_eq!(
            trace[5], traces[0][5],
            "both orders end in one configuration"
        );
        let (first, first_owner) = marker(&trace[2]);
        let (second, second_owner) = marker(&trace[4]);
        assert_eq!(first_owner, second_owner, "one language owns both slots");
        assert_ne!(first, second, "each slot steps once");
        assert!(first == locator(0) || first == locator(1));
        assert!(second == locator(0) || second == locator(1));
        first_steps.push(first);
    }
    assert_ne!(
        first_steps[0], first_steps[1],
        "the traces start with different slots"
    );
    assert_ne!(traces[0][3], traces[1][3]);
    assert_eq!(
        trace_set(&public_values(&service, "slots.failure").await).len(),
        0
    );
}

#[tokio::test]
async fn public_lookahead_two_languages_one_subject() {
    let service = slots_service().await;
    let source = format!(
        r#"new install(`rho:mettail:install`) in {{
          new flagLoaded, lampLoaded, flagHandles, lampHandles, reply in {{
            install!({flag}, *flagLoaded) |
            install!({lamp}, *lampLoaded) |
            for (@installed <- flagLoaded) {{
              flagHandles!(installed.get("ok").get("exports_by_name").get("FlagTheory"))
            }} |
            for (@installed <- lampLoaded) {{
              lampHandles!(installed.get("ok").get("exports_by_name").get("LampTheory"))
            }} |
            for (flags <- flagHandles) {{
              for (lamps <- lampHandles) {{
                reply!(flags:Flag`check(on)` | lamps:Lamp`flip(lit)`)[*] |
                for (@success, @failure <- reply) {{
                  @"languages.success"!(success) |
                  @"languages.failure"!(failure)
                }}
              }}
            }}
          }}
        }}"#,
        flag = FLAG,
        lamp = LAMP,
    );
    let response = public_eval(&service, &source).await;
    assert!(
        !response.output.contains("Errors received"),
        "{}",
        response.output
    );
    assert!(rendered_errors(&service).await.is_empty());
    let traces = traces(&public_values(&service, "languages.success").await);
    assert_eq!(
        traces.len(),
        2,
        "each order of the two guest steps is one trace"
    );
    let mut first_owners = Vec::with_capacity(traces.len());
    for trace in &traces {
        assert_eq!(trace.len(), 6);
        assert_eq!(trace[..2], traces[0][..2]);
        assert_eq!(
            trace[5], traces[0][5],
            "both orders end in one configuration"
        );
        let (first, first_owner) = marker(&trace[2]);
        let (second, second_owner) = marker(&trace[4]);
        assert_ne!(
            first_owner, second_owner,
            "each slot steps under its own language"
        );
        assert_ne!(first, second);
        assert!(first == locator(0) || first == locator(1));
        assert!(second == locator(0) || second == locator(1));
        first_owners.push(first_owner);
    }
    assert_ne!(
        first_owners[0], first_owners[1],
        "the traces start with different languages"
    );
    assert_eq!(
        trace_set(&public_values(&service, "languages.failure").await).len(),
        0
    );
}

#[tokio::test]
async fn public_lookahead_grants_flt_in_pathmap_key() {
    let service = slots_service().await;
    let source = format!(
        r#"new install(`rho:mettail:install`) in {{
          new loaded, handles, flags, seed, keys in {{
            install!({flag}, *loaded) |
            for (@installed <- loaded) {{
              handles!(installed.get("ok").get("exports_by_name").get("FlagTheory"))
            }} |
            for (h <- handles) {{
              flags!(h:Flag`check(on)`) |
              for (@flag <- flags) {{
                seed!(@"grants.tick"!(1))[0] |
                for (@success, @failure <- seed) {{
                  keys!(failure.set(flag, 1)) |
                  for (@keymap <- keys) {{
                    @"grants.keymap"!(keymap) |
                    @"^spec-all-v4"!([4, {{ @"grants.held"!(keymap) }}, [*h], []], "grants.data") |
                    @"^spec-all-v4"!([4, {{ flag | @"grants.held"!(keymap) }}, [*h], []], "grants.slot")
                  }}
                }}
              }}
            }}
          }}
        }}"#,
        flag = FLAG,
    );
    let response = public_eval(&service, &source).await;
    assert!(
        !response.output.contains("Errors received"),
        "{}",
        response.output
    );
    assert!(rendered_errors(&service).await.is_empty());
    let keymap = public_values(&service, "grants.keymap").await;
    assert_eq!(keymap.len(), 1);

    let data = public_values(&service, "grants.data").await;
    assert_eq!(data.len(), 2, "one success and one failure PathMap");
    let data_traces = traces(&data[..1]);
    assert_eq!(data_traces.len(), 1);
    let states = &data_traces[0];
    assert_eq!(states.len(), 2, "no step reduces a granted Data FLT");
    let held = states.last().expect("final state");
    assert_eq!(held.sends.len(), 1);
    assert_eq!(held.sends[0].data, keymap);
    assert_eq!(trace_set(&data[1..]).len(), 0);

    let slot = public_values(&service, "grants.slot").await;
    assert_eq!(slot.len(), 2, "one success and one failure PathMap");
    let slot_traces = traces(&slot[..1]);
    assert_eq!(slot_traces.len(), 1);
    let states = &slot_traces[0];
    assert_eq!(
        states.len(),
        4,
        "one guest step beside the granted Data FLT"
    );
    let (step, _) = marker(&states[2]);
    assert_eq!(step, locator(0));
    let last = states.last().expect("final state");
    assert_eq!(last.sends.len(), 1);
    assert_eq!(last.sends[0].data, keymap);
    assert_ne!(last.exprs, states[1].exprs, "the slot reduces");
    assert_eq!(trace_set(&slot[1..]).len(), 0);
    assert!(public_values(&service, "grants.held").await.is_empty());
}
