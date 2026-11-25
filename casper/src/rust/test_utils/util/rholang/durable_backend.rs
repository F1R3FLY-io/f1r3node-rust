use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use async_trait::async_trait;
use dashmap::DashMap;
use rspace_plus_plus::rspace::errors::AuthorityBackendMismatch;
use rspace_plus_plus::rspace::shared::key_value_store_manager::{
    KeyValueStoreManager, RSpaceBackendSelection,
};
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::LmdbDirStoreManager;
use rspace_plus_plus::rspace::state::rspace_state_authority::RSpaceStateAuthority;
use shared::rust::store::key_value_store::KeyValueStore;
use tokio::sync::OnceCell;

pub const RSPACE_BACKEND_VARIABLE: &str = "F1R3_RSPACE_BACKEND";

const RSPACE_PREFIX: &str = "rspace";

static DURABLE_SCOPES: OnceLock<DashMap<PathBuf, Arc<DurableScope>>> = OnceLock::new();

fn selected_rspace_backend() -> RSpaceBackendSelection {
    match std::env::var(RSPACE_BACKEND_VARIABLE).as_deref() {
        Err(std::env::VarError::NotPresent) | Ok("lmdb") => RSpaceBackendSelection::Legacy,
        Ok("durable") => RSpaceBackendSelection::Durable,
        other => panic!(
            "{RSPACE_BACKEND_VARIABLE} must be unset, `lmdb` or `durable`, and it is {other:?}"
        ),
    }
}

pub fn with_selected_rspace_backend<M: KeyValueStoreManager>(
    manager: M,
    environment: &Path,
    rspace_scope: Option<&str>,
) -> impl KeyValueStoreManager {
    SelectedBackendStoreManager {
        manager,
        durable_scope: match selected_rspace_backend() {
            RSpaceBackendSelection::Legacy => None,
            RSpaceBackendSelection::Durable => Some(DurableScope::of(environment, rspace_scope)),
        },
    }
}

struct DurableScope {
    directory: PathBuf,
    authority: OnceCell<Arc<RSpaceStateAuthority>>,
}

impl DurableScope {
    fn of(environment: &Path, rspace_scope: Option<&str>) -> Arc<Self> {
        let directory = match rspace_scope {
            Some(scope) => environment.join(format!("durable-scope-{}", hex::encode(scope))),
            None => environment.to_path_buf(),
        };
        let scopes = DURABLE_SCOPES.get_or_init(DashMap::new);
        match scopes.get(&directory) {
            Some(scope) => Arc::clone(scope.value()),
            None => Arc::clone(
                scopes
                    .entry(directory.clone())
                    .or_insert_with(|| {
                        Arc::new(Self {
                            directory,
                            authority: OnceCell::new(),
                        })
                    })
                    .value(),
            ),
        }
    }

    async fn authority(&self) -> Result<Arc<RSpaceStateAuthority>, heed::Error> {
        self.authority
            .get_or_try_init(|| async {
                let mut manager = LmdbDirStoreManager::new(self.directory.clone(), HashMap::new());
                manager
                    .select_rspace_backend(RSPACE_PREFIX, RSpaceBackendSelection::Durable)
                    .await?;
                manager.state_authority(RSPACE_PREFIX).await
            })
            .await
            .map(Arc::clone)
    }
}

struct SelectedBackendStoreManager<M> {
    manager: M,
    durable_scope: Option<Arc<DurableScope>>,
}

#[async_trait]
impl<M: KeyValueStoreManager> KeyValueStoreManager for SelectedBackendStoreManager<M> {
    async fn store(&mut self, name: String) -> Result<Arc<dyn KeyValueStore>, heed::Error> {
        let legacy_facet = match (&self.durable_scope, name.as_str()) {
            (Some(_), "rspace-history") => Some(AuthorityBackendMismatch::History),
            (Some(_), "rspace-cold") => Some(AuthorityBackendMismatch::Cold),
            (Some(_), "rspace-roots") => Some(AuthorityBackendMismatch::Roots),
            _ => None,
        };
        match legacy_facet {
            Some(facet) => Err(facet.into()),
            None => self.manager.store(name).await,
        }
    }

    async fn shutdown(&mut self) -> Result<(), heed::Error> { self.manager.shutdown().await }

    async fn state_authority(
        &mut self,
        db_prefix: &str,
    ) -> Result<Arc<RSpaceStateAuthority>, heed::Error> {
        match (&self.durable_scope, db_prefix) {
            (Some(scope), RSPACE_PREFIX) => scope.authority().await,
            _ => self.manager.state_authority(db_prefix).await,
        }
    }

    async fn select_rspace_backend(
        &mut self,
        db_prefix: &str,
        selection: RSpaceBackendSelection,
    ) -> Result<(), heed::Error> {
        match (&self.durable_scope, db_prefix, selection) {
            (Some(_), RSPACE_PREFIX, RSpaceBackendSelection::Durable) => Ok(()),
            (Some(_), RSPACE_PREFIX, RSpaceBackendSelection::Legacy) => {
                Err(heed::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::InvalidInput,
                    format!(
                        "{RSPACE_BACKEND_VARIABLE} fixes the RSpace backend of prefix \
                         {RSPACE_PREFIX} as durable"
                    ),
                )))
            }
            _ => {
                self.manager
                    .select_rspace_backend(db_prefix, selection)
                    .await
            }
        }
    }
}
