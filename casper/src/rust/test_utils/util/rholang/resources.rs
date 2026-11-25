// See casper/src/test/scala/coop/rchain/casper/util/rholang/Resources.scala
// Moved from casper/tests/util/rholang/resources.rs to casper/src/rust/test_utils/util/rholang/resources.rs
// All imports fixed for library crate context

use std::collections::{HashMap, HashSet};
use std::future::Future;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicU64;
use std::sync::{Arc, LazyLock, Mutex, OnceLock};
use std::{fs, io};

use block_storage::rust::dag::block_dag_key_value_storage::KeyValueDagRepresentation;
use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
use block_storage::rust::key_value_block_store::KeyValueBlockStore;
use dashmap::DashSet;
use models::rhoapi::Par;
use models::rust::block_hash::BlockHash;
use models::rust::casper::protocol::casper_message::BlockMessage;
use parking_lot::RwLock;
use prost::bytes::Bytes;
use rholang::rust::interpreter::rho_runtime::RhoHistoryRepository;
use rspace_plus_plus::rspace::shared::in_mem_key_value_store::InMemoryKeyValueStore;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::{
    Db, LmdbDirStoreManager, LmdbEnvConfig, GB, MB,
};
use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;
use shared::rust::test_scratch::{self, ProcessScratchDir};
use tempfile::Builder;
use uuid::Uuid;

use crate::rust::casper::{CasperShardConf, CasperSnapshot, OnChainCasperState};
use crate::rust::errors::CasperError;
use crate::rust::genesis::genesis::Genesis;
use crate::rust::storage::rnode_key_value_store_manager::rnode_db_mapping;
use crate::rust::test_utils::util::genesis_builder::{GenesisBuilder, GenesisContext};
use crate::rust::test_utils::util::rholang::durable_backend::with_selected_rspace_backend;
use crate::rust::util::rholang::runtime_manager::RuntimeManager;

static CACHED_GENESIS: OnceLock<Arc<Mutex<Option<GenesisContext>>>> = OnceLock::new();

/// Prefix every scratch directory of this suite carries, and the prefix the reaper in
/// [`shared::rust::test_scratch`] sweeps. Kept identical in both copies of this module so one
/// process reaps the other's leftovers.
const SHARED_LMDB_PREFIX: &str = "casper-shared-lmdb-";

/// The one LMDB environment this test process uses.
///
/// # Why the environment is shared
///
/// The comment this replaced said the sharing exists "to avoid exhausting OS resources
/// (file descriptors, LMDB environments)". **That rationale is wrong**, and being wrong is why
/// the leak underneath it survived review. `ulimit -n` here is 524,288 and an LMDB environment
/// costs at most about twenty descriptors, so even 300 separate environments would be under
/// 6,000 — nowhere near a limit.
///
/// The real reason sharing is load-bearing is **genesis reuse**. Genesis is built once per
/// process into this environment under a `rspace_scope_id` and then cached (see
/// [`genesis_context`]); tests reach that state by opening the same environment with the same
/// scope. Give each test its own environment and every one of them rebuilds genesis, which is
/// the single most expensive operation in this suite. Isolation is bought separately and more
/// cheaply, by scoping *database names* within the shared environment (see
/// [`generate_scope_id`]).
///
/// # Why `OnceLock<ProcessScratchDir>` and not `lazy_static! { (PathBuf, TempDir) }`
///
/// **Rust runs no destructors for `static`s.** The previous form held a `TempDir` — a type
/// whose entire contract is `Drop` — in a `lazy_static!`, where `Drop` can never run, under a
/// comment promising "automatic cleanup when TempDir is dropped (at program exit)". It never
/// was. Measured live: 285 directories / 824 MB of `tmpfs` in 145 seconds of one test run.
///
/// [`ProcessScratchDir`] deliberately has **no** `Drop`. Its cleanup is a property of the
/// process — an `atexit` hook for normal exit, and a `flock`-proved reaper in the next process
/// for everything else. See the [`shared::rust::test_scratch`] module documentation.
static SHARED_LMDB_DIR: OnceLock<ProcessScratchDir> = OnceLock::new();

