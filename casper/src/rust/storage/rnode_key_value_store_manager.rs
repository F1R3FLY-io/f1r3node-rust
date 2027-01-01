// See casper/src/main/scala/coop/rchain/casper/storage/RNodeKeyValueStoreManager.scala

use std::path::PathBuf;

use block_storage::rust::dag::block_dag_key_value_storage::V6_EXECUTOR_STATE_DB;
use block_storage::rust::deploy::key_value_deploy_storage::{
    DEPLOY_STORAGE_EVICTIONS_DB, DEPLOY_STORAGE_OWNERS_DB, DEPLOY_STORAGE_QUARANTINE_DB,
    DEPLOY_STORAGE_SEEDS_DB, REJECTED_DEPLOY_BUFFER_QUARANTINE_DB, REJECTED_DEPLOY_BUFFER_SEEDS_DB,
};
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::{
    Db, LmdbDirStoreManager, LmdbEnvConfig, GB, TB,
};

pub fn new_key_value_store_manager(
    dir_path: PathBuf,
    legacy_rspace_paths: Option<bool>,
    deploy_pool_max_bytes: Option<u64>,
) -> impl KeyValueStoreManager {
    LmdbDirStoreManager::new(
        dir_path,
        rnode_db_mapping(legacy_rspace_paths, deploy_pool_max_bytes)
            .into_iter()
            .collect(),
    )
}

// Config name is used as a sub-folder for LMDB files

// RSpace
fn rspace_history_env_config() -> LmdbEnvConfig {
    LmdbEnvConfig::new("rspace/history".to_string(), TB)
}

fn rspace_cold_env_config() -> LmdbEnvConfig { LmdbEnvConfig::new("rspace/cold".to_string(), TB) }

// RSpace evaluator
fn eval_history_env_config() -> LmdbEnvConfig { LmdbEnvConfig::new("eval/history".to_string(), TB) }

fn eval_cold_env_config() -> LmdbEnvConfig { LmdbEnvConfig::new("eval/cold".to_string(), TB) }

// Blocks
fn block_storage_env_config() -> LmdbEnvConfig {
    LmdbEnvConfig::new("blockstorage".to_string(), TB)
}

fn dag_storage_env_config() -> LmdbEnvConfig {
    LmdbEnvConfig::new("dagstorage".to_string(), 100 * GB)
}

/// Map-size headroom over `deploy-admission.max-bytes` to cover LMDB B-tree
/// pages, free-list, and the quarantine/seeds sub-DBs that share the env.
/// 25% is the smallest margin that absorbs those without approaching the
/// admission ceiling.
const DEPLOY_STORE_OVERHEAD_NUMERATOR: u64 = 5;
const DEPLOY_STORE_OVERHEAD_DENOMINATOR: u64 = 4;

/// Size of the deploystorage LMDB env, derived from the admission byte limit.
///
/// Issue #1256: a hard-coded 1 GiB map accepted deploys up to any
/// `max-bytes` the operator configured, so an over-configured node filled
/// the env and returned `MDB_MAP_FULL` as 500 to every later submission.
/// Sizing from `max-bytes` keeps admission and storage coherent by
/// construction. Callers that do not carry the admission config (tests,
/// diagnostics) pass `None` and get the 1 GiB default.
pub fn deploy_storage_env_size(deploy_pool_max_bytes: Option<u64>) -> usize {
    let default = GB as u64;
    let size = match deploy_pool_max_bytes {
        Some(max_bytes) => {
            let with_overhead = max_bytes.saturating_mul(DEPLOY_STORE_OVERHEAD_NUMERATOR)
                / DEPLOY_STORE_OVERHEAD_DENOMINATOR;
            with_overhead.max(default)
        }
        None => default,
    };
    usize::try_from(size).unwrap_or(usize::MAX)
}

fn deploy_storage_env_config(deploy_pool_max_bytes: Option<u64>) -> LmdbEnvConfig {
    LmdbEnvConfig::new(
        "deploystorage".to_string(),
        deploy_storage_env_size(deploy_pool_max_bytes),
    )
}

fn reporting_env_config() -> LmdbEnvConfig { LmdbEnvConfig::new("reporting".to_string(), 10 * TB) }

fn transaction_env_config() -> LmdbEnvConfig { LmdbEnvConfig::new("transaction".to_string(), GB) }

