// See node/src/main/scala/coop/rchain/node/runtime/Setup.scala
// Imports needed for function signature and return type
use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
use casper::rust::api::block_report_api::BlockReportAPI;
use casper::rust::blocks::ingest::block_ingest::{self, IngestSetup};
use casper::rust::blocks::proposer::proposer::{ProductionProposer, ProposerResult};
use casper::rust::casper::{Casper, MultiParentCasper};
use casper::rust::engine::casper_launch::CasperLaunch;
use casper::rust::errors::CasperError;
use casper::rust::metrics_constants::{
    PROPOSER_QUEUE_PENDING_METRIC, PROPOSER_QUEUE_REJECTED_TOTAL_METRIC, VALIDATOR_METRICS_SOURCE,
};
use casper::rust::state::instances::ProposerState;
use casper::rust::ProposeFunction;
use comm::rust::discovery::node_discovery::NodeDiscovery;
use comm::rust::p2p::packet_handler::PacketHandler;
use comm::rust::rp::connect::ConnectionsCell;
use comm::rust::transport::transport_layer::TransportLayer;
use futures::StreamExt;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::ApprovedBlock;
use shared::rust::shared::f1r3fly_event::{BlockFinalised, F1r3flyEvent};
use shared::rust::shared::f1r3fly_events::{EventStream, F1r3flyEvents};
use tokio::sync::mpsc::error::TrySendError;
use tokio::sync::{mpsc, oneshot, watch, RwLock};
use tokio::task::JoinSet;
use tracing::{debug, info, trace, warn};

use crate::rust::api::admin_web_api::AdminWebApi;
use crate::rust::api::web_api::WebApi;
use crate::rust::configuration::NodeConf;
use crate::rust::instances::validation_width::resolve_validation_width;
use crate::rust::runtime::api_servers::APIServers;
use crate::rust::runtime::node_runtime::{CasperLoop, EngineInit};
use crate::rust::web::block_info_enricher::TransferSummaries;
use crate::rust::web::reporting_routes::{ReportingHttpRoutes, ReportingRoutes};

const PROPOSER_QUEUE_MAX_PENDING: usize = 1_024;

type ProposerQueueEntry = (
    Arc<dyn Casper + Send + Sync>,
    bool,
    oneshot::Sender<ProposerResult>,
    u8,
);

fn proposer_queue_max_pending() -> usize { PROPOSER_QUEUE_MAX_PENDING }

fn block_report_prewarm_enabled(is_node_read_only: bool, dev_mode: bool) -> bool {
    is_node_read_only || dev_mode
}

/// Populate the `RootIdentityRegistry` from the operator's consensus-mode
/// static-provisioning entries so `/@bundle/<logical>` -> on-disk root
/// resolution works at Rholang-handler syscall time.
///
/// Composed Fs-genesis source (`format_bundle_for_rholang`, Shape A) emits
/// `BUNDLE_ROOT_PREFIX` ("/@bundle") for every consensus bundle entry's
/// Rholang-visible root.  `safe_descend`'s
/// `resolve_or_identity_gated_for_consensus` consults the registry to
/// map that virtual root to a real on-disk path.  Without this
/// registration, every consensus-mode cap read/write fails at
/// `identity.rs:315` with FSERR_UNSUPPORTED.
///
/// Mirrors `casper/tests/helper/rho_spec.rs:429-523` structurally so the
/// test-harness coverage transfers.
///
/// Convention:
///   * Dir entries: `/@bundle/<logical>` -> `Root::capture(operator_path)`.
///     The operator-declared directory IS the root; no staging.
///   * File entries: stage the operator-declared file at
///     `<data_dir>/fs_bundle_staging/<logical>`; register
///     `/@bundle` or `/@bundle/<parent-segs>` -> `Root::capture(<staging
///     dir>)`.  Multiple files sharing a parent segment collapse to one
///     registration via a BTreeMap dedupe.
///
/// Oracular entries bypass this path entirely (the resolver
/// short-circuits on `BundleConsensusMode::Oracular`).
///
/// # Preconditions
///
///   * **One node per `data_dir`.**  The staging layer writes
///     `<data_dir>/fs_bundle_staging/<logical>.partial` and renames
///     to the final path.  Two nodes sharing the same `data_dir`
///     would race on the same rename target — last writer wins,
///     and a crash mid-write can leave a `.partial` from one node
///     that the other overwrites next boot.  Each node must own
///     its own `data_dir`; this matches the single-validator-per-
///     host deployment model Casper CBC assumes anyway.
///   * **Local POSIX filesystem for `data_dir`.**  The Wave-B
///     fcntl bracket around read/write syscalls relies on POSIX
///     advisory-lock semantics; NFS and some shared-storage setups
///     have well-known fcntl gaps.  On those, a cooperating
///     sidecar reader can observe torn writes.
pub(crate) async fn register_consensus_bundle_roots(
    manager: &casper::rust::util::rholang::runtime_manager::RuntimeManager,
    provisioning: &crate::rust::configuration::file_io_provisioning::FileIoProvisioning,
    data_dir: &std::path::Path,
) -> Result<(), CasperError> {
    // Thin wrapper over the testable core: snapshot the manager's
    // registry and feed `register_consensus_static_root` back as the
    // allowed-roots callback.  Keeping the registry + callback as
    // explicit params lets the test module exercise the stage-and-
    // register logic without constructing a full `RuntimeManager`.
    let mut allowed_roots: Vec<std::path::PathBuf> = Vec::new();
    register_consensus_bundle_roots_core(
        &manager.root_registry,
        &mut allowed_roots,
        provisioning,
        data_dir,
    )?;
    // Log registry state at boot.  Operators diagnosing an
    // `FSERR_UNSUPPORTED: unregistered logical root` at deploy
    // time can grep for `consensus bundle root` in the node log
    // to see what IS registered.  Sort before iterating so the
    // log order is stable across nodes with identical config —
    // defense against the HashMap-iteration non-determinism in
    // the parent helper (file-staging dedupe uses a BTreeMap for
    // its own correctness, but Dir entries push in HashMap order).
    let mut sorted_roots = allowed_roots.clone();
    sorted_roots.sort();
    for root in &sorted_roots {
        tracing::info!(
            target: "f1r3fly.node.setup",
            on_disk_root = %root.display(),
            "consensus bundle root registered"
        );
    }
    tracing::info!(
        target: "f1r3fly.node.setup",
        count = allowed_roots.len(),
        file_entries = provisioning.consensus_static_files.len(),
        dir_entries = provisioning.consensus_static_dirs.len(),
        "register_consensus_bundle_roots: boot registration complete"
    );
    for root in allowed_roots {
        manager.register_consensus_static_root(root).await;
    }
    Ok(())
}

/// Testable core of `register_consensus_bundle_roots`.  Writes staging
/// files + registrations into the supplied `registry`; appends each
/// manager-visible consensus-static root (the staging dir for file
/// entries, the operator path for dir entries) to `allowed_roots`.
///
/// Separated from the manager-side wrapper so tests can drive it with
/// a bare `RootIdentityRegistry` + a `Vec` collector — constructing a
/// full `RuntimeManager` in a unit test is prohibitively expensive.
pub(crate) fn register_consensus_bundle_roots_core(
    registry: &rholang::rust::interpreter::io::path::identity::RootIdentityRegistry,
    allowed_roots: &mut Vec<std::path::PathBuf>,
    provisioning: &crate::rust::configuration::file_io_provisioning::FileIoProvisioning,
    data_dir: &std::path::Path,
) -> Result<(), CasperError> {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use casper::rust::genesis::contracts::fs_genesis::BUNDLE_ROOT_PREFIX;
    use rholang::rust::interpreter::io::path::identity::Root;

    if provisioning.consensus_static_dirs.is_empty()
        && provisioning.consensus_static_files.is_empty()
    {
        info!(
            target: "f1r3fly.setup.consensus_bundle_roots",
            "no consensus-mode bundle entries; skipping registration"
        );
        return Ok(());
    }

    let staging_root = data_dir.join("fs_bundle_staging");

    // Dir entries: register operator path directly.
    for (logical_name, entry) in &provisioning.consensus_static_dirs {
        let logical = PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/{logical_name}"));
        let captured = Root::capture(&entry.path).map_err(|e| {
            CasperError::Other(format!(
                "register_consensus_bundle_roots: capture Dir root {:?} \
                 for logical `{logical_name}` failed: {e:?}",
                entry.path
            ))
        })?;
        registry.register(logical, captured);
        allowed_roots.push(entry.path.clone());
        info!(
            target: "f1r3fly.setup.consensus_bundle_roots",
            logical = %logical_name,
            on_disk = ?entry.path,
            kind = "dir",
            "registered consensus bundle root"
        );
    }

    // File entries: stage then register.  Build a dedupe map keyed on
    // the logical_root string so N files sharing a parent collapse to
    // one registration (matches rho_spec.rs:508 BTreeMap behavior).
    if !provisioning.consensus_static_files.is_empty() {
        std::fs::create_dir_all(&staging_root).map_err(|e| {
            CasperError::Other(format!(
                "register_consensus_bundle_roots: create staging root {:?} failed: {e}",
                staging_root
            ))
        })?;

        let mut registrations: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();

        for (logical_name, entry) in &provisioning.consensus_static_files {
            let on_disk_target = staging_root.join(logical_name);
            if let Some(parent) = on_disk_target.parent() {
                std::fs::create_dir_all(parent).map_err(|e| {
                    CasperError::Other(format!(
                        "register_consensus_bundle_roots: create staging parent {:?} \
                         for logical `{logical_name}` failed: {e}",
                        parent
                    ))
                })?;
            }
            // Atomic copy: write to .partial then rename.  A crash
            // mid-copy leaves a `.partial` sidecar (operator-visible)
            // rather than a torn staging file.
            let partial = on_disk_target.with_extension({
                let mut e = on_disk_target
                    .extension()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default();
                if !e.is_empty() {
                    e.push('.');
                }
                e.push_str("partial");
                e
            });
            std::fs::copy(&entry.path, &partial).map_err(|e| {
                CasperError::Other(format!(
                    "register_consensus_bundle_roots: copy {:?} -> {:?} for \
                     logical `{logical_name}` failed: {e}",
                    entry.path, partial
                ))
            })?;
            std::fs::rename(&partial, &on_disk_target).map_err(|e| {
                CasperError::Other(format!(
                    "register_consensus_bundle_roots: rename {:?} -> {:?} failed: {e}",
                    partial, on_disk_target
                ))
            })?;

            // Mirror format_bundle_for_rholang's (root, rel) split:
            // bare logical name -> ("/@bundle", <staging_root>);
            // nested "cfg/x" -> ("/@bundle/cfg", <staging_root>/cfg).
            let logical_path = std::path::Path::new(logical_name);
            let parent_rel = logical_path.parent().and_then(|p| p.to_str()).unwrap_or("");
            let (logical_root, on_disk_root) = if parent_rel.is_empty() {
                (PathBuf::from(BUNDLE_ROOT_PREFIX), staging_root.clone())
            } else {
                (
                    PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/{parent_rel}")),
                    staging_root.join(parent_rel),
                )
            };
            registrations.insert(logical_root, on_disk_root);
            info!(
                target: "f1r3fly.setup.consensus_bundle_roots",
                logical = %logical_name,
                source = ?entry.path,
                staged = ?on_disk_target,
                kind = "file",
                "staged consensus bundle file"
            );
        }

        for (logical, on_disk) in registrations {
            let captured = Root::capture(&on_disk).map_err(|e| {
                CasperError::Other(format!(
                    "register_consensus_bundle_roots: capture File staging root \
                     {:?} failed: {e:?}",
                    on_disk
                ))
            })?;
            registry.register(logical.clone(), captured);
            allowed_roots.push(on_disk.clone());
            info!(
                target: "f1r3fly.setup.consensus_bundle_roots",
                logical_root = ?logical,
                on_disk_root = ?on_disk,
                "registered consensus bundle file-staging root"
            );
        }
    }

    Ok(())
}