/// Acquire (once per process) the scratch directory holding the shared LMDB environment.
fn shared_lmdb_dir() -> &'static ProcessScratchDir {
    SHARED_LMDB_DIR.get_or_init(|| test_scratch::acquire(SHARED_LMDB_PREFIX))
}

/// ★ THE SINGLE global lock guarding the shared LMDB environment — for BOTH lanes.
///
/// # What it is for
///
/// Unlike the Scala tests, where each test creates its own LMDB database, these tests share
/// one environment ([`shared_lmdb_dir`]) for performance. Every test's
/// `BlockDagKeyValueStorage` has its own `global_lock`, but those serialize operations only
/// WITHIN a test; they do not order two tests against each other:
///
/// ```text
///   Test A: insert(block_A) -> unlock -> get_representation() -> reads a snapshot
///   Test B: insert(block_B) -> unlock -> (writes to the SAME LMDB)
///   Test A: validate()      -> looks up block_B -> "DAG storage is missing hash"
/// ```
///
/// Acquiring this mutex for a whole fixture body makes shared-storage tests run one at a
/// time, which is slower than running them in parallel and far faster than rebuilding
/// genesis per test.
///
/// # ⚠ Why it lives HERE and not in the test target
///
/// There are two copies of this fixture module — `casper/tests/helper/` (a module of the
/// `casper/tests/mod.rs` integration target) and `casper/src/rust/test_utils/helper/` (a
/// `pub` module of the library, so other crates can use it). The lock used to be declared in
/// the TEST copy only, which made the two copies of `with_genesis` / `with_storage`
/// *look identical and behave differently*: one serialized against this mutex, the other did
/// not serialize at all. The library copy — the one another crate would reach for, because
/// the test copy is not importable — was the unguarded one, and it would have reproduced
/// exactly the race quoted above with no indication that anything was missing.
///
/// Declaring it in the LIBRARY is what makes "the same lock" true rather than merely
/// intended: the test lane re-exports THIS static (see
/// `casper/tests/util/rholang/resources.rs`), so both lanes name one mutex. Two mutexes
/// would be worse than the missing one, because two fixtures in the same process could each
/// hold "the" lock at once.
/// ⚠ A `tokio::sync::Mutex`, not a `std::sync::Mutex`. The guard is held across `.await`
/// points by construction — that is the whole design, since the fixture must serialize a
/// WHOLE async test body, not one statement of it. A `std` guard held across an await blocks
/// its worker thread for the duration and deadlocks outright if the awaited work needs the
/// same lock; `tokio::sync::Mutex` yields instead. `clippy::await_holding_lock` flags the
/// `std` form for exactly this reason, and it was flagging the test-lane copy before this
/// moved here.
pub static SHARED_LMDB_LOCK: LazyLock<tokio::sync::Mutex<()>> =
    LazyLock::new(|| tokio::sync::Mutex::new(()));

pub async fn genesis_context() -> Result<GenesisContext, CasperError> {
    let genesis_arc = CACHED_GENESIS
        .get_or_init(|| Arc::new(Mutex::new(None)))
        .clone();

    // Handle PoisonError gracefully - if mutex was poisoned by a previous panic,
    // recover by getting the inner value. This can happen when tests run concurrently
    // and one panics while holding the lock (e.g., during build_genesis_with_parameters).
    // This is more likely now that the code is in src/ and shared across all tests.
    let mut genesis_guard = genesis_arc.lock().unwrap_or_else(|poisoned| {
        // If poisoned, recover the inner value - this allows tests to continue
        // even if a previous test panicked while holding the lock
        poisoned.into_inner()
    });

    if genesis_guard.is_none() {
        let mut genesis_builder = GenesisBuilder::new();
        let new_genesis = genesis_builder.build_genesis_with_parameters(None).await?;
        *genesis_guard = Some(new_genesis);
    }

    // Safe to unwrap here - we just checked is_none() above and set it if needed
    Ok(genesis_guard.as_ref().unwrap().clone())
}

