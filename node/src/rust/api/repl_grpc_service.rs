//! REPL gRPC Service implementation
//!
//! This module provides a gRPC service for the REPL (Read-Eval-Print Loop) functionality,
//! allowing clients to execute Rholang code and receive formatted output.

use std::collections::HashMap;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;

/// Protobuf message types for REPL service
pub mod repl {
    tonic::include_proto!("repl");
}

use itertools::Itertools;
use models::rhoapi::Par;
use repl::{CmdRequest, EvalRequest, ReplResponse};
#[cfg(any(test, not(feature = "mettail-frontend")))]
use rholang::rust::interpreter::accounting::costs::Cost;
#[cfg(not(feature = "mettail-frontend"))]
use rholang::rust::interpreter::compiler::compiler::Compiler;
#[cfg(not(feature = "mettail-frontend"))]
use rholang::rust::interpreter::frontend::PreparedProgram;
use rholang::rust::interpreter::interpreter::EvaluateResult;
use rholang::rust::interpreter::pretty_printer::PrettyPrinter;
use rholang::rust::interpreter::rho_runtime::{RhoRuntime, RhoRuntimeImpl};

use crate::rust::api::repl_grpc_service::repl::repl_server::Repl;

#[derive(Clone)]
pub struct ReplGrpcServiceImpl {
    runtime: Arc<tokio::sync::Mutex<RhoRuntimeImpl>>,
    #[cfg(feature = "mettail-frontend")]
    f1r3lang: Option<crate::rust::runtime::f1r3lang::F1r3langEvaluation>,
}

impl ReplGrpcServiceImpl {
    pub fn new(runtime: RhoRuntimeImpl) -> Self {
        Self {
            runtime: Arc::new(tokio::sync::Mutex::new(runtime)),
            #[cfg(feature = "mettail-frontend")]
            f1r3lang: None,
        }
    }

    #[cfg(feature = "mettail-frontend")]
    pub fn with_f1r3lang(
        runtime: RhoRuntimeImpl,
        composition: crate::rust::runtime::f1r3lang::F1r3langEvaluation,
    ) -> Self {
        Self {
            runtime: Arc::new(tokio::sync::Mutex::new(runtime)),
            f1r3lang: Some(composition),
        }
    }

    async fn execute_code(
        &self,
        source: &str,
        print_unmatched_sends_only: bool,
    ) -> eyre::Result<ReplResponse> {
        // TODO: maybe we should move this call to tokio::task::spawn_blocking if the execution will block the task for a long time
        use rholang::rust::interpreter::storage::storage_printer;

        // Serialize preparation, matcher ledger, checkpoint and execution together.
        // Separate requests must not reset one another's runtime funding/ledger.
        let mut runtime = self.runtime.lock().await;
        #[cfg(feature = "mettail-frontend")]
        let composition = match &self.f1r3lang {
            Some(composition) => composition,
            None => {
                return Ok(ReplResponse {
                    output: "Error: F1R3Lang public evaluation is not configured".into(),
                })
            }
        };

        #[cfg(feature = "mettail-frontend")]
        let preparation = {
            if source.len() > composition.max_source_bytes {
                return Ok(ReplResponse {
                    output: "Error: Rholang source byte limit exceeded".into(),
                });
            }
            let frontend = composition.frontend.clone();
            let source = source.to_owned();
            tokio::task::spawn_blocking(move || {
                rholang::rust::interpreter::frontend::prepare_program(
                    frontend.as_ref(),
                    &source,
                    HashMap::new(),
                )
            })
            .await?
        };
        #[cfg(not(feature = "mettail-frontend"))]
        let preparation = Compiler::source_to_adt_with_normalizer_env(source, HashMap::new())
            .map(PreparedProgram::from_normalized);

        // Match Scala behavior: catch compilation errors and return them as successful responses
        // with "Error: {error}" format, rather than propagating as gRPC errors
        let prepared = match preparation {
            Ok(p) => p,
            Err(e) => {
                // Return error as successful response, matching Scala's ReplGrpcService behavior
                // Scala: case _: InterpreterError => Sync[F].delay(s"Error: ${er.toString}")
                let error_msg = format!("Error: {}", e);
                return Ok(ReplResponse { output: error_msg });
            }
        };

        #[cfg(feature = "mettail-frontend")]
        if let Err(error) = composition.matcher.prepare_flt_patterns(prepared.as_par()) {
            return Ok(ReplResponse {
                output: format!("Error: {error}"),
            });
        }
        let prepared = tokio::task::spawn_blocking(move || {
            print_normalized_term(prepared.as_par());
            prepared
        })
        .await?;

        let rand = Blake2b512Random::create_from_length(10);
        #[cfg(feature = "mettail-frontend")]
        let funding = composition.funding.clone();
        #[cfg(not(feature = "mettail-frontend"))]
        let funding = Cost::unsafe_max();
        #[cfg(feature = "mettail-frontend")]
        composition.matcher.refusals().take();
        let checkpoint = runtime.create_soft_checkpoint().await;
        let evaluated = runtime.evaluate_prepared(prepared, funding, rand).await;
        // Added by the merge of feature/cost-accounted-rho (clippy gate): only the
        // `mettail-frontend` build pushes to `errors`, so the binding is mutable
        // only there.
        #[cfg_attr(not(feature = "mettail-frontend"), allow(unused_mut))]
        let EvaluateResult {
            cost, mut errors, ..
        } = match evaluated {
            Ok(result) => result,
            Err(error) => {
                runtime.revert_to_soft_checkpoint(checkpoint).await;
                return Err(error.into());
            }
        };
        #[cfg(feature = "mettail-frontend")]
        if let Some(error) = composition.matcher.refusals().decider_gap_error() {
            errors.push(error);
        }
        if !errors.is_empty() {
            runtime.revert_to_soft_checkpoint(checkpoint).await;
        }

        let pretty_storage = if print_unmatched_sends_only {
            // Changed by the merge of feature/cost-accounted-rho (clippy gate): the
            // runtime guard dereferences to the runtime automatically.
            // storage_printer::pretty_print_unmatched_sends_with_reasons(&*runtime).await
            storage_printer::pretty_print_unmatched_sends_with_reasons(&runtime).await
        } else {
            // Changed by the merge of feature/cost-accounted-rho (clippy gate): the
            // runtime guard dereferences to the runtime automatically.
            // storage_printer::pretty_print(&*runtime).await
            storage_printer::pretty_print(&runtime).await
        };

        #[cfg(feature = "mettail-frontend")]
        if errors.is_empty() {
            runtime.create_checkpoint().await;
        }

        let error_str = if errors.is_empty() {
            String::new()
        } else {
            format!(
                "Errors received during evaluation:\n{}\n",
                errors.into_iter().map(|err| err.to_string()).join("\n")
            )
        };

        let output = format!(
            "Deployment cost: {cost:?}\n
        {error_str}Storage Contents:\n{pretty_storage}",
        );

        Ok(ReplResponse { output })
    }
}

fn print_normalized_term(normalized_term: &Par) {
    println!(
        "\nEvaluating:{}",
        PrettyPrinter::new().build_channel_string(normalized_term)
    );
}

