//! Exclusive authority for RSpace's immutable content-addressed state.
//!
//! History nodes, cold leaves, and the verified-root catalog are deliberately
//! owned together.  Callers receive read/content-addressed-write facets, never
//! the mutation-capable backing databases.  Root publication consumes an
//! unforgeable capability produced either by a completed local checkpoint or
//! by a sealed import; arbitrary digests cannot acquire publication authority.

use std::any::{Any, type_name};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{Debug, Display, Formatter};
use std::hash::Hash;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use async_trait::async_trait;
use heed::types::SerdeBincode;
use heed::{Database, Env};
use serde::Serialize;
use shared::rust::ByteBuffer;
use shared::rust::store::key_value_store::{
    KeyValueStore, KeyValueStoreMutation, KvStoreError, validate_atomic_batch,
};
use tokio::sync::OwnedRwLockWriteGuard;

use crate::rspace::data_index::DataIndexError;
use crate::rspace::errors::{
    AuthorityBackendMismatch, HistoryError, HistoryRepositoryError, RSpaceError, RootError,
};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hashing::stable_hash_provider::StableHashSerialize;
use crate::rspace::history::cold_store::{ColdLeafAddress, validate_cold_leaf};
use crate::rspace::history::instances::radix_history::{PreparedHistoryCheckpoint, RadixHistory};
use crate::rspace::history::roots_store::CurrentRoot;
use crate::rspace::hot_store::{DurableJournalBaseV1, HotStore, HotStoreInstances, HotStoreState};
use crate::rspace::persistence::{
    AdoptionModeV1, DurableAdmissionErrorV1, DurableDirectoryV1, DurableImportSessionV1,
    DurableIoError, DurablePublishedCoreV1, DurableRSpaceAuthorityV1,
    DurableRSpaceTransactionError, DurableSealedImportV1, DurableStateReadHandleErrorV1,
    DurableStateRootV1, DurableStoreGenesisErrorV1, DurableViewReaderV1, GenerationLeaseRegistryV1,
    OwnerIncarnationV1, RSpaceSemanticProfile, SemanticProfile, TransferBindingV1,
    TransferImportErrorV1, TransferObjectRefusalV1, TransferPageLimitsV1, ViewBaseV1,
    ViewCheckpointLimitsV1, abort_import, create_empty_store_v1, recover_read_authority,
};
use crate::rspace::rho_path::RhoPathEncode;
use crate::rspace::serializers::cold_store_decode::ColdStoreDecode;
use crate::rspace::shared::env_cache;
use crate::rspace::shared::trie_exporter::NodePath;
use crate::rspace::state::closure_verifier::{RecordValidator, verify_state_closure};
use crate::rspace::state::import_session::{
    StateImportActivation, StateImportError, StateImportPublication, StateImportPublicationMode,
    StateImportPublicationWitness, StateImportSpec,
};
use crate::rspace::state::legacy_state_migration::{complete_legacy_state, migrate_legacy_state};

type BytesDb = Database<SerdeBincode<ByteBuffer>, SerdeBincode<ByteBuffer>>;

const VERIFIED_ROOT_KEY_PREFIX: &[u8] = b"rspace-root-catalog/v1/verified/";
const VERIFIED_ROOT_VALUE_PREFIX: &[u8] = b"rspace-verified-root\0\x01";
const CURRENT_ROOT_KEY: &[u8] = b"rspace-root-catalog/v1/current";
const CURRENT_ROOT_VALUE_PREFIX: &[u8] = b"rspace-current-root\0\x01";
const LEGACY_CURRENT_ROOT_KEY: &[u8] = b"current-root";
const ROOT_HASH_LENGTH: usize = 32;

pub(crate) struct LmdbAuthorityLayout {
    names: [String; 3],
    namespace: Arc<[u8]>,
    legacy_compatible: bool,
}

impl LmdbAuthorityLayout {
    pub(crate) fn for_prefix(prefix: &str) -> Result<Self, heed::Error> {
        Self::new(prefix, [
            format!("{prefix}-history"),
            format!("{prefix}-roots"),
            format!("{prefix}-cold"),
        ])
    }

    pub(crate) fn new(prefix: &str, names: [String; 3]) -> Result<Self, heed::Error> {
        let invalid = |message| {
            heed::Error::Io(std::io::Error::new(std::io::ErrorKind::InvalidInput, message))
        };
        if names.iter().any(|name| name.contains('\0')) {
            return Err(invalid("authority database names cannot contain NUL"));
        }
        if names[0] == names[1] || names[0] == names[2] || names[1] == names[2] {
            return Err(invalid("authority database roles must have distinct physical names"));
        }
        let legacy_compatible = ["history", "roots", "cold"]
            .into_iter()
            .zip(&names)
            .all(|(role, name)| *name == format!("{prefix}-{role}"));
        let namespace = if legacy_compatible {
            u32::try_from(prefix.len())
                .map_err(|_| invalid("migration namespace exceeds its manifest length field"))?;
            prefix.as_bytes().to_vec()
        } else {
            const TAG: &[u8] = b"\0rspace-authority-layout\0\x01";
            let fields = [prefix, names[0].as_str(), names[1].as_str(), names[2].as_str()];
            let mut encoded_len = TAG.len();
            for field in fields {
                u64::try_from(field.len())
                    .map_err(|_| invalid("authority namespace field exceeds u64"))?;
                encoded_len = encoded_len
                    .checked_add(8)
                    .and_then(|length| length.checked_add(field.len()))
                    .ok_or_else(|| invalid("authority namespace length overflow"))?;
            }
            u32::try_from(encoded_len)
                .map_err(|_| invalid("migration namespace exceeds its manifest length field"))?;
            let mut encoded = Vec::new();
            encoded
                .try_reserve_exact(encoded_len)
                .map_err(|_| invalid("cannot allocate authority namespace"))?;
            encoded.extend_from_slice(TAG);
            for field in fields {
                let length = u64::try_from(field.len())
                    .map_err(|_| invalid("authority namespace field exceeds u64"))?;
                encoded.extend_from_slice(&length.to_be_bytes());
                encoded.extend_from_slice(field.as_bytes());
            }
            encoded
        };
        Ok(Self {
            names,
            namespace: namespace.into(),
            legacy_compatible,
        })
    }

    pub(crate) fn names(&self) -> &[String; 3] { &self.names }

    pub(crate) fn namespace(&self) -> &[u8] { &self.namespace }

    pub(crate) fn legacy_compatible(&self) -> bool { self.legacy_compatible }

    pub(crate) fn cold_source_names(&self) -> [&str; 2] { [&self.names[2], "db"] }
}

struct AuthorityIdentity;

#[derive(Clone, Copy)]
enum ObjectKind {
    History,
    Cold,
    Roots,
}

struct MemoryState {
    history: BTreeMap<ByteBuffer, ByteBuffer>,
    cold: BTreeMap<ByteBuffer, ByteBuffer>,
    roots: BTreeMap<ByteBuffer, ByteBuffer>,
}

struct LmdbState {
    namespace: Arc<[u8]>,
    env: Arc<Env>,
    history: BytesDb,
    cold: BytesDb,
    roots: BytesDb,
}

pub(crate) struct DurableOwnerLockV1<T> {
    value: tokio::sync::Mutex<T>,
    released: tokio::sync::Notify,
}

pub(crate) struct DurableOwnerGuardV1<'a, T> {
    value: Option<tokio::sync::MutexGuard<'a, T>>,
    released: &'a tokio::sync::Notify,
}

impl<T> DurableOwnerLockV1<T> {
    pub(crate) fn new(value: T) -> Self {
        Self {
            value: tokio::sync::Mutex::new(value),
            released: tokio::sync::Notify::new(),
        }
    }

    pub(crate) fn try_lock(&self) -> Result<DurableOwnerGuardV1<'_, T>, tokio::sync::TryLockError> {
        self.value.try_lock().map(|value| DurableOwnerGuardV1 {
            value: Some(value),
            released: &self.released,
        })
    }

    pub(crate) async fn lock(&self) -> DurableOwnerGuardV1<'_, T> {
        loop {
            let mut released = std::pin::pin!(self.released.notified());
            released.as_mut().enable();
            if let Ok(guard) = self.try_lock() {
                return guard;
            }
            released.await;
        }
    }
}

impl<T> std::ops::Deref for DurableOwnerGuardV1<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        self.value
            .as_deref()
            .expect("an owner guard holds the owner until it is dropped")
    }
}

impl<T> std::ops::DerefMut for DurableOwnerGuardV1<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        self.value
            .as_deref_mut()
            .expect("an owner guard holds the owner until it is dropped")
    }
}

impl<T> Drop for DurableOwnerGuardV1<'_, T> {
    fn drop(&mut self) {
        drop(self.value.take());
        self.released.notify_waiters();
    }
}

pub(crate) struct DurableBackendV1 {
    directory: PathBuf,
    limits: ViewCheckpointLimitsV1,
    opening: Mutex<()>,
    slot: OnceLock<Arc<dyn Any + Send + Sync>>,
}

pub(crate) struct DurableOwnerSlotV1<S: SemanticProfile>
where S::Channel: Clone + Hash + Eq
{
    owner: DurableOwnerLockV1<DurableRSpaceAuthorityV1<S>>,
    published: DurablePublishedCoreV1<S>,
    generation_leases: GenerationLeaseRegistryV1,
    incarnation: OwnerIncarnationV1,
    checkpoint_limits: ViewCheckpointLimitsV1,
    store_directory: PathBuf,
    transfer_staging: tokio::sync::Mutex<()>,
}

#[async_trait]
pub(crate) trait DurableViewOwnerV1<C, P, A, K>: Send + Sync {
    async fn checkpoint_from_base(
        &self,
        permit: OwnedRwLockWriteGuard<()>,
        base: ViewBaseV1,
        gate: &Arc<tokio::sync::RwLock<()>>,
        hot: &Arc<Box<dyn HotStore<C, P, A, K>>>,
    ) -> Result<(Blake2b256Hash, OwnedRwLockWriteGuard<()>), DurableBackendErrorV1>;

