// See casper/src/test/scala/coop/rchain/casper/helper/RhoSpec.scala

use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use casper::rust::genesis::genesis::Genesis;
use casper::rust::helper::test_result_collector::{
    RhoTestAssertion, TestResult, TestResultCollector,
};
use casper::rust::util::rholang::tools::Tools;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::Signed;
use models::rhoapi::{BindPattern, ListParWithRandom, TaggedContinuation};
use models::rust::casper::protocol::casper_message::DeployData;
use models::rust::utils::new_gbool_par;
use rholang::rust::build::compile_rholang_source::CompiledRholangSource;
use rholang::rust::interpreter::errors::{illegal_argument_error, InterpreterError};
use rholang::rust::interpreter::matcher::r#match::Matcher;
use rholang::rust::interpreter::pretty_printer::PrettyPrinter;
use rholang::rust::interpreter::rho_runtime::{create_runtime_from_kv_store, RhoRuntime};
use rholang::rust::interpreter::rho_type::RhoString;
use rholang::rust::interpreter::system_processes::{byte_name, Definition};
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::r#match::Match;

use crate::genesis::contracts::test_util::TestUtil;
use crate::helper::process_context_ext::ProcessContextExt;
use crate::helper::{
    block_data_contract, casper_invalid_blocks_contract, deployer_id_contract, rho_logger_contract,
    secp256k1_sign_contract, sys_auth_token_contract,
};
use crate::util::genesis_builder::{GenesisBuilder, GenesisParameters};
use crate::util::rholang::resources::mk_test_rnode_store_manager_shared;

const SHARD_ID: &str = "root-shard";
const RHO_SPEC_PRIVATE_KEY: &str =
    "abaa20c1d578612b568a7c3d9b16e81c68d73b931af92cf79727e02011c558c6";
const RHO_SPEC_TIMESTAMP: i64 = 1559158671800;

pub struct RhoSpec {
    pub test_object: CompiledRholangSource,
    pub extra_non_genesis_deploys: Vec<Signed<DeployData>>,
    pub execution_timeout: Duration,
    pub genesis_parameters: GenesisParameters,
    enabled_tests: Option<Arc<HashSet<String>>>,
}

impl RhoSpec {
    pub fn new(
        test_object: CompiledRholangSource,
        extra_non_genesis_deploys: Vec<Signed<DeployData>>,
        execution_timeout: Duration,
    ) -> Self {
        Self {
            test_object,
            extra_non_genesis_deploys,
            execution_timeout,
            genesis_parameters: GenesisBuilder::build_genesis_parameters_with_defaults(None, None),
            enabled_tests: None,
        }
    }

    pub fn new_with_genesis_parameters(
        test_object: CompiledRholangSource,
        extra_non_genesis_deploys: Vec<Signed<DeployData>>,
        execution_timeout: Duration,
        genesis_parameters: GenesisParameters,
    ) -> Self {
        Self {
            test_object,
            extra_non_genesis_deploys,
            execution_timeout,
            genesis_parameters,
            enabled_tests: None,
        }
    }

    // Changed by the ca-canary merge of 2026-11-25 (DR-139 item 13; PoSV6 port): its only caller
    // was the retired PoSTest suite (D-JP-1). It was:
    // pub fn new_with_genesis_parameters_and_enabled_tests(
    //     test_object: CompiledRholangSource,
    //     extra_non_genesis_deploys: Vec<Signed<DeployData>>,
    //     execution_timeout: Duration,
    //     genesis_parameters: GenesisParameters,
    //     enabled_tests: Vec<String>,
    // ) -> Self {
    //     Self {
    //         test_object,
    //         extra_non_genesis_deploys,
    //         execution_timeout,
    //         genesis_parameters,
    //         enabled_tests: Some(Arc::new(enabled_tests.into_iter().collect())),
    //     }
    // }

    fn printer() -> PrettyPrinter { PrettyPrinter::new() }