pub fn create_repl_grpc_service(runtime: RhoRuntimeImpl) -> impl Repl {
    ReplGrpcServiceImpl::new(runtime)
}

#[cfg(all(test, feature = "mettail-frontend"))]
mod prepared_route_tests {
    mod latent_activation;
    mod lookahead_roster;
    mod multi_slot;
    mod projection;
    mod registry_pin;
    mod rewrite_graph;

    use std::sync::atomic::{AtomicUsize, Ordering};

    use mettail_rholang_runtime::guard_par_substrate::SubstrateGuardMatcher;
    use mettail_rholang_runtime::speculation::server::LookaheadEngine;
    use rholang::rust::interpreter::accounting::has_cost::HasCost;
    use rholang::rust::interpreter::accounting::BillableKind;
    use rholang::rust::interpreter::external_services::ExternalServices;
    use rholang::rust::interpreter::frontend::{
        PreparationError, PreparedProgram, ProgramFrontend, PREPARED_PROGRAM_ABI_V1,
    };
    use rholang::rust::interpreter::rho_runtime::{
        create_runtime_from_kv_store, create_runtime_from_kv_store_for_epoch,
    };
    use rspace_plus_plus::rspace::hashing::stable_hash_provider::EventCodecEpoch;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    use super::*;

    struct CountingFrontend(Arc<AtomicUsize>);
    impl ProgramFrontend for CountingFrontend {
        fn abi_version(&self) -> u16 { PREPARED_PROGRAM_ABI_V1 }
        fn prepare(
            &self,
            source: &str,
            _: HashMap<String, Par>,
        ) -> Result<PreparedProgram, PreparationError> {
            self.0.fetch_add(1, Ordering::SeqCst);
            if source == "refuse" {
                Err(PreparationError::new("explicit test refusal"))
            } else {
                Ok(PreparedProgram::from_normalized(Par::default()))
            }
        }
    }

    async fn runtime(matcher: SubstrateGuardMatcher) -> RhoRuntimeImpl {
        let mut stores = InMemoryStoreManager::new();
        let store = stores.r_space_stores().await.unwrap();
        create_runtime_from_kv_store(
            store,
            Arc::new(HashMap::new()),
            false,
            &mut Vec::new(),
            Arc::new(Box::new(matcher)),
            ExternalServices::noop(),
        )
        .await
        .expect("test RSpace runtime initializes")
    }