pub async fn with_runtime_manager<F, Fut, R>(f: F) -> Result<R, CasperError>
where
    F: FnOnce(RuntimeManager, GenesisContext, BlockMessage) -> Fut,
    Fut: Future<Output = R>,
{
    let genesis_context = genesis_context().await?;
    let genesis_block = genesis_context.genesis_block.clone();

    // Use the same scope_id as genesis to access all genesis data including RSpace history
    // This ensures tests can reset to the genesis state root hash
    let mut kvm = mk_test_rnode_store_manager_from_genesis(&genesis_context);
    // Use create_with_history to ensure tests can reset to genesis state root hash
    let (runtime_manager, _history_repo) = mk_runtime_manager_with_history_at(&mut *kvm).await;

    Ok(f(runtime_manager, genesis_context, genesis_block).await)
}

pub fn mk_test_rnode_store_manager(dir_path: PathBuf) -> impl KeyValueStoreManager {
    // Limit maximum environment (file) size for LMDB in tests
    let limit_size = 100 * MB;

    let db_mappings: Vec<(Db, LmdbEnvConfig)> = rnode_db_mapping(None)
        .into_iter()
        .map(|(db, mut conf)| {
            let new_conf = if conf.max_env_size > limit_size {
                conf.max_env_size = limit_size;
                conf
            } else {
                conf
            };

            (db, new_conf)
        })
        .collect();

    LmdbDirStoreManager::new(dir_path, db_mappings.into_iter().collect())
}

pub fn mk_test_rnode_store_manager_with_scope(
    dir_path: PathBuf,
    scope_id: Option<String>,
) -> impl KeyValueStoreManager {
    // Cap on the shared LMDB env's map_size. heed 0.22's env cache locks the
    // map_size at first open per path, so the entire casper test suite shares
    // one env at this size — not 500 MB per test like legacy heed 0.11. Bumped
    // to 4 GB to give the suite headroom (virtual address space; real disk
    // usage matches data written).
    //
    // Reconciled with casper/tests/util/rholang/resources.rs, which had already
    // been raised to 4 GB while this copy was left at 500 MB. Two live copies of
    // the same shared environment disagreeing about its map_size is not a style
    // difference: whichever opens the path first wins for the whole process, so
    // the effective cap depended on test ordering.
    let limit_size = 4 * GB;

    let db_mappings: Vec<(Db, LmdbEnvConfig)> = rnode_db_mapping(None)
        .into_iter()
        .map(|(db, mut conf)| {
            let new_conf = if conf.max_env_size > limit_size {
                conf.max_env_size = limit_size;
                conf
            } else {
                conf
            }
            .with_max_dbs(10_000);

            // If scope_id is provided, create a scoped database name using name_override
            // This ensures test isolation while keeping the original ID for lookup
            let scoped_db = if let Some(ref scope) = scope_id {
                let scoped_name = format!("{}-{}", scope, db.id());
                Db::new(db.id().to_string(), Some(scoped_name))
            } else {
                db
            };

            (scoped_db, new_conf)
        })
        .collect();

    let manager = LmdbDirStoreManager::new(dir_path.clone(), db_mappings.into_iter().collect());
    with_selected_rspace_backend(manager, &dir_path, scope_id.as_deref())
}