    fn view_at(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<(ViewBaseV1, Box<dyn HotStore<C, P, A, K>>), DurableBackendErrorV1>;

    fn store_on(
        &self,
        base: ViewBaseV1,
        cache: HotStoreState<C, P, A, K>,
    ) -> Result<Box<dyn HotStore<C, P, A, K>>, DurableBackendErrorV1>
    where
        C: Eq + Hash,
        P: Clone,
        A: Clone,
        K: Clone;

    fn begin_transfer_import(
        &self,
        root: DurableStateRootV1,
        limits: TransferPageLimitsV1,
    ) -> Result<
        (DurableImportSessionV1<RSpaceSemanticProfile<C, P, A, K>>, bool),
        Box<TransferImportErrorV1>,
    >
    where
        RSpaceSemanticProfile<C, P, A, K>:
            SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>;

    fn seal_transfer_import(
        &self,
        session: DurableImportSessionV1<RSpaceSemanticProfile<C, P, A, K>>,
    ) -> Result<DurableSealedImportV1<RSpaceSemanticProfile<C, P, A, K>>, Box<TransferImportErrorV1>>
    where
        RSpaceSemanticProfile<C, P, A, K>:
            SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>;

    async fn adopt_transfer_import(
        &self,
        sealed: DurableSealedImportV1<RSpaceSemanticProfile<C, P, A, K>>,
        mode: &StateImportPublicationMode,
        witness: &StateImportPublicationWitness,
    ) -> Result<(DurableStateRootV1, u64), Box<DurableRSpaceTransactionError>>
    where
        RSpaceSemanticProfile<C, P, A, K>:
            SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>;
}

pub(crate) struct DurableViewV1<C, P, A, K> {
    owner: Arc<dyn DurableViewOwnerV1<C, P, A, K>>,
    base: Mutex<ViewBaseV1>,
}

#[derive(Debug)]
pub(crate) enum DurableBackendErrorV1 {
    Directory(DurableIoError),
    Genesis(Box<DurableStoreGenesisErrorV1>),
    Recovery(Box<DurableAdmissionErrorV1>),
    View(DurableStateReadHandleErrorV1),
    HotStore(DataIndexError),
    Owner(Box<DurableRSpaceTransactionError>),
    Checkpoint(Box<DurableRSpaceTransactionError>),
    ProfileMismatch { requested: &'static str },
}

pub(crate) enum AuthorityRouteV1<'a> {
    Legacy,
    Durable(&'a DurableBackendV1),
}

enum AuthorityBackend {
    Memory(Mutex<MemoryState>),
    Lmdb(LmdbState),
    Durable(DurableBackendV1),
}

/// The sole mutation authority for the three persistent RSpace state domains.
pub struct RSpaceStateAuthority {
    identity: Arc<AuthorityIdentity>,
    backend: AuthorityBackend,
}

/// Affine import staging authority.  It is consumed by `seal_import`.
pub struct StagedImport {
    identity: Arc<AuthorityIdentity>,
    spec: StateImportSpec,
    expected_generation: Option<u64>,
    pending_paths: BTreeSet<NodePath>,
}

/// Proof that every requested imported root had a complete verified closure.
/// It is consumed by `publish_import`.
pub struct SealedImportedRoots {
    identity: Arc<AuthorityIdentity>,
    spec: StateImportSpec,
    expected_generation: Option<u64>,
}

/// Proof that a root is already a member of this authority's verified catalog.
pub struct KnownVerifiedRoot {
    identity: Arc<AuthorityIdentity>,
    root: Blake2b256Hash,
}

impl StagedImport {
    pub fn spec(&self) -> &StateImportSpec { &self.spec }
}

impl SealedImportedRoots {
    pub fn spec(&self) -> &StateImportSpec { &self.spec }
}

impl KnownVerifiedRoot {
    pub fn root(&self) -> &Blake2b256Hash { &self.root }
}

impl RSpaceStateAuthority {
    pub fn in_memory() -> Arc<Self> {
        let authority = Arc::new(Self {
            identity: Arc::new(AuthorityIdentity),
            backend: AuthorityBackend::Memory(Mutex::new(MemoryState {
                history: BTreeMap::new(),
                cold: BTreeMap::new(),
                roots: BTreeMap::new(),
            })),
        });
        authority
            .initialize_empty_root()
            .expect("new in-memory authority must initialize its empty root");
        authority
    }

    /// Opens all live state databases in one LMDB environment and migrates an
    /// optional legacy cold environment without modifying it.
    pub(crate) fn open_lmdb(
        authority_dir: &Path,
        db_prefix: &str,
        split_cold_dir: Option<&Path>,
        legacy_v2_dir: Option<&Path>,
        map_size: usize,
        max_dbs: u32,
    ) -> Result<Arc<Self>, heed::Error> {
        Self::open_resolved_lmdb(
            authority_dir,
            &LmdbAuthorityLayout::for_prefix(db_prefix)?,
            split_cold_dir,
            legacy_v2_dir,
            map_size,
            max_dbs,
        )
    }

    pub(crate) fn open_resolved_lmdb(
        authority_dir: &Path,
        layout: &LmdbAuthorityLayout,
        split_cold_dir: Option<&Path>,
        legacy_v2_dir: Option<&Path>,
        map_size: usize,
        max_dbs: u32,
    ) -> Result<Arc<Self>, heed::Error> {
        if legacy_v2_dir.is_some() &&
            (!layout.legacy_compatible() || layout.namespace() != b"rspace")
        {
            return Err(heed::Error::Io(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "legacy v2 migration requires the unscoped RSpace layout",
            )));
        }
        let resolved =
            crate::rspace::shared::lmdb_dir_store_manager::resolve_lmdb_environment(authority_dir)?;
        let env = env_cache::get_or_open_env(&resolved, map_size, max_dbs)?;
        let mut txn = env.write_txn()?;
        let history = env.create_database(&mut txn, Some(&layout.names[0]))?;
        let cold = env.create_database(&mut txn, Some(&layout.names[2]))?;
        let roots = env.create_database(&mut txn, Some(&layout.names[1]))?;
        txn.commit()?;

        let state = LmdbState {
            namespace: Arc::clone(&layout.namespace),
            env,
            history,
            cold,
            roots,
        };
        migrate_legacy_state(
            Arc::clone(&state.env),
            state.history,
            state.cold,
            state.roots,
            layout,
            split_cold_dir,
            legacy_v2_dir,
            map_size,
            max_dbs,
        )?;
        let authority = Arc::new(Self {
            identity: Arc::new(AuthorityIdentity),
            backend: AuthorityBackend::Lmdb(state),
        });
        Ok(authority)
    }

    pub(crate) fn durable(
        directory: impl Into<PathBuf>,
        limits: ViewCheckpointLimitsV1,
    ) -> Arc<Self> {
        Arc::new(Self {
            identity: Arc::new(AuthorityIdentity),
            backend: AuthorityBackend::Durable(DurableBackendV1 {
                directory: directory.into(),
                limits,
                opening: Mutex::new(()),
                slot: OnceLock::new(),
            }),
        })
    }

    pub(crate) fn route(&self) -> AuthorityRouteV1<'_> {
        match &self.backend {
            AuthorityBackend::Memory(_) | AuthorityBackend::Lmdb(_) => AuthorityRouteV1::Legacy,
            AuthorityBackend::Durable(durable) => AuthorityRouteV1::Durable(durable),
        }
    }

    fn require_legacy(
        &self,
        facet: AuthorityBackendMismatch,
    ) -> Result<(), AuthorityBackendMismatch> {
        match &self.backend {
            AuthorityBackend::Memory(_) | AuthorityBackend::Lmdb(_) => Ok(()),
            AuthorityBackend::Durable(_) => Err(facet),
        }
    }

    /// Finish any structurally staged legacy migration with the concrete
    /// RSpace record decoder, then initialize an actually fresh catalog.
    pub(crate) fn initialize_for_records(
        &self,
        validator: &RecordValidator,
    ) -> Result<(), RootError> {
        self.require_legacy(AuthorityBackendMismatch::Roots)?;
        if let AuthorityBackend::Lmdb(state) = &self.backend {
            complete_legacy_state(
                &state.env,
                state.history,
                state.cold,
                state.roots,
                &state.namespace,
                validator,
            )
            .map_err(root_heed)?;
        }
        self.initialize_empty_root()
    }

    pub(crate) fn history_store(
        self: &Arc<Self>,
    ) -> Result<Arc<dyn KeyValueStore>, AuthorityBackendMismatch> {
        self.legacy_facet(ObjectKind::History)
    }

    pub(crate) fn cold_store(
        self: &Arc<Self>,
    ) -> Result<Arc<dyn KeyValueStore>, AuthorityBackendMismatch> {
        self.legacy_facet(ObjectKind::Cold)
    }

    pub(crate) fn roots_store_for_inspection(
        self: &Arc<Self>,
    ) -> Result<Arc<dyn KeyValueStore>, AuthorityBackendMismatch> {
        self.legacy_facet(ObjectKind::Roots)
    }

    fn legacy_facet(
        self: &Arc<Self>,
        kind: ObjectKind,
    ) -> Result<Arc<dyn KeyValueStore>, AuthorityBackendMismatch> {
        match &self.backend {
            AuthorityBackend::Memory(_) | AuthorityBackend::Lmdb(_) => {
                Ok(Arc::new(ContentAddressedStore {
                    authority: Arc::clone(self),
                    kind,
                }))
            }
            AuthorityBackend::Durable(_) => Err(facet_mismatch(kind)),
        }
    }