    #[tokio::test]
    async fn configured_route_prepares_once_and_never_reparses_the_source() {
        let matcher = SubstrateGuardMatcher::new();
        let calls = Arc::new(AtomicUsize::new(0));
        let runtime = runtime(matcher.clone()).await;
        let lookahead = LookaheadEngine::new();
        // Disabled by the DR-131 extension to F1R3Lang (user decision 1): the
        // lookahead service has no host-work budget.
        // let lookahead_host_work = models::rust::host_work::HostWorkLimits::uniform(
        //     models::rust::host_work::HostWorkLimit::new(10_000),
        // );
        // assert!(lookahead
        //     .bind_standalone_host(runtime.cost().clone(), lookahead_host_work.clone())
        //     .expect("finite test host-work policy"));
        assert!(lookahead.bind_standalone_host(runtime.cost().clone()));
        let service = ReplGrpcServiceImpl::with_f1r3lang(
            runtime,
            crate::rust::runtime::f1r3lang::F1r3langEvaluation {
                frontend: Arc::new(CountingFrontend(calls.clone())),
                max_source_bytes: 4096,
                funding: Cost::create(10_000, "test host grant"),
                // lookahead_host_work,
                matcher,
                lookahead,
            },
        );
        let result = service
            .execute_code("not valid legacy Rholang source", false)
            .await
            .unwrap();
        assert!(
            result.output.contains("Storage Contents"),
            "{}",
            result.output
        );
        assert!(
            !result.output.contains("Errors received"),
            "{}",
            result.output
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        let failure = service.execute_code("refuse", false).await.unwrap();
        assert!(failure.output.contains("explicit test refusal"));
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn unconfigured_route_refuses_before_any_legacy_parse() {
        let service = ReplGrpcServiceImpl::new(runtime(SubstrateGuardMatcher::new()).await);
        let result = service.execute_code("new (", false).await.unwrap();
        assert!(result.output.contains("not configured"));
    }

    async fn finite_public_service(funding: i64) -> ReplGrpcServiceImpl {
        use mettail_rholang_runtime::guard_discharge::LoweringOptions;
        use mettail_rholang_runtime::language_install::{
            EmptyRegistrySnapshot, LanguageInstallPolicy, LANGUAGE_CAPABILITY_ABI_CURRENT,
        };
        use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
        use mettail_rholang_runtime::{LanguageRights, RuntimePolicy};

        let mut composition = crate::rust::runtime::f1r3lang::F1r3langComposition::new(
            Arc::new(EmptyRegistrySnapshot),
            LanguageInstallPolicy::new(
                LanguageRights::native_flt_default(),
                RuntimePolicy::default(),
                LANGUAGE_CAPABILITY_ABI_CURRENT,
            ),
            RholangPreparationPolicy {
                max_source_bytes: 4096,
                max_import_entries: 16,
                max_import_nodes: 4096,
                max_import_payload_bytes: 65_536,
                // Disabled by the DR-131 extension to F1R3Lang (user decision 1):
                // checked preparation has no work budget and no storage-unit budget.
                // max_preparation_work: 10_000_000,
                // max_preparation_units: 10_000_000,
                lowering: LoweringOptions::NO_DISCHARGE,
            },
            funding,
            // Disabled by the DR-131 extension to F1R3Lang (user decision 1).
            // models::rust::host_work::HostWorkLimits::uniform(
            //     models::rust::host_work::HostWorkLimit::new(10_000_000),
            // ),
        )
        .unwrap();
        let mut stores = InMemoryStoreManager::new();
        let runtime = create_runtime_from_kv_store_for_epoch(
            EventCodecEpoch::CostV2,
            stores.r_space_stores().await.unwrap(),
            Arc::new(HashMap::new()),
            false,
            &mut composition.definitions,
            Arc::new(Box::new(composition.evaluation.matcher.clone())),
            ExternalServices::noop(),
        )
        .await
        .expect("public-route test runtime initializes");
        // Disabled by the DR-131 extension to F1R3Lang (user decision 1): the
        // binding takes no host-work limits. The former call passed
        // `composition.evaluation.lookahead_host_work.clone()` and then
        // `.expect("finite test host-work policy")`.
        assert!(composition
            .evaluation
            .lookahead
            .bind_standalone_host(runtime.cost().clone()));
        ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation)
    }

    async fn public_eval(service: &ReplGrpcServiceImpl, source: &str) -> ReplResponse {
        service
            .eval(tonic::Request::new(EvalRequest {
                program: source.into(),
                print_unmatched_sends_only: false,
                language: "rho".into(),
            }))
            .await
            .unwrap()
            .into_inner()
    }

    async fn public_values(service: &ReplGrpcServiceImpl, name: &str) -> Vec<Par> {
        let channel = models::rust::utils::new_gstring_par(name.into(), Vec::new(), false);
        service
            .runtime
            .lock()
            .await
            .get_data(&channel)
            .await
            .expect("public channel read")
            .into_iter()
            .flat_map(|datum| datum.a.pars.clone())
            .collect()
    }

    fn trace_set(values: &[Par]) -> &models::rhoapi::EPathMap {
        assert_eq!(values.len(), 1, "expected one trace-set datum");
        assert_eq!(values[0].exprs.len(), 1, "expected one PathMap expression");
        match &values[0].exprs[0].expr_instance {
            Some(models::rhoapi::expr::ExprInstance::EPathmapBody(map)) => map,
            other => panic!("expected a trace PathMap, got {other:?}"),
        }
    }

    fn trace_states(trace: &Par) -> &[Par] {
        assert_eq!(trace.exprs.len(), 1, "expected one trace list");
        match &trace.exprs[0].expr_instance {
            Some(models::rhoapi::expr::ExprInstance::EListBody(list)) => &list.ps,
            other => panic!("expected a trace list, got {other:?}"),
        }
    }

    async fn successful_public_send_costs(
        service: &ReplGrpcServiceImpl,
        source: &str,
        expected: &[(&str, i64)],
    ) -> (i64, i64) {
        let response = public_eval(service, source).await;
        assert!(!response.output.contains("Error"), "{}", response.output);
        for (name, value) in expected {
            assert_eq!(public_values(service, name).await, vec![
                models::rust::utils::new_gint_par(*value, Vec::new(), false),
            ]);
        }
        let runtime = service.runtime.lock().await;
        let events = runtime.get_cost_event_log();
        let mut introductions = 0;
        let mut cost = 0_u64;
        let mut largest = 0_u64;
        for event in events {
            match event.kind {
                BillableKind::RSpaceProduce => {
                    assert!(event.weight > 0);
                    introductions += 1;
                    cost = cost.checked_add(event.weight).unwrap();
                    largest = largest.max(event.weight);
                }
                BillableKind::Comm | BillableKind::RSpaceConsume => {
                    panic!("unexpected interaction in unmatched-send control: {event:?}");
                }
                BillableKind::Reduction
                | BillableKind::Primitive(_)
                | BillableKind::Substitution => {}
            }
        }
        assert_eq!(introductions, expected.len());
        let cost = i64::try_from(cost).unwrap();
        assert_eq!(runtime.cost.total_cost().value, cost);
        assert!(runtime.cost.last_oop_event().is_none());
        (cost, i64::try_from(largest).unwrap())
    }

    #[tokio::test]
    async fn finite_public_funding_exhaustion_rolls_back_and_next_request_is_clean() {
        let seed = "@\"public.keep\"!(7)";
        let next = "@\"public.next\"!(9)";
        let partial =
            "@\"public.partial.a\"!(1) | @\"public.partial.b\"!(2) | @\"public.partial.c\"!(3)";
        let calibration = finite_public_service(10_000_000).await;
        let (seed_cost, _) =
            successful_public_send_costs(&calibration, seed, &[("public.keep", 7)]).await;
        let (next_cost, _) =
            successful_public_send_costs(&calibration, next, &[("public.next", 9)]).await;
        let (partial_cost, largest_introduction) =
            successful_public_send_costs(&calibration, partial, &[
                ("public.partial.a", 1),
                ("public.partial.b", 2),
                ("public.partial.c", 3),
            ])
            .await;
        let funding = seed_cost.max(next_cost).max(largest_introduction);
        assert!(0 < funding && funding < partial_cost);
        let service = finite_public_service(funding).await;
        let seeded = public_eval(&service, seed).await;
        assert!(!seeded.output.contains("Error"), "{}", seeded.output);
        let expected = vec![models::rust::utils::new_gint_par(7, Vec::new(), false)];
        assert_eq!(public_values(&service, "public.keep").await, expected);

        let refused = public_eval(&service, partial).await;
        assert!(
            refused.output.contains("Errors received during evaluation"),
            "{}",
            refused.output
        );
        assert!(
            refused
                .output
                .contains("Computation ran out of phlogistons."),
            "{}",
            refused.output
        );
        {
            let runtime = service.runtime.lock().await;
            assert_eq!(runtime.cost.total_cost().value, funding);
            assert!(runtime.cost.last_oop_event().is_some());
            assert!(runtime
                .get_cost_event_log()
                .iter()
                .any(|event| event.kind == BillableKind::RSpaceProduce));
        }
        assert_eq!(public_values(&service, "public.keep").await, expected);
        for name in ["public.partial.a", "public.partial.b", "public.partial.c"] {
            assert!(
                public_values(&service, name).await.is_empty(),
                "partial effect on {name}"
            );
        }

        let empty = public_eval(&service, "Nil").await;
        assert!(!empty.output.contains("Error"), "{}", empty.output);
        {
            let runtime = service.runtime.lock().await;
            assert_eq!(runtime.cost.total_cost().value, 0);
            assert!(runtime.cost.last_oop_event().is_none());
            assert!(runtime.get_cost_event_log().is_empty());
            assert_eq!(runtime.cost.remaining().value, funding);
        }
        let valid = public_eval(&service, next).await;
        assert!(!valid.output.contains("Error"), "{}", valid.output);
        assert_eq!(public_values(&service, "public.next").await, vec![
            models::rust::utils::new_gint_par(9, Vec::new(), false),
        ]);
        assert_eq!(public_values(&service, "public.keep").await, expected);
        let runtime = service.runtime.lock().await;
        assert_eq!(runtime.cost.total_cost().value, next_cost);
        assert!(runtime.cost.last_oop_event().is_none());
        assert_eq!(service.f1r3lang.as_ref().unwrap().funding.value, funding);
    }

    #[tokio::test]
    async fn public_preparation_refusal_preserves_storage_and_next_request_runs() {
        let before = "@\"public.before\"!(11)";
        let after = "@\"public.after\"!(12)";
        let calibration = finite_public_service(10_000_000).await;
        let (seed_cost, _) =
            successful_public_send_costs(&calibration, before, &[("public.before", 11)]).await;
        let (after_cost, _) =
            successful_public_send_costs(&calibration, after, &[("public.after", 12)]).await;
        let funding = seed_cost.max(after_cost);
        let service = finite_public_service(funding).await;
        let seeded = public_eval(&service, before).await;
        assert!(!seeded.output.contains("Error"), "{}", seeded.output);
        let before_cost = service.runtime.lock().await.cost.total_cost();
        let before_events = service.runtime.lock().await.get_cost_event_log();
        let expected = public_values(&service, "public.before").await;
        assert_eq!(expected, vec![models::rust::utils::new_gint_par(
            11,
            Vec::new(),
            false
        )]);

        let refused = public_eval(&service, "new (").await;
        assert!(refused.output.starts_with("Error:"), "{}", refused.output);
        assert!(
            !refused.output.contains("Deployment cost:"),
            "{}",
            refused.output
        );
        assert_eq!(public_values(&service, "public.before").await, expected);
        {
            let runtime = service.runtime.lock().await;
            assert_eq!(runtime.cost.total_cost(), before_cost);
            assert_eq!(runtime.get_cost_event_log(), before_events);
        }

        let valid = public_eval(&service, after).await;
        assert!(!valid.output.contains("Error"), "{}", valid.output);
        assert_eq!(public_values(&service, "public.before").await, expected);
        assert_eq!(public_values(&service, "public.after").await, vec![
            models::rust::utils::new_gint_par(12, Vec::new(), false),
        ]);
        let runtime = service.runtime.lock().await;
        assert_eq!(runtime.cost.total_cost().value, after_cost);
        assert!(runtime.cost.last_oop_event().is_none());
        assert_eq!(service.f1r3lang.as_ref().unwrap().funding.value, funding);
    }

    #[tokio::test]
    async fn public_native_lookahead_refuses_forged_owner_without_reply() {
        let service = finite_public_service(10_000_000).await;
        let response = public_eval(
            &service,
            r#"new forged in {
                @"^spec-all-v2"!([2, "a", [[[], *forged, "Scalar", 0]]], "public.forged.reply")
            }"#,
        )
        .await;
        assert!(
            !response.output.starts_with("Error:"),
            "{}",
            response.output
        );
        let errors = public_values(
            &service,
            mettail_rholang_runtime::lookahead::SPEC_ERR_CHANNEL,
        )
        .await;
        assert_eq!(errors.len(), 1, "one typed authority refusal");
        let rendered = mettail_rholang_runtime::observation::render_par_text(&errors[0]);
        assert!(rendered.contains("not authorized for Reduce"), "{rendered}");
        assert!(public_values(&service, "public.forged.reply")
            .await
            .is_empty());
    }