/// Creates a test store manager using a shared LMDB environment.
///
/// This is the recommended approach for tests to avoid exhausting OS resources
/// (file descriptors, LMDB environments). All tests share a single LMDB environment,
/// with test isolation achieved through scoped database names (UUID prefixes).
///
/// # Best Practices
/// - Always use this function instead of `mk_test_rnode_store_manager()` for tests
/// - Each test gets a unique scope_id via `generate_scope_id()`
/// - Works efficiently with parallel test execution (test-threads=4-8 recommended)
///
/// # Cleanup
/// The environment's directory is removed by an `atexit` hook when this process exits, and by
/// the next process's `flock`-proved reaper if this one is killed. It is **not** removed by a
/// destructor — see [`shared::rust::test_scratch`] for why a destructor could never work here.
pub fn mk_test_rnode_store_manager_shared(scope_id: String) -> Box<dyn KeyValueStoreManager> {
    // Create the manager with scoped database names in the mapping
    // This ensures isolation at the LMDB level while keeping lookup by original name
    Box::new(mk_test_rnode_store_manager_with_scope(
        shared_lmdb_dir().to_path_buf(),
        Some(scope_id),
    ))
}

/// Generates a unique scope ID for test isolation.
///
/// Each test should use a unique scope ID to ensure database isolation
/// within the shared LMDB environment.
#[cfg(feature = "test-utils")]
pub fn generate_scope_id() -> String { Uuid::new_v4().to_string() }

/// Returns the path to the shared LMDB environment.
///
/// This is useful for logging/debugging purposes when tests need a path
/// to reference, but actual LMDB storage is in the shared environment.
pub fn get_shared_lmdb_path() -> PathBuf { shared_lmdb_dir().to_path_buf() }

/// Creates a test store manager with dual scoping for RSpace and other stores.
///
/// This function creates a manager where:
/// - RSpace stores (rspace-history, rspace-roots, rspace-cold) use `rspace_scope`
/// - All other stores (blocks, DAG, deploys, etc.) use `node_scope`
///
/// This allows multiple nodes within a test to share RSpace state (see each other's
/// committed roots) while maintaining isolation for block and DAG stores.
#[cfg(feature = "test-utils")]
pub fn mk_test_rnode_store_manager_with_dual_scope(
    node_scope: String,
    rspace_scope: String,
) -> impl KeyValueStoreManager {
    let shared_path = shared_lmdb_dir().to_path_buf();
    // Dual-scope variant — same shared-env consideration as
    // mk_test_rnode_store_manager_with_scope. Reconciled with
    // casper/tests/util/rholang/resources.rs, which had already been raised from
    // 100 MB to 1 GB while this copy was left behind.
    let limit_size = 1 * GB;

    let db_mappings: Vec<(Db, LmdbEnvConfig)> = rnode_db_mapping(None)
        .into_iter()
        .map(|(db, mut conf)| {
            let new_conf = if conf.max_env_size > limit_size {
                conf.max_env_size = limit_size;
                conf
            } else {
                conf
            }
            .with_max_dbs(10_000);

            // Determine which scope to use based on database type
            let scope_to_use = if db.id().starts_with("rspace-") {
                &rspace_scope
            } else {
                &node_scope
            };

            // Create scoped database name
            let scoped_name = format!("{}-{}", scope_to_use, db.id());
            let scoped_db = Db::new(db.id().to_string(), Some(scoped_name));

            (scoped_db, new_conf)
        })
        .collect();

    let manager = LmdbDirStoreManager::new(shared_path.clone(), db_mappings.into_iter().collect());
    with_selected_rspace_backend(manager, &shared_path, Some(rspace_scope.as_str()))
}

