use std::path::Path;

use block_storage::rust::deploy::key_value_deploy_storage::{
    DeployPoolLimits, KeyValueDeployStorage, KeyValueRejectedDeployBuffer, MempoolEviction,
    PreparedInsertResult, DEPLOY_STORAGE_DB, DEPLOY_STORAGE_EVICTIONS_DB,
    DEPLOY_STORAGE_QUARANTINE_DB, DEPLOY_STORAGE_SEEDS_DB, REJECTED_DEPLOY_BUFFER_DB,
    REJECTED_DEPLOY_BUFFER_QUARANTINE_DB, REJECTED_DEPLOY_BUFFER_SEEDS_DB,
};
use crypto::rust::private_key::PrivateKey;
use crypto::rust::signatures::secp256k1::Secp256k1;
use crypto::rust::signatures::signed::Signed;
use models::rust::casper::protocol::casper_message::DeployData;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::{
    Db, LmdbDirStoreManager, LmdbEnvConfig,
};

fn manager(dir: &Path) -> impl KeyValueStoreManager {
    let env = LmdbEnvConfig::new("deploystorage".into(), 64 * 1024 * 1024);
    let names = [
        DEPLOY_STORAGE_DB,
        DEPLOY_STORAGE_EVICTIONS_DB,
        block_storage::rust::deploy::key_value_deploy_storage::DEPLOY_STORAGE_OWNERS_DB,
        DEPLOY_STORAGE_QUARANTINE_DB,
        DEPLOY_STORAGE_SEEDS_DB,
        REJECTED_DEPLOY_BUFFER_DB,
        REJECTED_DEPLOY_BUFFER_QUARANTINE_DB,
        REJECTED_DEPLOY_BUFFER_SEEDS_DB,
    ];
    LmdbDirStoreManager::new(
        dir.to_owned(),
        names
            .into_iter()
            .map(|name| (Db::new(name.into(), None), env.clone()))
            .collect(),
    )
}

fn deploy(seed: u8, valid_after: i64) -> Signed<DeployData> {
    Signed::create(
        DeployData {
            term: "Nil".into(),
            time_stamp: 1,
            phlo_price: 1.into(),
            phlo_limit: 10_000,
            valid_after_block_number: valid_after,
            shard_id: "root".into(),
            expiration_timestamp: None,
            parameters: Vec::new(),
            cosignatures: Vec::new(),
            required_cosigners: Vec::new(),
        },
        Box::new(Secp256k1),
        PrivateKey::from_bytes(&[seed; 32]),
    )
    .unwrap()
}

#[tokio::test]
async fn local_eviction_preserves_recovery_and_survives_reopen() {
    let dir = tempfile::tempdir().unwrap();
    let deploy = deploy(1, 20);
    let sig = deploy.sig.to_vec();
    let seed = models::rust::deploy_seed::deploy_name_seed(&deploy);
    {
        let mut manager = manager(dir.path());
        let pool = KeyValueDeployStorage::new_with_evictions(&mut manager)
            .await
            .unwrap();
        let rejected = KeyValueRejectedDeployBuffer::new(&mut manager)
            .await
            .unwrap();
        pool.add(vec![deploy.clone()]).unwrap();
        rejected.add(vec![deploy.clone()]).unwrap();
        let prepared = pool.prepare(&deploy).unwrap();
        let before = pool.inspect_sig(&sig).unwrap();
        assert_eq!(pool.evict(&sig, None).unwrap(), MempoolEviction::Removed);
        assert_eq!(
            pool.evict(&sig, None).unwrap(),
            MempoolEviction::AlreadyEvicted
        );
        assert!(pool.sigs().unwrap().is_empty());
        assert_eq!(rejected.sigs().unwrap(), vec![sig.clone()]);
        assert_eq!(pool.seed_holder(&seed).unwrap(), None);
        assert_eq!(rejected.seed_holder(&seed).unwrap(), Some(sig.clone()));
        assert_eq!(
            pool.add_prepared_if_unchanged(&prepared, &before, DeployPoolLimits::default(), None)
                .unwrap(),
            PreparedInsertResult::Evicted
        );
    }
    let mut manager = manager(dir.path());
    let pool = KeyValueDeployStorage::new_with_evictions(&mut manager)
        .await
        .unwrap();
    let prepared = pool.prepare(&deploy).unwrap();
    let after = pool.inspect_sig(&sig).unwrap();
    assert!(pool.is_locally_evicted(&sig).unwrap());
    assert_eq!(
        pool.add_prepared_if_unchanged(&prepared, &after, DeployPoolLimits::default(), None)
            .unwrap(),
        PreparedInsertResult::Evicted
    );
    assert_eq!(pool.prune_local_evictions(19).unwrap(), 0);
    assert!(pool.is_locally_evicted(&sig).unwrap());
    assert_eq!(pool.prune_local_evictions(20).unwrap(), 1);
    assert!(!pool.is_locally_evicted(&sig).unwrap());
    drop(pool);
    drop(manager);

    let mut reopened = self::manager(dir.path());
    let pool = KeyValueDeployStorage::new_with_evictions(&mut reopened)
        .await
        .unwrap();
    assert_eq!(
        pool.add_prepared_if_unchanged(&prepared, &after, DeployPoolLimits::default(), None)
            .unwrap(),
        PreparedInsertResult::Inserted
    );
    let later = self::deploy(2, 21);
    let current = pool.inspect_sig(&later.sig).unwrap();
    assert_eq!(
        pool.add_prepared_if_unchanged(
            &pool.prepare(&later).unwrap(),
            &current,
            DeployPoolLimits::default(),
            None,
        )
        .unwrap(),
        PreparedInsertResult::Inserted
    );
}