    pub fn current_verified_root(&self) -> Result<Option<CurrentRoot>, RootError> {
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let state = lock_memory(state)?;
                decode_current_from_map(&state.roots)
            }
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn().map_err(root_heed)?;
                decode_current_from_db(state.roots, &txn)
            }
            AuthorityBackend::Durable(_) => {
                Err(RootError::BackendMismatch(AuthorityBackendMismatch::Roots))
            }
        }
    }

    pub fn current_root(&self) -> Result<Blake2b256Hash, RootError> {
        if let Some(current) = self.current_verified_root()? {
            return Ok(current.root().clone());
        }
        Err(RootError::CorruptRootCatalog("authority has no initialized current root".to_string()))
    }

    fn initialize_empty_root(&self) -> Result<(), RootError> {
        if self.current_verified_root()?.is_some() {
            return Ok(());
        }
        let empty = RadixHistory::empty_root_node_hash();
        match self.publish_roots(std::slice::from_ref(&empty), Some(&empty), None) {
            Ok(_) | Err(RootError::RootCatalogConflict { .. }) => Ok(()),
            Err(error) => Err(error),
        }
    }

    /// Atomically publish a locally prepared checkpoint.
    ///
    /// The target is derived from an encoded root object produced by
    /// `RadixHistory`; no digest-taking local publication API exists. Cold
    /// leaves, history nodes, verified membership, and current-root generation
    /// become visible under one memory lock or one LMDB write transaction.
    pub(crate) fn commit_local_checkpoint(
        self: &Arc<Self>,
        prepared: &PreparedHistoryCheckpoint,
        cold_leaves: Vec<(ColdLeafAddress, ByteBuffer)>,
        record_validator: &RecordValidator,
    ) -> Result<CurrentRoot, HistoryError> {
        self.require_legacy(AuthorityBackendMismatch::History)?;
        if !Arc::ptr_eq(self, prepared.authority()) {
            return Err(HistoryError::ActionError(
                "prepared checkpoint belongs to a different RSpace authority".to_string(),
            ));
        }

        let history_objects = Arc::new(validate_content_addressed_batch(
            ObjectKind::History,
            prepared
                .history_objects()
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        )?);
        let cold_objects = Arc::new(validate_content_addressed_batch(
            ObjectKind::Cold,
            cold_leaves
                .into_iter()
                .map(|(address, value)| (address.encode(), value))
                .collect(),
        )?);

        if !prepared.changed() {
            if !self.contains_verified_root(prepared.base())? {
                return Err(unknown_verified_root(prepared.base()).into());
            }
            return self
                .current_verified_root()?
                .ok_or_else(uninitialized_current_root)
                .map_err(HistoryError::from);
        }

        let root_encoding = prepared.root_encoding().ok_or_else(|| {
            HistoryError::ActionError("changed checkpoint has no encoded root object".to_string())
        })?;
        let derived_root = Blake2b256Hash::new(root_encoding);
        if &derived_root != prepared.target_root() {
            return Err(HistoryError::ActionError(format!(
                "prepared target root {} differs from encoded root digest {}",
                prepared.target_root(),
                derived_root
            )));
        }
        match history_objects.get(&prepared.target_root().0) {
            Some(bytes) if bytes.as_slice() == root_encoding => {}
            _ => {
                return Err(HistoryError::ActionError(
                    "prepared history objects do not contain the exact derived root".to_string(),
                ));
            }
        }

        let history_overlay =
            OverlayStore::new(self.history_store()?, Arc::clone(&history_objects));
        let cold_overlay = OverlayStore::new(self.cold_store()?, Arc::clone(&cold_objects));
        verify_state_closure(
            &history_overlay,
            &cold_overlay,
            std::slice::from_ref(prepared.target_root()),
            record_validator,
        )
        .map_err(|error| HistoryError::ActionError(error.to_string()))?;

        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let mut state = lock_memory(state)?;
                require_verified_base(
                    state
                        .roots
                        .get(&verified_root_key(prepared.base()))
                        .map(Vec::as_slice),
                    prepared.base(),
                )?;
                let current = decode_current_from_map(&state.roots)?
                    .ok_or_else(uninitialized_current_root)?;
                ensure_immutable_map(&state.history, history_objects.as_ref())?;
                ensure_immutable_map(&state.cold, cold_objects.as_ref())?;
                let target_roots = std::iter::once(prepared.target_root().clone()).collect();
                validate_memberships_map(
                    &state.roots,
                    &target_roots,
                    Some(prepared.target_root()),
                )?;
                let next = next_current(Some(prepared.target_root()), Some(current.generation()))?
                    .ok_or_else(|| {
                        RootError::CorruptRootCatalog(
                            "local checkpoint did not derive a current root".to_string(),
                        )
                    })?;

                state.history.extend(
                    history_objects
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone())),
                );
                state.cold.extend(
                    cold_objects
                        .iter()
                        .map(|(key, value)| (key.clone(), value.clone())),
                );
                state.roots.insert(
                    verified_root_key(prepared.target_root()),
                    verified_root_value(prepared.target_root()),
                );
                state
                    .roots
                    .insert(CURRENT_ROOT_KEY.to_vec(), encode_current_root(&next));
                Ok(next)
            }
            AuthorityBackend::Lmdb(state) => {
                let mut txn = state.env.write_txn().map_err(root_heed)?;
                require_verified_base(
                    state
                        .roots
                        .get(&txn, &verified_root_key(prepared.base()))
                        .map_err(root_heed)?
                        .as_deref(),
                    prepared.base(),
                )?;
                let current = decode_current_pair(
                    state
                        .roots
                        .get(&txn, &CURRENT_ROOT_KEY.to_vec())
                        .map_err(root_heed)?
                        .as_deref(),
                    state
                        .roots
                        .get(&txn, &LEGACY_CURRENT_ROOT_KEY.to_vec())
                        .map_err(root_heed)?
                        .as_deref(),
                )?
                .ok_or_else(uninitialized_current_root)?;
                ensure_immutable_db(state.history, &txn, history_objects.as_ref())?;
                ensure_immutable_db(state.cold, &txn, cold_objects.as_ref())?;
                for (key, value) in history_objects.iter() {
                    if state.history.get(&txn, key).map_err(root_heed)?.is_none() {
                        state.history.put(&mut txn, key, value).map_err(root_heed)?;
                    }
                }
                for (key, value) in cold_objects.iter() {
                    if state.cold.get(&txn, key).map_err(root_heed)?.is_none() {
                        state.cold.put(&mut txn, key, value).map_err(root_heed)?;
                    }
                }
                let target_roots = std::iter::once(prepared.target_root().clone()).collect();
                let next = publish_in_db(
                    state.roots,
                    &mut txn,
                    &target_roots,
                    Some(prepared.target_root()),
                    Some(current.generation()),
                )?
                .ok_or_else(|| {
                    RootError::CorruptRootCatalog(
                        "local checkpoint did not derive a current root".to_string(),
                    )
                })?;
                txn.commit().map_err(root_heed)?;
                Ok(next)
            }
            AuthorityBackend::Durable(_) => {
                Err(HistoryError::BackendMismatch(AuthorityBackendMismatch::History))
            }
        }
    }

    pub fn begin_import(&self, spec: StateImportSpec) -> Result<StagedImport, StateImportError> {
        self.require_legacy(AuthorityBackendMismatch::History)?;
        let expected_generation = self
            .current_verified_root()?
            .map(|current| current.generation());
        Ok(StagedImport {
            identity: Arc::clone(&self.identity),
            pending_paths: spec
                .roots()
                .iter()
                .cloned()
                .map(|root| vec![(root, None)])
                .collect(),
            spec,
            expected_generation,
        })
    }

    pub(crate) fn accept_import_page(
        &self,
        staged: &mut StagedImport,
        start_path: &NodePath,
        next_path: NodePath,
        terminal: bool,
    ) -> Result<(), StateImportError> {
        self.require_legacy(AuthorityBackendMismatch::History)?;
        self.ensure_authority(&staged.identity)?;
        if !staged.pending_paths.remove(start_path) {
            return Err(StateImportError::UnexpectedStartPath(start_path.clone()));
        }
        if !terminal {
            staged.pending_paths.insert(next_path);
        }
        Ok(())
    }

    pub fn seal_import(
        self: &Arc<Self>,
        staged: StagedImport,
        record_validator: &RecordValidator,
    ) -> Result<SealedImportedRoots, StateImportError> {
        self.require_legacy(AuthorityBackendMismatch::History)?;
        self.ensure_authority(&staged.identity)?;
        if !staged.pending_paths.is_empty() {
            return Err(StateImportError::IncompletePagination(
                staged.pending_paths.iter().cloned().collect(),
            ));
        }
        let history = self.history_store()?;
        let cold = self.cold_store()?;
        verify_state_closure(
            history.as_ref(),
            cold.as_ref(),
            staged.spec.roots(),
            record_validator,
        )?;
        Ok(SealedImportedRoots {
            identity: staged.identity,
            spec: staged.spec,
            expected_generation: staged.expected_generation,
        })
    }

    pub fn publish_import(
        &self,
        sealed: SealedImportedRoots,
        witness: &StateImportPublicationWitness,
    ) -> Result<StateImportPublication, StateImportError> {
        self.require_legacy(AuthorityBackendMismatch::Roots)?;
        self.ensure_authority(&sealed.identity)?;
        let activation = match sealed.spec.publication_mode() {
            StateImportPublicationMode::PreserveCurrent => {
                self.publish_roots(sealed.spec.roots(), None, sealed.expected_generation)?;
                witness.record_authoritative_publication();
                None
            }
            StateImportPublicationMode::Activate(target) => {
                let current = self.publish_roots(
                    sealed.spec.roots(),
                    Some(target),
                    sealed.expected_generation,
                )?;
                witness.record_authoritative_publication();
                let current = current.ok_or_else(|| {
                    StateImportError::InternalInvariant(
                        "import activation did not produce a current root".to_string(),
                    )
                })?;
                Some(StateImportActivation {
                    root: current.root().clone(),
                    generation: current.generation(),
                })
            }
        };
        Ok(StateImportPublication {
            verified_roots: sealed.spec.roots().to_vec(),
            activation,
        })
    }

    pub fn known_verified_root(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<KnownVerifiedRoot, RootError> {
        self.require_legacy(AuthorityBackendMismatch::Roots)?;
        if !self.contains_verified_root(root)? {
            return Err(RootError::UnknownRootError(format!("unknown verified root: {root}")));
        }
        Ok(KnownVerifiedRoot {
            identity: Arc::clone(&self.identity),
            root: root.clone(),
        })
    }

    pub fn activate_known(&self, known: KnownVerifiedRoot) -> Result<CurrentRoot, RootError> {
        self.require_legacy(AuthorityBackendMismatch::Roots)?;
        self.ensure_root_authority(&known.identity)?;
        self.publish_roots(
            &[],
            Some(&known.root),
            self.current_verified_root()?
                .map(|current| current.generation()),
        )?
        .ok_or_else(|| RootError::CorruptRootCatalog("known activation was not produced".into()))
    }

    pub fn contains_verified_root(&self, root: &Blake2b256Hash) -> Result<bool, RootError> {
        self.require_legacy(AuthorityBackendMismatch::Roots)?;
        validate_root_hash(root)?;
        let key = verified_root_key(root);
        let expected = verified_root_value(root);
        match &self.backend {
            AuthorityBackend::Memory(state) => match lock_memory(state)?.roots.get(&key) {
                None => Ok(false),
                Some(value) if value == &expected => Ok(true),
                Some(_) => Err(corrupt_membership(root)),
            },
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn().map_err(root_heed)?;
                match state.roots.get(&txn, &key).map_err(root_heed)? {
                    None => Ok(false),
                    Some(value) if value == expected => Ok(true),
                    Some(_) => Err(corrupt_membership(root)),
                }
            }
            AuthorityBackend::Durable(_) => {
                Err(RootError::BackendMismatch(AuthorityBackendMismatch::Roots))
            }
        }
    }

    fn publish_roots(
        &self,
        roots: &[Blake2b256Hash],
        target: Option<&Blake2b256Hash>,
        expected_generation: Option<u64>,
    ) -> Result<Option<CurrentRoot>, RootError> {
        let roots = unique_validated_roots(roots)?;
        if let Some(target) = target {
            validate_root_hash(target)?;
        }
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let mut state = lock_memory(state)?;
                publish_in_map(&mut state.roots, &roots, target, expected_generation)
            }
            AuthorityBackend::Lmdb(state) => {
                // One authority transaction owns history, cold, catalog membership, and
                // current-root publication.  No per-database transaction can interleave.
                let mut txn = state.env.write_txn().map_err(root_heed)?;
                let result =
                    publish_in_db(state.roots, &mut txn, &roots, target, expected_generation)?;
                txn.commit().map_err(root_heed)?;
                Ok(result)
            }
            AuthorityBackend::Durable(_) => {
                Err(RootError::BackendMismatch(AuthorityBackendMismatch::Roots))
            }
        }
    }

    fn ensure_authority(&self, observed: &Arc<AuthorityIdentity>) -> Result<(), StateImportError> {
        if Arc::ptr_eq(observed, &self.identity) {
            Ok(())
        } else {
            Err(StateImportError::InternalInvariant(
                "state-import capability belongs to a different RSpace authority".to_string(),
            ))
        }
    }

    fn ensure_root_authority(&self, observed: &Arc<AuthorityIdentity>) -> Result<(), RootError> {
        if Arc::ptr_eq(observed, &self.identity) {
            Ok(())
        } else {
            Err(RootError::UnknownRootError(
                "root capability belongs to a different RSpace authority".to_string(),
            ))
        }
    }

    fn get_objects(
        &self,
        kind: ObjectKind,
        keys: &[ByteBuffer],
    ) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let state = lock_memory_kv(state)?;
                let map = memory_map(&state, kind);
                Ok(keys.iter().map(|key| map.get(key).cloned()).collect())
            }
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn()?;
                let db = lmdb_db(state, kind);
                keys.iter()
                    .map(|key| db.get(&txn, key).map_err(Into::into))
                    .collect()
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }

    fn put_objects(
        &self,
        kind: ObjectKind,
        pairs: Vec<(ByteBuffer, ByteBuffer)>,
    ) -> Result<(), KvStoreError> {
        let pairs = validate_content_addressed_batch(kind, pairs)?;
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let mut state = lock_memory_kv(state)?;
                let map = memory_map_mut(&mut state, kind);
                put_if_absent_equal_map(map, pairs)
            }
            AuthorityBackend::Lmdb(state) => {
                let mut txn = state.env.write_txn()?;
                let db = lmdb_db(state, kind);
                for (key, value) in pairs {
                    match db.get(&txn, &key)? {
                        Some(existing) if existing != value => {
                            return Err(KvStoreError::InvalidArgument(format!(
                                "immutable content-addressed key {} already has different bytes",
                                hex::encode(key)
                            )));
                        }
                        Some(_) => {}
                        None => db.put(&mut txn, &key, &value)?,
                    }
                }
                txn.commit()?;
                Ok(())
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }

    fn compare_and_swap_objects(
        &self,
        kind: ObjectKind,
        conditions: &[(ByteBuffer, Option<ByteBuffer>)],
        mutations: &[KeyValueStoreMutation],
    ) -> Result<bool, KvStoreError> {
        validate_atomic_batch(conditions, mutations)?;
        if mutations
            .iter()
            .any(|mutation| matches!(mutation, KeyValueStoreMutation::Delete(_)))
        {
            return Err(KvStoreError::InvalidArgument(
                "content-addressed RSpace objects cannot be deleted".to_string(),
            ));
        }
        let requested = validate_content_addressed_batch(
            kind,
            mutations
                .iter()
                .map(|mutation| match mutation {
                    KeyValueStoreMutation::Put(key, value) => (key.clone(), value.clone()),
                    KeyValueStoreMutation::Delete(_) => unreachable!(),
                })
                .collect(),
        )?;
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let mut state = lock_memory_kv(state)?;
                let map = memory_map_mut(&mut state, kind);
                if conditions
                    .iter()
                    .any(|(key, expected)| map.get(key) != expected.as_ref())
                {
                    return Ok(false);
                }
                put_if_absent_equal_map(map, requested)?;
                Ok(true)
            }
            AuthorityBackend::Lmdb(state) => {
                let mut txn = state.env.write_txn()?;
                let db = lmdb_db(state, kind);
                for (key, expected) in conditions {
                    if db.get(&txn, key)?.as_ref() != expected.as_ref() {
                        return Ok(false);
                    }
                }
                for (key, value) in requested {
                    match db.get(&txn, &key)? {
                        Some(existing) if existing != value => {
                            return Err(KvStoreError::InvalidArgument(format!(
                                "immutable content-addressed key {} already has different bytes",
                                hex::encode(key)
                            )));
                        }
                        Some(_) => {}
                        None => db.put(&mut txn, &key, &value)?,
                    }
                }
                txn.commit()?;
                Ok(true)
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }

    fn object_map(
        &self,
        kind: ObjectKind,
    ) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let state = lock_memory_kv(state)?;
                Ok(memory_map(&state, kind).clone())
            }
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn()?;
                let mut result = BTreeMap::new();
                for item in lmdb_db(state, kind).iter(&txn)? {
                    let (key, value) = item?;
                    result.insert(key, value);
                }
                Ok(result)
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }

    fn iterate_objects(
        &self,
        kind: ObjectKind,
        f: fn(ByteBuffer, ByteBuffer),
    ) -> Result<(), KvStoreError> {
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let state = lock_memory_kv(state)?;
                for (key, value) in memory_map(&state, kind) {
                    f(key.clone(), value.clone());
                }
                Ok(())
            }
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn()?;
                for item in lmdb_db(state, kind).iter(&txn)? {
                    let (key, value) = item?;
                    f(key, value);
                }
                Ok(())
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }

    fn iterate_objects_while(
        &self,
        kind: ObjectKind,
        f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
    ) -> Result<(), KvStoreError> {
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let state = lock_memory_kv(state)?;
                for (key, value) in memory_map(&state, kind) {
                    if !f(key.clone(), value.clone())? {
                        break;
                    }
                }
                Ok(())
            }
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn()?;
                for item in lmdb_db(state, kind).iter(&txn)? {
                    let (key, value) = item?;
                    if !f(key, value)? {
                        break;
                    }
                }
                Ok(())
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }

    fn objects_non_empty(&self, kind: ObjectKind) -> Result<bool, KvStoreError> {
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let state = lock_memory_kv(state)?;
                Ok(!memory_map(&state, kind).is_empty())
            }
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn()?;
                let has_first = {
                    let mut objects = lmdb_db(state, kind).iter(&txn)?;
                    objects.next().transpose()?.is_some()
                };
                Ok(has_first)
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }

    fn objects_size_bytes(&self, kind: ObjectKind) -> Result<usize, KvStoreError> {
        let add = |total: usize, key: &[u8], value: &[u8]| {
            total
                .checked_add(key.len())
                .and_then(|total| total.checked_add(value.len()))
                .ok_or_else(|| {
                    KvStoreError::InvalidArgument(
                        "content-addressed store byte size exceeds usize".to_string(),
                    )
                })
        };
        match &self.backend {
            AuthorityBackend::Memory(state) => {
                let state = lock_memory_kv(state)?;
                memory_map(&state, kind)
                    .iter()
                    .try_fold(0usize, |total, (key, value)| add(total, key, value))
            }
            AuthorityBackend::Lmdb(state) => {
                let txn = state.env.read_txn()?;
                let mut total = 0usize;
                for item in lmdb_db(state, kind).iter(&txn)? {
                    let (key, value) = item?;
                    total = add(total, &key, &value)?;
                }
                Ok(total)
            }
            AuthorityBackend::Durable(_) => Err(durable_object_refusal(kind)),
        }
    }
}