pub async fn setup_node_program<T: TransportLayer + Send + Sync + Clone + 'static>(
    rp_connections: ConnectionsCell,
    rp_conf_cell: comm::rust::rp::rp_conf::RPConfCell,
    transport_layer: Arc<T>,
    conf: NodeConf,
    event_publisher: F1r3flyEvents,
    node_discovery: Arc<dyn NodeDiscovery + Send + Sync>,
    last_approved_block: Arc<Mutex<Option<ApprovedBlock>>>,
    observer: Option<Arc<casper::rust::soak_observer::ObserverController>>,
) -> Result<
    (
        Arc<dyn PacketHandler>,
        APIServers,
        CasperLoop,
        CasperLoop,
        EngineInit,
        Arc<dyn CasperLaunch>,
        ReportingHttpRoutes,
        Arc<dyn WebApi + Send + Sync + 'static>,
        Arc<dyn AdminWebApi + Send + Sync + 'static>,
        Option<ProductionProposer<T>>,
        mpsc::Receiver<ProposerQueueEntry>,
        mpsc::Sender<ProposerQueueEntry>,
        Arc<AtomicUsize>,
        usize,
        Option<Arc<RwLock<ProposerState>>>,
        JoinSet<()>,
        Option<Arc<ProposeFunction>>,
        Arc<casper::rust::api::block_report_api::BlockReportAPI>,
        block_storage::rust::key_value_block_store::KeyValueBlockStore,
        // Heartbeat dependencies
        Option<casper::rust::validator_identity::ValidatorIdentity>,
        Arc<casper::rust::engine::engine_cell::EngineCell>,
        casper::rust::casper_conf::HeartbeatConf,
        i32, // max_number_of_parents for heartbeat safety check
        casper::rust::heartbeat_signal::HeartbeatSignalRef,
        // Mergeable channels GC loop (optional - only when GC enabled)
        Option<CasperLoop>,
    ),
    CasperError,