    #[tokio::test]
    async fn public_host_only_lookahead_keeps_both_interleavings() {
        let service = finite_public_service(10_000_000).await;
        let response = public_eval(
            &service,
            r#"new reply in {
                @"^spec-all-v2"!(
                    [
                        2,
                        {
                            @"public.host-only.left"!(1) |
                            for (_ <- @"public.host-only.left") { Nil } |
                            @"public.host-only.right"!(2) |
                            for (_ <- @"public.host-only.right") { Nil }
                        },
                        []
                    ],
                    *reply
                ) |
                for (@success, @failure <- reply) {
                    @"public.host-only.success"!(success) |
                    @"public.host-only.failure"!(failure)
                }
            }"#,
        )
        .await;
        assert!(
            !response.output.starts_with("Error:"),
            "{}",
            response.output
        );
        assert!(public_values(
            &service,
            mettail_rholang_runtime::lookahead::SPEC_ERR_CHANNEL,
        )
        .await
        .is_empty());

        let success = public_values(&service, "public.host-only.success").await;
        let success = trace_set(&success);
        assert_eq!(
            success.len(),
            2,
            "two independent COMMs have two interleavings"
        );
        let first_key = success.next_value_key(&[]).expect("first interleaving key");
        let second_key = success
            .next_value_key(&first_key)
            .expect("second interleaving key");
        let first = success
            .leaf_at_encoded_key(&first_key)
            .expect("first interleaving trace");
        let second = success
            .leaf_at_encoded_key(&second_key)
            .expect("second interleaving trace");
        assert_ne!(first, second);
        let first = trace_states(&first);
        let second = trace_states(&second);
        assert_eq!(first.len(), second.len());
        assert_eq!(first.first(), second.first());
        assert_eq!(first.last(), second.last());