impl DurableBackendV1 {
    pub(crate) fn owner_slot<C, P, A, K>(
        &self,
    ) -> Result<Arc<DurableOwnerSlotV1<RSpaceSemanticProfile<C, P, A, K>>>, DurableBackendErrorV1>
    where
        C: Default
            + Clone
            + Debug
            + Eq
            + Hash
            + RhoPathEncode
            + ColdStoreDecode
            + Send
            + Sync
            + 'static,
        P: Default + Clone + Debug + StableHashSerialize + ColdStoreDecode + Send + Sync + 'static,
        A: Default
            + Clone
            + Debug
            + Serialize
            + RhoPathEncode
            + ColdStoreDecode
            + Send
            + Sync
            + 'static,
        K: Default + Clone + Debug + StableHashSerialize + ColdStoreDecode + Send + Sync + 'static,
    {
        if let Some(installed) = self.slot.get() {
            return typed_owner_slot(Arc::clone(installed));
        }
        let _opening = match self.opening.lock() {
            Ok(opening) => opening,
            Err(poisoned) => poisoned.into_inner(),
        };
        if let Some(installed) = self.slot.get() {
            return typed_owner_slot(Arc::clone(installed));
        }
        let opened: Arc<dyn Any + Send + Sync> =
            Arc::new(DurableOwnerSlotV1::<RSpaceSemanticProfile<C, P, A, K>>::open(self)?);
        typed_owner_slot(Arc::clone(self.slot.get_or_init(|| opened)))
    }
}