> {
    info!(data_dir = ?conf.storage.data_dir, "Initializing key-value store manager");

    // Clone before moving conf.storage.data_dir into the kv-store manager —
    // register_consensus_bundle_roots (post-RuntimeManager-build) needs the
    // path to compute the staging root `<data_dir>/fs_bundle_staging/`.
    let data_dir_for_bundle_staging = conf.storage.data_dir.clone();

    // RNode key-value store manager / manages LMDB databases
    let mut rnode_store_manager = {
        use casper::rust::storage::rnode_key_value_store_manager::{
            deploy_storage_env_size, new_key_value_store_manager,
        };

        let deploy_max_bytes = conf.casper.deploy_admission.max_bytes;
        // Issue #1256: the deploy LMDB env is sized from the admission byte
        // limit so an over-configured node cannot admit more deploys than
        // the store can hold.
        tracing::info!(
            target: "f1r3fly.casper.deploy.storage",
            max_bytes = deploy_max_bytes,
            map_size = deploy_storage_env_size(Some(deploy_max_bytes)) as u64,
            "Deploy storage LMDB env sized from casper.deploy-admission.max-bytes"
        );
        new_key_value_store_manager(conf.storage.data_dir, None, Some(deploy_max_bytes))
    };

    // Block storage
    let block_store = {
        use block_storage::rust::key_value_block_store::KeyValueBlockStore;

        KeyValueBlockStore::create_from_kvm(&mut rnode_store_manager).await?
    };

    // Block DAG storage
    let block_dag_storage = {
        use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;

        BlockDagKeyValueStorage::ensure_metadata_schema(&mut rnode_store_manager).await?;
        BlockDagKeyValueStorage::new_with_hot_window(
            &mut rnode_store_manager,
            conf.casper.dag_hot_window_depth,
        )
        .await?
    };

    // This node's chain identity, as far as storage knows it. A node that
    // restarts on existing data has its genesis already, so the guard against
    // peers of a previous chain is live from the first message rather than
    // only once Casper reaches the running state. A fresh node gets nothing
    // here and learns its identity during bootstrap.
    {
        let conf = rp_conf_cell
            .read()
            .map_err(|e| CasperError::RuntimeError(format!("Failed to read RPConf: {}", e)))?;
        match block_dag_storage.genesis_hash()? {
            Some(genesis) => {
                conf.chain_id.set_once(genesis.clone()).map_err(|e| {
                    CasperError::RuntimeError(format!("Failed to publish chain identity: {}", e))
                })?;
                info!(
                    genesis = %models::rust::casper::pretty_printer::PrettyPrinter::build_string_bytes(&genesis),
                    "Chain identity seeded from storage"
                );
            }
            None => info!("Chain identity not known yet; it is learned during bootstrap"),
        }
    }

    // Repeat-deploy carrier-index watermark (same pattern as the LFB
    // migration above): the height since which every insert records carriers,
    // which gates the fast path's absence proofs. An empty database gets none
    // here — the history root is not known until genesis or restore completes.
    let carrier_index_watermark = block_dag_storage.ensure_carrier_watermark()?;
    info!(
        carrier_index_watermark = ?carrier_index_watermark,
        "repeat-deploy carrier index checked"
    );

    // Deploy storage
    let (deploy_storage, deploy_storage_arc) = {
        use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;

        let deploy_storage = KeyValueDeployStorage::new(&mut rnode_store_manager).await?;
        deploy_storage.set_rejection_log_bounds(
            conf.casper.offer_rejection_log_capacity,
            conf.casper.offer_rejection_reason_bytes,
        );
        let deploy_storage_arc = Arc::new(deploy_storage.clone());
        (deploy_storage, deploy_storage_arc)
    };

    // Buffer of deploys rejected during multi-parent merge; re-proposed in
    // subsequent blocks to avoid silent loss of otherwise-valid user deploys.
    let rejected_deploy_buffer_arc = {
        use block_storage::rust::deploy::key_value_deploy_storage::KeyValueRejectedDeployBuffer;

        let buffer = KeyValueRejectedDeployBuffer::new(&mut rnode_store_manager).await?;
        Arc::new(Mutex::new(buffer))
    };

    // Safety oracle (clique oracle implementation)
    let oracle = {
        use casper::rust::safety_oracle::CliqueOracleImpl;

        CliqueOracleImpl
    };

    // Estimator (stateless; parent bounds come from the shard conf per call)
    let estimator = casper::rust::estimator::Estimator::apply();

    // Determine if this node is a validator
    let is_validator = conf.casper.validator_private_key.is_some();
    info!(
        validator = is_validator,
        autopropose = conf.autopropose,
        "Node role determined"
    );

    // Create external services based on node type
    // Load OpenAI config from HOCON with environment variable override
    let external_services = {
        use rholang::rust::interpreter::external_services::ExternalServices;
        use rholang::rust::interpreter::ollama_service::OllamaConfig;
        use rholang::rust::interpreter::openai_service::OpenAIConfig;

        // Load config from HOCON values, with env vars taking priority
        let config = OpenAIConfig::from_config_values(
            conf.openai.enabled,
            conf.openai.api_key.clone(),
            conf.openai.validate_api_key,
            conf.openai.validation_timeout_sec,
        );
        let ollama_config = OllamaConfig::from_env();
        ExternalServices::for_node_type(is_validator, &config, &ollama_config)
    };

    // Runtime for `rnode eval`
    let eval_runtime = {
        use rholang::rust::interpreter::matcher::r#match::Matcher;
        use rholang::rust::interpreter::rho_runtime;
        use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

        let eval_stores = rnode_store_manager
            .eval_stores()
            .await
            .map_err(|e| CasperError::Other(format!("Failed to get eval stores: {}", e)))?;

        rho_runtime::create_runtime_from_kv_store(
            eval_stores,
            casper::rust::genesis::genesis::Genesis::default_mergeable_tags_arc(),
            false,
            &mut Vec::new(),
            Arc::new(Box::new(Matcher)),
            external_services.clone(),
        )
        .await?
    };

    // Runtime manager (play and replay runtimes)
    let validation_width = resolve_validation_width();
    let (runtime_manager, history_repo) = {
        use casper::rust::genesis::genesis::Genesis;
        use casper::rust::util::rholang::runtime_manager::{
            ExploratoryDeployConfig, ReplayLock, RuntimeManager,
        };
        use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

        let rspace_stores = rnode_store_manager
            .r_space_stores()
            .await
            .map_err(|e| CasperError::Other(format!("Failed to get rspace stores: {}", e)))?;

        let mergeable_store = RuntimeManager::mergeable_store(&mut rnode_store_manager).await?;

        // Cold-store GC bookkeeping (issue #1181). When the operator
        // enables `casper.enable-cold-gc-bookkeeping`, open the two
        // dedicated sub-DBs and wire an `LmdbColdGc`; otherwise use
        // `NoopColdGc` so the hot path is a cheap virtual call and no
        // extra files are touched.
        let cold_gc: std::sync::Arc<dyn rspace_plus_plus::rspace::history::cold_gc::ColdGc> =
            if conf.casper.enable_cold_gc_bookkeeping {
                let refcount = rnode_store_manager
                    .store("rspace-cold-refcount".to_string())
                    .await
                    .map_err(|e| {
                        CasperError::Other(format!("Failed to open rspace-cold-refcount: {}", e))
                    })?;
                let retention = rnode_store_manager
                    .store("rspace-retention-set".to_string())
                    .await
                    .map_err(|e| {
                        CasperError::Other(format!("Failed to open rspace-retention-set: {}", e))
                    })?;
                tracing::info!(
                "[Setup] cold-GC bookkeeping ENABLED (issue #1181); refcount + retention stores opened"
            );
                std::sync::Arc::new(
                    rspace_plus_plus::rspace::history::cold_gc_lmdb::LmdbColdGc::new(
                        refcount, retention,
                    ),
                )
            } else {
                std::sync::Arc::new(rspace_plus_plus::rspace::history::cold_gc::NoopColdGc)
            };

        tracing::debug!("[Setup] Creating RuntimeManager with history...");
        let result = RuntimeManager::create_with_history_config_with_cold_gc(
            rspace_stores,
            mergeable_store,
            Genesis::default_mergeable_tags_arc(),
            external_services.clone(),
            {
                let exploratory = ExploratoryDeployConfig::resolve(
                    conf.api_server.exploratory_deploy_max_concurrent,
                    conf.api_server.exploratory_deploy_phlo_limit,
                    conf.api_server.exploratory_deploy_execution_timeout,
                )?;
                tracing::info!(
                    max_concurrent = exploratory.max_concurrent,
                    derived = conf.api_server.exploratory_deploy_max_concurrent == 0,
                    "exploratory-deploy concurrency resolved"
                );
                exploratory
            },
            Arc::new(ReplayLock::with_permits(validation_width + 2)),
            cold_gc,
            conf.casper.enable_strict_missing_leaf,
        );
        tracing::debug!("[Setup] RuntimeManager created successfully");
        result
    };

    // Populate the RootIdentityRegistry from the operator's
    // consensus-mode static-provisioning entries BEFORE anything that
    // spawns a runtime (CasperLaunch below spawns via spawn_runtime,
    // which snapshots the manager's registry into each spawn via
    // broadcast_fs_slots).  Oracular entries bypass the registry;
    // observer nodes with no consensus provisioning fast-path through
    // the empty-input branch of the helper.
    register_consensus_bundle_roots(
        &runtime_manager,
        &conf.storage.file_io_provisioning,
        &data_dir_for_bundle_staging,
    )
    .await?;

    // Reporting runtime
    let reporting_runtime = {
        use casper::rust::reporting_casper;
        use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

        if conf.api_server.enable_reporting {
            // In reporting replay channels map is not needed
            let rspace_stores = rnode_store_manager
                .r_space_stores()
                .await
                .map_err(|e| CasperError::Other(format!("Failed to get rspace stores: {}", e)))?;
            reporting_casper::rho_reporter(
                &rspace_stores,
                runtime_manager.replay_lock(),
                rholang::rust::interpreter::external_services::ExternalServices::noop(),
            )
        } else {
            reporting_casper::noop()
        }
    };

    // RSpace state manager (for CasperLaunch)
    // Note: rnodeStateManager is created in Scala but never used, so we only create rspaceStateManager
    let rspace_state_manager = {
        use rspace_plus_plus::rspace::state::rspace_state_manager::RSpaceStateManager;

        let exporter = history_repo.exporter();
        let importer = history_repo.importer();
        RSpaceStateManager::new(exporter, importer)
    };

    // Engine dynamic reference
    let engine_cell = {
        use casper::rust::engine::engine_cell::EngineCell;

        match observer {
            Some(observer) => EngineCell::observed(observer),
            None => EngineCell::init(),
        }
    };

    // Read RPConf once for use in multiple places
    let rp_conf = rp_conf_cell
        .read()
        .map_err(|e| CasperError::Other(format!("Failed to read RPConf: {}", e)))?;

    // Runtime state requester: fetches rspace roots named as missing while the
    // node runs — the state a settled-history admission arrives without, and
    // the state a deferred replay is waiting on. Block ingest names roots on
    // `fetch_tx` and hears each fetch's outcome on `results`; Running routes
    // incoming StoreItemsMessage chunks to `items_tx`.
    let state_requester_handles = {
        let has_root_rm = runtime_manager.clone();
        let has_root: casper::rust::engine::lfs_horizon_requester::HasRootFn =
            Arc::new(move |root| has_root_rm.has_root(root));
        casper::rust::engine::runtime_state_requester::spawn(
            transport_layer.clone(),
            rp_conf.clone(),
            rspace_state_manager.importer.clone(),
            has_root,
        )
    };

    let (ingest, ingest_tasks) = block_ingest::spawn(IngestSetup {
        block_store: block_store.clone(),
        dag: block_dag_storage.clone(),
        transport: transport_layer.clone(),
        connections: rp_connections.clone(),
        conf: rp_conf.clone(),
        validation_width,
        max_number_of_parents: conf.casper.max_number_of_parents,
        state_root_fetch_tx: Some(state_requester_handles.fetch_tx.clone()),
        state_root_results: Some(state_requester_handles.results),
    })?;

    // Proposer instance
    let validator_identity_opt = {
        use casper::rust::validator_identity::ValidatorIdentity;

        ValidatorIdentity::from_private_key_with_logging(
            conf.casper.validator_private_key.as_deref(),
        )
    };

    // Clone validator_identity for heartbeat (used by both proposer and heartbeat)
    let validator_identity_for_heartbeat = validator_identity_opt.clone();

    let proposer = validator_identity_opt.map(|validator_identity| {
        use crypto::rust::private_key::PrivateKey;

        // Parse dummy deployer key from config
        let dummy_deploy_opt = conf
            .dev
            .deployer_private_key
            .as_ref()
            .and_then(|key_hex| hex::decode(key_hex).ok())
            .map(|bytes| {
                let private_key = PrivateKey::from_bytes(&bytes);
                // TODO: Make term for dummy deploy configurable - OLD
                (private_key, "Nil".to_string())
            });

        casper::rust::blocks::proposer::proposer::new_proposer(
            validator_identity,
            dummy_deploy_opt,
            runtime_manager.clone(),
            block_store.clone(),
            deploy_storage_arc.clone(),
            rejected_deploy_buffer_arc.clone(),
            transport_layer.clone(),
            rp_connections.clone(),
            rp_conf.clone(),
            event_publisher.clone(),
            conf.casper.heartbeat_conf.enabled,
        )
    });
    match &proposer {
        Some(_) => info!("Proposer initialized"),
        None => info!("Running without proposer"),
    }

    // Propose request is a tuple - Casper, async flag and deferred proposer result that will be resolved by proposer
    let proposer_queue_pending = Arc::new(AtomicUsize::new(0));
    let proposer_queue_max_pending = proposer_queue_max_pending();
    metrics::gauge!(
        PROPOSER_QUEUE_PENDING_METRIC,
        "source" => VALIDATOR_METRICS_SOURCE
    )
    .set(0.0);

    let (proposer_queue_tx, proposer_queue_rx) =
        mpsc::channel::<ProposerQueueEntry>(proposer_queue_max_pending);

    // Trigger propose function - wraps proposerQueue to provide propose functionality
    let trigger_propose_f_opt: Option<Arc<ProposeFunction>> = if proposer.is_some() {
        let queue_tx = proposer_queue_tx.clone();
        let queue_pending = proposer_queue_pending.clone();
        let queue_max_pending = proposer_queue_max_pending;
        Some(Arc::new(
            move |casper: Arc<dyn MultiParentCasper + Send + Sync>, is_async: bool| {
                let queue_tx = queue_tx.clone();
                let queue_pending = queue_pending.clone();
                // Downcast to Arc<dyn Casper + Send + Sync> for the queue (MultiParentCasper extends Casper)
                let casper_for_queue: Arc<dyn Casper + Send + Sync> = casper;

                Box::pin(async move {
                    debug!(async_mode = is_async, "Propose request enqueued");

                    // Guard against unbounded queue growth under high deploy/autopropose load.
                    let enqueue_reserved = queue_pending
                        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |curr| {
                            (curr < queue_max_pending).then_some(curr + 1)
                        })
                        .is_ok();
                    if !enqueue_reserved {
                        metrics::counter!(
                            PROPOSER_QUEUE_REJECTED_TOTAL_METRIC,
                            "source" => VALIDATOR_METRICS_SOURCE
                        )
                        .increment(1);
                        return Ok(ProposerResult::empty());
                    }
                    metrics::gauge!(
                        PROPOSER_QUEUE_PENDING_METRIC,
                        "source" => VALIDATOR_METRICS_SOURCE
                    )
                    .set(queue_pending.load(Ordering::Relaxed) as f64);

                    // Create oneshot channel
                    let (result_tx, result_rx) = oneshot::channel::<ProposerResult>();

                    // Send to proposer queue
                    match queue_tx
                        .send((casper_for_queue, is_async, result_tx, 0))
                        .await
                    {
                        Ok(()) => {}
                        Err(e) => {
                            let _ = queue_pending.fetch_sub(1, Ordering::AcqRel);
                            metrics::gauge!(
                                PROPOSER_QUEUE_PENDING_METRIC,
                                "source" => VALIDATOR_METRICS_SOURCE
                            )
                            .set(queue_pending.load(Ordering::Relaxed) as f64);
                            return Err(CasperError::Other(format!(
                                "Failed to send to proposer queue: {}",
                                e
                            )));
                        }
                    }

                    // Wait for result
                    result_rx.await.map_err(|e| {
                        warn!(error = %e, "Failed to enqueue propose request");
                        CasperError::Other(format!("Failed to receive proposer result: {}", e))
                    })
                })
            },
        ))
    } else {
        None
    };

    let propose_f_for_api = trigger_propose_f_opt.clone().filter(|_| conf.autopropose);

    // Proposer state ref - created if trigger_propose_f_opt exists
    // Wrapped in Arc for sharing across multiple API instances
    let proposer_state_ref_opt: Option<Arc<RwLock<ProposerState>>> = trigger_propose_f_opt
        .as_ref()
        .map(|_| Arc::new(RwLock::new(ProposerState::default())));

    // CasperLaunch - orchestrates the launch of the Casper consensus
    // Create heartbeat signal reference - starts empty, will be set when heartbeat starts
    // Created outside the block so it can be returned for use by HeartbeatProposer
    let heartbeat_signal_ref = casper::rust::heartbeat_signal::new_heartbeat_signal_ref();

    let casper_launch = {
        // Determine which propose function to use based on autopropose config
        // Startup-propose on direct-to-Running path was tied to the former
        // `connect_to_existing_network`; removed in #1059 as part of the
        // unified Initializing resume. Validators still propose at their
        // regular heartbeat cadence once Running.
        info!(
            autopropose = conf.autopropose,
            heartbeat = conf.casper.heartbeat_conf.enabled,
            standalone = conf.standalone,
            "Initializing CasperLaunch"
        );
        // Create CasperLaunch with all dependencies
        Arc::new(casper::rust::engine::casper_launch::CasperLaunchImpl::new(
            // Infrastructure dependencies
            transport_layer.clone(),
            rp_conf.clone(),
            rp_connections.clone(),
            last_approved_block,
            event_publisher.clone(),
            Arc::new(engine_cell.clone()),
            block_store.clone(),
            block_dag_storage.clone(),
            deploy_storage,
            rejected_deploy_buffer_arc.clone(),
            rspace_state_manager,
            Arc::new(runtime_manager.clone()),
            estimator.clone(),
            // Explicit parameters
            ingest,
            conf.casper.clone(),
            !conf.protocol_client.disable_lfs,
            conf.protocol_server.disable_state_exporter,
            heartbeat_signal_ref.clone(),
            conf.standalone,
            casper::rust::engine::casper_launch::deploy_heartbeat_wake_for_node(
                conf.autopropose,
                &trigger_propose_f_opt,
            ),
            {
                // Project the merged FileIoProvisioning into the
                // bundle format `fs_generator` consumes.  Combines
                // config-file entries with CLI `--*-static-*` flags
                // (threaded through `conf.storage.cli_*` by
                // `ConfigMapper::override_config_values`) and runs
                // boot-time invariants (canonicity, mode whitelist,
                // PB-M-16 bucket disjointness, forbidden chars,
                // cross-source name conflicts).  On validation
                // failure we panic: an invalid provisioning would
                // yield a genesis block no validator could accept,
                // so failing loud at boot is the correct outcome.
                let merged = crate::rust::configuration::provisioning_merge::merge_and_validate(
                    conf.storage.file_io_provisioning.clone(),
                    conf.storage.cli_oracle_static_files.clone(),
                    conf.storage.cli_oracle_static_dirs.clone(),
                    conf.storage.cli_consensus_static_files.clone(),
                    conf.storage.cli_consensus_static_dirs.clone(),
                )
                .unwrap_or_else(|errs| {
                    let msg = errs
                        .iter()
                        .map(|e| format!("  - {e}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    panic!(
                        "static-provisioning validation failed at boot; refusing \
                             to proceed to genesis:\n{msg}"
                    );
                });
                crate::rust::configuration::provisioning_merge::project_bundle(&merged)
            },
            Some(state_requester_handles.items_tx.clone()),
        )) as Arc<dyn CasperLaunch>
    };
    info!("CasperLaunch initialized");

    // Packet handler - handles incoming Casper protocol messages
    // Note: Scala has a commented-out fairDispatcher option (Setup.scala:268-277) that uses
    // round-robin dispatching with queue management. Currently using simple handler.
    let packet_handler = casper::rust::util::comm::casper_packet_handler::CasperPacketHandler::new(
        engine_cell.clone(),
    );
    let packet_handler: Arc<dyn PacketHandler> = Arc::new(packet_handler);

    // Reporting store - storage for block event reports with LZ4 compression
    let reporting_store =
        casper::rust::report_store::report_store(&mut rnode_store_manager).await?;

    // Block Report API - API for block reporting
    let block_report_api = casper::rust::api::block_report_api::BlockReportAPI::new(
        reporting_runtime,
        reporting_store,
        engine_cell.clone(),
        block_store.clone(),
        oracle,
        conf.dev_mode,
    )
    .with_report_cache_retention(conf.api_server.report_cache_retention_blocks);

    // API Servers - gRPC services for REPL, Deploy, Propose, and LSP
    let is_node_read_only = conf.casper.validator_private_key.is_none();

    let block_report_api_for_return = block_report_api.clone();

    // Transfer unforgeable channel — used for transfer extraction from block reports
    let transfer_unforgeable = {
        use crate::rust::web::transaction::transfer_unforgeable;
        transfer_unforgeable()
    };

    // Shared is_ready flag — set to true when engine enters Running state.
    // Used by both HTTP and gRPC status endpoints.
    let is_ready = Arc::new(AtomicBool::new(false));

    let event_stream = event_publisher.consume();
    let reports = if block_report_prewarm_enabled(is_node_read_only, conf.dev_mode) {
        const PREWARM_QUEUE_CAPACITY: usize = 64;
        let (report_tx, mut report_rx) = mpsc::channel::<BlockFinalised>(PREWARM_QUEUE_CAPACITY);
        let report_api = block_report_api.clone();
        let transfer_unforgeable_for_reports = transfer_unforgeable.clone();
        let event_pub_for_reports = event_publisher.clone();
        let report_dag = block_dag_storage.clone();
        let (recover, recovery_requested) = watch::channel(());
        let reported = Arc::new(parking_lot::Mutex::new(RecentBlockReports::default()));
        let live_reported = reported.clone();
        let live_report_api = report_api.clone();
        let live_engine_cell = engine_cell.clone();
        let recovery_engine_cell = engine_cell.clone();
        let live_recover = recover.clone();
        let live_transfer = transfer_unforgeable_for_reports.clone();
        let live_events = event_pub_for_reports.clone();

        let startup_height = report_dag.last_finalized_height().unwrap_or(0);
        let startup_history = load_startup_report_history(startup_height, || {
            let history_dag = report_dag.clone();
            let history_api = report_api.clone();
            async move {
                tokio::task::spawn_blocking(move || {
                    startup_finalized_report_hashes(&history_dag, &history_api)
                })
                .await?
            }
        })
        .await;

        tokio::spawn(async move {
            while let Some(finalized) = report_rx.recv().await {
                metrics::gauge!("block_report.prewarm_queue_depth", "source" => "node")
                    .set(report_rx.len() as f64);
                handle_block_finalized(
                    &live_report_api,
                    &live_engine_cell,
                    &live_transfer,
                    &live_events,
                    finalized,
                    &live_reported,
                    &live_recover,
                )
                .await;
            }
        });
        tokio::spawn(async move {
            let recover_once = || {
                recover_block_reports(
                    &report_dag,
                    &report_api,
                    &recovery_engine_cell,
                    &transfer_unforgeable_for_reports,
                    &event_pub_for_reports,
                    &reported,
                    &startup_history,
                )
            };
            run_report_recovery(recovery_requested, recover_once).await;
        });
        Some((report_tx, recover))
    } else {
        None
    };
    tokio::spawn(consume_runtime_events(
        event_stream,
        is_ready.clone(),
        reports,
    ));

    // Clone trigger_propose_f_opt before passing to api_servers since we'll use it later for web_api, admin_web_api, and return value
    let trigger_propose_f_opt_for_web_api = trigger_propose_f_opt.clone();
    let trigger_propose_f_opt_for_admin_web_api = trigger_propose_f_opt.clone();
    let trigger_propose_f_opt_for_return = trigger_propose_f_opt.clone();

    // Clone proposer_state_ref_opt before passing to api_servers since we'll use it later for admin_web_api and return value
    let proposer_state_ref_opt_for_admin_web_api = proposer_state_ref_opt.clone();
    let proposer_state_ref_opt_for_return = proposer_state_ref_opt.clone();

    let api_servers = APIServers::build(
        eval_runtime,
        trigger_propose_f_opt,
        proposer_state_ref_opt,
        conf.api_server.max_blocks_limit as i32,
        conf.dev_mode,
        propose_f_for_api,
        block_report_api,
        transfer_unforgeable.clone(),
        conf.protocol_server.network_id.clone(),
        conf.casper.shard_name.clone(),
        conf.casper.min_phlo_price.clone(),
        conf.casper.genesis_block_data.native_token_name.clone(),
        conf.casper.genesis_block_data.native_token_symbol.clone(),
        conf.casper.genesis_block_data.native_token_decimals,
        is_validator,
        is_node_read_only,
        engine_cell.clone(),
        block_store.clone(),
        rp_conf_cell.clone(),
        rp_connections.clone(),
        node_discovery.clone(),
        conf.casper.genesis_block_data.epoch_length,
        is_ready.clone(),
    );

    // Reporting HTTP Routes - REST API for block reporting and tracing
    // Note: In Rust with Axum, BlockReportAPI is accessed via State extraction
    // at runtime rather than being captured at route creation time
    let reporting_routes = ReportingRoutes::create_router();

    // Casper loop: until casper runs, lets the engine act on each tick.
    let casper_loop = {
        let engine_cell_clone = engine_cell.clone();
        let casper_loop_interval = conf.casper.casper_loop_interval;

        move || -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> {
            let engine_cell = engine_cell_clone.clone();

            Box::pin(async move {
                let engine = engine_cell.get().await;
                if engine.with_casper().is_none() {
                    trace!("Casper not initialized yet; no-casper tick");
                    if let Err(err) = engine.on_no_casper_tick().await {
                        warn!("no-casper tick failed: {}", err);
                    }
                }
                tokio::time::sleep(casper_loop_interval).await;
                Ok::<(), CasperError>(())
            })
        }
    };

    // Update Fork Choice Loop - requests fork choice tips if node is stuck
    // Broadcast fork choice tips request if current fork choice is more than
    // `forkChoiceStaleThreshold` old, which indicates the node might be stuck.
    // For details, see Running::update_fork_choice_tips_if_stuck description.
    let update_fork_choice_loop = {
        let engine_cell_clone = engine_cell.clone();
        let transport_layer_clone = transport_layer.clone();
        let rp_connections_clone = rp_connections.clone();
        let rp_conf_cell_clone = rp_conf_cell.clone();
        let fork_choice_check_interval = conf.casper.fork_choice_check_if_stale_interval;
        let fork_choice_stale_threshold = conf.casper.fork_choice_stale_threshold;

        move || -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> {
            let engine_cell = engine_cell_clone.clone();
            let transport_layer = transport_layer_clone.clone();
            let rp_connections = rp_connections_clone.clone();
            let rp_conf_cell = rp_conf_cell_clone.clone();

            Box::pin(async move {
                // Sleep first
                tokio::time::sleep(fork_choice_check_interval).await;

                // Read current RPConf
                let rp_conf = rp_conf_cell
                    .read()
                    .map_err(|e| CasperError::Other(e.to_string()))?;

                debug!(stale_threshold = ?fork_choice_stale_threshold, "Checking fork choice staleness");
                // Call the standalone function
                casper::rust::engine::running::update_fork_choice_tips_if_stuck(
                    &engine_cell,
                    &transport_layer,
                    &rp_connections,
                    &rp_conf,
                    fork_choice_stale_threshold,
                )
                .await?;

                Ok::<(), CasperError>(())
            })
        }
    };

    // Engine Init - reads engine from engine cell and calls init
    let engine_init = {
        let engine_cell_clone = engine_cell.clone();

        move || -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> {
            let engine_cell = engine_cell_clone.clone();

            Box::pin(async move {
                let engine = engine_cell.get().await;
                engine.init().await?;
                Ok::<(), CasperError>(())
            })
        }
    };

    // Scala has: runtimeCleanup = NodeRuntime.cleanup(rnodeStoreManager)
    // But it's commented out in NodeRuntime.scala line 321:
    //   //_ <- addShutdownHook(servers, runtimeCleanup, blockStore)
    //
    // Rust implementation notes:
    // - The store managers (LmdbDirStoreManager, LmdbStoreManager) have both:
    //   1. async shutdown() methods for graceful cleanup
    //   2. Drop implementations for fallback cleanup
    // - shutdown() should be called explicitly for proper async cleanup
    // - This should be implemented in the main runtime's signal handler
    //   (SIGTERM, SIGINT, etc.) before program exit
    // - For now, Drop implementations will handle cleanup on program exit
    //
    // When implementing, add shutdown call like:
    //   rnode_store_manager.shutdown().await?;

    // Web API - HTTP REST API implementation
    let web_api = {
        use crate::rust::api::web_api::WebApiImpl;

        let is_node_read_only = conf.casper.validator_private_key.is_none();

        // Conditional propose function for autopropose.
        // Expose deploy-triggered propose from REST API whenever autopropose is enabled.
        let trigger_propose_f = if conf.autopropose {
            trigger_propose_f_opt_for_web_api
        } else {
            None
        };

        WebApiImpl::new(
            conf.api_server.max_blocks_limit as i32,
            conf.dev_mode,
            conf.protocol_server.network_id.clone(),
            conf.casper.shard_name.clone(),
            conf.casper.min_phlo_price.clone(),
            conf.casper.genesis_block_data.native_token_name.clone(),
            conf.casper.genesis_block_data.native_token_symbol.clone(),
            conf.casper.genesis_block_data.native_token_decimals,
            is_validator,
            is_node_read_only,
            block_report_api_for_return.clone(),
            transfer_unforgeable,
            Arc::new(engine_cell.clone()),
            rp_conf_cell.clone(),
            rp_connections.clone(),
            node_discovery.clone(),
            trigger_propose_f,
            conf.casper.genesis_block_data.epoch_length,
            conf.casper.genesis_block_data.quarantine_length,
            is_ready.clone(),
        )
    };

    // Admin Web API - Admin HTTP REST API implementation
    let admin_web_api = {
        use crate::rust::api::admin_web_api::AdminWebApiImpl;

        AdminWebApiImpl::new(
            trigger_propose_f_opt_for_admin_web_api,
            proposer_state_ref_opt_for_admin_web_api,
            Arc::new(engine_cell.clone()),
        )
    };

    // Mergeable Channels GC Loop - background garbage collection for mergeable channel data
    // Only created when GC is enabled in config (required for multi-parent mode)
    let mergeable_channels_gc_loop: Option<CasperLoop> = if conf.casper.enable_mergeable_channel_gc
    {
        let gc_block_dag_storage = block_dag_storage.clone();
        let gc_block_store = block_store.clone();
        let gc_runtime_manager = Arc::new(runtime_manager.clone());
        // tokio::sync::Mutex, not parking_lot: the fallback (non-multi-thread)
        // path below holds the guard across the `collect_garbage().await`, and
        // only a Send guard can cross an await point in this boxed future.
        let gc_state = Arc::new(tokio::sync::Mutex::new(
            casper::rust::util::mergeable_channels_gc::GcSweep::new(),
        ));
        let gc_interval = conf.casper.mergeable_channels_gc_interval;
        let gc_engine_cell = engine_cell.clone();

        Some(Arc::new(
            move || -> Pin<Box<dyn Future<Output = Result<(), CasperError>> + Send>> {
                use casper::rust::util::mergeable_channels_gc;

                let gc_block_dag_storage = gc_block_dag_storage.clone();
                let gc_block_store = gc_block_store.clone();
                let gc_runtime_manager = gc_runtime_manager.clone();
                let gc_engine_cell = gc_engine_cell.clone();
                let gc_state = gc_state.clone();
                let gc_interval = gc_interval;

                Box::pin(async move {
                    // Sleep for the configured interval
                    tokio::time::sleep(gc_interval).await;

                    // The GC anchors deletion on a finalized floor, so it must
                    // run on the SAME shard conf as consensus — the running
                    // casper's (chain-adopted at hash_set_casper), never a
                    // second locally-derived copy. No casper yet = no floor to
                    // anchor on; skip the pass.
                    let engine = gc_engine_cell.get().await;
                    let Some(gc_casper) = engine.with_casper() else {
                        tracing::debug!(
                            "Mergeable-channels GC: casper not initialized yet; skipping pass"
                        );
                        return Ok(());
                    };
                    let gc_casper_shard_conf = gc_casper.casper_shard_conf().clone();
                    let gc_effective_anchor = gc_casper.effective_anchor_handle();

                    loop {
                        let progress = match tokio::runtime::Handle::try_current() {
                            Ok(rt_handle)
                                if rt_handle.runtime_flavor()
                                    == tokio::runtime::RuntimeFlavor::MultiThread =>
                            {
                                tokio::task::block_in_place(|| {
                                    let mut gc_state = gc_state.blocking_lock();
                                    rt_handle
                                        .block_on(mergeable_channels_gc::collect_garbage(
                                            &mut gc_state,
                                            &gc_block_dag_storage,
                                            &gc_block_store,
                                            &gc_runtime_manager,
                                            &gc_casper_shard_conf,
                                            &gc_effective_anchor,
                                        ))
                                        .map_err(|e| CasperError::RuntimeError(e.to_string()))
                                })?
                            }
                            _ => {
                                let mut gc_state = gc_state.lock().await;
                                mergeable_channels_gc::collect_garbage(
                                    &mut gc_state,
                                    &gc_block_dag_storage,
                                    &gc_block_store,
                                    &gc_runtime_manager,
                                    &gc_casper_shard_conf,
                                    &gc_effective_anchor,
                                )
                                .await
                                .map_err(|e| CasperError::RuntimeError(e.to_string()))?
                            }
                        };
                        match progress {
                            mergeable_channels_gc::GcProgress::Complete { .. } => break,
                            mergeable_channels_gc::GcProgress::Yielded { .. } => {
                                tokio::task::yield_now().await
                            }
                        }
                    }

                    // Run one rspace-history mark-and-sweep pass per tick,
                    // once the mergeable-channel sweep has completed. Default
                    // off; a no-op when `enable_history_pruning = false`. The
                    // pass synchronously walks every retained root's trie
                    // and iterates the LMDB env in pages — runs inside
                    // `block_in_place` on multi-thread runtimes for the same
                    // reason the GC above does.
                    let history_gc_dag = gc_block_dag_storage
                        .get_representation()
                        .map_err(|e| CasperError::RuntimeError(e.to_string()))?;
                    let history_gc_conf = gc_casper_shard_conf.clone();
                    let history_gc_runtime = gc_runtime_manager.clone();
                    let history_gc_block_store = gc_block_store.clone();
                    match tokio::runtime::Handle::try_current() {
                        Ok(rt_handle)
                            if rt_handle.runtime_flavor()
                                == tokio::runtime::RuntimeFlavor::MultiThread =>
                        {
                            tokio::task::block_in_place(|| {
                                casper::rust::util::rspace_history_gc::prune_history_once(
                                    &history_gc_dag,
                                    &history_gc_block_store,
                                    &history_gc_runtime,
                                    &history_gc_conf,
                                )
                                .map_err(|e| CasperError::RuntimeError(e.to_string()))
                            })?;
                        }
                        _ => {
                            casper::rust::util::rspace_history_gc::prune_history_once(
                                &history_gc_dag,
                                &history_gc_block_store,
                                &history_gc_runtime,
                                &history_gc_conf,
                            )
                            .map_err(|e| CasperError::RuntimeError(e.to_string()))?;
                        }
                    }

                    Ok::<(), CasperError>(())
                })
            },
        ))
    } else {
        None
    };

    // Return all initialized components
    Ok((
        packet_handler,
        api_servers,
        Arc::new(casper_loop),
        Arc::new(update_fork_choice_loop),
        Arc::new(engine_init),
        casper_launch,
        reporting_routes,
        Arc::new(web_api),
        Arc::new(admin_web_api),
        proposer,
        proposer_queue_rx,
        proposer_queue_tx,
        proposer_queue_pending,
        proposer_queue_max_pending,
        proposer_state_ref_opt_for_return,
        ingest_tasks,
        trigger_propose_f_opt_for_return,
        Arc::new(block_report_api_for_return),
        block_store,
        // Heartbeat dependencies
        validator_identity_for_heartbeat,
        Arc::new(engine_cell.clone()),
        conf.casper.heartbeat_conf.clone(),
        conf.casper.max_number_of_parents,
        heartbeat_signal_ref,
        // Mergeable channels GC loop
        mergeable_channels_gc_loop,
    ))
}