    pub fn mk_test(&self, _test_name: &str, test_attempts: &HashMap<i64, Vec<RhoTestAssertion>>) {
        assert!(
            !test_attempts.is_empty(),
            "It doesn't make sense to have less than one attempt"
        );

        let (attempt, assertions) = test_attempts
            .iter()
            .find(|(_, assertions)| Self::has_failures(assertions))
            .map(|(k, v)| (*k, v.clone()))
            .unwrap_or_else(|| {
                let first = test_attempts.iter().next().unwrap();
                (*first.0, first.1.clone())
            });

        let clue_msg = |clue: &str| format!("{} (test attempt: {})", clue, attempt);

        let mut printer = Self::printer();

        for assertion in assertions {
            match assertion {
                RhoTestAssertion::RhoAssertEquals {
                    expected,
                    actual,
                    clue,
                    ..
                } => {
                    assert_eq!(
                        printer.build_string_from_message(&expected),
                        printer.build_string_from_message(&actual),
                        "{}",
                        clue_msg(&clue)
                    );
                    assert_eq!(expected, actual, "{}", clue_msg(&clue));
                }
                RhoTestAssertion::RhoAssertNotEquals {
                    unexpected,
                    actual,
                    clue,
                    ..
                } => {
                    assert_ne!(
                        printer.build_string_from_message(&unexpected),
                        printer.build_string_from_message(&actual),
                        "{}",
                        clue_msg(&clue)
                    );
                    assert_ne!(unexpected, actual, "{}", clue_msg(&clue));
                }
                RhoTestAssertion::RhoAssertTrue {
                    is_success, clue, ..
                } => {
                    assert!(is_success, "{}", clue_msg(&clue));
                }
            }
        }
    }

    // Note: Original Scala code has a bug here - it checks `_.isSuccess` instead of `!_.isSuccess`.
    // This was fixed in Rust to correctly return true when there are failures (not successes).
    pub fn has_failures(assertions: &[RhoTestAssertion]) -> bool {
        assertions.iter().any(|a| !a.is_success())
    }

    /// Runs the tests by executing get_results and iterating through assertions
    /// Original Scala:
    /// ```scala
    /// val result = getResults(testObject, extraNonGenesisDeploys, executionTimeout).runSyncUnsafe(Duration.Inf)
    /// result.assertions.foreach(mkTest)
    /// ```
    pub async fn run_tests(&self) -> Result<TestResult, InterpreterError> {
        let test_result_collector = Arc::new(TestResultCollector::new());

        let result = get_results_with_test_filter(
            &self.test_object,
            &self.extra_non_genesis_deploys,
            self.execution_timeout,
            self.genesis_parameters.clone(),
            test_result_collector,
            self.enabled_tests.clone(),
        )
        .await?;

        // Anti-vacuity guard: a suite that never reported completion or collected zero
        // assertions is a HARNESS failure, not a pass — it must never read as green. (Only the
        // framework path goes through `run_tests`; the low-level `failing_result_collector` /
        // `timeout` specs call `get_results` directly and legitimately inspect `has_finished`.)
        if !result.has_finished || result.assertions.is_empty() {
            return Err(InterpreterError::BugFoundError(format!(
                "RhoSpec suite '{}' did not complete (has_finished={}) or collected no assertions \
                 (count={}). The test runtime is likely missing genesis/registry state.",
                self.test_object.path,
                result.has_finished,
                result.assertions.len(),
            )));
        }

        // Run mkTest for each assertion
        for (test_name, test_attempts) in &result.assertions {
            self.mk_test(test_name, test_attempts);
        }

        Ok(result)
    }
}