// Legacy RSpace paths
fn legacy_env_config(dir: &str) -> LmdbEnvConfig {
    LmdbEnvConfig::new(format!("{}/{}", "rspace/casper/v2", dir), TB)
}

// Database name to store instance name mapping (sub-folder for LMDB store)
// - keys with the same instance will be in one LMDB file (environment)
pub fn rnode_db_mapping(
    legacy_rspace_paths: Option<bool>,
    deploy_pool_max_bytes: Option<u64>,
) -> Vec<(Db, LmdbEnvConfig)> {
    let legacy_rspace_paths = legacy_rspace_paths.unwrap_or(false);
    let deploy_env = || deploy_storage_env_config(deploy_pool_max_bytes);

    let mut mappings = vec![
        // Block storage
        (
            Db::new("blocks".to_string(), None),
            block_storage_env_config(),
        ),
        // Block metadata storage
        (
            Db::new("blocks-approved".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new("block-metadata".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new(V6_EXECUTOR_STATE_DB.to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new("latest-messages".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new("dag-equivocations-v1".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new("floor-index".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Per-block finalized frontier F(X) (the warm up-walk pivot). Must be
            // registered here so the production LMDB store manager can open it in
            // BlockDagKeyValueStorage::new (mirrors "floor-index").
            Db::new("frontier-index".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Deploy-lifecycle event rows (per-sig body projection, bounded to
            // open sigs — pruned at the terminal write). Opened in
            // BlockDagKeyValueStorage::new like the indices above.
            Db::new("deploy-lifecycle-events".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Repeat-deploy carrier index: per-sig carrier records over valid,
            // invalid, and settled blocks, in a dedicated store (no shared
            // keyspace with wire-keyed rows). Opened in
            // BlockDagKeyValueStorage::new (mirrors "floor-index").
            Db::new("carrier-index".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Seed carrier index: per unforgeable-name seed, the carriers of
            // deploys with that seed and their sigs.
            Db::new("carrier-index-seeds".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Carrier-index metadata: the write-once engagement watermark and
            // the prune stride cursor.
            Db::new("carrier-index-meta".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Each validator's committee handoff block per epoch.
            Db::new("committee-handoffs-v1".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // The recovery commitments each held block carries.
            Db::new("recovery-commitments-v1".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Each held recovery, by its validator and recovery id.
            Db::new("recoveries-v1".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // The recovery intents this node will commit to, by validator.
            Db::new("recovery-intents-v1".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // The false recovery commitments this node holds proof of.
            Db::new("recovery-lies-v1".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new("block-metadata-schema".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // WRITE-ONCE terminal deploy verdicts (Finalized/Expired/Failed),
            // written by the finality layer's lifecycle register.
            Db::new("deploy-lifecycle-terminal".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new("finalization-commit-marker".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            Db::new("lfb-pointer".to_string(), None),
            dag_storage_env_config(),
        ),
        (
            // Single-slot register for the shard's genesis hash (learned during
            // a truncated restore). Opened in BlockDagKeyValueStorage::new like
            // the indices above.
            Db::new("genesis-hash".to_string(), None),
            dag_storage_env_config(),
        ),
        // Runtime mergeable store (cache of mergeable channels for block-merge)
        (
            Db::new("mergeable-channel-cache".to_string(), None),
            dag_storage_env_config(),
        ),
        // Deploy storage
        (Db::new("deploy_storage".to_string(), None), deploy_env()),
        (
            Db::new(DEPLOY_STORAGE_EVICTIONS_DB.to_string(), None),
            deploy_env(),
        ),
        (
            Db::new(DEPLOY_STORAGE_OWNERS_DB.to_string(), None),
            deploy_env(),
        ),
        // Buffer of deploys rejected during multi-parent merge; shares sizing
        // with deploy_storage since its entries are the same value type
        // (Signed<DeployData>) and it is bounded by `deploy_lifespan`.
        (
            Db::new("rejected_deploy_buffer".to_string(), None),
            deploy_env(),
        ),
        // Undecodable records moved out of deploy_storage and
        // rejected_deploy_buffer by a scan, kept byte-for-byte for diagnosis.
        (
            Db::new(DEPLOY_STORAGE_QUARANTINE_DB.to_string(), None),
            deploy_env(),
        ),
        (
            Db::new(REJECTED_DEPLOY_BUFFER_QUARANTINE_DB.to_string(), None),
            deploy_env(),
        ),
        // Name-seed claims of deploy_storage and rejected_deploy_buffer.
        (
            Db::new(DEPLOY_STORAGE_SEEDS_DB.to_string(), None),
            deploy_env(),
        ),
        (
            Db::new(REJECTED_DEPLOY_BUFFER_SEEDS_DB.to_string(), None),
            deploy_env(),
        ),
        // Reporting (trace) cache
        (
            Db::new("reporting-cache".to_string(), None),
            reporting_env_config(),
        ),
        // Rholang evaluator store
        (
            Db::new("eval-history".to_string(), None),
            eval_history_env_config(),
        ),
        (
            Db::new("eval-roots".to_string(), None),
            eval_history_env_config(),
        ),
        (
            Db::new("eval-cold".to_string(), None),
            eval_cold_env_config(),
        ),
        // Transaction store
        (
            Db::new("transaction".to_string(), None),
            transaction_env_config(),
        ),
    ];

    for name in [
        "dag-membership-v1",
        "dag-height-v1",
        "dag-children-v1",
        "dag-history-state-v1",
        "dag-gc-retry-v1",
        "dag-sequence-v1",
    ] {
        mappings.push((Db::new(name.to_string(), None), dag_storage_env_config()));
    }

    // RSpace
    if !legacy_rspace_paths {
        // History and roots maps are part of the same LMDB file (environment)
        mappings.push((
            Db::new("rspace-history".to_string(), None),
            rspace_history_env_config(),
        ));
        mappings.push((
            Db::new("rspace-roots".to_string(), None),
            rspace_history_env_config(),
        ));
        mappings.push((
            Db::new("rspace-cold".to_string(), None),
            rspace_cold_env_config(),
        ));
    } else {
        // Legacy config has the same database name for all maps
        mappings.push((
            Db::new("rspace-history".to_string(), Some("db".to_string())),
            legacy_env_config("history"),
        ));
        mappings.push((
            Db::new("rspace-roots".to_string(), Some("db".to_string())),
            legacy_env_config("roots"),
        ));
        mappings.push((
            Db::new("rspace-cold".to_string(), Some("db".to_string())),
            legacy_env_config("cold"),
        ));
        mappings.push((
            Db::new("rspace-channels".to_string(), Some("db".to_string())),
            legacy_env_config("channels"),
        ));
    }

    mappings
}

#[cfg(test)]
mod tests {
    use block_storage::rust::dag::block_dag_key_value_storage::{
        BlockDagKeyValueStorage, InsertMode,
    };
    use block_storage::rust::deploy::key_value_deploy_storage::{
        KeyValueDeployStorage, KeyValueRejectedDeployBuffer,
    };
    use models::rust::block_implicits::get_random_block_default;
    use shared::rust::store::lmdb_key_value_store::LmdbKeyValueStore;

    use super::*;

    #[test]
    fn deploy_storage_env_size_defaults_to_one_gib() {
        // Callers that do not carry the admission config (tests, diagnostics)
        // pass `None` and get the historical 1 GiB default.
        assert_eq!(deploy_storage_env_size(None), GB);
    }

    #[test]
    fn deploy_storage_env_size_floors_small_configs_at_one_gib() {
        // The default `max_bytes` (16 MiB) and other small admission limits
        // stay at the historical 1 GiB floor so existing data dirs are
        // untouched.
        assert_eq!(deploy_storage_env_size(Some(16 * 1024 * 1024)), GB);
        assert_eq!(deploy_storage_env_size(Some(100 * 1024 * 1024)), GB);
    }

    #[test]
    fn deploy_storage_env_size_grows_with_max_bytes() {
        // Above the floor, the env grows at 125% of max_bytes to cover LMDB
        // B-tree overhead and the quarantine/seeds sub-DBs that share the env.
        let two_gib: u64 = 2 * GB as u64;
        let sized = deploy_storage_env_size(Some(two_gib));
        assert_eq!(sized as u64, two_gib * 5 / 4);
        assert!(sized > two_gib as usize);
    }

    #[test]
    fn deploy_storage_env_size_saturates_without_panic() {
        // A pathological `max_bytes` cannot panic and still produces a
        // usable usize for LMDB env sizing.
        let huge = deploy_storage_env_size(Some(u64::MAX));
        assert!(huge >= GB);
    }

    #[tokio::test]
    async fn production_lmdb_mapping_supports_bigint_restart() {
        let directory = tempfile::tempdir().unwrap();
        let mut manager = new_key_value_store_manager(directory.path().to_path_buf(), None, None);
        let dag = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
        let mut block = get_random_block_default();
        block.header.parents_hash_list.clear();
        block.body.state.block_number = 0;
        block.body.state.bonds[0].stake = "100000000000000000000".parse().unwrap();
        dag.insert(&block, InsertMode::Approved).unwrap();
        drop(dag);
        manager.shutdown().await.unwrap();
        drop(manager);
        let mut manager = new_key_value_store_manager(directory.path().to_path_buf(), None, None);
        let dag = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
        assert_eq!(
            dag.get_representation()
                .unwrap()
                .lookup(&block.block_hash)
                .unwrap()
                .unwrap()
                .weight_map[&block.body.state.bonds[0].validator],
            block.body.state.bonds[0].stake
        );
        drop(dag);
    }

    #[tokio::test]
    async fn metadata_schema_marks_unmarked_stores_and_refuses_other_schemas() {
        let directory = tempfile::tempdir().unwrap();
        let mut manager = new_key_value_store_manager(directory.path().to_path_buf(), None, None);
        BlockDagKeyValueStorage::ensure_metadata_schema(&mut manager)
            .await
            .unwrap();
        let dag = BlockDagKeyValueStorage::new(&mut manager).await.unwrap();
        let mut block = get_random_block_default();
        block.header.parents_hash_list.clear();
        block.body.state.block_number = 0;
        dag.insert(&block, InsertMode::Approved).unwrap();
        drop(dag);
        let schema = manager
            .store("block-metadata-schema".to_string())
            .await
            .unwrap();
        let version = b"version".to_vec();
        assert_eq!(
            schema.get_one(&version).unwrap(),
            Some(BlockDagKeyValueStorage::METADATA_SCHEMA.to_vec())
        );

        schema.delete(vec![version.clone()]).unwrap();
        BlockDagKeyValueStorage::ensure_metadata_schema(&mut manager)
            .await
            .unwrap();
        assert_eq!(
            schema.get_one(&version).unwrap(),
            Some(BlockDagKeyValueStorage::METADATA_SCHEMA.to_vec())
        );

        let metadata = manager.store("block-metadata".to_string()).await.unwrap();
        let before = metadata.to_map().unwrap();
        schema.put_one(version, b"other-v0".to_vec()).unwrap();
        assert!(
            BlockDagKeyValueStorage::ensure_metadata_schema(&mut manager)
                .await
                .is_err()
        );
        assert_eq!(metadata.to_map().unwrap(), before);
    }

    #[tokio::test]
    async fn deploy_records_reopen_without_a_verification_environment() {
        let directory = tempfile::tempdir().unwrap();
        let deploy = crate::rust::util::construct_deploy::source_deploy(
            "Nil".to_string(),
            1,
            None,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        for pass in 0..2 {
            let mut manager =
                new_key_value_store_manager(directory.path().to_path_buf(), None, None);
            let pool = KeyValueDeployStorage::new(&mut manager).await.unwrap();
            let rejected = KeyValueRejectedDeployBuffer::new(&mut manager)
                .await
                .unwrap();
            if pass == 0 {
                pool.add(vec![deploy.clone()]).unwrap();
                rejected.add(vec![deploy.clone()]).unwrap();
            }
            assert_eq!(
                pool.read_all().unwrap(),
                std::collections::HashSet::from([deploy.clone()])
            );
            assert!(rejected
                .any(|candidate| Ok(candidate.sig == deploy.sig))
                .unwrap());
            let live = pool
                .store
                .raw_store()
                .as_any()
                .downcast_ref::<LmdbKeyValueStore>()
                .unwrap();
            assert!(live.env.path().ends_with("deploystorage"));
            assert!(pool
                .store
                .raw_store()
                .to_map()
                .unwrap()
                .values()
                .all(|bytes| bytes.starts_with(b"F1R3DEP\x02")));
            assert!(manager
                .store("deploy_storage_verified".to_string())
                .await
                .is_err());
            assert!(!directory.path().join("deployverification").exists());
        }
    }
}