#[tokio::test]
async fn pruning_visits_one_page_and_wraps_to_earlier_markers() {
    let dir = tempfile::tempdir().unwrap();
    let mut manager = manager(dir.path());
    let pool = KeyValueDeployStorage::new_with_evictions(&mut manager)
        .await
        .unwrap();
    let markers = manager
        .store(DEPLOY_STORAGE_EVICTIONS_DB.into())
        .await
        .unwrap();
    markers
        .put(
            (0..300u16)
                .map(|i| {
                    let height = if i == 299 { 5i64 } else { 10 };
                    (i.to_be_bytes().to_vec(), height.to_le_bytes().to_vec())
                })
                .collect(),
        )
        .unwrap();

    assert_eq!(pool.prune_local_evictions(5).unwrap(), 0);
    assert!(pool.is_locally_evicted(&299u16.to_be_bytes()).unwrap());
    assert_eq!(pool.clone().prune_local_evictions(5).unwrap(), 1);
    assert!(!pool.is_locally_evicted(&299u16.to_be_bytes()).unwrap());
    assert_eq!(pool.prune_local_evictions(10).unwrap(), 256);
    assert_eq!(pool.prune_local_evictions(10).unwrap(), 43);
    assert!(!pool.is_locally_evicted(&0u16.to_be_bytes()).unwrap());
}

#[tokio::test]
async fn an_owned_eviction_matches_only_the_live_admission_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let candidate = deploy(7, 42);
    let sig = candidate.sig.to_vec();
    let owner = [1; 32];
    let other = [2; 32];
    {
        let mut manager = manager(dir.path());
        let pool = KeyValueDeployStorage::new_with_evictions(&mut manager)
            .await
            .unwrap();
        let prepared = pool.prepare_checked(&candidate).unwrap();
        let before = pool.inspect_sig(&sig).unwrap();
        assert_eq!(
            pool.add_prepared_if_unchanged(
                &prepared,
                &before,
                DeployPoolLimits::default(),
                Some(owner)
            )
            .unwrap(),
            PreparedInsertResult::Inserted
        );
        let duplicate = pool.inspect_sig(&sig).unwrap();
        assert_eq!(
            pool.add_prepared_if_unchanged(
                &prepared,
                &duplicate,
                DeployPoolLimits::default(),
                Some(other)
            )
            .unwrap(),
            PreparedInsertResult::AlreadyPresent
        );
        assert_eq!(
            pool.evict(&sig, Some(other)).unwrap(),
            MempoolEviction::OwnershipMismatch
        );
        assert!(pool.contains_sig(&sig).unwrap());
    }
    let mut manager = manager(dir.path());
    let pool = KeyValueDeployStorage::new_with_evictions(&mut manager)
        .await
        .unwrap();
    assert_eq!(
        pool.evict(&sig, Some(owner)).unwrap(),
        MempoolEviction::Removed
    );
    assert_eq!(
        pool.evict(&sig, Some(other)).unwrap(),
        MempoolEviction::OwnershipMismatch
    );
    assert_eq!(
        pool.evict(&sig, Some(owner)).unwrap(),
        MempoolEviction::AlreadyEvicted
    );

    let independent = deploy(8, 42);
    pool.add(vec![independent.clone()]).unwrap();
    assert_eq!(
        pool.evict(&independent.sig, Some(owner)).unwrap(),
        MempoolEviction::OwnershipMismatch
    );
    assert!(pool.contains_sig(&independent.sig).unwrap());
}