        let failure = public_values(&service, "public.host-only.failure").await;
        assert_eq!(trace_set(&failure).len(), 0);
        for sandbox_channel in ["public.host-only.left", "public.host-only.right"] {
            assert!(public_values(&service, sandbox_channel).await.is_empty());
        }
    }

    #[tokio::test]
    async fn public_lookahead_continues_a_returned_state() {
        let service = finite_public_service(10_000_000).await;
        let response = public_eval(
            &service,
            r#"new first, direct, again, traces, states in {
                first!(
                    @"public.chain.a"!(0) |
                    for (_ <- @"public.chain.a") { @"public.chain.b"!(0) } |
                    for (_ <- @"public.chain.b") { @"public.chain.done"!(0) }
                )[1] |
                direct!(
                    @"public.chain.a"!(0) |
                    for (_ <- @"public.chain.a") { @"public.chain.b"!(0) } |
                    for (_ <- @"public.chain.b") { @"public.chain.done"!(0) }
                )[*] |
                for (@success, @failure <- first) {
                    @"public.chain.first.success"!(success) |
                    @"public.chain.first.failure"!(failure) |
                    traces!(success.keys().toList())
                } |
                for (@[trace] <- traces) {
                    again!(trace.last())[*] |
                    states!(trace.last())
                } |
                for (@state <- states) { state } |
                for (@success, @failure <- direct) {
                    @"public.chain.direct.success"!(success) |
                    @"public.chain.direct.failure"!(failure)
                } |
                for (@success, @failure <- again) {
                    @"public.chain.again.success"!(success) |
                    @"public.chain.again.failure"!(failure)
                }
            }"#,
        )
        .await;
        assert!(
            !response.output.starts_with("Error:"),
            "{}",
            response.output
        );
        for channel in [
            mettail_rholang_runtime::lookahead::SPEC_ERR_CHANNEL,
            mettail_rholang_runtime::lookahead::SPEC_ALL_V2_CHANNEL,
            mettail_rholang_runtime::lookahead::SPEC_N_V2_CHANNEL,
        ] {
            assert!(
                public_values(&service, channel).await.is_empty(),
                "{channel}"
            );
        }

        let first = public_values(&service, "public.chain.first.success").await;
        let first = trace_set(&first);
        assert_eq!(first.len(), 1, "one branch still runs at step 1");
        let first_key = first.next_value_key(&[]).expect("one-step trace key");
        let first = first
            .leaf_at_encoded_key(&first_key)
            .expect("one-step trace");
        let first = trace_states(&first);
        assert_eq!(first.len(), 3);
        let first_failure = public_values(&service, "public.chain.first.failure").await;
        assert_eq!(trace_set(&first_failure).len(), 0);

        let direct = public_values(&service, "public.chain.direct.success").await;
        let direct = trace_set(&direct);
        assert_eq!(direct.len(), 1);
        let direct_key = direct.next_value_key(&[]).expect("unbounded trace key");
        let direct = direct
            .leaf_at_encoded_key(&direct_key)
            .expect("unbounded trace");
        let direct = trace_states(&direct);
        assert_eq!(direct.len(), 4);
        let direct_failure = public_values(&service, "public.chain.direct.failure").await;
        assert_eq!(trace_set(&direct_failure).len(), 0);

        let again = public_values(&service, "public.chain.again.success").await;
        let again = trace_set(&again);
        assert_eq!(again.len(), 1);
        let again_key = again.next_value_key(&[]).expect("continued trace key");
        let again = again
            .leaf_at_encoded_key(&again_key)
            .expect("continued trace");
        let again = trace_states(&again);
        assert!(again.len() >= 2);
        assert_eq!(again[0], first[2]);
        assert_eq!(again[1], again[0]);
        let again_failure = public_values(&service, "public.chain.again.failure").await;
        assert_eq!(trace_set(&again_failure).len(), 0);

        let mut joined = Vec::with_capacity(first.len() + again.len() - 2);
        joined.extend_from_slice(first);
        joined.extend_from_slice(&again[2..]);
        assert_eq!(joined, direct);

        assert_eq!(public_values(&service, "public.chain.done").await, vec![
            models::rust::utils::new_gint_par(0, Vec::new(), false),
        ]);
        for channel in ["public.chain.a", "public.chain.b"] {
            assert!(
                public_values(&service, channel).await.is_empty(),
                "{channel}"
            );
        }
    }

    #[tokio::test]
    async fn public_zero_bound_returns_the_subject_trace() {
        let service = finite_public_service(10_000_000).await;
        let response = public_eval(
            &service,
            r#"new zero, traces, states in {
                zero!(
                    @"public.zero.tick"!(1) |
                    for (@value <- @"public.zero.tick") { @"public.zero.out"!(value) }
                )[0] |
                for (@success, @failure <- zero) {
                    @"public.zero.success"!(success) |
                    @"public.zero.failure"!(failure) |
                    traces!(success.keys().toList())
                } |
                for (@[trace] <- traces) { states!(trace.last()) } |
                for (@state <- states) { state }
            }"#,
        )
        .await;
        assert!(
            !response.output.starts_with("Error:"),
            "{}",
            response.output
        );
        assert!(public_values(
            &service,
            mettail_rholang_runtime::lookahead::SPEC_ERR_CHANNEL,
        )
        .await
        .is_empty());

        let success = public_values(&service, "public.zero.success").await;
        let success = trace_set(&success);
        assert_eq!(success.len(), 1, "[0] returns one trace");
        let key = success.next_value_key(&[]).expect("zero-step trace key");
        let trace = success.leaf_at_encoded_key(&key).expect("zero-step trace");
        assert_eq!(trace_states(&trace).len(), 2);
        let failure = public_values(&service, "public.zero.failure").await;
        assert_eq!(trace_set(&failure).len(), 0);

        assert_eq!(public_values(&service, "public.zero.out").await, vec![
            models::rust::utils::new_gint_par(1, Vec::new(), false),
        ]);
        assert!(public_values(&service, "public.zero.tick").await.is_empty());
    }

    #[tokio::test]
    async fn actual_regex_application_uses_shared_provider_public_route() {
        use mettail_rholang_runtime::guard_discharge::LoweringOptions;
        use mettail_rholang_runtime::language_install::{
            decode_ddl_envelope, par_to_canonical_value, CanonicalValueLimits,
            EmptyRegistrySnapshot, LanguageInstallService,
        };
        use mettail_rholang_runtime::rholang_ast::RholangPreparationPolicy;
        use models::rhoapi::expr::ExprInstance;
        use models::rhoapi::Expr;
        use models::rust::epathmap_trie_codec::EPathMapMode;

        use crate::rust::runtime::f1r3lang::{inline_language_install_policy, F1r3langComposition};

        fn scalar(value: ExprInstance) -> Par {
            Par::default().with_exprs(vec![Expr {
                expr_instance: Some(value),
            }])
        }

        fn list(value: &Par) -> &[Par] {
            assert_eq!(
                value.exprs.len(),
                1,
                "expected one list expression: {value:?}"
            );
            match &value.exprs[0].expr_instance {
                Some(ExprInstance::EListBody(list)) => &list.ps,
                other => panic!("expected an observation list, got {other:?}"),
            }
        }

        async fn observation(runtime: &RhoRuntimeImpl, name: &str) -> Par {
            let channel = scalar(ExprInstance::GString(name.to_owned()));
            let data = runtime
                .get_data(&channel)
                .await
                .expect("observation channel read");
            assert_eq!(data.len(), 1, "expected exactly one observation on {name}");
            assert_eq!(data[0].a.pars.len(), 1, "expected one payload on {name}");
            data[0].a.pars[0].clone()
        }

        fn assert_observation(value: &Par, expected_prefix: &[Par]) {
            let fields = list(value);
            assert_eq!(fields.len(), expected_prefix.len() + 2);
            assert_eq!(&fields[..expected_prefix.len()], expected_prefix);
            assert_ne!(
                fields[expected_prefix.len()],
                Par::default(),
                "missing receipt"
            );
            assert_ne!(
                fields[expected_prefix.len() + 1],
                Par::default(),
                "missing usage"
            );
        }

        fn trace_pathmap(value: &Par) -> &models::rhoapi::EPathMap {
            assert_eq!(value.exprs.len(), 1, "expected one PathMap expression");
            match &value.exprs[0].expr_instance {
                Some(ExprInstance::EPathmapBody(map)) => map,
                other => panic!("expected a trace PathMap, got {other:?}"),
            }
        }

        fn reflected_text(owner: &str, text: &str) -> Par {
            let tag =
                models::rust::rholang::implicits::GPrivateBuilder::new_par_from_string(format!(
                    "{}{}.^dynamic-text:{}",
                    mettail_rholang_runtime::REFLECTED_TERM_ABI_PREFIX,
                    owner,
                    hex::encode(text.as_bytes()),
                ));
            models::rust::utils::new_elist_par(
                vec![tag],
                Vec::new(),
                false,
                None,
                Vec::new(),
                false,
            )
        }

        fn reflected_constructor(owner: &str, label: &str, children: Vec<Par>) -> Par {
            let tag = |label: &str| {
                models::rust::rholang::implicits::GPrivateBuilder::new_par_from_string(format!(
                    "{}{}.{}",
                    mettail_rholang_runtime::REFLECTED_TERM_ABI_PREFIX,
                    owner,
                    label,
                ))
            };
            let mut elements = vec![tag(label), tag("^gnd")];
            elements.extend(children);
            models::rust::utils::new_elist_par(elements, Vec::new(), false, None, Vec::new(), false)
        }

        let mut composition = F1r3langComposition::new(
            Arc::new(EmptyRegistrySnapshot),
            inline_language_install_policy(),
            RholangPreparationPolicy {
                max_source_bytes: 1_000_000,
                max_import_entries: 16,
                max_import_nodes: 4096,
                max_import_payload_bytes: 65_536,
                // Disabled by the DR-131 extension to F1R3Lang (user decision 1):
                // checked preparation has no work budget and no storage-unit budget.
                // max_preparation_work: 100_000_000,
                // max_preparation_units: 100_000_000,
                lowering: LoweringOptions::NO_DISCHARGE,
            },
            100_000_000,
            // Disabled by the DR-131 extension to F1R3Lang (user decision 1).
            // models::rust::host_work::HostWorkLimits::uniform(
            //     models::rust::host_work::HostWorkLimit::new(100_000_000),
            // ),
        )
        .unwrap();
        let declaration_source = include_str!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt.rho"
        ));
        let declaration = composition
            .evaluation
            .frontend
            .prepare(declaration_source, HashMap::new())
            .expect("independent expected declaration uses the checked frontend");
        let declaration =
            par_to_canonical_value(declaration.as_par(), CanonicalValueLimits::default())
                .expect("independent expected declaration is a canonical value");
        let expected_installer = LanguageInstallService::new(
            Arc::new(EmptyRegistrySnapshot),
            inline_language_install_policy(),
        );
        let expected_installation = expected_installer
            .install_all(decode_ddl_envelope(declaration).expect("canonical declaration envelope"))
            .expect("independent expected declaration installs");
        assert_eq!(expected_installation.exports.len(), 1);
        assert_eq!(expected_installation.exports[0].name, "Regex");
        let expected_owner = format!(
            "mettail-grammar-core-v1:{}",
            hex::encode(expected_installation.exports[0].receipt.fingerprint),
        );
        let mut stores = InMemoryStoreManager::new();
        let store = stores.eval_stores().await.unwrap();
        let mut runtime = create_runtime_from_kv_store_for_epoch(
            EventCodecEpoch::CostV2,
            store,
            Arc::new(HashMap::new()),
            false,
            &mut composition.definitions,
            Arc::new(Box::new(composition.evaluation.matcher.clone())),
            ExternalServices::noop(),
        )
        .await
        .expect("Regex application test runtime initializes");
        crate::rust::runtime::f1r3lang::ensure_eval_registry(&mut runtime)
            .await
            .expect("the production eval registry installs");
        // Disabled by the DR-131 extension to F1R3Lang (user decision 1): the
        // binding takes no host-work limits. The former call passed
        // `composition.evaluation.lookahead_host_work.clone()` and then
        // `.expect("finite test host-work policy")`.
        assert!(composition
            .evaluation
            .lookahead
            .bind_standalone_host(runtime.cost().clone()));
        let service = ReplGrpcServiceImpl::with_f1r3lang(runtime, composition.evaluation);
        let source = include_str!(concat!(env!("CARGO_MANIFEST_DIR"),
            "/../../mettail-module-dev/mettail-rust/rholang-runtime/tests/fixtures/regex_gslt_application.rho"));
        let response = service
            .eval(tonic::Request::new(EvalRequest {
                program: source.into(),
                print_unmatched_sends_only: false,
                language: "rho".into(),
            }))
            .await
            .unwrap()
            .into_inner();
        assert!(
            response.output.contains("Storage Contents"),
            "{}",
            response.output
        );
        assert!(
            !response.output.contains("Errors received"),
            "{}",
            response.output
        );
        let runtime = service.runtime.lock().await;
        let nullable_channel = scalar(ExprInstance::GString("regex.nullable".into()));
        assert!(
            !runtime
                .get_data(&nullable_channel)
                .await
                .expect("nullable channel read")
                .is_empty(),
            "Regex application produced no nullable observation; storage:\n{}",
            response.output
        );
        for channel in ["regex.nullable", "regex.match"] {
            assert_observation(&observation(&runtime, channel).await, &[scalar(
                ExprInstance::GBool(true),
            )]);
        }
        let success = observation(&runtime, "regex.lookahead.success").await;
        let success = trace_pathmap(&success);
        assert_eq!(success.mode(), EPathMapMode::Set);
        assert_eq!(success.len(), 1, "nullable(a?) must have one success trace");
        let first_key = success.next_value_key(&[]).expect("success trace key");
        let trace = success
            .leaf_at_encoded_key(&first_key)
            .expect("success trace member");
        let trace = list(&trace);
        assert!(trace.len() >= 2, "lookahead must record a guest transition");
        let expected_terminal =
            reflected_constructor(&expected_owner, "DoneBool", vec![reflected_constructor(
                &expected_owner,
                "BTrue",
                Vec::new(),
            )]);
        assert_ne!(trace.first(), trace.last(), "nullable(a?) must reduce");
        assert_eq!(
            trace.last(),
            Some(&expected_terminal),
            "nullable(a?) must produce doneBool(yes)"
        );
        let failure = observation(&runtime, "regex.lookahead.failure").await;
        let failure = trace_pathmap(&failure);
        assert_eq!(failure.mode(), EPathMapMode::Empty);
        assert_eq!(failure.len(), 0);
        let choices = observation(&runtime, "regex.lookahead.choices.success").await;
        let choices = trace_pathmap(&choices);
        assert_eq!(choices.mode(), EPathMapMode::Set);
        assert_eq!(
            choices.len(),
            2,
            "both installed rewrite choices must survive"
        );
        let first_choice = choices.next_value_key(&[]).expect("first choice trace key");
        let second_choice = choices
            .next_value_key(&first_choice)
            .expect("second choice trace key");
        assert_ne!(
            first_choice, second_choice,
            "proof-distinct traces need distinct keys"
        );
        assert!(choices.next_value_key(&second_choice).is_none());
        let mut guest_trace_lengths = Vec::with_capacity(2);
        let mut choice_traces = Vec::with_capacity(2);
        for key in [&first_choice, &second_choice] {
            let trace = choices
                .leaf_at_encoded_key(key)
                .expect("choice trace member");
            let trace = list(&trace);
            assert!(trace.len() >= 4, "each choice must include a guest rewrite");
            assert_eq!(
                trace.len() % 2,
                0,
                "guest-only path starts with input and saturation, then alternates proof and configuration"
            );
            assert_eq!(trace.last(), Some(&expected_terminal));
            guest_trace_lengths.push(trace.len());
            choice_traces.push(trace.to_vec());
        }
        let choice_failure = observation(&runtime, "regex.lookahead.choices.failure").await;
        let choice_failure = trace_pathmap(&choice_failure);
        assert_eq!(choice_failure.mode(), EPathMapMode::Empty);
        assert_eq!(choice_failure.len(), 0);
        let twins = observation(&runtime, "regex.lookahead.twins.success").await;
        let twins = trace_pathmap(&twins);
        assert_eq!(twins.mode(), EPathMapMode::Set);
        assert_eq!(
            twins.len(),
            2,
            "equal-target rewrite proofs must not coalesce"
        );
        let first_twin_key = twins.next_value_key(&[]).expect("first twin proof key");
        let second_twin_key = twins
            .next_value_key(&first_twin_key)
            .expect("second twin proof key");
        assert_ne!(first_twin_key, second_twin_key);
        assert!(twins.next_value_key(&second_twin_key).is_none());
        let first_twin = twins
            .leaf_at_encoded_key(&first_twin_key)
            .expect("first twin proof trace");
        let second_twin = twins
            .leaf_at_encoded_key(&second_twin_key)
            .expect("second twin proof trace");
        let first_twin = list(&first_twin);
        let second_twin = list(&second_twin);
        assert_ne!(first_twin, second_twin, "proof links must remain distinct");
        assert_eq!(first_twin.first(), second_twin.first());
        assert_eq!(first_twin.last(), Some(&expected_terminal));
        assert_eq!(second_twin.last(), Some(&expected_terminal));
        let twin_failure = observation(&runtime, "regex.lookahead.twins.failure").await;
        assert_eq!(trace_pathmap(&twin_failure).len(), 0);
        let mixed = observation(&runtime, "regex.lookahead.mixed.success").await;
        let mixed = trace_pathmap(&mixed);
        assert_eq!(mixed.mode(), EPathMapMode::Set);
        let expected_interleavings: usize =
            guest_trace_lengths.iter().map(|length| *length / 2).sum();
        assert_eq!(
            mixed.len(),
            expected_interleavings,
            "one host COMM must be schedulable at every boundary of each proof-distinct guest trace"
        );
        let mut key = Vec::new();
        for _ in 0..expected_interleavings {
            key = mixed.next_value_key(&key).expect("next mixed trace key");
            let trace = mixed.leaf_at_encoded_key(&key).expect("mixed trace member");
            let trace = list(&trace);
            assert!(
                guest_trace_lengths
                    .iter()
                    .any(|length| trace.len() == *length + 1),
                "mixed trace adds exactly one host COMM to a guest proof"
            );
            assert_eq!(trace.last(), Some(&expected_terminal));
        }
        assert!(mixed.next_value_key(&key).is_none());
        let mixed_failure = observation(&runtime, "regex.lookahead.mixed.failure").await;
        assert_eq!(trace_pathmap(&mixed_failure).len(), 0);
        let hole_success = observation(&runtime, "regex.lookahead.hole.success").await;
        let hole_success = trace_pathmap(&hole_success);
        assert_eq!(hole_success.mode(), EPathMapMode::Set);
        assert_eq!(hole_success.len(), 1, "received Pattern hole must reduce");
        let hole_key = hole_success
            .next_value_key(&[])
            .expect("received-hole success key");
        let hole_trace = hole_success
            .leaf_at_encoded_key(&hole_key)
            .expect("received-hole trace");
        let hole_trace = list(&hole_trace);
        assert!(hole_trace.len() >= 2);
        assert_eq!(hole_trace.last(), Some(&expected_terminal));
        let hole_failure = observation(&runtime, "regex.lookahead.hole.failure").await;
        assert_eq!(trace_pathmap(&hole_failure).len(), 0);
        let received_success = observation(&runtime, "regex.lookahead.received.success").await;
        let received_success = trace_pathmap(&received_success);
        assert_eq!(received_success.mode(), EPathMapMode::Set);
        assert_eq!(
            received_success.len(),
            1,
            "received FLT retains its checked owner"
        );
        let received_key = received_success
            .next_value_key(&[])
            .expect("received FLT trace key");
        let received_trace = received_success
            .leaf_at_encoded_key(&received_key)
            .expect("received FLT trace");
        let received_trace = list(&received_trace);
        let expected_pattern =
            reflected_constructor(&expected_owner, "POptional", vec![reflected_constructor(
                &expected_owner,
                "PLiteral",
                vec![reflected_text(&expected_owner, "a")],
            )]);
        assert_eq!(received_trace.first(), Some(&expected_pattern));
        assert_eq!(received_trace.last(), Some(&expected_pattern));
        let received_failure = observation(&runtime, "regex.lookahead.received.failure").await;
        assert_eq!(trace_pathmap(&received_failure).len(), 0);
        let speculation_error_channel = scalar(ExprInstance::GString(
            mettail_rholang_runtime::lookahead::SPEC_ERR_CHANNEL.into(),
        ));
        let speculation_errors = runtime
            .get_data(&speculation_error_channel)
            .await
            .expect("speculation error channel read");
        let rendered_errors = speculation_errors
            .iter()
            .flat_map(|datum| datum.a.pars.iter())
            .map(mettail_rholang_runtime::observation::render_par_text)
            .collect::<Vec<_>>();
        assert!(
            rendered_errors.is_empty(),
            "lookahead refusals: {rendered_errors:?}"
        );
        let request_channel = scalar(ExprInstance::GString(
            mettail_rholang_runtime::lookahead::SPEC_ALL_V2_CHANNEL.into(),
        ));
        let pending_requests = runtime
            .get_data(&request_channel)
            .await
            .expect("lookahead request channel read");
        let pending_requests = pending_requests
            .iter()
            .flat_map(|datum| datum.a.pars.iter())
            .map(mettail_rholang_runtime::observation::render_par_text)
            .collect::<Vec<_>>();
        assert!(
            pending_requests.is_empty(),
            "unserved v2 requests: {pending_requests:?}"
        );
        let composite_request_channel = scalar(ExprInstance::GString(
            mettail_rholang_runtime::lookahead::SPEC_ALL_V4_CHANNEL.into(),
        ));
        assert!(
            runtime
                .get_data(&composite_request_channel)
                .await
                .expect("mixed lookahead request channel read")
                .is_empty(),
            "unserved v4 mixed request"
        );
        let bounded_request_channel = scalar(ExprInstance::GString(
            mettail_rholang_runtime::lookahead::SPEC_N_V2_CHANNEL.into(),
        ));
        assert!(
            runtime
                .get_data(&bounded_request_channel)
                .await
                .expect("bounded lookahead request channel read")
                .is_empty(),
            "unserved v2 bounded request"
        );
        let native_success = observation(&runtime, "regex.lookahead.native.success").await;
        let native_success = trace_pathmap(&native_success);
        assert_eq!(native_success.mode(), EPathMapMode::Set);
        assert_eq!(native_success.len(), 1, "bound Scalar literal is quiescent");
        let native_key = native_success
            .next_value_key(&[])
            .expect("native Scalar trace key");
        let native_trace = native_success
            .leaf_at_encoded_key(&native_key)
            .expect("native Scalar trace");
        let native_trace = list(&native_trace);
        let native_value = scalar(ExprInstance::GString("a".into()));
        assert_eq!(native_trace.first(), Some(&native_value));
        assert_eq!(native_trace.last(), Some(&native_value));
        let native_failure = observation(&runtime, "regex.lookahead.native.failure").await;
        assert_eq!(trace_pathmap(&native_failure).len(), 0);
        let expected_fork_yes = reflected_constructor(&expected_owner, "ForkYes", Vec::new());
        let zero_success = observation(&runtime, "regex.lookahead.zero.success").await;
        let zero_success = trace_pathmap(&zero_success);
        assert_eq!(zero_success.mode(), EPathMapMode::Set);
        assert_eq!(zero_success.len(), 1, "[0] returns the subject trace");
        let zero_key = zero_success
            .next_value_key(&[])
            .expect("zero-step success key");
        let zero_trace = zero_success
            .leaf_at_encoded_key(&zero_key)
            .expect("zero-step success trace");
        assert_eq!(list(&zero_trace), [
            expected_fork_yes.clone(),
            expected_fork_yes.clone()
        ]);
        let zero_failure = observation(&runtime, "regex.lookahead.zero.failure").await;
        assert_eq!(trace_pathmap(&zero_failure).len(), 0);

        let one_success = observation(&runtime, "regex.lookahead.one.success").await;
        let one_success = trace_pathmap(&one_success);
        assert_eq!(one_success.mode(), EPathMapMode::Set);
        assert_eq!(
            one_success.len(),
            2,
            "[1] returns the finished and the running branch"
        );
        let expected_running = reflected_constructor(&expected_owner, "CallNullable", vec![
            expected_pattern.clone(),
        ]);
        let mut one_traces = Vec::with_capacity(2);
        let mut one_key = Vec::new();
        for _ in 0..2 {
            one_key = one_success
                .next_value_key(&one_key)
                .expect("next one-step success key");
            let trace = one_success
                .leaf_at_encoded_key(&one_key)
                .expect("one-step success trace");
            let trace = list(&trace);
            assert_eq!(trace.len(), 4);
            assert_eq!(trace[..2], [
                expected_fork_yes.clone(),
                expected_fork_yes.clone()
            ]);
            one_traces.push(trace.to_vec());
        }
        assert!(one_success.next_value_key(&one_key).is_none());
        assert!(one_traces
            .iter()
            .any(|trace| trace.last() == Some(&expected_terminal)));
        assert!(one_traces
            .iter()
            .any(|trace| trace.last() == Some(&expected_running)));
        let one_failure = observation(&runtime, "regex.lookahead.one.failure").await;
        assert_eq!(trace_pathmap(&one_failure).len(), 0);

        let continued_channel = scalar(ExprInstance::GString("regex.lookahead.continued".into()));
        let continued = runtime
            .get_data(&continued_channel)
            .await
            .expect("continued lookahead channel read");
        assert_eq!(continued.len(), 2, "each one-step trace is continued once");
        let mut joined_traces = Vec::with_capacity(continued.len());
        for datum in &continued {
            assert_eq!(datum.a.pars.len(), 1);
            let fields = list(&datum.a.pars[0]);
            assert_eq!(fields.len(), 2);
            assert_eq!(trace_pathmap(&fields[1]).len(), 0);
            let continued_success = trace_pathmap(&fields[0]);
            assert_eq!(continued_success.len(), 1);
            let continued_key = continued_success
                .next_value_key(&[])
                .expect("continued trace key");
            let continuation = continued_success
                .leaf_at_encoded_key(&continued_key)
                .expect("continued trace");
            let continuation = list(&continuation);
            assert!(continuation.len() >= 2);
            assert_eq!(continuation[0], continuation[1]);
            let prefix = one_traces
                .iter()
                .find(|trace| trace.last() == Some(&continuation[0]))
                .expect("a continuation starts at the last state of a one-step trace");
            let mut joined = Vec::with_capacity(prefix.len() + continuation.len() - 2);
            joined.extend_from_slice(prefix);
            joined.extend_from_slice(&continuation[2..]);
            joined_traces.push(joined);
        }
        assert_ne!(joined_traces[0], joined_traces[1]);
        for joined in &joined_traces {
            assert!(
                choice_traces.contains(joined),
                "a joined trace is a forkYes[*] choice trace"
            );
        }
        let derivative = observation(&runtime, "regex.derivative").await;
        let derivative_fields = list(&derivative);
        assert_eq!(derivative_fields.len(), 3);
        assert!(derivative_fields
            .iter()
            .all(|field| field != &Par::default()));
        assert_observation(&observation(&runtime, "regex.search").await, &[
            scalar(ExprInstance::GInt(2)),
            scalar(ExprInstance::GInt(6)),
            reflected_text(&expected_owner, "λλ"),
        ]);
        for (channel, expected) in [("regex.replace-first", "xba"), ("regex.replace", "xbx")] {
            assert_observation(&observation(&runtime, channel).await, &[reflected_text(
                &expected_owner,
                expected,
            )]);
        }
        assert_eq!(
            observation(&runtime, "regex.guard").await,
            scalar(ExprInstance::GString("abcb".into())),
        );
        assert_eq!(
            observation(&runtime, "regex.guard.input").await,
            scalar(ExprInstance::GString("ax".into())),
        );
        assert_eq!(
            observation(&runtime, "regex.guard.conjunction").await,
            scalar(ExprInstance::GString("abcb".into())),
        );
        assert_eq!(
            observation(&runtime, "regex.guard.conjunction.input").await,
            scalar(ExprInstance::GString("ax".into())),
        );
        assert_eq!(
            observation(&runtime, "regex.guard.disjunction").await,
            scalar(ExprInstance::GString("ax".into())),
        );
    }

    #[test]
    fn nonactivated_public_source_routes_fail_closed() {
        assert!(crate::rust::runtime::require_legacy_source_route("Signed deploy").is_err());
        assert!(crate::rust::runtime::require_legacy_source_route("LSP validation").is_err());
    }
}