/// Creates a test store manager with genesis data and shared RSpace scope.
///
/// This function:
/// 1. Generates a new unique scope for this node's blocks/DAG stores
/// 2. Uses the shared RSpace scope from genesis for RSpace stores
/// 3. Copies genesis block and DAG data to the new node's stores
///
/// This ensures all nodes in the same test can see each other's RSpace state
/// (committed roots) while maintaining isolation for block and DAG data.
#[cfg(feature = "test-utils")]
pub async fn mk_test_rnode_store_manager_with_shared_rspace(
    genesis_context: &GenesisContext,
    shared_rspace_scope: &str,
) -> Result<Box<dyn KeyValueStoreManager>, CasperError> {
    let new_node_scope = generate_scope_id();
    let mut new_kvm = Box::new(mk_test_rnode_store_manager_with_dual_scope(
        new_node_scope,
        shared_rspace_scope.to_string(),
    ));

    // Copy genesis block to the new scope's block store
    let new_block_store = KeyValueBlockStore::create_from_kvm(&mut *new_kvm).await?;
    new_block_store.put(
        genesis_context.genesis_block.block_hash.clone(),
        &genesis_context.genesis_block,
    )?;

    // Copy genesis DAG metadata to the new scope's DAG storage
    let new_dag_storage = block_dag_storage_from_dyn(&mut *new_kvm)
        .await
        .map_err(|e| CasperError::RuntimeError(format!("Failed to create DAG storage: {:?}", e)))?;
    new_dag_storage.insert(
        &genesis_context.genesis_block,
        block_storage::rust::dag::block_dag_key_value_storage::InsertMode::Approved,
    )?;

    Ok(new_kvm)
}

/// Creates a test store manager using the genesis rspace_scope_id directly.
///
/// This function reuses the same RSpace scope where genesis was created,
/// giving direct access to the genesis RSpace history and roots without copying.
///
/// CRITICAL: Uses rspace_scope_id, not scope_id! Genesis RSpace data is stored
/// in the rspace_scope_id, which ensures tests can access the genesis state and
/// its committed roots in the RootsStore.
///
/// Note: Multiple tests using this will share the same RSpace state.
/// Use `mk_test_rnode_store_manager_with_genesis` for complete test isolation.
#[cfg(feature = "test-utils")]
pub fn mk_test_rnode_store_manager_from_genesis(
    genesis_context: &GenesisContext,
) -> Box<dyn KeyValueStoreManager> {
    mk_test_rnode_store_manager_shared(genesis_context.rspace_scope_id.clone())
}

type MergeableStore = shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl<
    shared::rust::ByteVector,
    Vec<rholang::rust::interpreter::merging::rholang_merging_logic::DeployMergeableData>,
>;

pub async fn mergeable_store_from_dyn(
    kvm: &mut dyn KeyValueStoreManager,
) -> Result<MergeableStore, shared::rust::store::key_value_store::KvStoreError> {
    use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

    let store = kvm
        .store("mergeable-channel-cache".to_string())
        .await
        .map_err(|e| {
            shared::rust::store::key_value_store::KvStoreError::IoError(format!(
                "Failed to get mergeable store: {:?}",
                e
            ))
        })?;
    Ok(KeyValueTypedStoreImpl::new(store))
}

pub async fn block_dag_storage_from_dyn(
    kvm: &mut dyn KeyValueStoreManager,
) -> Result<
    block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage,
    shared::rust::store::key_value_store::KvStoreError,