async fn consume_runtime_events(
    mut stream: EventStream,
    is_ready: Arc<AtomicBool>,
    reports: Option<(mpsc::Sender<BlockFinalised>, watch::Sender<()>)>,
) {
    while let Some(item) = stream.next().await {
        match item {
            Ok(F1r3flyEvent::BlockFinalised(finalized)) => {
                if let Some((sender, recover)) = &reports {
                    let reason = match sender.try_send(finalized) {
                        Ok(()) => continue,
                        Err(TrySendError::Full(_)) => {
                            recover.send_replace(());
                            "queue_full"
                        }
                        Err(TrySendError::Closed(finalized)) => {
                            tracing::warn!(block_hash = %finalized.block_hash, "Block report prewarm queue closed");
                            "queue_closed"
                        }
                    };
                    metrics::counter!(
                        "block_report.prewarm_skipped", "source" => "node", "reason" => reason
                    )
                    .increment(1);
                }
            }
            Ok(F1r3flyEvent::EnteredRunningState(_)) => {
                is_ready.store(true, Ordering::Release);
                tracing::info!("Node is ready (EnteredRunningState received)");
            }
            Err(lagged) => {
                metrics::counter!("node.event_consumer.lagged_events", "source" => "node")
                    .increment(lagged.0);
                tracing::warn!(skipped = lagged.0, "Node event consumer lagged");
                if let Some((_, recover)) = &reports {
                    recover.send_replace(());
                }
            }
            Ok(_) => {}
        }
    }
}