impl<S: SemanticProfile> DurableOwnerSlotV1<S>
where S::Channel: Clone + Hash + Eq
{
    pub(crate) fn owner(&self) -> &DurableOwnerLockV1<DurableRSpaceAuthorityV1<S>> { &self.owner }

    pub(crate) fn published_core(&self) -> DurablePublishedCoreV1<S> { self.published.clone() }
}

impl<C, P, A, K> DurableOwnerSlotV1<RSpaceSemanticProfile<C, P, A, K>>
where
    C: Default
        + Clone
        + Debug
        + Eq
        + Hash
        + RhoPathEncode
        + ColdStoreDecode
        + Send
        + Sync
        + 'static,
    P: Default + Clone + Debug + StableHashSerialize + ColdStoreDecode + Send + Sync + 'static,
    A: Default
        + Clone
        + Debug
        + Serialize
        + RhoPathEncode
        + ColdStoreDecode
        + Send
        + Sync
        + 'static,
    K: Default + Clone + Debug + StableHashSerialize + ColdStoreDecode + Send + Sync + 'static,
{
    fn open(backend: &DurableBackendV1) -> Result<Self, DurableBackendErrorV1> {
        let directory = DurableDirectoryV1::open(backend.directory.as_path())
            .map_err(DurableBackendErrorV1::Directory)?;
        let store_files = directory
            .store_file_names()
            .map_err(DurableBackendErrorV1::Directory)?;
        if store_files.is_empty() {
            create_empty_store_v1::<RSpaceSemanticProfile<C, P, A, K>>(
                directory.path(),
                backend.limits.publication.recovery,
            )
            .map_err(|error| DurableBackendErrorV1::Genesis(Box::new(error)))?;
        }
        let view = recover_read_authority::<RSpaceSemanticProfile<C, P, A, K>>(
            directory.path(),
            backend.limits.publication.recovery,
            backend.limits.publication.wal,
            backend.limits.publication.admission,
        )
        .map_err(|error| DurableBackendErrorV1::Recovery(Box::new(error)))?;
        let resolved = view
            .resolve(DurableStateRootV1::of_manifest(view.manifest()))
            .map_err(|error| {
                DurableBackendErrorV1::View(DurableStateReadHandleErrorV1::Root(error))
            })?;
        let handle = view
            .read_handle_at(&resolved)
            .map_err(DurableBackendErrorV1::View)?;
        let probe = Arc::new(Self::lazy_store(
            DurableViewReaderV1::new(handle, resolved.roots()),
            HotStoreState::default(),
            DurableJournalBaseV1 {
                manifest: resolved.manifest(),
                registry: view.generation_leases(),
            },
        )?);
        probe
            .bind_journal_authority(view.catalog())
            .map_err(|error| {
                DurableBackendErrorV1::Owner(Box::new(DurableRSpaceTransactionError::from(error)))
            })?;
        let owner = match DurableRSpaceAuthorityV1::from_view(view, &probe) {
            Ok(owner) => owner,
            Err(refusal) => {
                let (_view, error) = *refusal;
                return Err(DurableBackendErrorV1::Owner(Box::new(error)));
            }
        };
        let incarnation = owner
            .attach(&probe)
            .map_err(|error| DurableBackendErrorV1::Owner(Box::new(error)))?
            .incarnation();
        Ok(Self {
            published: owner.published_core(),
            generation_leases: owner.generation_leases(),
            incarnation,
            checkpoint_limits: backend.limits,
            owner: DurableOwnerLockV1::new(owner),
            store_directory: directory.path().to_path_buf(),
            transfer_staging: tokio::sync::Mutex::new(()),
        })
    }

    pub(crate) fn view_store(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<Box<dyn HotStore<C, P, A, K>>, DurableBackendErrorV1> {
        let target = DurableStateRootV1::try_from(root).map_err(|error| {
            DurableBackendErrorV1::View(DurableStateReadHandleErrorV1::Root(error))
        })?;
        let (resolved, handle) = self
            .published
            .read_handle(Some(target))
            .map_err(DurableBackendErrorV1::View)?;
        Self::lazy_store(
            DurableViewReaderV1::new(handle, resolved.roots()),
            HotStoreState::default(),
            DurableJournalBaseV1 {
                manifest: resolved.manifest(),
                registry: self.generation_leases.clone(),
            },
        )
    }

    pub(crate) fn view_at(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<(ViewBaseV1, Box<dyn HotStore<C, P, A, K>>), DurableBackendErrorV1> {
        let target = DurableStateRootV1::try_from(root).map_err(|error| {
            DurableBackendErrorV1::View(DurableStateReadHandleErrorV1::Root(error))
        })?;
        let (resolved, handle) = self
            .published
            .read_handle(Some(target))
            .map_err(DurableBackendErrorV1::View)?;
        let store = Self::lazy_store(
            DurableViewReaderV1::new(handle, resolved.roots()),
            HotStoreState::default(),
            DurableJournalBaseV1 {
                manifest: resolved.manifest(),
                registry: self.generation_leases.clone(),
            },
        )?;
        Ok((ViewBaseV1::new(self.incarnation, resolved), store))
    }

    fn store_on(
        &self,
        base: ViewBaseV1,
        cache: HotStoreState<C, P, A, K>,
    ) -> Result<Box<dyn HotStore<C, P, A, K>>, DurableBackendErrorV1> {
        let (resolved, handle) = self
            .published
            .read_handle(Some(base.state().root()))
            .map_err(DurableBackendErrorV1::View)?;
        Self::lazy_store(
            DurableViewReaderV1::new(handle, resolved.roots()),
            cache,
            DurableJournalBaseV1 {
                manifest: resolved.manifest(),
                registry: self.generation_leases.clone(),
            },
        )
    }

    fn lazy_store(
        reader: DurableViewReaderV1<RSpaceSemanticProfile<C, P, A, K>>,
        cache: HotStoreState<C, P, A, K>,
        base: DurableJournalBaseV1,
    ) -> Result<Box<dyn HotStore<C, P, A, K>>, DurableBackendErrorV1> {
        HotStoreInstances::create_from_durable_reader(Box::new(reader), cache, base)
            .map_err(DurableBackendErrorV1::HotStore)
    }
}

#[async_trait]
impl<C, P, A, K> DurableViewOwnerV1<C, P, A, K>
    for DurableOwnerSlotV1<RSpaceSemanticProfile<C, P, A, K>>
where
    C: Default
        + Clone
        + Debug
        + Eq
        + Hash
        + RhoPathEncode
        + ColdStoreDecode
        + Send
        + Sync
        + 'static,
    P: Default + Clone + Debug + StableHashSerialize + ColdStoreDecode + Send + Sync + 'static,
    A: Default
        + Clone
        + Debug
        + Serialize
        + RhoPathEncode
        + ColdStoreDecode
        + Send
        + Sync
        + 'static,
    K: Default + Clone + Debug + StableHashSerialize + ColdStoreDecode + Send + Sync + 'static,
{
    async fn checkpoint_from_base(
        &self,
        permit: OwnedRwLockWriteGuard<()>,
        base: ViewBaseV1,
        gate: &Arc<tokio::sync::RwLock<()>>,
        hot: &Arc<Box<dyn HotStore<C, P, A, K>>>,
    ) -> Result<(Blake2b256Hash, OwnedRwLockWriteGuard<()>), DurableBackendErrorV1> {
        let mut owner = self.owner().lock().await;
        let outcome = owner
            .checkpoint_view_from_base(permit, base, gate, hot, self.checkpoint_limits)
            .await;
        drop(owner);
        outcome
            .map(|(reached, permit)| (reached.root().into(), permit))
            .map_err(|refusal| DurableBackendErrorV1::Checkpoint(Box::new(refusal)))
    }

    fn view_at(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<(ViewBaseV1, Box<dyn HotStore<C, P, A, K>>), DurableBackendErrorV1> {
        Self::view_at(self, root)
    }

    fn store_on(
        &self,
        base: ViewBaseV1,
        cache: HotStoreState<C, P, A, K>,
    ) -> Result<Box<dyn HotStore<C, P, A, K>>, DurableBackendErrorV1> {
        Self::store_on(self, base, cache)
    }

    fn begin_transfer_import(
        &self,
        root: DurableStateRootV1,
        limits: TransferPageLimitsV1,
    ) -> Result<
        (DurableImportSessionV1<RSpaceSemanticProfile<C, P, A, K>>, bool),
        Box<TransferImportErrorV1>,
    > {
        let Ok(_staging) = self.transfer_staging.try_lock() else {
            return Err(Box::new(TransferImportErrorV1::StagingInUse {
                path: self.store_directory.clone(),
            }));
        };
        let directory = self.store_directory.as_path();
        let binding = TransferBindingV1::new(root, RSpaceSemanticProfile::<C, P, A, K>::ID);
        let bounds = self
            .checkpoint_limits
            .publication
            .admission
            .per_state_structural;
        match DurableImportSessionV1::resume_import(directory, binding, limits, bounds) {
            Ok(session) => return Ok((session, true)),
            Err(TransferImportErrorV1::NoStaging { .. }) => {}
            Err(
                TransferImportErrorV1::BindingMismatch { .. } |
                TransferImportErrorV1::IncompleteStaging { .. },
            ) => abort_import(directory).map_err(Box::new)?,
            Err(
                damage @ (TransferImportErrorV1::Frontier { .. } |
                TransferImportErrorV1::UnsupportedTransferVersion { .. } |
                TransferImportErrorV1::StagedRecordLength { .. } |
                TransferImportErrorV1::StagedObjectsMissing { .. } |
                TransferImportErrorV1::StagedObject {
                    refusal:
                        TransferObjectRefusalV1::Duplicate { .. } |
                        TransferObjectRefusalV1::Unreferenced { .. } |
                        TransferObjectRefusalV1::LengthMismatch { .. } |
                        TransferObjectRefusalV1::NotCanonical { .. } |
                        TransferObjectRefusalV1::ForeignManifest { .. } |
                        TransferObjectRefusalV1::UnexpectedKind { .. } |
                        TransferObjectRefusalV1::Bound { .. },
                    ..
                }),
            ) => {
                tracing::warn!(
                    refusal = %damage,
                    binding = %binding,
                    store = %directory.display(),
                    "the import staging cannot be resumed, so it is aborted and a new staging \
                     begins"
                );
                abort_import(directory).map_err(Box::new)?;
            }
            Err(refusal) => return Err(Box::new(refusal)),
        }
        DurableImportSessionV1::begin_import(directory, binding, limits, bounds)
            .map(|session| (session, false))
            .map_err(Box::new)
    }

    fn seal_transfer_import(
        &self,
        session: DurableImportSessionV1<RSpaceSemanticProfile<C, P, A, K>>,
    ) -> Result<DurableSealedImportV1<RSpaceSemanticProfile<C, P, A, K>>, Box<TransferImportErrorV1>>
    {
        session
            .seal(
                self.checkpoint_limits
                    .publication
                    .admission
                    .current_semantics,
            )
            .map_err(|refused| {
                let (_session, refusal) = *refused;
                Box::new(refusal)
            })
    }

    async fn adopt_transfer_import(
        &self,
        sealed: DurableSealedImportV1<RSpaceSemanticProfile<C, P, A, K>>,
        mode: &StateImportPublicationMode,
        witness: &StateImportPublicationWitness,
    ) -> Result<(DurableStateRootV1, u64), Box<DurableRSpaceTransactionError>> {
        let adoption_mode = match mode {
            StateImportPublicationMode::PreserveCurrent => AdoptionModeV1::PreserveCurrent,
            StateImportPublicationMode::Activate(_) => AdoptionModeV1::Activate,
        };
        let staging = self.transfer_staging.lock().await;
        let mut owner = self.owner().lock().await;
        let adopted = owner.adopt_import(sealed, adoption_mode, self.checkpoint_limits);
        drop(staging);
        let settled = match adopted {
            Ok((adopted, staging_removal)) => {
                witness.record_authoritative_publication();
                if let Some(failure) = staging_removal {
                    tracing::warn!(
                        error = %failure,
                        root = %adopted,
                        "the imported state is published, but the removal of its transfer staging \
                         failed"
                    );
                }
                owner
                    .reconcile(self.checkpoint_limits.publication)
                    .map(|state| (adopted, state.generation()))
            }
            Err(refusal) => Err(refusal),
        };
        drop(owner);
        settled.map_err(Box::new)
    }
}

impl<C, P, A, K> DurableViewV1<C, P, A, K> {
    pub(crate) fn new(owner: Arc<dyn DurableViewOwnerV1<C, P, A, K>>, base: ViewBaseV1) -> Self {
        Self {
            owner,
            base: Mutex::new(base),
        }
    }

    pub(crate) async fn checkpoint(
        &self,
        permit: OwnedRwLockWriteGuard<()>,
        gate: &Arc<tokio::sync::RwLock<()>>,
        hot: &Arc<Box<dyn HotStore<C, P, A, K>>>,
    ) -> Result<(Blake2b256Hash, OwnedRwLockWriteGuard<()>), DurableBackendErrorV1> {
        let base = self.base();
        self.owner
            .checkpoint_from_base(permit, base, gate, hot)
            .await
    }

    pub(crate) fn view_at(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<(ViewBaseV1, Box<dyn HotStore<C, P, A, K>>), DurableBackendErrorV1> {
        self.owner.view_at(root)
    }

    pub(crate) fn spawned_view_at(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<(Self, Box<dyn HotStore<C, P, A, K>>), DurableBackendErrorV1> {
        let (base, store) = self.owner.view_at(root)?;
        Ok((Self::new(Arc::clone(&self.owner), base), store))
    }

    pub(crate) fn store_on_base(
        &self,
        cache: HotStoreState<C, P, A, K>,
    ) -> Result<Box<dyn HotStore<C, P, A, K>>, DurableBackendErrorV1>
    where
        C: Eq + Hash,
        P: Clone,
        A: Clone,
        K: Clone,
    {
        self.owner.store_on(self.base(), cache)
    }

    pub(crate) fn record_base(&self, base: ViewBaseV1) {
        let mut recorded = match self.base.lock() {
            Ok(recorded) => recorded,
            Err(poisoned) => poisoned.into_inner(),
        };
        *recorded = base;
    }

    fn base(&self) -> ViewBaseV1 {
        match self.base.lock() {
            Ok(recorded) => *recorded,
            Err(poisoned) => *poisoned.into_inner(),
        }
    }
}

#[cfg(test)]
impl<C, P, A, K> DurableViewV1<C, P, A, K> {
    pub(crate) fn owner_for_test(&self) -> &Arc<dyn DurableViewOwnerV1<C, P, A, K>> { &self.owner }

    pub(crate) fn base_for_test(&self) -> ViewBaseV1 { self.base() }
}

impl Display for DurableBackendErrorV1 {
    fn fmt(&self, formatter: &mut Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Directory(error) => {
                write!(formatter, "the durable store directory cannot be listed: {error}")
            }
            Self::Genesis(error) => {
                write!(formatter, "the empty durable store cannot be created: {error}")
            }
            Self::Recovery(error) => {
                write!(formatter, "the durable store cannot be recovered and admitted: {error}")
            }
            Self::View(error) => {
                write!(formatter, "the durable state cannot be pinned: {error}")
            }
            Self::HotStore(error) => {
                write!(formatter, "the durable hot store cannot be built: {error}")
            }
            Self::Owner(error) => {
                write!(formatter, "the durable owner cannot be built: {error:?}")
            }
            Self::Checkpoint(error) => {
                write!(formatter, "the durable owner refused the view checkpoint: {error:?}")
            }
            Self::ProfileMismatch { requested } => write!(
                formatter,
                "the durable owner slot holds another semantic profile than {requested}"
            ),
        }
    }
}

impl std::error::Error for DurableBackendErrorV1 {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Directory(error) => Some(error),
            Self::Genesis(error) => Some(&**error),
            Self::Recovery(error) => Some(&**error),
            Self::View(error) => Some(error),
            Self::HotStore(error) => Some(error),
            Self::Owner(_) | Self::Checkpoint(_) | Self::ProfileMismatch { .. } => None,
        }
    }
}

impl From<DurableBackendErrorV1> for HistoryRepositoryError {
    fn from(error: DurableBackendErrorV1) -> Self {
        HistoryRepositoryError::DurableBackend(Box::new(error))
    }
}

impl From<DurableBackendErrorV1> for RSpaceError {
    fn from(error: DurableBackendErrorV1) -> Self {
        match error {
            DurableBackendErrorV1::Checkpoint(refusal) => match *refusal {
                DurableRSpaceTransactionError::Journal(journal) => journal,
                DurableRSpaceTransactionError::Root(root) => {
                    RSpaceError::HistoryError(HistoryError::RootError(root))
                }
                refusal => RSpaceError::HistoryError(HistoryError::ActionError(
                    DurableBackendErrorV1::Checkpoint(Box::new(refusal)).to_string(),
                )),
            },
            DurableBackendErrorV1::View(DurableStateReadHandleErrorV1::Root(root)) => {
                RSpaceError::HistoryError(HistoryError::RootError(root))
            }
            DurableBackendErrorV1::View(lease) => RSpaceError::HistoryError(
                HistoryError::RootError(RootError::KvStoreError(lease.to_string())),
            ),
            DurableBackendErrorV1::HotStore(index) => RSpaceError::DataIndexError(index),
            other => RSpaceError::HistoryError(HistoryError::ActionError(other.to_string())),
        }
    }
}

fn typed_owner_slot<S: SemanticProfile>(
    installed: Arc<dyn Any + Send + Sync>,
) -> Result<Arc<DurableOwnerSlotV1<S>>, DurableBackendErrorV1>
where S::Channel: Clone + Hash + Eq {
    installed.downcast::<DurableOwnerSlotV1<S>>().map_err(|_| {
        DurableBackendErrorV1::ProfileMismatch {
            requested: type_name::<S>(),
        }
    })
}

fn facet_mismatch(kind: ObjectKind) -> AuthorityBackendMismatch {
    match kind {
        ObjectKind::History => AuthorityBackendMismatch::History,
        ObjectKind::Cold => AuthorityBackendMismatch::Cold,
        ObjectKind::Roots => AuthorityBackendMismatch::Roots,
    }
}

fn durable_object_refusal(kind: ObjectKind) -> KvStoreError {
    KvStoreError::InvalidArgument(facet_mismatch(kind).to_string())
}

#[derive(Clone)]
struct OverlayStore {
    base: Arc<dyn KeyValueStore>,
    prepared: Arc<BTreeMap<ByteBuffer, ByteBuffer>>,
}

impl OverlayStore {
    fn new(base: Arc<dyn KeyValueStore>, prepared: Arc<BTreeMap<ByteBuffer, ByteBuffer>>) -> Self {
        Self { base, prepared }
    }

    fn read_only_error() -> KvStoreError {
        KvStoreError::InvalidArgument("prepared checkpoint overlay is read-only".to_string())
    }
}

impl KeyValueStore for OverlayStore {
    fn get(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
        let mut result = vec![None; keys.len()];
        let mut missing_positions = Vec::new();
        let mut missing_keys = Vec::new();
        for (position, key) in keys.iter().enumerate() {
            if let Some(value) = self.prepared.get(key) {
                result[position] = Some(value.clone());
            } else {
                missing_positions.push(position);
                missing_keys.push(key.clone());
            }
        }
        let loaded = self.base.get(&missing_keys)?;
        if loaded.len() != missing_positions.len() {
            return Err(KvStoreError::IoError(format!(
                "checkpoint overlay base returned {} values for {} keys",
                loaded.len(),
                missing_positions.len()
            )));
        }
        for (position, value) in missing_positions.into_iter().zip(loaded) {
            result[position] = value;
        }
        Ok(result)
    }

    fn put(&self, _pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
        Err(Self::read_only_error())
    }

    fn compare_and_swap_batch(
        &self,
        _conditions: &[(ByteBuffer, Option<ByteBuffer>)],
        _mutations: &[KeyValueStoreMutation],
    ) -> Result<bool, KvStoreError> {
        Err(Self::read_only_error())
    }

    fn delete(&self, _keys: Vec<ByteBuffer>) -> Result<usize, KvStoreError> {
        Err(Self::read_only_error())
    }

    fn iterate(&self, f: fn(ByteBuffer, ByteBuffer)) -> Result<(), KvStoreError> {
        for (key, value) in self.to_map()? {
            f(key, value);
        }
        Ok(())
    }

    fn iterate_while(
        &self,
        f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
    ) -> Result<(), KvStoreError> {
        for (key, value) in self.to_map()? {
            if !f(key, value)? {
                break;
            }
        }
        Ok(())
    }

    fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

    fn to_map(&self) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
        let mut all = self.base.to_map()?;
        all.extend(
            self.prepared
                .iter()
                .map(|(key, value)| (key.clone(), value.clone())),
        );
        Ok(all)
    }

    fn print_store(&self) -> Result<(), KvStoreError> {
        println!("{:?}", self.to_map()?);
        Ok(())
    }

    fn non_empty(&self) -> Result<bool, KvStoreError> {
        Ok(!self.prepared.is_empty() || self.base.non_empty()?)
    }

    fn size_bytes(&self) -> Result<usize, KvStoreError> {
        self.to_map()?
            .iter()
            .try_fold(0usize, |total, (key, value)| {
                total
                    .checked_add(key.len())
                    .and_then(|total| total.checked_add(value.len()))
                    .ok_or_else(|| KvStoreError::IoError("checkpoint overlay size overflow".into()))
            })
    }
}

#[derive(Clone)]
struct ContentAddressedStore {
    authority: Arc<RSpaceStateAuthority>,
    kind: ObjectKind,
}

impl KeyValueStore for ContentAddressedStore {
    fn get(&self, keys: &Vec<ByteBuffer>) -> Result<Vec<Option<ByteBuffer>>, KvStoreError> {
        self.authority.get_objects(self.kind, keys)
    }

    fn put(&self, pairs: Vec<(ByteBuffer, ByteBuffer)>) -> Result<(), KvStoreError> {
        if matches!(self.kind, ObjectKind::Roots) {
            return Err(KvStoreError::InvalidArgument(
                "verified root catalog mutations require RSpaceStateAuthority".to_string(),
            ));
        }
        self.authority.put_objects(self.kind, pairs)
    }

    fn compare_and_swap_batch(
        &self,
        conditions: &[(ByteBuffer, Option<ByteBuffer>)],
        mutations: &[KeyValueStoreMutation],
    ) -> Result<bool, KvStoreError> {
        if matches!(self.kind, ObjectKind::Roots) {
            return Err(KvStoreError::InvalidArgument(
                "verified root catalog mutations require RSpaceStateAuthority".to_string(),
            ));
        }
        self.authority
            .compare_and_swap_objects(self.kind, conditions, mutations)
    }

    fn delete(&self, _keys: Vec<ByteBuffer>) -> Result<usize, KvStoreError> {
        Err(KvStoreError::InvalidArgument(
            "content-addressed RSpace objects cannot be deleted".to_string(),
        ))
    }

    fn iterate(&self, f: fn(ByteBuffer, ByteBuffer)) -> Result<(), KvStoreError> {
        self.authority.iterate_objects(self.kind, f)
    }

    fn iterate_while(
        &self,
        f: &mut dyn FnMut(ByteBuffer, ByteBuffer) -> Result<bool, KvStoreError>,
    ) -> Result<(), KvStoreError> {
        self.authority.iterate_objects_while(self.kind, f)
    }

    fn clone_box(&self) -> Box<dyn KeyValueStore> { Box::new(self.clone()) }

    fn to_map(&self) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
        self.authority.object_map(self.kind)
    }

    fn print_store(&self) -> Result<(), KvStoreError> {
        println!("{:?}", self.to_map()?);
        Ok(())
    }

    fn non_empty(&self) -> Result<bool, KvStoreError> {
        self.authority.objects_non_empty(self.kind)
    }

    fn size_bytes(&self) -> Result<usize, KvStoreError> {
        self.authority.objects_size_bytes(self.kind)
    }
}