> {
    use std::collections::BTreeSet;
    use std::sync::Arc;

    use block_storage::rust::dag::block_dag_key_value_storage::BlockDagKeyValueStorage;
    use block_storage::rust::dag::block_metadata_store::BlockMetadataStore;
    use block_storage::rust::dag::equivocation_tracker_store::EquivocationTrackerStore;
    use models::rust::block_hash::BlockHashSerde;
    use models::rust::block_metadata::BlockMetadata;
    use models::rust::equivocation_record::SequenceNumber;
    use models::rust::validator::ValidatorSerde;
    use parking_lot::RwLock;
    use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

    let block_metadata_kv_store = kvm.store("block-metadata".to_string()).await.map_err(|e| {
        shared::rust::store::key_value_store::KvStoreError::IoError(format!(
            "Failed to get block-metadata store: {:?}",
            e
        ))
    })?;
    let block_metadata_db: KeyValueTypedStoreImpl<BlockHashSerde, BlockMetadata> =
        KeyValueTypedStoreImpl::new(block_metadata_kv_store);
    let block_metadata_store = BlockMetadataStore::new(block_metadata_db);

    let equivocation_tracker_kv_store = kvm
        .store("equivocation-tracker".to_string())
        .await
        .map_err(|e| {
            shared::rust::store::key_value_store::KvStoreError::IoError(format!(
                "Failed to get equivocation-tracker store: {:?}",
                e
            ))
        })?;
    let equivocation_tracker_db: KeyValueTypedStoreImpl<
        (ValidatorSerde, SequenceNumber),
        BTreeSet<BlockHashSerde>,
    > = KeyValueTypedStoreImpl::new(equivocation_tracker_kv_store);
    let equivocation_tracker_store = EquivocationTrackerStore::new(equivocation_tracker_db);

    let latest_messages_kv_store = kvm
        .store("latest-messages".to_string())
        .await
        .map_err(|e| {
            shared::rust::store::key_value_store::KvStoreError::IoError(format!(
                "Failed to get latest-messages store: {:?}",
                e
            ))
        })?;
    let latest_messages_db: KeyValueTypedStoreImpl<ValidatorSerde, BlockHashSerde> =
        KeyValueTypedStoreImpl::new(latest_messages_kv_store);

    let invalid_blocks_kv_store = kvm.store("invalid-blocks".to_string()).await.map_err(|e| {
        shared::rust::store::key_value_store::KvStoreError::IoError(format!(
            "Failed to get invalid-blocks store: {:?}",
            e
        ))
    })?;
    let invalid_blocks_db: KeyValueTypedStoreImpl<BlockHashSerde, BlockMetadata> =
        KeyValueTypedStoreImpl::new(invalid_blocks_kv_store);

    let deploy_index_kv_store = kvm.store("deploy-index".to_string()).await.map_err(|e| {
        shared::rust::store::key_value_store::KvStoreError::IoError(format!(
            "Failed to get deploy-index store: {:?}",
            e
        ))
    })?;
    let deploy_index_db: KeyValueTypedStoreImpl<
        block_storage::rust::dag::block_dag_key_value_storage::DeployId,
        BlockHashSerde,
    > = KeyValueTypedStoreImpl::new(deploy_index_kv_store);

    Ok(BlockDagKeyValueStorage::from_parts(
        Arc::new(RwLock::new(())),
        latest_messages_db,
        Arc::new(RwLock::new(block_metadata_store)),
        Arc::new(RwLock::new(deploy_index_db)),
        invalid_blocks_db,
        equivocation_tracker_store,
        Arc::new(AtomicU64::new(0)),
    ))
}

pub async fn key_value_deploy_storage_from_dyn(
    kvm: &mut dyn KeyValueStoreManager,
) -> Result<
    block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage,
    shared::rust::store::key_value_store::KvStoreError,
> {
    use block_storage::rust::deploy::key_value_deploy_storage::KeyValueDeployStorage;
    use crypto::rust::signatures::signed::Signed;
    use models::rust::casper::protocol::casper_message::DeployData;
    use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;
    use shared::rust::ByteString;

    let deploy_storage_kv_store = kvm.store("deploy_storage".to_string()).await.map_err(|e| {
        shared::rust::store::key_value_store::KvStoreError::IoError(format!(
            "Failed to get deploy_storage store: {:?}",
            e
        ))
    })?;
    let deploy_storage_db: KeyValueTypedStoreImpl<ByteString, Signed<DeployData>> =
        KeyValueTypedStoreImpl::new(deploy_storage_kv_store);

    Ok(KeyValueDeployStorage {
        store: deploy_storage_db,
    })
}

pub async fn casper_buffer_storage_from_dyn(
    kvm: &mut dyn KeyValueStoreManager,
) -> Result<
    block_storage::rust::casperbuffer::casper_buffer_key_value_storage::CasperBufferKeyValueStorage,
    shared::rust::store::key_value_store::KvStoreError,