#[cfg(test)]
mod report_event_tests {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::Duration;

    use shared::rust::shared::f1r3fly_event::F1r3flyEvent;
    use shared::rust::shared::f1r3fly_events::F1r3flyEvents;
    use tokio::sync::{mpsc, watch};

    fn finalized(height: i64) -> F1r3flyEvent {
        F1r3flyEvent::block_finalised(
            format!("{height:064x}"),
            height,
            0,
            Vec::new(),
            Vec::new(),
            Vec::new(),
            String::new(),
            0,
        )
    }

    #[tokio::test]
    async fn recovery_runs_one_pass_at_startup() {
        let (request, requested) = watch::channel(());
        let (attempt, mut attempts) = mpsc::unbounded_channel();
        let worker = tokio::spawn(async move {
            let mut count = 0;
            super::run_report_recovery(requested, || {
                count += 1;
                attempt.send(count).unwrap();
                std::future::ready(Ok(()))
            })
            .await;
        });
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), attempts.recv())
                .await
                .unwrap(),
            Some(1)
        );
        assert!(attempts.try_recv().is_err());
        drop(request);
        worker.await.unwrap();
        assert!(attempts.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_single_request_retries_until_recovery_succeeds() {
        let (request, requested) = watch::channel(());
        let (attempt, mut attempts) = mpsc::unbounded_channel();
        let worker = tokio::spawn(async move {
            let mut count = 0;
            super::run_report_recovery(requested, || {
                count += 1;
                attempt.send(count).unwrap();
                std::future::ready(if (2..4).contains(&count) {
                    Err(eyre::eyre!("temporary storage error"))
                } else {
                    Ok(())
                })
            })
            .await;
        });
        assert_eq!(
            tokio::time::timeout(Duration::from_secs(5), attempts.recv())
                .await
                .unwrap(),
            Some(1)
        );
        request.send_replace(());
        for count in 2..=4 {
            assert_eq!(
                tokio::time::timeout(Duration::from_secs(5), attempts.recv())
                    .await
                    .unwrap(),
                Some(count)
            );
        }
        drop(request);
        worker.await.unwrap();
        assert!(attempts.try_recv().is_err());
    }

    #[tokio::test]
    async fn a_full_report_queue_requests_recovery_without_blocking_readiness() {
        let events = F1r3flyEvents::new();
        let stream = events.consume();
        let (reports, mut queued) = mpsc::channel(1);
        let (recover, mut recovery_requested) = watch::channel(());
        let ready = Arc::new(AtomicBool::new(false));
        events.publish(finalized(1)).unwrap();
        events.publish(finalized(2)).unwrap();
        events
            .publish(F1r3flyEvent::entered_running_state(String::new()))
            .unwrap();

        let task = tokio::spawn(super::consume_runtime_events(
            stream,
            ready.clone(),
            Some((reports, recover)),
        ));

        tokio::time::timeout(Duration::from_secs(1), recovery_requested.changed())
            .await
            .expect("the dropped finalization must request recovery")
            .unwrap();
        assert!(ready.load(Ordering::Acquire));
        assert_eq!(queued.try_recv().unwrap().block_number, 1);
        assert!(queued.try_recv().is_err());
        task.abort();
    }

    #[tokio::test]
    async fn a_gap_in_the_event_stream_requests_recovery_without_a_later_finalization() {
        let events = F1r3flyEvents::new();
        events.seal_startup();
        let stream = events.consume();
        let (reports, mut queued) = mpsc::channel(1);
        let (recover, mut recovery_requested) = watch::channel(());
        events.publish(finalized(1)).unwrap();
        for _ in 0..256 {
            events
                .publish(F1r3flyEvent::node_started(String::new()))
                .unwrap();
        }

        let task = tokio::spawn(super::consume_runtime_events(
            stream,
            Arc::new(AtomicBool::new(false)),
            Some((reports, recover)),
        ));

        tokio::time::timeout(Duration::from_secs(1), recovery_requested.changed())
            .await
            .expect("a broadcast gap must request recovery")
            .unwrap();
        assert!(queued.try_recv().is_err());
        task.abort();
    }

    #[tokio::test]
    async fn a_report_dropped_by_a_full_queue_publishes_transfers_once() {
        use block_storage::rust::dag::block_dag_key_value_storage::{
            BlockDagKeyValueStorage, InsertMode,
        };
        use block_storage::rust::key_value_block_store::KeyValueBlockStore;
        use casper::rust::api::block_report_api::BlockReportError;
        use casper::rust::engine::engine_cell::EngineCell;
        use casper::rust::report_store::ReportStore;
        use casper::rust::safety_oracle::CliqueOracleImpl;
        use crypto::rust::signatures::secp256k1::Secp256k1;
        use crypto::rust::signatures::signatures_alg::SignaturesAlg;
        use futures::{FutureExt, StreamExt};
        use models::casper::{
            report_proto, BlockEventInfo, DeployInfo, DeployInfoWithEventData, ReportCommProto,
            ReportConsumeProto, ReportPhase, ReportProduceProto, ReportProto, SingleReport,
        };
        use models::rhoapi::{ListParWithRandom, Par};
        use models::rust::block_implicits::get_random_block;
        use rholang::rust::interpreter::rho_type::{RhoBigInt, RhoString};
        use rholang::rust::interpreter::util::vault_address::VaultAddress;
        use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
        use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
        use shared::rust::store::key_value_typed_store::KeyValueTypedStore;

        let storage = BlockDagKeyValueStorage::new(&mut InMemoryStoreManager::new())
            .await
            .unwrap();
        let genesis = get_random_block(
            Some(0),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![]),
            None,
            None,
            None,
            Some(vec![]),
            None,
            None,
        );
        storage.insert(&genesis, InsertMode::Approved).unwrap();
        let ancestor = get_random_block(
            Some(1),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![genesis.block_hash]),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        storage
            .insert(&ancestor, InsertMode::Equivocation {
                sibling: vec![0xee; 32].into(),
            })
            .unwrap();
        let block = get_random_block(
            Some(2),
            None,
            None,
            None,
            None,
            None,
            None,
            Some(vec![ancestor.block_hash.clone()]),
            None,
            None,
            None,
            None,
            None,
            None,
        );
        storage.insert(&block, InsertMode::Normal).unwrap();

        let transfer_channel = crate::rust::web::transaction::transfer_unforgeable();
        let (_, public_key) = Secp256k1.new_key_pair();
        let sender = VaultAddress::from_public_key(&public_key)
            .unwrap()
            .to_base58();
        let report = BlockEventInfo {
            deploys: vec![DeployInfoWithEventData {
                deploy_info: Some(DeployInfo {
                    sig: "deploy".into(),
                    deployer: hex::encode(public_key.bytes),
                    ..Default::default()
                })
                .into(),
                report: vec![SingleReport {
                    phase: ReportPhase::User as i32,
                    events: vec![ReportProto {
                        report: Some(report_proto::Report::Comm(ReportCommProto {
                            consume: Some(ReportConsumeProto {
                                channels: vec![transfer_channel.clone()],
                                ..Default::default()
                            }),
                            produces: vec![ReportProduceProto {
                                channel: Some(transfer_channel.clone()),
                                data: Some(ListParWithRandom {
                                    pars: vec![
                                        RhoString::create_par(sender),
                                        Par::default(),
                                        RhoString::create_par("recipient".into()),
                                        RhoBigInt::create_par(&7.into()),
                                        Par::default(),
                                        transfer_channel.clone(),
                                    ],
                                    random_state: vec![],
                                    seal: None,
                                }),
                            }],
                        })),
                    }],
                }],
            }],
            ..Default::default()
        };
        let reports = ReportStore::new(Arc::new(InMemoryKeyValueStore::new()));
        reports
            .put(vec![(block.block_hash.to_vec(), report.clone())])
            .unwrap();
        let api = super::BlockReportAPI::new(
            casper::rust::reporting_casper::noop(),
            reports.clone(),
            EngineCell::init(),
            KeyValueBlockStore::new(
                Arc::new(InMemoryKeyValueStore::new()),
                Arc::new(InMemoryKeyValueStore::new()),
            ),
            CliqueOracleImpl,
            false,
        );

        let startup_height = storage.last_finalized_height().unwrap();
        let mut startup_reads = 0;
        let startup = super::load_startup_report_history(startup_height, || {
            startup_reads += 1;
            std::future::ready(if startup_reads == 1 {
                Err(eyre::eyre!("temporary startup read failure"))
            } else {
                super::startup_finalized_report_hashes(&storage, &api)
            })
        })
        .await;
        assert_eq!(startup_reads, 2);
        assert!(matches!(
            &startup,
            super::StartupReportHistory::FinalizedHashes(_)
        ));

        storage
            .record_directly_finalized(block.block_hash.clone(), 1.0, |_| async { Ok(()) })
            .await
            .unwrap();
        let events = F1r3flyEvents::new();
        let stream = events.consume();
        let (sender, mut queued) = mpsc::channel(1);
        let (recover, mut recovery_requested) = watch::channel(());
        let F1r3flyEvent::BlockFinalised(mut lost) = finalized(2) else {
            unreachable!()
        };
        lost.block_hash = hex::encode(&block.block_hash);
        events.publish(finalized(0)).unwrap();
        events
            .publish(F1r3flyEvent::BlockFinalised(lost.clone()))
            .unwrap();
        let task = tokio::spawn(super::consume_runtime_events(
            stream,
            Arc::new(AtomicBool::new(false)),
            Some((sender, recover)),
        ));
        tokio::time::timeout(Duration::from_secs(1), recovery_requested.changed())
            .await
            .expect("the dropped finalization must request recovery")
            .unwrap();
        assert_eq!(queued.try_recv().unwrap().block_number, 0);
        assert!(queued.try_recv().is_err());

        let mut outcomes = events.consume();
        let reported = parking_lot::Mutex::new(super::RecentBlockReports::default());
        let engine_cell = EngineCell::init();
        let summaries = super::TransferSummaries::load(&engine_cell).await;
        let error = super::recover_block_reports(
            &storage,
            &api,
            &engine_cell,
            &transfer_channel,
            &events,
            &reported,
            &startup,
        )
        .await
        .expect_err("the finalized equivocation still needs a report");
        assert!(matches!(
            error.downcast_ref::<BlockReportError>(),
            Some(BlockReportError::CasperNotInitialized)
        ));
        assert!(reported.lock().hashes.contains_key(&block.block_hash));
        reports
            .put(vec![(
                ancestor.block_hash.to_vec(),
                BlockEventInfo::default(),
            )])
            .unwrap();
        super::handle_block_finalized(
            &api,
            &engine_cell,
            &transfer_channel,
            &events,
            lost,
            &reported,
            &watch::channel(()).0,
        )
        .await;
        reported.lock().publish(
            &events,
            &transfer_channel,
            &summaries,
            block.block_hash.clone(),
            2,
            1,
            &report,
        );
        super::recover_block_reports(
            &storage,
            &api,
            &engine_cell,
            &transfer_channel,
            &events,
            &reported,
            &startup,
        )
        .await
        .unwrap();

        assert!(reported.lock().hashes.contains_key(&ancestor.block_hash));
        let Some(Ok(F1r3flyEvent::TransfersAvailable(event))) =
            outcomes.next().now_or_never().flatten()
        else {
            panic!("recovery must publish the transfer event");
        };
        assert_eq!(event.block_hash, hex::encode(&block.block_hash));
        assert_eq!(event.deploys[0].transfers[0].amount, "7");
        assert!(outcomes.next().now_or_never().is_none());

        let startup = super::StartupReportHistory::FinalizedHashes(
            super::startup_finalized_report_hashes(&storage, &api).unwrap(),
        );
        assert!(startup.should_suppress_publication(&block.block_hash, 2));
        assert!(startup.should_suppress_publication(&ancestor.block_hash, 1));
        let restarted = parking_lot::Mutex::new(super::RecentBlockReports::default());
        super::recover_block_reports(
            &storage,
            &api,
            &engine_cell,
            &transfer_channel,
            &events,
            &restarted,
            &startup,
        )
        .await
        .unwrap();
        assert!(
            outcomes.next().now_or_never().is_none(),
            "startup history is not republished"
        );

        let mut startup_reads = 0;
        let fallback = super::load_startup_report_history(startup_height, || {
            startup_reads += 1;
            std::future::ready(Err(eyre::eyre!("startup history unavailable")))
        })
        .await;
        assert_eq!(startup_reads, 2);
        assert!(fallback.should_suppress_publication(&block.block_hash, startup_height));
        let restarted = parking_lot::Mutex::new(super::RecentBlockReports::default());
        super::recover_block_reports(
            &storage,
            &api,
            &engine_cell,
            &transfer_channel,
            &events,
            &restarted,
            &fallback,
        )
        .await
        .unwrap();
        assert!(
            matches!(
                outcomes.next().now_or_never().flatten(),
                Some(Ok(F1r3flyEvent::TransfersAvailable(event)))
                    if event.block_hash == hex::encode(&block.block_hash)
            ),
            "a new block still publishes transfers after a startup history read error"
        );
        task.abort();
    }

    #[tokio::test]
    async fn a_retryable_live_report_failure_requests_recovery() {
        use block_storage::rust::key_value_block_store::KeyValueBlockStore;
        use casper::rust::engine::engine_cell::EngineCell;
        use casper::rust::report_store::ReportStore;
        use casper::rust::safety_oracle::CliqueOracleImpl;
        use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;

        let api = super::BlockReportAPI::new(
            casper::rust::reporting_casper::noop(),
            ReportStore::new(Arc::new(InMemoryKeyValueStore::new())),
            EngineCell::init(),
            KeyValueBlockStore::new(
                Arc::new(InMemoryKeyValueStore::new()),
                Arc::new(InMemoryKeyValueStore::new()),
            ),
            CliqueOracleImpl,
            false,
        );
        let F1r3flyEvent::BlockFinalised(block) = finalized(1) else {
            unreachable!()
        };
        let reported = parking_lot::Mutex::new(super::RecentBlockReports::default());
        let (recover, requested) = watch::channel(());
        super::handle_block_finalized(
            &api,
            &EngineCell::init(),
            &crate::rust::web::transaction::transfer_unforgeable(),
            &F1r3flyEvents::new(),
            block,
            &reported,
            &recover,
        )
        .await;
        assert!(
            requested
                .has_changed()
                .expect("the recovery sender is open"),
            "a report that recovery can retry must request recovery"
        );
        assert!(reported.lock().hashes.is_empty());
    }

    #[tokio::test]
    async fn a_protocol_7_report_without_its_execution_record_stays_unreported() {
        use casper::rust::engine::engine_cell::EngineCell;
        use casper::rust::v6::resource_policy::PROTOCOL_V7;
        use futures::{FutureExt, StreamExt};
        use models::casper::{
            BlockEventInfo, DeployInfo, DeployInfoWithEventData, LightBlockInfo, ReportPhase,
            SingleReport,
        };
        use models::rust::block_hash::BlockHash;

        let hash = BlockHash::from(vec![9; 32]);
        let report = BlockEventInfo {
            block_info: Some(LightBlockInfo {
                block_hash: hex::encode(&hash),
                version: PROTOCOL_V7,
                ..Default::default()
            }),
            deploys: vec![DeployInfoWithEventData {
                deploy_info: Some(DeployInfo {
                    sig: "deploy".into(),
                    ..Default::default()
                }),
                report: vec![SingleReport {
                    events: Vec::new(),
                    phase: ReportPhase::User as i32,
                }],
            }],
            ..Default::default()
        };
        let events = F1r3flyEvents::new();
        let mut outcomes = events.consume();
        let mut reported = super::RecentBlockReports::default();
        reported.publish(
            &events,
            &crate::rust::web::transaction::transfer_unforgeable(),
            &super::TransferSummaries::load(&EngineCell::init()).await,
            hash,
            3,
            1,
            &report,
        );
        assert!(reported.hashes.is_empty());
        assert!(outcomes.next().now_or_never().is_none());
    }
}

