use mettail_dovetail_runtime::SemanticProjectionEvidence;
use mettail_grammar_core::{ProjectionDirectionV1, ProjectionRelationBodyImageV1};
use mettail_rholang_codegen::ReflectedCodecBudget;
use mettail_rholang_runtime::guard_discharge::LoweringOptions;
use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
use mettail_rholang_runtime::semantic_wire::{
    decode_projection_result_v3, decode_relation_results_v2, decode_u64, decode_usage_v1,
    DecodedProjectionResult,
};
use mettail_rholang_runtime::{
    decode_ddl_envelope, par_to_canonical_value, CanonicalValueLimits, EmptyRegistrySnapshot,
    LanguageInstallService, LanguageRight,
};
use models::rhoapi::expr::ExprInstance;

use super::*;
use crate::rust::runtime::f1r3lang::{inline_language_install_policy, F1r3langComposition};

fn declaration(reversed: bool) -> String {
    let identity = r#"
      projection Identity : Flag <~> host::Bool {
        OnIdentity : (On) <~> true;
        OffIdentity : (Off) <~> false;
      }
    "#;
    let invert = r#"
      projection Invert : Flag <~> host::Bool {
        OnInvert : (On) <~> false;
        OffInvert : (Off) <~> true;
      }
    "#;
    let projections = if reversed {
        format!("{invert}{identity}")
    } else {
        format!("{identity}{invert}")
    };
    format!(
        r#"Module ProjectionProbe {{
          Theory FlagTheory() {{
            Types {{ noadmit Flag; noadmit Holder; }}
            Terms {{
              On . |- "on" : Flag;
              Off . |- "off" : Flag;
              Box . flag: Flag |- "box" "(" flag ")" : Holder;
              Check . flag: Flag |- "check" "(" flag ")" : Flag;
            }}
            Rewrites {{
              CheckOn : (Check (On)) ~> (On);
              CheckOff : (Check (Off)) ~> (Off);
              {projections}
            }}
          }}
          theory FlagTheory()
        }}"#
    )
}