fn validate_content_addressed_batch(
    kind: ObjectKind,
    pairs: Vec<(ByteBuffer, ByteBuffer)>,
) -> Result<BTreeMap<ByteBuffer, ByteBuffer>, KvStoreError> {
    let mut result = BTreeMap::new();
    for (key, value) in pairs {
        match kind {
            ObjectKind::History => {
                let actual = Blake2b256Hash::new(&value);
                if actual.0 != key {
                    return Err(KvStoreError::InvalidArgument(format!(
                        "history object key {} does not match content digest {}",
                        hex::encode(key),
                        actual
                    )));
                }
            }
            ObjectKind::Cold => {
                let address = ColdLeafAddress::decode(&key)
                    .map_err(|error| KvStoreError::InvalidArgument(error.to_string()))?;
                validate_cold_leaf(&address, &value)
                    .map_err(|error| KvStoreError::InvalidArgument(error.to_string()))?;
            }
            ObjectKind::Roots => {
                return Err(KvStoreError::InvalidArgument(
                    "verified root catalog values are not content-addressed objects".to_string(),
                ));
            }
        }
        if let Some(existing) = result.insert(key.clone(), value.clone()) {
            if existing != value {
                return Err(KvStoreError::InvalidArgument(format!(
                    "content-addressed batch assigns conflicting bytes to {}",
                    hex::encode(key)
                )));
            }
        }
    }
    Ok(result)
}