/// Pre-warm the ReportStore cache for a finalized block, then extract transfers
/// and publish a `TransfersAvailable` event so WebSocket clients can receive
/// transfer data without polling the REST API.
///
/// Runs as a fire-and-forget task. Errors are logged; an error that report
/// recovery retries, such as a protocol 7 block that is not yet executed,
/// also requests recovery.
async fn handle_block_finalized(
    report_api: &BlockReportAPI,
    engine_cell: &casper::rust::engine::engine_cell::EngineCell,
    transfer_unforgeable: &models::rhoapi::Par,
    event_publisher: &F1r3flyEvents,
    finalized: BlockFinalised,
    reported: &parking_lot::Mutex<RecentBlockReports>,
    recover: &watch::Sender<()>,
) {
    let BlockFinalised {
        block_hash,
        block_number,
        ..
    } = finalized;
    let block_hash_bytes: BlockHash = match hex::decode(&block_hash) {
        Ok(bytes) => bytes.into(),
        Err(e) => {
            tracing::warn!(
                %block_hash,
                error = %e,
                "Invalid block hash hex in finalization event"
            );
            return;
        }
    };
    if reported.lock().hashes.contains_key(&block_hash_bytes) {
        return;
    }
    match report_api
        .prewarm_block_report(block_hash_bytes.clone())
        .await
    {
        Ok(report) => {
            let summaries = TransferSummaries::load(engine_cell).await;
            reported.lock().publish(
                event_publisher,
                transfer_unforgeable,
                &summaries,
                block_hash_bytes,
                block_number,
                report_api.recovery_window_start(block_number),
                &report,
            )
        }
        Err(
            e @ casper::rust::api::block_report_api::BlockReportError::UnavailableForProtocol {
                ..
            },
        ) => {
            tracing::debug!(
                target: "f1r3fly.node.transaction",
                %block_hash,
                error = %e,
                "Block report is not available; not retried"
            );
            let start = report_api.recovery_window_start(block_number);
            reported
                .lock()
                .record(block_hash_bytes, block_number, start);
        }
        Err(e) => {
            tracing::warn!(
                target: "f1r3fly.node.transaction",
                %block_hash,
                error = %e,
                "Block report pre-cache failed"
            );
            if e.is_retryable() {
                recover.send_replace(());
            }
        }
    }
}