#[async_trait::async_trait]
impl Repl for ReplGrpcServiceImpl {
    async fn run(
        &self,
        request: tonic::Request<CmdRequest>,
    ) -> Result<tonic::Response<ReplResponse>, tonic::Status> {
        let cmd_request = request.into_inner();
        let response = self
            .execute_code(&cmd_request.line, false)
            .await
            .map_err(|e| tonic::Status::internal(e.to_string()))?;

        Ok(tonic::Response::new(response))
    }

    async fn eval(
        &self,
        request: tonic::Request<EvalRequest>,
    ) -> Result<tonic::Response<ReplResponse>, tonic::Status> {
        let eval_request = request.into_inner();
        #[cfg(feature = "mettail-frontend")]
        if !matches!(
            eval_request.language.as_str(),
            "" | "rho" | "rholang" | "f1r3lang"
        ) {
            return Err(tonic::Status::invalid_argument(
                "Unsupported evaluation language",
            ));
        }
        let response = self
            .execute_code(
                &eval_request.program,
                eval_request.print_unmatched_sends_only,
            )
            .await
            .map_err(|e| tonic::Status::internal(e.to_string()))?;
        Ok(tonic::Response::new(response))
    }
}

#[cfg(all(test, not(feature = "mettail-frontend")))]
mod tests {
    use std::sync::Arc;