fn put_if_absent_equal_map(
    map: &mut BTreeMap<ByteBuffer, ByteBuffer>,
    pairs: BTreeMap<ByteBuffer, ByteBuffer>,
) -> Result<(), KvStoreError> {
    for (key, value) in &pairs {
        if let Some(existing) = map.get(key) {
            if existing != value {
                return Err(KvStoreError::InvalidArgument(format!(
                    "immutable content-addressed key {} already has different bytes",
                    hex::encode(key)
                )));
            }
        }
    }
    map.extend(pairs);
    Ok(())
}

fn ensure_immutable_map(
    existing: &BTreeMap<ByteBuffer, ByteBuffer>,
    prepared: &BTreeMap<ByteBuffer, ByteBuffer>,
) -> Result<(), KvStoreError> {
    for (key, value) in prepared {
        if existing.get(key).is_some_and(|old| old != value) {
            return Err(KvStoreError::InvalidArgument(format!(
                "immutable content-addressed key {} already has different bytes",
                hex::encode(key)
            )));
        }
    }
    Ok(())
}

fn ensure_immutable_db(
    db: BytesDb,
    txn: &heed::RwTxn<'_>,
    prepared: &BTreeMap<ByteBuffer, ByteBuffer>,
) -> Result<(), HistoryError> {
    for (key, value) in prepared {
        if db
            .get(txn, key)
            .map_err(KvStoreError::from)?
            .is_some_and(|old| old != *value)
        {
            return Err(HistoryError::KvStoreError(KvStoreError::InvalidArgument(format!(
                "immutable content-addressed key {} already has different bytes",
                hex::encode(key)
            ))));
        }
    }
    Ok(())
}

fn memory_map(state: &MemoryState, kind: ObjectKind) -> &BTreeMap<ByteBuffer, ByteBuffer> {
    match kind {
        ObjectKind::History => &state.history,
        ObjectKind::Cold => &state.cold,
        ObjectKind::Roots => &state.roots,
    }
}