pub fn test_framework_contracts(
    test_result_collector: Arc<TestResultCollector>,
    enabled_tests: Option<Arc<HashSet<String>>>,
) -> Vec<Definition> {
    vec![
        Definition {
            urn: "rho:test:assertAck".to_string(),
            fixed_channel: byte_name(101),
            arity: 5,
            body_ref: 101,
            handler: {
                let trc = test_result_collector.clone();
                Box::new(move |ctx| {
                    let trc = trc.clone();
                    Box::new(move |args| {
                        let trc = trc.clone();
                        let ctx = ctx.clone();
                        Box::pin(async move {
                            trc.handle_message(ctx, args).await;
                            Ok(vec![])
                        })
                    })
                })
            },
            remainder: None,
        },
        Definition {
            urn: "rho:test:testSuiteCompleted".to_string(),
            fixed_channel: byte_name(102),
            arity: 1,
            body_ref: 102,
            handler: {
                let trc = test_result_collector.clone();
                Box::new(move |ctx| {
                    let trc = trc.clone();
                    Box::new(move |args| {
                        let trc = trc.clone();
                        let ctx = ctx.clone();
                        Box::pin(async move {
                            trc.handle_message(ctx, args).await;
                            Ok(vec![])
                        })
                    })
                })
            },
            remainder: None,
        },
        Definition {
            urn: "rho:io:stdlog".to_string(),
            fixed_channel: byte_name(103),
            arity: 2,
            body_ref: 103,
            handler: Box::new(|ctx| {
                Box::new(move |args| {
                    let ctx = ctx.clone();
                    Box::pin(async move { rho_logger_contract::handle_message(ctx, args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:deployerId:make".to_string(),
            fixed_channel: byte_name(104),
            arity: 3,
            body_ref: 104,
            handler: Box::new(|ctx| {
                Box::new(move |args| {
                    let ctx = ctx.clone();
                    Box::pin(async move { deployer_id_contract::get(ctx, args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:crypto:secp256k1Sign".to_string(),
            fixed_channel: byte_name(105),
            arity: 3,
            body_ref: 105,
            handler: Box::new(|ctx| {
                Box::new(move |args| {
                    let ctx = ctx.clone();
                    Box::pin(async move { secp256k1_sign_contract::get(ctx, args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "sys:test:authToken:make".to_string(),
            fixed_channel: byte_name(106),
            arity: 1,
            body_ref: 106,
            handler: Box::new(|ctx| {
                Box::new(move |args| {
                    let ctx = ctx.clone();
                    Box::pin(async move { sys_auth_token_contract::get(ctx, args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:block:data:set".to_string(),
            fixed_channel: byte_name(107),
            arity: 3,
            body_ref: 107,
            handler: Box::new(|ctx| {
                Box::new(move |args| {
                    let ctx = ctx.clone();
                    Box::pin(async move { block_data_contract::set(ctx, args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:casper:invalidBlocks:set".to_string(),
            fixed_channel: byte_name(108),
            arity: 2,
            body_ref: 108,
            handler: Box::new(|ctx| {
                Box::new(move |args| {
                    let ctx = ctx.clone();
                    Box::pin(async move { casper_invalid_blocks_contract::set(ctx, args).await })
                })
            }),
            remainder: None,
        },
        Definition {
            urn: "rho:test:filter".to_string(),
            fixed_channel: byte_name(109),
            arity: 2,
            body_ref: 109,
            handler: {
                let enabled_tests = enabled_tests.clone();
                Box::new(move |ctx| {
                    let enabled_tests = enabled_tests.clone();
                    Box::new(move |args| {
                        let ctx = ctx.clone();
                        let enabled_tests = enabled_tests.clone();
                        Box::pin(async move {
                            let is_contract_call = ctx.contract_call();

                            if let Some((produce, _, _, args)) = is_contract_call.unapply(args) {
                                match args.as_slice() {
                                    [test_name_par, ack_channel] => {
                                        let Some(test_name) = RhoString::unapply(test_name_par)
                                        else {
                                            return Err(illegal_argument_error("test_filter"));
                                        };
                                        let include = enabled_tests
                                            .as_ref()
                                            .is_none_or(|tests| tests.contains(&test_name));
                                        let output =
                                            vec![new_gbool_par(include, Vec::new(), false)];
                                        produce(&output, ack_channel).await?;
                                        Ok(output)
                                    }
                                    _ => Err(illegal_argument_error("test_filter")),
                                }
                            } else {
                                Err(illegal_argument_error("test_filter"))
                            }
                        })
                    })
                })
            },
            remainder: None,
        },
    ]
}

pub async fn get_results(
    test_object: &CompiledRholangSource,
    other_libs: &[Signed<DeployData>],
    execution_timeout: Duration,
    genesis_parameters: GenesisParameters,
    test_result_collector: Arc<TestResultCollector>,
) -> Result<TestResult, InterpreterError> {
    get_results_with_test_filter(
        test_object,
        other_libs,
        execution_timeout,
        genesis_parameters,
        test_result_collector,
        None,
    )
    .await
}

pub async fn get_results_with_test_filter(
    test_object: &CompiledRholangSource,
    other_libs: &[Signed<DeployData>],
    execution_timeout: Duration,
    genesis_parameters: GenesisParameters,
    test_result_collector: Arc<TestResultCollector>,
    enabled_tests: Option<Arc<HashSet<String>>>,
) -> Result<TestResult, InterpreterError> {
    // The WHOLE pipeline runs under the execution bound, with a live phase
    // label folded into the timeout error. The bound must cover genesis
    // build and runtime setup, not just the test-source eval: a wedge in an
    // untimed phase is an unbounded hang, and the observed intermittent
    // wedge (all workers parked, zero runnable tasks — see the flake-hunt
    // wedge samples) must always surface as a bounded, phase-named failure.
    let phase = Arc::new(std::sync::Mutex::new("genesis-build"));
    let phase_in_body = phase.clone();
    let set_phase = move |name: &'static str| {
        *phase_in_body
            .lock()
            .expect("phase label mutex is never poisoned") = name;
    };

    // Clone the Consensus fs_bundle entries BEFORE `genesis_parameters`
    // moves into `build_genesis_with_parameters`.  They're needed later to
    // register the on-disk roots in the runtime's RootIdentityRegistry
    // (Dir entries) and to stage files into a per-test subdir with the
    // logical name on disk (File entries).
    let consensus_dir_entries: Vec<(String, std::path::PathBuf)> = genesis_parameters
        .2
        .fs_bundle
        .iter()
        .filter(|e| {
            e.consensus_mode
                == casper::rust::genesis::contracts::fs_genesis::BundleConsensusMode::Consensus
                && e.kind == casper::rust::genesis::contracts::fs_genesis::BundleEntryKind::Dir
        })
        .map(|e| (e.logical_name.clone(), e.canon_path.clone()))
        .collect();
    let consensus_file_entries: Vec<(String, std::path::PathBuf)> = genesis_parameters
        .2
        .fs_bundle
        .iter()
        .filter(|e| {
            e.consensus_mode
                == casper::rust::genesis::contracts::fs_genesis::BundleConsensusMode::Consensus
                && e.kind == casper::rust::genesis::contracts::fs_genesis::BundleEntryKind::File
        })
        .map(|e| (e.logical_name.clone(), e.canon_path.clone()))
        .collect();
    // Per-call Consensus File staging dir.  Mirrors fileio's
    // `casper/tests/helper/test_node.rs::project_bundle_per_validator`:
    // Consensus File entries emit `(canon_root, logical_file_name)` where
    // `logical_file_name` is a Rholang-visible bundle key, NOT the
    // on-disk file name.  Production boot stages the file into a per-
    // validator subdir under its logical name; the test harness mirrors
    // that pattern with a per-test staging dir so `safe_descend_verified
    // (<staging>, <logical_file_name>)` finds the file.
    //
    // Kept at `get_results` scope (outside the `body` async block) so
    // the `TempDir` outlives every reference the registry holds into
    // it.  `None` if there are no Consensus File entries.
    let consensus_file_staging: Option<tempfile::TempDir> = if consensus_file_entries.is_empty() {
        None
    } else {
        match tempfile::tempdir() {
            Ok(td) => Some(td),
            Err(e) => {
                return Err(InterpreterError::BugFoundError(format!(
                    "Failed to create Consensus File staging dir: {:?}",
                    e
                )));
            }
        }
    };

    let body = async {
        let parameter_vaults = genesis_parameters.2.vaults.clone();
        let mut genesis_builder = GenesisBuilder::new().with_vaults(parameter_vaults);
        let genesis = genesis_builder
            .build_genesis_with_parameters(Some(genesis_parameters))
            .await
            .map_err(|e| {
                InterpreterError::BugFoundError(format!("Failed to build genesis: {:?}", e))
            })?;

        // Run the suite against the GENESIS post-state (registry, ListOps, PoS, vaults, …), not a
        // fresh empty scope. Otherwise the RhoSpec framework — whose `testSuite` contracts are gated
        // on `rho:lang:listOps` (RhoSpecContract.rho) — never installs, no assertions are collected,
        // and every genesis spec passes VACUOUSLY. Open the same shared RSpace scope genesis was
        // written into and reset the runtime to the genesis root below.
        set_phase("store-open");
        let mut kvs_manager = mk_test_rnode_store_manager_shared(genesis.rspace_scope_id.clone());
        let r_store = kvs_manager.r_space_stores().await.map_err(|e| {
            InterpreterError::BugFoundError(format!("Failed to create RSpaceStore: {}", e))
        })?;

        // NOTE: In Scala, RSpacePlusPlus_RhoTypes.create() calls Rust via JNA, where Matcher
        // is created automatically (see rspace++/libs/rspace_rhotypes/src/lib.rs).
        // In pure Rust code (without JNA), we must create the Matcher explicitly here,
        // as RSpace::create(stores, matcher) requires it as a parameter.
        let matcher =
            Arc::new(Box::new(Matcher)
                as Box<
                    dyn Match<BindPattern, ListParWithRandom, TaggedContinuation>,
                >);

        let mut additional_system_processes =
            test_framework_contracts(test_result_collector.clone(), enabled_tests.clone());

        set_phase("runtime-create");
        let mut runtime = create_runtime_from_kv_store(
            r_store,
            Genesis::default_mergeable_tags_arc(),
            true,
            &mut additional_system_processes,
            matcher,
            rholang::rust::interpreter::external_services::ExternalServices::noop(),
        )
        .await
        .unwrap();

        // Register Consensus-mode fs_bundle entries into the runtime's
        // RootIdentityRegistry so Consensus-cap tests resolve the
        // `/@bundle/<logical>` path emitted by `format_bundle_for_rholang`
        // back to the operator-supplied on-disk root.  Production boot
        // does this via `node::setup::create_casper_infrastructure`'s
        // `register_consensus_bundle_roots`; the test harness mirrors
        // that pattern here.
        //
        // Dir entries: the Rholang-visible `canonRoot` is
        // `/@bundle/<logical_name>` and the handler's `rel` is the leaf
        // (empty for the Dir itself, or a child name).  Register
        // `/@bundle/<logical_name>` → `Root::capture(canon_path)`.
        //
        // File entries: the Rholang-visible `canonRoot` is
        // `/@bundle` (bare logical name) or `/@bundle/<parent-segments>`
        // (nested), and the handler's `rel` is the logical file name
        // — NOT the on-disk file name.  Stage the file into the per-
        // test `consensus_file_staging` dir under its logical name
        // (mirrors fileio's `project_bundle_per_validator` from
        // `casper/tests/helper/test_node.rs`), then register
        // `/@bundle[/<parent-segments>]` → that staging subdir.
        {
            use casper::rust::genesis::contracts::fs_genesis::BUNDLE_ROOT_PREFIX;
            use rholang::rust::interpreter::io::path::identity::Root;
            for (logical_name, canon_path) in &consensus_dir_entries {
                let logical =
                    std::path::PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/{logical_name}"));
                let captured = match Root::capture(canon_path) {
                    Ok(r) => r,
                    Err(e) => {
                        return Err(InterpreterError::BugFoundError(format!(
                            "Failed to capture Consensus Dir bundle root {:?}: {:?}",
                            canon_path, e
                        )));
                    }
                };
                runtime.fs_handles.root_registry.register(logical, captured);
            }

            if let Some(staging) = consensus_file_staging.as_ref() {
                let staging_root = staging.path();
                use std::collections::BTreeMap;
                use std::path::PathBuf;
                // Dedupe by on-disk staging root so a bundle with
                // two bare-logical File entries only registers
                // `/@bundle` → `<staging>` once.
                let mut registrations: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
                for (logical_name, canon_path) in &consensus_file_entries {
                    let on_disk_target = staging_root.join(logical_name);
                    if let Some(parent) = on_disk_target.parent() {
                        if let Err(e) = std::fs::create_dir_all(parent) {
                            return Err(InterpreterError::BugFoundError(format!(
                                "Failed to create Consensus File staging parent dir \
                                     {:?} for logical {:?}: {:?}",
                                parent, logical_name, e
                            )));
                        }
                    }
                    if let Err(e) = std::fs::copy(canon_path, &on_disk_target) {
                        return Err(InterpreterError::BugFoundError(format!(
                            "Failed to stage Consensus File {:?} -> {:?}: {:?}",
                            canon_path, on_disk_target, e
                        )));
                    }
                    // Compute the (logical_root, on_disk_root)
                    // split that matches `format_bundle_for_rholang`.
                    let logical_path = std::path::Path::new(logical_name);
                    let parent_rel = logical_path.parent().and_then(|p| p.to_str()).unwrap_or("");
                    let (logical_root, on_disk_root) = if parent_rel.is_empty() {
                        (
                            PathBuf::from(BUNDLE_ROOT_PREFIX),
                            staging_root.to_path_buf(),
                        )
                    } else {
                        (
                            PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/{parent_rel}")),
                            staging_root.join(parent_rel),
                        )
                    };
                    registrations.insert(logical_root, on_disk_root);
                }
                for (logical, on_disk) in registrations {
                    let captured = match Root::capture(&on_disk) {
                        Ok(r) => r,
                        Err(e) => {
                            return Err(InterpreterError::BugFoundError(format!(
                                "Failed to capture Consensus File staging root {:?}: {:?}",
                                on_disk, e
                            )));
                        }
                    };
                    runtime.fs_handles.root_registry.register(logical, captured);
                }
            }
        }

        // Position the runtime at the genesis post-state so the standard library / registry
        // (rho:lang:listOps, rho:system:pos, rho:vault:*, …) resolve for the test suite.
        set_phase("genesis-reset");
        runtime
            .reset(&Blake2b256Hash::from_bytes_prost(
                &genesis.genesis_block.body.state.post_state_hash,
            ))
            .await?;

        println!("Starting tests from {}", test_object.path);

        set_phase("rhospec-install");
        let runtime = setup_runtime(runtime, other_libs).await?;

        let rand = Blake2b512Random::create_from_length(128).split_short(1);

        set_phase("eval-test-source");
        TestUtil::eval_source(test_object, &runtime, rand).await
    };

    match tokio::time::timeout(execution_timeout, body).await {
        Ok(result) => result?,
        Err(_) => {
            return Err(timeout_error(
                execution_timeout,
                &phase.lock().expect("phase label mutex is never poisoned"),
                &test_object.path,
            ))
        }
    }

    Ok(test_result_collector.get_result())
}

/// Pipeline phase that evaluates the spec's Rholang source.
pub const EVAL_TEST_SOURCE_PHASE: &str = "eval-test-source";

const TIMEOUT_PREFIX: &str = "Timeout of ";
const TIMEOUT_PHASE_OPEN: &str = " expired in phase '";
const TIMEOUT_PHASE_CLOSE: &str = "' while executing test from ";

fn timeout_error(timeout: Duration, phase: &str, path: &str) -> InterpreterError {
    InterpreterError::BugFoundError(format!(
        "{TIMEOUT_PREFIX}{timeout:?}{TIMEOUT_PHASE_OPEN}{phase}{TIMEOUT_PHASE_CLOSE}{path}"
    ))
}

/// Phase a `run_tests` timeout expired in, or `None` when the error is not a
/// harness timeout. The encoder and decoder live together so a message
/// change cannot silently disable a caller's retry gate.
pub fn timeout_phase(err: &InterpreterError) -> Option<&str> {
    let InterpreterError::BugFoundError(message) = err else {
        return None;
    };
    let rest = message.strip_prefix(TIMEOUT_PREFIX)?;
    let start = rest.find(TIMEOUT_PHASE_OPEN)? + TIMEOUT_PHASE_OPEN.len();
    let end = rest[start..].find(TIMEOUT_PHASE_CLOSE)? + start;
    Some(&rest[start..end])
}

async fn setup_runtime<R: RhoRuntime>(
    runtime: R,
    extra_libs: &[Signed<DeployData>],
) -> Result<R, InterpreterError> {
    eval_deploy(&rho_spec_deploy(), &runtime).await?;

    for deploy in extra_libs {
        eval_deploy(deploy, &runtime).await?;
    }

    Ok(runtime)
}

async fn eval_deploy(
    deploy: &Signed<DeployData>,
    runtime: &impl RhoRuntime,
) -> Result<(), InterpreterError> {
    use models::rust::normalizer_env::normalizer_env_from_deploy;
    use rholang::rust::interpreter::system_processes::DeployData as SystemProcessDeployData;

    let rand = Tools::deploy_name_rng(deploy);
    let deploy_data = SystemProcessDeployData::from_deploy(deploy);

    runtime.set_deploy_data(deploy_data).await;

    TestUtil::eval(
        &deploy.data.term,
        runtime,
        normalizer_env_from_deploy(deploy).unwrap(),
        rand,
    )
    .await?;

    Ok(())
}

fn rho_spec_deploy() -> Signed<DeployData> {
    let sk_bytes = hex::decode(RHO_SPEC_PRIVATE_KEY).expect("Invalid RHO_SPEC_PRIVATE_KEY hex");
    let sk = PrivateKey::from_bytes(&sk_bytes);

    let code = crate::util::rholang::test_rho_loader::load_test_rho("RhoSpecContract.rho")
        .expect("Failed to load RhoSpecContract.rho");

    let compiled =
        CompiledRholangSource::new(code, HashMap::new(), "RhoSpecContract.rho".to_string())
            .expect("Failed to compile RhoSpecContract.rho");

    let deploy_data = DeployData {
        term: compiled.code,
        time_stamp: RHO_SPEC_TIMESTAMP,
        phlo_price: (0).into(),
        phlo_limit: i64::MAX,
        valid_after_block_number: 0,
        shard_id: SHARD_ID.to_string(),
        expiration_timestamp: None,
        parameters: Vec::new(),
    };

    Signed::create(deploy_data, Box::new(Secp256k1), sk).expect("Failed to sign RhoSpec deploy")
}

#[cfg(test)]
mod timeout_phase_tests {
    use super::*;

    #[test]
    fn timeout_phase_round_trips_the_encoded_phase() {
        let err = timeout_error(
            Duration::from_secs(60),
            EVAL_TEST_SOURCE_PHASE,
            "PoSTest.rho",
        );
        assert_eq!(timeout_phase(&err), Some(EVAL_TEST_SOURCE_PHASE));
    }

    #[test]
    fn timeout_phase_rejects_other_errors() {
        let err = InterpreterError::BugFoundError("Failed to create RSpaceStore: x".into());
        assert_eq!(timeout_phase(&err), None);
        assert_eq!(
            timeout_phase(&InterpreterError::UndefinedRequiredProtobufFieldError(
                "f".into()
            )),
            None
        );
    }
}