    use rholang::rust::interpreter::external_services::ExternalServices;
    use rholang::rust::interpreter::matcher::r#match::Matcher;
    use rholang::rust::interpreter::rho_runtime::create_runtime_from_kv_store;
    use rholang::rust::interpreter::system_processes::test_framework_contracts;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    use super::*;

    async fn create_test_runtime_with_stdout() -> RhoRuntimeImpl {
        let mut kvm = InMemoryStoreManager::new();
        let store = kvm.r_space_stores().await.unwrap();
        let runtime = create_runtime_from_kv_store(
            store,
            Arc::new(std::collections::HashMap::new()),
            true,
            &mut test_framework_contracts(),
            Arc::new(Box::new(Matcher)),
            ExternalServices::noop(),
        )
        .await
        .unwrap();

        runtime
    }

    #[tokio::test]
    async fn test_repl_service_run() {
        let runtime = create_test_runtime_with_stdout().await;
        let service = ReplGrpcServiceImpl::new(runtime);
        let request = tonic::Request::new(CmdRequest {
            line: "1 + 1".to_string(),
        });

        let result = service.run(request).await;
        assert!(result.is_ok());
        let response = result.unwrap().into_inner();
        assert!(response.output.contains("Storage Contents"));
    }

    #[tokio::test]
    async fn test_repl_service_eval() {
        let runtime = create_test_runtime_with_stdout().await;
        let service = ReplGrpcServiceImpl::new(runtime);
        let request = tonic::Request::new(EvalRequest {
            program: "1 + 1".to_string(),
            print_unmatched_sends_only: true,
            language: "rho".to_string(),
        });

        let result = service.eval(request).await;
        assert!(result.is_ok());

        let response = result.unwrap().into_inner();
        assert!(response.output.contains("Storage Contents"));
        assert!(response.output.contains("Resting diagnostics:"));
    }
}