> {
    use std::collections::HashSet;

    use block_storage::rust::casperbuffer::casper_buffer_key_value_storage::CasperBufferKeyValueStorage;
    use models::rust::block_hash::BlockHashSerde;
    use shared::rust::store::key_value_typed_store_impl::KeyValueTypedStoreImpl;

    let parents_store_kv = kvm.store("parents-map".to_string()).await.map_err(|e| {
        shared::rust::store::key_value_store::KvStoreError::IoError(format!(
            "Failed to get parents-map store: {:?}",
            e
        ))
    })?;
    let parents_store: KeyValueTypedStoreImpl<BlockHashSerde, HashSet<BlockHashSerde>> =
        KeyValueTypedStoreImpl::new(parents_store_kv);

    CasperBufferKeyValueStorage::new_from_kv_store(parents_store)
        .await
        .map_err(|e| {
            shared::rust::store::key_value_store::KvStoreError::IoError(format!(
                "Failed to create CasperBufferKeyValueStorage: {:?}",
                e
            ))
        })
}

pub async fn mk_runtime_manager(
    _prefix: &str,
    mergeable_tags: Option<
        std::sync::Arc<
            std::collections::HashMap<
                Par,
                rspace_plus_plus::rspace::merger::merging_logic::MergeType,
            >,
        >,
    >,
) -> RuntimeManager {
    let scope_id = generate_scope_id();
    let mut kvm = mk_test_rnode_store_manager_shared(scope_id);

    mk_runtime_manager_at(&mut *kvm, mergeable_tags).await
}

pub async fn mk_runtime_manager_at(
    kvm: &mut dyn KeyValueStoreManager,
    mergeable_tags: Option<
        std::sync::Arc<
            std::collections::HashMap<
                Par,
                rspace_plus_plus::rspace::merger::merging_logic::MergeType,
            >,
        >,
    >,
) -> RuntimeManager {
    let mergeable_tags =
        mergeable_tags.unwrap_or_else(|| std::sync::Arc::new(Genesis::default_mergeable_tags()));

    let r_store = kvm.r_space_stores().await.unwrap();
    let m_store = mergeable_store_from_dyn(kvm).await.unwrap();
    RuntimeManager::create_with_store(
        r_store,
        m_store,
        mergeable_tags,
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    )
}

pub async fn mk_runtime_manager_with_history_at(
    kvm: &mut dyn KeyValueStoreManager,
) -> (RuntimeManager, RhoHistoryRepository) {
    let r_store = kvm.r_space_stores().await.unwrap();
    let m_store = mergeable_store_from_dyn(kvm).await.unwrap();
    let (rt_manager, history_repo) = RuntimeManager::create_with_history(
        r_store,
        m_store,
        std::sync::Arc::new(Genesis::default_mergeable_tags()),
        rholang::rust::interpreter::external_services::ExternalServices::noop(),
    );
    (rt_manager, history_repo)
}

/// Creates a managed temporary directory that will be automatically removed when the TempDir is dropped
///
/// This one is **correct as written, and deliberately left alone**: the `TempDir` lives in a
/// genuinely scoped local, so its `Drop` really does run at the end of this function. It is
/// the contrast that makes the point about [`create_persisted_temp_dir`] below — a `TempDir`
/// is the right tool exactly when the directory's lifetime is a *scope*, and the wrong tool
/// the moment it is asked to outlive one.
#[cfg(feature = "test-utils")]
pub fn with_temp_dir<F, R>(prefix: &str, f: F) -> R
where F: FnOnce(&Path) -> R {
    let temp_dir = Builder::new()
        .prefix(prefix)
        .tempdir()
        .expect("Failed to create temp dir");

    // Run the function with the temp_dir path
    let result = f(temp_dir.path());

    // TempDir will be dropped here and automatically cleaned up
    // unless we've decided to manually persist it
    result
}