fn memory_map_mut(
    state: &mut MemoryState,
    kind: ObjectKind,
) -> &mut BTreeMap<ByteBuffer, ByteBuffer> {
    match kind {
        ObjectKind::History => &mut state.history,
        ObjectKind::Cold => &mut state.cold,
        ObjectKind::Roots => &mut state.roots,
    }
}

fn lmdb_db(state: &LmdbState, kind: ObjectKind) -> BytesDb {
    match kind {
        ObjectKind::History => state.history,
        ObjectKind::Cold => state.cold,
        ObjectKind::Roots => state.roots,
    }
}

fn lock_memory(
    state: &Mutex<MemoryState>,
) -> Result<std::sync::MutexGuard<'_, MemoryState>, RootError> {
    state
        .lock()
        .map_err(|_| RootError::KvStoreError("RSpace authority lock poisoned".into()))
}

fn lock_memory_kv(
    state: &Mutex<MemoryState>,
) -> Result<std::sync::MutexGuard<'_, MemoryState>, KvStoreError> {
    state
        .lock()
        .map_err(|_| KvStoreError::LockError("RSpace authority lock poisoned".into()))
}

fn root_heed(error: heed::Error) -> RootError { RootError::from(KvStoreError::from(error)) }

fn validate_root_hash(root: &Blake2b256Hash) -> Result<(), RootError> {
    if root.bytes().len() == ROOT_HASH_LENGTH {
        Ok(())
    } else {
        Err(RootError::InvalidRootHash(format!(
            "expected {ROOT_HASH_LENGTH} bytes, found {}",
            root.bytes().len()
        )))
    }
}

fn unique_validated_roots(roots: &[Blake2b256Hash]) -> Result<BTreeSet<Blake2b256Hash>, RootError> {
    roots.iter().try_fold(BTreeSet::new(), |mut result, root| {
        validate_root_hash(root)?;
        result.insert(root.clone());
        Ok(result)
    })
}

fn verified_root_key(root: &Blake2b256Hash) -> Vec<u8> {
    [VERIFIED_ROOT_KEY_PREFIX, root.bytes().as_slice()].concat()
}

fn verified_root_value(root: &Blake2b256Hash) -> Vec<u8> {
    [VERIFIED_ROOT_VALUE_PREFIX, root.bytes().as_slice()].concat()
}

fn corrupt_membership(root: &Blake2b256Hash) -> RootError {
    RootError::CorruptRootCatalog(format!("verified membership does not bind root {root}"))
}

fn encode_current_root(current: &CurrentRoot) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(CURRENT_ROOT_VALUE_PREFIX.len() + 8 + ROOT_HASH_LENGTH);
    bytes.extend_from_slice(CURRENT_ROOT_VALUE_PREFIX);
    bytes.extend_from_slice(&current.generation().to_be_bytes());
    bytes.extend_from_slice(&current.root().bytes());
    bytes
}

fn decode_current_root(bytes: &[u8]) -> Result<CurrentRoot, RootError> {
    let expected = CURRENT_ROOT_VALUE_PREFIX.len() + 8 + ROOT_HASH_LENGTH;
    if bytes.len() != expected || !bytes.starts_with(CURRENT_ROOT_VALUE_PREFIX) {
        return Err(RootError::CorruptRootCatalog(
            "current-root value has an unknown version or invalid length".to_string(),
        ));
    }
    let generation_offset = CURRENT_ROOT_VALUE_PREFIX.len();
    let root_offset = generation_offset + 8;
    let generation = u64::from_be_bytes(bytes[generation_offset..root_offset].try_into().unwrap());
    Ok(CurrentRoot::new(Blake2b256Hash::from_bytes(bytes[root_offset..].to_vec()), generation))
}

fn decode_current_from_map(
    roots: &BTreeMap<ByteBuffer, ByteBuffer>,
) -> Result<Option<CurrentRoot>, RootError> {
    let current = roots.get(CURRENT_ROOT_KEY);
    let legacy = roots.get(LEGACY_CURRENT_ROOT_KEY);
    decode_current_pair(current.map(Vec::as_slice), legacy.map(Vec::as_slice))
}

fn decode_current_from_db(
    roots: BytesDb,
    txn: &heed::RoTxn<'_>,
) -> Result<Option<CurrentRoot>, RootError> {
    decode_current_pair(
        roots
            .get(txn, &CURRENT_ROOT_KEY.to_vec())
            .map_err(root_heed)?
            .as_deref(),
        roots
            .get(txn, &LEGACY_CURRENT_ROOT_KEY.to_vec())
            .map_err(root_heed)?
            .as_deref(),
    )
}

fn decode_current_pair(
    current: Option<&[u8]>,
    legacy: Option<&[u8]>,
) -> Result<Option<CurrentRoot>, RootError> {
    if legacy.is_some() {
        return Err(RootError::LegacyRootCatalog(
            "unversioned current-root cannot coexist with verified authority".to_string(),
        ));
    }
    current.map(decode_current_root).transpose()
}

fn publish_in_map(
    catalog: &mut BTreeMap<ByteBuffer, ByteBuffer>,
    roots: &BTreeSet<Blake2b256Hash>,
    target: Option<&Blake2b256Hash>,
    expected_generation: Option<u64>,
) -> Result<Option<CurrentRoot>, RootError> {
    let current = decode_current_from_map(catalog)?;
    check_generation(current.as_ref(), expected_generation)?;
    validate_memberships_map(catalog, roots, target)?;
    for root in roots {
        catalog.insert(verified_root_key(root), verified_root_value(root));
    }
    let next = next_current(target, expected_generation)?;
    if let Some(next) = &next {
        catalog.insert(CURRENT_ROOT_KEY.to_vec(), encode_current_root(next));
    }
    Ok(next)
}

fn publish_in_db(
    catalog: BytesDb,
    txn: &mut heed::RwTxn<'_>,
    roots: &BTreeSet<Blake2b256Hash>,
    target: Option<&Blake2b256Hash>,
    expected_generation: Option<u64>,
) -> Result<Option<CurrentRoot>, RootError> {
    let current = decode_current_pair(
        catalog
            .get(txn, &CURRENT_ROOT_KEY.to_vec())
            .map_err(root_heed)?
            .as_deref(),
        catalog
            .get(txn, &LEGACY_CURRENT_ROOT_KEY.to_vec())
            .map_err(root_heed)?
            .as_deref(),
    )?;
    check_generation(current.as_ref(), expected_generation)?;
    for root in roots {
        let key = verified_root_key(root);
        let value = verified_root_value(root);
        match catalog.get(txn, &key).map_err(root_heed)? {
            Some(existing) if existing != value => return Err(corrupt_membership(root)),
            _ => {}
        }
    }
    if let Some(target) = target {
        let published_now = roots.contains(target);
        match catalog
            .get(txn, &verified_root_key(target))
            .map_err(root_heed)?
        {
            Some(value) if value != verified_root_value(target) => {
                return Err(corrupt_membership(target));
            }
            None if !published_now => {
                return Err(RootError::UnknownRootError(format!(
                    "unknown verified root: {target}"
                )));
            }
            _ => {}
        }
    }
    for root in roots {
        catalog
            .put(txn, &verified_root_key(root), &verified_root_value(root))
            .map_err(root_heed)?;
    }
    let next = next_current(target, expected_generation)?;
    if let Some(next) = &next {
        catalog
            .put(txn, &CURRENT_ROOT_KEY.to_vec(), &encode_current_root(next))
            .map_err(root_heed)?;
    }
    Ok(next)
}

fn validate_memberships_map(
    catalog: &BTreeMap<ByteBuffer, ByteBuffer>,
    roots: &BTreeSet<Blake2b256Hash>,
    target: Option<&Blake2b256Hash>,
) -> Result<(), RootError> {
    for root in roots {
        if let Some(existing) = catalog.get(&verified_root_key(root)) {
            if existing != &verified_root_value(root) {
                return Err(corrupt_membership(root));
            }
        }
    }
    if let Some(target) = target {
        if !roots.contains(target) {
            match catalog.get(&verified_root_key(target)) {
                Some(value) if value == &verified_root_value(target) => {}
                Some(_) => return Err(corrupt_membership(target)),
                None => {
                    return Err(RootError::UnknownRootError(format!(
                        "unknown verified root: {target}"
                    )));
                }
            }
        }
    }
    Ok(())
}

fn check_generation(
    current: Option<&CurrentRoot>,
    expected_generation: Option<u64>,
) -> Result<(), RootError> {
    let actual_generation = current.map(CurrentRoot::generation);
    if actual_generation == expected_generation {
        Ok(())
    } else {
        Err(RootError::RootCatalogConflict {
            expected_generation,
            actual_generation,
        })
    }
}

fn unknown_verified_root(root: &Blake2b256Hash) -> RootError {
    RootError::UnknownRootError(format!("unknown verified root: {root}"))
}

fn uninitialized_current_root() -> RootError {
    RootError::CorruptRootCatalog("authority has no initialized current root".to_string())
}

fn require_verified_base(
    membership: Option<&[u8]>,
    base: &Blake2b256Hash,
) -> Result<(), RootError> {
    match membership {
        Some(value) if value == verified_root_value(base).as_slice() => Ok(()),
        Some(_) => Err(corrupt_membership(base)),
        None => Err(unknown_verified_root(base)),
    }
}

fn next_current(
    target: Option<&Blake2b256Hash>,
    generation: Option<u64>,
) -> Result<Option<CurrentRoot>, RootError> {
    target
        .map(|root| {
            let generation = generation
                .map_or(Some(0), |value| value.checked_add(1))
                .ok_or(RootError::RootCatalogGenerationOverflow)?;
            Ok(CurrentRoot::new(root.clone(), generation))
        })
        .transpose()
}

#[cfg(test)]
#[path = "../../../tests/state/atomic_state_authority.rs"]
mod atomic_state_authority_tests;