fn startup_finalized_report_hashes(
    storage: &BlockDagKeyValueStorage,
    report_api: &BlockReportAPI,
) -> eyre::Result<HashSet<BlockHash>> {
    if storage.last_finalized_block().is_none() {
        return Ok(HashSet::new());
    }
    storage.with_representation(|dag| {
        let mut finalized = HashSet::new();
        for page in report_api.finalized_report_pages(dag)? {
            finalized.extend(page?.into_iter().map(|(hash, _)| hash));
        }
        Ok(finalized)
    })
}

enum StartupReportHistory {
    FinalizedHashes(HashSet<BlockHash>),
    HeightFallback(i64),
}

impl StartupReportHistory {
    fn should_suppress_publication(&self, hash: &BlockHash, height: i64) -> bool {
        match self {
            Self::FinalizedHashes(hashes) => hashes.contains(hash),
            Self::HeightFallback(startup_height) => height <= *startup_height,
        }
    }
}

async fn load_startup_report_history<F>(
    startup_height: i64,
    mut load: impl FnMut() -> F,
) -> StartupReportHistory
where
    F: Future<Output = eyre::Result<HashSet<BlockHash>>>,
{
    match load().await {
        Ok(hashes) => return StartupReportHistory::FinalizedHashes(hashes),
        Err(error) => {
            tracing::warn!(%error, "Could not read finalized report history at startup; retrying")
        }
    }
    tokio::time::sleep(std::time::Duration::from_secs(1)).await;
    match load().await {
        Ok(hashes) => StartupReportHistory::FinalizedHashes(hashes),
        Err(error) => {
            tracing::warn!(%error, startup_height, "Could not read finalized report history after retry; limiting recovered transfer notifications to blocks above the startup LFB");
            StartupReportHistory::HeightFallback(startup_height)
        }
    }
}

async fn run_report_recovery<F: Future<Output = eyre::Result<()>>>(
    mut requested: watch::Receiver<()>,
    mut recover: impl FnMut() -> F,
) {
    use std::time::Duration;

    loop {
        let mut delay = Duration::from_secs(1);
        while let Err(error) = recover().await {
            tracing::warn!(%error, ?delay, "Block report recovery incomplete; retrying");
            tokio::time::sleep(delay).await;
            if requested.has_changed().is_err() {
                return;
            }
            delay = (delay * 2).min(Duration::from_secs(60));
        }
        if requested.changed().await.is_err() {
            return;
        }
    }
}

async fn recover_block_reports(
    storage: &BlockDagKeyValueStorage,
    report_api: &BlockReportAPI,
    engine_cell: &casper::rust::engine::engine_cell::EngineCell,
    transfer_unforgeable: &models::rhoapi::Par,
    event_publisher: &F1r3flyEvents,
    reported: &parking_lot::Mutex<RecentBlockReports>,
    startup_history: &StartupReportHistory,
) -> eyre::Result<()> {
    if storage.last_finalized_height().is_none() {
        return Ok(());
    }
    let dag = storage.get_representation_after_finalization().await?;
    let summaries = TransferSummaries::load(engine_cell).await;
    report_api
        .recover_finalized_reports(
            &dag,
            |hash| !reported.lock().hashes.contains_key(hash),
            |hash, height, report| {
                let mut reported = reported.lock();
                let start = report_api.recovery_window_start(height);
                if startup_history.should_suppress_publication(&hash, height) {
                    reported.record(hash, height, start);
                } else {
                    reported.publish(
                        event_publisher,
                        transfer_unforgeable,
                        &summaries,
                        hash,
                        height,
                        start,
                        &report,
                    );
                }
            },
            |hash, height| {
                let start = report_api.recovery_window_start(height);
                reported.lock().record(hash, height, start);
            },
        )
        .await?;
    Ok(())
}

#[derive(Default)]
struct RecentBlockReports {
    hashes: HashMap<BlockHash, i64>,
    start: i64,
}

impl RecentBlockReports {
    fn publish(
        &mut self,
        events: &F1r3flyEvents,
        transfer_unforgeable: &models::rhoapi::Par,
        summaries: &TransferSummaries,
        hash: BlockHash,
        height: i64,
        start: i64,
        report: &models::casper::BlockEventInfo,
    ) {
        if !self.hashes.contains_key(&hash)
            && publish_report_transfers(
                events,
                transfer_unforgeable,
                summaries,
                hex::encode(&hash),
                height,
                report,
            )
        {
            self.record(hash, height, start);
        }
    }

    fn record(&mut self, hash: BlockHash, height: i64, start: i64) {
        if start > self.start {
            self.start = start;
            self.hashes.retain(|_, height| *height >= start);
        }
        if height >= self.start {
            self.hashes.insert(hash, height);
        }
    }
}

fn publish_report_transfers(
    events: &F1r3flyEvents,
    transfer_unforgeable: &models::rhoapi::Par,
    summaries: &TransferSummaries,
    hash: String,
    height: i64,
    report: &models::casper::BlockEventInfo,
) -> bool {
    let Some(transfers_by_deploy) = summaries.by_deploy(report, transfer_unforgeable) else {
        return false;
    };
    let transfers = build_deploy_transfers(transfers_by_deploy);
    if transfers.is_empty() {
        return true;
    }
    if let Err(error) = events.publish(F1r3flyEvent::transfers_available(
        hash.clone(),
        height,
        transfers,
    )) {
        tracing::warn!(block_hash = %hash, %error, "Failed to publish TransfersAvailable event");
        return false;
    }
    true
}