/// Creates a temporary directory that outlives this call.
///
/// The previous body built a `TempDir` and immediately called `TempDir::keep()`, which
/// detaches the guard and leaks the directory **forever** — a `TempDir` used precisely to
/// throw away the only thing a `TempDir` provides.
///
/// The caller genuinely wants a directory that outlives this scope, so the answer is not a
/// different destructor but a different owner: [`shared::rust::test_scratch`] removes the
/// directory with an `atexit` hook at normal process exit, and with a `flock`-proved reaper
/// from the next process when this one is killed.
#[cfg(feature = "test-utils")]
pub fn create_persisted_temp_dir(prefix: &str) -> PathBuf {
    test_scratch::acquire(prefix).to_path_buf()
}

/// Copy a template storage directory to a new temporary directory that is persisted
/// If the source directory doesn't exist, it creates an empty directory instead
#[cfg(feature = "test-utils")]
pub fn copy_storage(storage_template_path: PathBuf) -> PathBuf {
    // Create a persistent temporary directory instead of using with_temp_dir
    let temp_path_buf = create_persisted_temp_dir("casper-test-");
    copy_dir(storage_template_path, temp_path_buf.clone()).expect("Failed to copy directory");
    temp_path_buf
}

fn copy_dir<P: AsRef<Path>, Q: AsRef<Path>>(src: P, dest: Q) -> io::Result<()> {
    let src = src.as_ref();
    let dest = dest.as_ref();

    if !dest.exists() {
        fs::create_dir_all(dest)?;
    }

    for entry in fs::read_dir(src)? {
        let entry = entry?;
        let entry_path = entry.path();
        let dest_path = dest.join(entry_path.strip_prefix(src).unwrap());

        if entry_path.is_dir() {
            fs::create_dir_all(&dest_path)?;
            copy_dir(&entry_path, &dest_path)?;
        } else {
            fs::copy(&entry_path, &dest_path)?;
        }
    }

    Ok(())
}

fn new_key_value_dag_representation() -> KeyValueDagRepresentation {
    let block_metadata_store = KeyValueTypedStoreImpl::new(Arc::new(InMemoryKeyValueStore::new()));

    KeyValueDagRepresentation {
        dag_set: imbl::HashSet::new(),
        latest_messages_map: imbl::HashMap::new(),
        child_map: imbl::HashMap::new(),
        height_map: imbl::OrdMap::new(),
        block_number_map: imbl::HashMap::new(),
        main_parent_map: imbl::HashMap::new(),
        self_justification_map: imbl::HashMap::new(),
        invalid_blocks_set: imbl::HashSet::new(),
        last_finalized_block_hash: BlockHash::new(),
        finalized_blocks_set: imbl::HashSet::new(),
        block_metadata_index: Arc::new(RwLock::new(BlockMetadataStore::new(block_metadata_store))),
        deploy_index: Arc::new(RwLock::new(KeyValueTypedStoreImpl::new(Arc::new(
            InMemoryKeyValueStore::new(),
        )))),
    }
}

pub fn mk_dummy_casper_snapshot() -> CasperSnapshot {
    let dag = new_key_value_dag_representation();

    CasperSnapshot {
        dag,
        last_finalized_block: Bytes::new(),
        lca: Bytes::new(),
        tips: Vec::new(),
        parents: Vec::new(),
        justifications: HashSet::new(),
        invalid_blocks: HashMap::new(),
        deploys_in_scope: Arc::new(DashSet::new()),
        rejected_in_scope: Arc::new(DashSet::new()),
        max_block_num: 0,
        max_seq_nums: HashMap::new(),
        on_chain_state: OnChainCasperState {
            shard_conf: CasperShardConf::new(),
            bonds_map: HashMap::new(),
            active_validators: Vec::new(),
        },
    }
}