fn application(declaration: &str) -> String {
    let mut operations = vec![r#"@"projection.handle"!(*h)"#.to_owned()];
    for value in [false, true] {
        let flag = if value { "on" } else { "off" };
        operations.push(format!(
            r#"@"expected.flag.{value}"!(h:Flag`{flag}`) |
                @"expected.box.{value}"!(h:Holder`box({flag})`)"#
        ));
        for name in ["Identity", "Invert"] {
            operations.push(format!(
                r#"observe!([2, *h, "Flag", "Check", "{name}", h:Flag`{flag}`, [], "observe.{name}.{value}"]) |
                    project!([3, *h, "{name}", 0, h:Flag`{flag}`, 1, [], "forward.{name}.{value}"]) |
                    new projected in {{
                      project!([3, *h, "{name}", 1, {value}, 1, [], *projected]) |
                      for (@[3, 0, [2, [[term, receipt]], [1, 0]], usage] <- projected) {{
                        @"reverse.{name}.{value}"!([3, 0, [2, [[term, receipt]], [1, 0]], usage]) |
                        @"box.{name}.{value}"!(h:Holder`box(${{term:Flag}})`)
                      }}
                    }}"#
            ));
        }
    }
    format!(
        r#"new install(`rho:mettail:install`), project(`rho:mettail:flt:project`),
            observe(`rho:mettail:flt:observe-relation`) in {{
          new loaded, handles in {{
          install!({declaration}, *loaded) |
          for (@installed <- loaded) {{
            handles!(installed.get("ok").get("exports_by_name").get("FlagTheory"))
          }} |
            for (h <- handles) {{ {} }}
          }}
        }}"#,
        operations.join(" | ")
    )
}

fn list(value: &Par) -> &[Par] {
    assert_eq!(value.exprs.len(), 1, "expected one list expression");
    match &value.exprs[0].expr_instance {
        Some(ExprInstance::EListBody(list)) => &list.ps,
        other => panic!("expected a list, got {other:?}"),
    }
}

async fn one_value(service: &ReplGrpcServiceImpl, name: &str) -> Par {
    let mut values = public_values(service, name).await;
    assert_eq!(values.len(), 1, "expected one value on {name}");
    values.pop().expect("one public value")
}

#[tokio::test]
async fn actual_named_projections_and_reverse_typed_holes_use_public_route() {
    for reversed in [false, true] {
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
        .expect("public projection composition");
        let declaration = declaration(reversed);
        let expected = composition
            .evaluation
            .frontend
            .prepare(&declaration, HashMap::new())
            .expect("independent expected declaration");
        let expected = par_to_canonical_value(expected.as_par(), CanonicalValueLimits::default())
            .expect("canonical expected declaration");
        let installer = LanguageInstallService::new(
            Arc::new(EmptyRegistrySnapshot),
            inline_language_install_policy(),
        );
        let installed = installer
            .install_all(decode_ddl_envelope(expected).expect("expected declaration envelope"))
            .expect("expected projection installation");
        assert_eq!(installed.exports.len(), 1);
        let installed = installer
            .table()
            .authorize(
                &installed.exports[0].receipt.handle,
                LanguageRight::Construct,
            )
            .expect("expected installed language");
        let core = installed.projected_core().expect("projected source");
        let image = installed.projected_image().expect("projected image");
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
        .expect("public projection runtime");
        assert!(composition
            .evaluation
            .lookahead
            .bind_standalone_host(runtime.cost().clone()));
        let service = ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation);
        let response = public_eval(&service, &application(&declaration)).await;
        assert!(!response.output.contains("Error"), "{}", response.output);
        for value in [false, true] {
            for (name, invert) in [("Identity", false), ("Invert", true)] {
                let expected_value = value ^ invert;
                let expected_flag =
                    one_value(&service, &format!("expected.flag.{expected_value}")).await;
                let expected_box =
                    one_value(&service, &format!("expected.box.{expected_value}")).await;
                assert_eq!(
                    one_value(&service, &format!("box.{name}.{value}")).await,
                    expected_box
                );
                let observed = one_value(&service, &format!("observe.{name}.{value}")).await;
                let fields = list(&observed);
                assert_eq!(fields.len(), 4);
                let mut work = 0;
                let mut cancel = || false;
                let mut budget =
                    ReflectedCodecBudget::new(&mut work, 1_000_000, 1_000_000, &mut cancel);
                assert_eq!(decode_u64(&fields[0], &mut budget), Ok(2));
                if expected_value {
                    assert_eq!(decode_u64(&fields[1], &mut budget), Ok(0));
                    let results = decode_relation_results_v2(&fields[2], &mut budget)
                        .expect("complete named observation result");
                    assert_eq!(results.len(), 1);
                    assert_eq!(
                        results[0].term,
                        &one_value(&service, &format!("expected.flag.{value}")).await
                    );
                    assert_eq!(results[0].terminal_receipts.len(), 1);
                    assert_eq!(results[0].projection_receipts.len(), 1);
                    let receipt = &results[0].projection_receipts[0];
                    let projection = core
                        .projections
                        .iter()
                        .position(|projection| projection.name == name)
                        .expect("named observation source relation")
                        as u32;
                    assert_eq!(receipt.projection, projection);
                    assert_eq!(receipt.direction, ProjectionDirectionV1::GuestToHost);
                    assert_eq!(
                        Some(receipt.image_fingerprint),
                        installed.commitment().semantic_image_fingerprint
                    );
                    let relation = image
                        .relations
                        .iter()
                        .find(|relation| {
                            relation.projection == projection
                                && relation.direction == receipt.direction
                        })
                        .expect("named observation image relation");
                    assert_eq!(receipt.input_sort, relation.input_sort);
                    assert_eq!(receipt.output_sort, relation.output_sort);
                    let ProjectionRelationBodyImageV1::Rules(rows) = &relation.body else {
                        panic!("expected named observation rule rows");
                    };
                    let SemanticProjectionEvidence::Rule {
                        source_occurrence,
                        rule,
                        ..
                    } = &receipt.evidence
                    else {
                        panic!("expected named observation rule evidence");
                    };
                    assert!(rows.iter().any(|row| {
                        row.program == *rule && row.source_occurrence == *source_occurrence
                    }));
                } else {
                    assert_eq!(decode_u64(&fields[1], &mut budget), Ok(1));
                    let diagnostic = list(&fields[2]);
                    assert_eq!(diagnostic.len(), 2);
                    assert_eq!(decode_u64(&diagnostic[0], &mut budget), Ok(3));
                    assert_eq!(decode_u64(&diagnostic[1], &mut budget), Ok(3));
                }
                for (prefix, direction, expected) in [
                    (
                        "forward",
                        ProjectionDirectionV1::GuestToHost,
                        Par::default().with_exprs(vec![models::rhoapi::Expr {
                            expr_instance: Some(ExprInstance::GBool(expected_value)),
                        }]),
                    ),
                    ("reverse", ProjectionDirectionV1::HostToGuest, expected_flag),
                ] {
                    let reply = one_value(&service, &format!("{prefix}.{name}.{value}")).await;
                    let fields = list(&reply);
                    assert_eq!(fields.len(), 4);
                    let mut work = 0;
                    let mut cancel = || false;
                    let mut budget =
                        ReflectedCodecBudget::new(&mut work, 1_000_000, 1_000_000, &mut cancel);
                    assert_eq!(decode_u64(&fields[0], &mut budget), Ok(3));
                    assert_eq!(decode_u64(&fields[1], &mut budget), Ok(0));
                    let DecodedProjectionResult::Selected {
                        results,
                        selected_index,
                    } = decode_projection_result_v3(&fields[2], &mut budget)
                        .expect("complete public projection result")
                    else {
                        panic!("expected the complete selected family");
                    };
                    assert_eq!(selected_index, Some(0));
                    assert_eq!(results.len(), 1);
                    assert_eq!(results[0].term, &expected);
                    let receipt = &results[0].receipt;
                    let projection =
                        core.projections
                            .iter()
                            .position(|projection| projection.name == name)
                            .expect("selected source relation") as u32;
                    let relation = image
                        .relations
                        .iter()
                        .find(|relation| {
                            relation.projection == projection && relation.direction == direction
                        })
                        .expect("selected current-image direction");
                    assert_eq!(receipt.projection, projection);
                    assert_eq!(receipt.direction, direction);
                    assert_eq!(receipt.input_sort, relation.input_sort);
                    assert_eq!(receipt.output_sort, relation.output_sort);
                    assert_eq!(
                        receipt.projected_language_fingerprint,
                        image.projected_language_fingerprint
                    );
                    assert_eq!(receipt.base_image_fingerprint, image.base_image_fingerprint);
                    assert_eq!(
                        Some(receipt.image_fingerprint),
                        installed.commitment().semantic_image_fingerprint
                    );
                    assert_eq!(
                        receipt.host_signature_fingerprint,
                        image.host_signature_fingerprint
                    );
                    assert_eq!(
                        receipt.host_codec_profile_fingerprint,
                        image.host_codec_profile_fingerprint
                    );
                    let ProjectionRelationBodyImageV1::Rules(rows) = &relation.body else {
                        panic!("expected authored projection rows");
                    };
                    let SemanticProjectionEvidence::Rule {
                        source_occurrence,
                        rule,
                        premises,
                        ..
                    } = &receipt.evidence
                    else {
                        panic!("expected authored projection rule evidence");
                    };
                    assert!(rows.iter().any(|row| {
                        row.program == *rule && row.source_occurrence == *source_occurrence
                    }));
                    assert!(!receipt.input.is_empty());
                    assert!(!receipt.output.is_empty());
                    assert!(premises.is_empty());
                    let usage = decode_usage_v1(&fields[3], &mut budget).expect("public usage");
                    assert_eq!(usage.kernel_work, Some(receipt.work));
                    assert!(usage.work >= receipt.work);
                }
            }
            let invalid = format!(
                r#"new input in {{ input!({value}) |
                  for (@value <- input; h <- @"projection.handle") {{
                    @"projection.raw"!(h:Holder`box(${{value:Flag}})`)
                  }}
                }}"#
            );
            let response = public_eval(&service, &invalid).await;
            assert!(
                response
                    .output
                    .contains("Errors received during evaluation")
                    && response.output.contains("rho:mettail:flt:construct"),
                "{}",
                response.output
            );
            assert!(public_values(&service, "projection.raw").await.is_empty());
        }
        let retained_handle = public_values(&service, "projection.handle").await;
        let retained_result = public_values(&service, "forward.Identity.true").await;
        let missing = r#"new project(`rho:mettail:flt:project`) in {
          for (h <- @"projection.handle") {
            project!([3, *h, "Missing", 1, true, 1, [], "projection.missing"])
          }
        }"#;
        let response = public_eval(&service, missing).await;
        assert!(
            response
                .output
                .contains("Errors received during evaluation")
                && response
                    .output
                    .contains("projection request could not prepare an authorized bounded reply"),
            "{}",
            response.output
        );
        assert!(public_values(&service, "projection.missing")
            .await
            .is_empty());
        assert_eq!(
            public_values(&service, "projection.handle").await,
            retained_handle
        );
        assert_eq!(
            public_values(&service, "forward.Identity.true").await,
            retained_result
        );
    }
}