fn build_deploy_transfers(
    transfers_by_deploy: std::collections::HashMap<String, Vec<models::casper::TransferInfo>>,
) -> Vec<shared::rust::shared::f1r3fly_event::DeployTransfers> {
    use shared::rust::shared::f1r3fly_event::{DeployTransfers, TransferEvent};

    transfers_by_deploy
        .into_iter()
        .filter(|(_, transfers)| !transfers.is_empty())
        .map(|(deploy_id, transfers)| DeployTransfers {
            deploy_id,
            transfers: transfers
                .into_iter()
                .map(|t| TransferEvent {
                    from_addr: t.from_addr,
                    to_addr: t.to_addr,
                    amount: t.amount_raw,
                    success: t.success,
                })
                .collect(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use models::casper::TransferInfo;

    use super::{block_report_prewarm_enabled, build_deploy_transfers};

    #[test]
    fn block_report_prewarm_supports_read_only_and_dev_mode_nodes() {
        assert!(block_report_prewarm_enabled(true, false));
        assert!(block_report_prewarm_enabled(false, true));
        assert!(block_report_prewarm_enabled(true, true));
        assert!(!block_report_prewarm_enabled(false, false));
    }

    fn transfer(from: &str, to: &str, amount: impl ToString) -> TransferInfo {
        TransferInfo {
            from_addr: from.to_string(),
            to_addr: to.to_string(),
            amount_raw: amount.to_string(),
            success: true,
            fail_reason: String::new(),
        }
    }

    #[test]
    fn build_deploy_transfers_drops_deploys_with_no_transfers() {
        let mut map = std::collections::HashMap::new();
        map.insert("deploy_with".to_string(), vec![transfer("a", "b", 10)]);
        map.insert("deploy_without".to_string(), vec![]);

        let out = build_deploy_transfers(map);

        assert_eq!(out.len(), 1, "only deploys with transfers are kept");
        let entry = &out[0];
        assert_eq!(entry.deploy_id, "deploy_with");
        assert_eq!(entry.transfers.len(), 1);
        assert_eq!(entry.transfers[0].amount, "10");
    }

    #[test]
    fn build_deploy_transfers_returns_empty_when_no_deploy_has_transfers() {
        let mut map = std::collections::HashMap::new();
        map.insert("d1".to_string(), vec![]);
        map.insert("d2".to_string(), vec![]);

        let out = build_deploy_transfers(map);

        assert!(
            out.is_empty(),
            "no event payload when no deploy in the block has transfers"
        );
    }

    #[test]
    fn build_deploy_transfers_preserves_multiple_transfers_per_deploy() {
        let mut map = std::collections::HashMap::new();
        map.insert("d1".to_string(), vec![
            transfer("a", "b", 1),
            transfer("a", "c", 2),
        ]);

        let out = build_deploy_transfers(map);

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].transfers.len(), 2);
        assert_eq!(out[0].transfers[0].amount, "1");
        assert_eq!(out[0].transfers[1].amount, "2");
    }

    #[test]
    fn websocket_transfers_carry_exact_amounts() {
        let above_uint256 = (num_bigint::BigInt::from(1u8) << 256usize).to_string();
        for amount in ["0", "-5", "10000000000000000000", above_uint256.as_str()] {
            let mut transfer = transfer("sender", "recipient", amount);
            transfer.success = false;
            let out = build_deploy_transfers(std::collections::HashMap::from([(
                "deploy".to_string(),
                vec![transfer],
            )]));
            let json = serde_json::to_value(&out[0].transfers[0]).unwrap();
            assert_eq!(json["amount"], amount);
            assert_eq!(json["success"], false);
        }
    }

    // ---------- register_consensus_bundle_roots_core ----------

    use std::collections::HashMap;
    use std::path::PathBuf;

    use casper::rust::genesis::contracts::fs_genesis::BUNDLE_ROOT_PREFIX;
    use rholang::rust::interpreter::io::path::identity::RootIdentityRegistry;
    use tempfile::TempDir;

    use super::register_consensus_bundle_roots_core;
    use crate::rust::configuration::file_io_provisioning::{
        FileIoProvisioning, StaticDirEntry, StaticFileEntry,
    };

    fn empty_provisioning() -> FileIoProvisioning {
        FileIoProvisioning {
            oracle_static_files: HashMap::new(),
            oracle_static_dirs: HashMap::new(),
            consensus_static_files: HashMap::new(),
            consensus_static_dirs: HashMap::new(),
        }
    }

    fn write_bytes(path: &std::path::Path, contents: &[u8]) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).unwrap();
        }
        std::fs::write(path, contents).unwrap();
    }

    /// Empty provisioning -> no registrations, no staging dir created.
    #[test]
    fn register_consensus_bundle_roots_core_empty_input_is_noop() {
        let data_dir = TempDir::new().unwrap();
        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let cfg = empty_provisioning();

        register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
            .expect("empty input should succeed");

        assert!(allowed.is_empty(), "no allowed roots recorded");
        assert!(
            !data_dir.path().join("fs_bundle_staging").exists(),
            "no staging dir created on empty input"
        );
    }

    /// Only oracular entries present -> no consensus registrations,
    /// no staging dir created.  Oracular entries bypass this path.
    #[test]
    fn register_consensus_bundle_roots_core_skips_oracular() {
        let data_dir = TempDir::new().unwrap();
        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let mut cfg = empty_provisioning();
        cfg.oracle_static_files
            .insert("cfg".into(), StaticFileEntry {
                path: PathBuf::from("/etc/cfg"),
                mode: "r".into(),
            });
        cfg.oracle_static_dirs
            .insert("share".into(), StaticDirEntry {
                path: PathBuf::from("/srv/share"),
                mode: "r".into(),
            });

        register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
            .expect("oracular-only input should succeed");

        assert!(
            allowed.is_empty(),
            "oracular entries don't produce allowed roots"
        );
        assert!(
            !data_dir.path().join("fs_bundle_staging").exists(),
            "no staging dir created when only oracular entries present"
        );
    }

    /// One bare consensus file -> staging dir created, file copied,
    /// registry has `/@bundle -> <staging>` entry, allowed_roots
    /// contains the staging dir.
    #[test]
    fn register_consensus_bundle_roots_core_stages_bare_file() {
        let data_dir = TempDir::new().unwrap();
        let source_dir = TempDir::new().unwrap();
        let source = source_dir.path().join("logfile.src");
        write_bytes(&source, b"hello consensus\n");

        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let mut cfg = empty_provisioning();
        cfg.consensus_static_files
            .insert("logfile".into(), StaticFileEntry {
                path: source.clone(),
                mode: "r+".into(),
            });

        register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
            .expect("bare consensus file should succeed");

        let staging_root = data_dir.path().join("fs_bundle_staging");
        let staged_file = staging_root.join("logfile");
        assert!(staging_root.is_dir(), "staging root created");
        assert!(staged_file.is_file(), "file staged under logical name");
        assert_eq!(
            std::fs::read(&staged_file).unwrap(),
            b"hello consensus\n",
            "staged bytes match source"
        );
        assert_eq!(
            allowed,
            vec![staging_root.clone()],
            "staging dir in allowed roots"
        );
        assert!(
            registry.get(&PathBuf::from(BUNDLE_ROOT_PREFIX)).is_some(),
            "/@bundle registered"
        );
    }

    /// Nested consensus file `cfg/theme.json` -> `/@bundle/cfg` entry
    /// in registry, staging at `<staging>/cfg/theme.json`, allowed
    /// root is `<staging>/cfg` (not `<staging>` — nested files
    /// register their parent segment).
    #[test]
    fn register_consensus_bundle_roots_core_stages_nested_file() {
        let data_dir = TempDir::new().unwrap();
        let source_dir = TempDir::new().unwrap();
        let source = source_dir.path().join("theme.src");
        write_bytes(&source, b"{\"theme\": \"dark\"}");

        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let mut cfg = empty_provisioning();
        cfg.consensus_static_files
            .insert("cfg/theme.json".into(), StaticFileEntry {
                path: source,
                mode: "r".into(),
            });

        register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
            .expect("nested consensus file should succeed");

        let staging_root = data_dir.path().join("fs_bundle_staging");
        let staged_file = staging_root.join("cfg").join("theme.json");
        assert!(staged_file.is_file(), "nested file staged at logical path");
        assert_eq!(
            std::fs::read(&staged_file).unwrap(),
            b"{\"theme\": \"dark\"}",
            "staged bytes match source"
        );
        assert_eq!(
            allowed,
            vec![staging_root.join("cfg")],
            "allowed root is the parent segment, not the root staging dir"
        );
        assert!(
            registry
                .get(&PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/cfg")))
                .is_some(),
            "/@bundle/cfg registered"
        );
    }

    /// A consensus dir entry registers `/@bundle/<logical>` directly
    /// to the operator path, with no staging and no copy.
    #[test]
    fn register_consensus_bundle_roots_core_dir_entry_no_staging() {
        let data_dir = TempDir::new().unwrap();
        let source_dir = TempDir::new().unwrap();
        // Dir entries point at an EXISTING directory on the operator's
        // host; capture needs it to be a real dir.
        write_bytes(&source_dir.path().join("placeholder"), b"x");

        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let mut cfg = empty_provisioning();
        cfg.consensus_static_dirs
            .insert("shared".into(), StaticDirEntry {
                path: source_dir.path().to_path_buf(),
                mode: "r+".into(),
            });

        register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
            .expect("consensus dir should succeed");

        assert!(
            !data_dir.path().join("fs_bundle_staging").exists(),
            "dir entries don't create a staging dir"
        );
        assert_eq!(
            allowed,
            vec![source_dir.path().to_path_buf()],
            "operator-declared dir path in allowed roots"
        );
        assert!(
            registry
                .get(&PathBuf::from(format!("{BUNDLE_ROOT_PREFIX}/shared")))
                .is_some(),
            "/@bundle/shared registered"
        );
    }

    /// Multiple files sharing a parent segment collapse to one
    /// registration via the BTreeMap dedupe.  Two files under
    /// `cfg/` produce ONE `/@bundle/cfg` registration + ONE allowed
    /// root; both files are staged.
    #[test]
    fn register_consensus_bundle_roots_core_shared_parent_dedupes() {
        let data_dir = TempDir::new().unwrap();
        let source_dir = TempDir::new().unwrap();
        let src_a = source_dir.path().join("a.src");
        let src_b = source_dir.path().join("b.src");
        write_bytes(&src_a, b"AAAA");
        write_bytes(&src_b, b"BBBB");

        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let mut cfg = empty_provisioning();
        cfg.consensus_static_files
            .insert("cfg/a.json".into(), StaticFileEntry {
                path: src_a,
                mode: "r".into(),
            });
        cfg.consensus_static_files
            .insert("cfg/b.json".into(), StaticFileEntry {
                path: src_b,
                mode: "r".into(),
            });

        register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
            .expect("shared-parent files should succeed");

        let staging_root = data_dir.path().join("fs_bundle_staging");
        assert!(staging_root.join("cfg").join("a.json").is_file());
        assert!(staging_root.join("cfg").join("b.json").is_file());
        assert_eq!(
            allowed,
            vec![staging_root.join("cfg")],
            "shared parent collapses to one allowed root"
        );
    }

    /// Missing source file surfaces as a specific error naming the
    /// logical name and source path.  Boot MUST refuse to continue
    /// rather than silently drop the entry.
    #[test]
    fn register_consensus_bundle_roots_core_missing_source_errors() {
        let data_dir = TempDir::new().unwrap();
        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let mut cfg = empty_provisioning();
        cfg.consensus_static_files
            .insert("logfile".into(), StaticFileEntry {
                path: PathBuf::from("/nonexistent/path/that/does/not/exist"),
                mode: "r".into(),
            });

        let err =
            register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
                .expect_err("missing source should fail");
        let msg = format!("{err}");
        assert!(
            msg.contains("logfile") || msg.contains("/nonexistent/path"),
            "error should name the offending entry; got {msg:?}"
        );
    }

    /// After a successful stage, a leftover `.partial` sidecar from a
    /// prior crashed boot does NOT prevent the current boot from
    /// succeeding — `std::fs::copy` overwrites.  Final state is clean
    /// (`.partial` renamed away, final file holds new bytes).
    #[test]
    fn register_consensus_bundle_roots_core_overwrites_leftover_partial() {
        let data_dir = TempDir::new().unwrap();
        let staging_root = data_dir.path().join("fs_bundle_staging");
        std::fs::create_dir_all(&staging_root).unwrap();
        std::fs::write(staging_root.join("logfile.partial"), b"stale leftover").unwrap();

        let source_dir = TempDir::new().unwrap();
        let source = source_dir.path().join("logfile.src");
        write_bytes(&source, b"fresh content");

        let registry = RootIdentityRegistry::new();
        let mut allowed = Vec::new();
        let mut cfg = empty_provisioning();
        cfg.consensus_static_files
            .insert("logfile".into(), StaticFileEntry {
                path: source,
                mode: "r".into(),
            });

        register_consensus_bundle_roots_core(&registry, &mut allowed, &cfg, data_dir.path())
            .expect("overwrite leftover .partial");

        assert_eq!(
            std::fs::read(staging_root.join("logfile")).unwrap(),
            b"fresh content",
            "final file has new source bytes"
        );
        assert!(
            !staging_root.join("logfile.partial").exists(),
            ".partial renamed away"
        );
    }
}
