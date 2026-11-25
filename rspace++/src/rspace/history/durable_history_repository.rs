use std::cmp::Reverse;
use std::hash::Hash;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};

use pathmap::PathMap;
use shared::rust::store::key_value_store::KvStoreError;
use shared::rust::{Byte, ByteVector};

use super::cold_store::ColdLeafAddress;
use super::history_reader::HistoryReader;
use super::history_repository::HistoryRepository;
use super::instances::durable_history_reader::DurableHistoryReaderV1;
use super::instances::rspace_history_reader_impl::RSpaceHistoryReaderImpl;
use super::roots_store::CurrentRoot;
use crate::rspace::bag::BagDelta;
use crate::rspace::errors::{AuthorityBackendMismatch, HistoryError, RSpaceError, RootError};
use crate::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use crate::rspace::hot_store_action::HotStoreAction;
use crate::rspace::hot_store_trie_action::HotStoreTrieAction;
use crate::rspace::persistence::{
    DurableExportSessionV1, DurableImportSessionV1, DurablePublishedCoreV1,
    DurableRSpaceTransactionError, DurableSealedImportV1, DurableStateReadHandleErrorV1,
    DurableStateRootV1, DurableViewReaderV1, RSpaceSemanticProfile, SemanticProfile,
    TransferExportErrorV1, TransferImportErrorV1, TransferPageLimitsV1, TransferPageViewV1,
    TransferStagingOutcomeV1, TransferTokenV1,
};
use crate::rspace::shared::trie_exporter::{
    AuthenticatedTraversalPage, KeyHash, NodePath, StateExportError, TrieExporter, Value,
    dag_transfer_cursor, parse_dag_transfer_cursor,
};
use crate::rspace::state::import_session::{
    SealedStateImport, StateImportActivation, StateImportError, StateImportPage,
    StateImportPageReceipt, StateImportPublication, StateImportPublicationMode,
    StateImportPublicationWitness, StateImportSession, StateImportSpec,
};
use crate::rspace::state::rspace_exporter::{
    RSpaceExporter, StateTransferFormat, StateTransferPage,
};
use crate::rspace::state::rspace_importer::RSpaceImporter;
use crate::rspace::state::rspace_state_authority::{DurableBackendErrorV1, DurableViewOwnerV1};

pub(crate) type DurableMergeOwnerV1<P> = Weak<
    dyn DurableViewOwnerV1<
            <P as SemanticProfile>::Channel,
            <P as SemanticProfile>::Pattern,
            <P as SemanticProfile>::Datum,
            <P as SemanticProfile>::Continuation,
        >,
>;

type DurableHistoryRepositoryObjectV1<P> = Box<
    dyn HistoryRepository<
            <P as SemanticProfile>::Channel,
            <P as SemanticProfile>::Pattern,
            <P as SemanticProfile>::Datum,
            <P as SemanticProfile>::Continuation,
        > + Send
        + Sync
        + 'static,
>;

pub(crate) struct DurableHistoryRepositoryV1<P: SemanticProfile>
where P::Channel: Clone + Hash + Eq
{
    published: DurablePublishedCoreV1<P>,
    root: DurableStateRootV1,
    genesis: DurableStateRootV1,
    reader: DurableViewReaderV1<P>,
    exporter: Arc<dyn RSpaceExporter>,
    importer: Arc<dyn RSpaceImporter>,
    owner: Option<DurableMergeOwnerV1<P>>,
}

impl<P: SemanticProfile> DurableHistoryRepositoryV1<P>
where P::Channel: Clone + Hash + Eq
{
    pub(crate) fn new(published: DurablePublishedCoreV1<P>) -> Result<Self, HistoryError> {
        let (root, reader) = pinned_state(&published, None)?;
        Ok(Self {
            exporter: Arc::new(DurableRSpaceExporterV1::new(published.clone())),
            importer: Arc::new(UnattachedRSpaceImporterV1),
            genesis: DurableStateRootV1::store_genesis::<P>(),
            published,
            root,
            reader,
            owner: None,
        })
    }

    pub(crate) fn attached_to(self, owner: DurableMergeOwnerV1<P>) -> Self
    where RSpaceSemanticProfile<P::Channel, P::Pattern, P::Datum, P::Continuation>: SemanticProfile<
                Channel = P::Channel,
                Pattern = P::Pattern,
                Datum = P::Datum,
                Continuation = P::Continuation,
            > {
        Self {
            importer: Arc::new(DurableRSpaceImporterV1 {
                owner: owner.clone(),
            }),
            owner: Some(owner),
            ..self
        }
    }

    pub(crate) fn reset_view(&self, root: &Blake2b256Hash) -> Result<Self, HistoryError> {
        let target = DurableStateRootV1::try_from(root)?;
        let (root, reader) = pinned_state(&self.published, Some(target))?;
        Ok(Self {
            published: self.published.clone(),
            root,
            genesis: self.genesis,
            reader,
            exporter: Arc::clone(&self.exporter),
            importer: Arc::clone(&self.importer),
            owner: self.owner.clone(),
        })
    }

    pub(crate) fn reader(&self) -> &DurableViewReaderV1<P> { &self.reader }

    fn history_reader_at(
        &self,
        state_hash: &Blake2b256Hash,
    ) -> Result<DurableHistoryReaderV1<P>, HistoryError> {
        let target = DurableStateRootV1::try_from(state_hash)?;
        let (root, reader) = pinned_state(&self.published, Some(target))?;
        Ok(DurableHistoryReaderV1::new(self.published.clone(), root, reader))
    }
}

fn history_error(refusal: DurableStateReadHandleErrorV1) -> HistoryError {
    match refusal {
        DurableStateReadHandleErrorV1::Root(error) => HistoryError::RootError(error),
        lease => HistoryError::RootError(RootError::KvStoreError(lease.to_string())),
    }
}

fn journal_refusal(refusal: RSpaceError) -> HistoryError {
    match refusal {
        RSpaceError::HistoryError(error) => error,
        other => HistoryError::ActionError(other.to_string()),
    }
}

fn publication_refusal(refusal: DurableBackendErrorV1) -> HistoryError {
    journal_refusal(RSpaceError::from(refusal))
}

fn pinned_state<P: SemanticProfile>(
    published: &DurablePublishedCoreV1<P>,
    target: Option<DurableStateRootV1>,
) -> Result<(DurableStateRootV1, DurableViewReaderV1<P>), HistoryError> {
    let (resolved, handle) = published.read_handle(target).map_err(history_error)?;
    Ok((resolved.root(), DurableViewReaderV1::new(handle, resolved.roots())))
}

impl<P: SemanticProfile> HistoryRepository<P::Channel, P::Pattern, P::Datum, P::Continuation>
    for DurableHistoryRepositoryV1<P>
where P::Channel: Clone + Hash + Eq
{
    fn checkpoint(
        &self,
        _actions: Vec<HotStoreAction<P::Channel, P::Pattern, P::Datum, P::Continuation>>,
    ) -> Result<DurableHistoryRepositoryObjectV1<P>, HistoryError> {
        Err(HistoryError::BackendMismatch(AuthorityBackendMismatch::History))
    }

    fn checkpoint_at(
        &self,
        _expected: &CurrentRoot,
        _actions: Vec<HotStoreAction<P::Channel, P::Pattern, P::Datum, P::Continuation>>,
    ) -> Result<DurableHistoryRepositoryObjectV1<P>, HistoryError> {
        Err(HistoryError::BackendMismatch(AuthorityBackendMismatch::Roots))
    }

    fn current_authority_root(&self) -> Result<CurrentRoot, HistoryError> {
        Err(HistoryError::BackendMismatch(AuthorityBackendMismatch::Roots))
    }

    fn do_checkpoint(
        &self,
        actions: Vec<HotStoreTrieAction<P::Channel, P::Pattern, P::Datum, P::Continuation>>,
    ) -> Result<DurableHistoryRepositoryObjectV1<P>, HistoryError> {
        let merge_base = self.root();
        if actions.is_empty() {
            return Ok(Box::new(self.reset_view(&merge_base)?));
        }
        let Some(owner) = &self.owner else {
            return Err(HistoryError::BackendMismatch(AuthorityBackendMismatch::History));
        };
        let Some(owner) = owner.upgrade() else {
            return Err(publication_refusal(DurableBackendErrorV1::Checkpoint(Box::new(
                DurableRSpaceTransactionError::Closed,
            ))));
        };
        let overlay = self
            .history_reader_at(&merge_base)?
            .merge_overlay(actions)?;
        let (base, _) = owner.view_at(&merge_base).map_err(publication_refusal)?;
        let merged = owner.store_on(base, overlay).map_err(publication_refusal)?;
        merged
            .rebase_pending_deltas(
                &BagDelta::new(),
                &BagDelta::new(),
                &PathMap::new(),
                &PathMap::new(),
                &BagDelta::new(),
            )
            .map_err(journal_refusal)?;
        let gate = Arc::new(tokio::sync::RwLock::new(()));
        let permit = Arc::clone(&gate)
            .try_write_owned()
            .expect("the gate of one merge has no other holder");
        let (root, _permit) = futures::executor::block_on(owner.checkpoint_from_base(
            permit,
            base,
            &gate,
            &Arc::new(merged),
        ))
        .map_err(publication_refusal)?;
        Ok(Box::new(self.reset_view(&root)?))
    }

    fn reset(
        &self,
        root: &Blake2b256Hash,
    ) -> Result<DurableHistoryRepositoryObjectV1<P>, HistoryError> {
        Ok(Box::new(self.reset_view(root)?))
    }

    fn exporter(&self) -> Arc<dyn RSpaceExporter> { Arc::clone(&self.exporter) }

    fn importer(&self) -> Arc<dyn RSpaceImporter> { Arc::clone(&self.importer) }

    fn get_history_reader(
        &self,
        state_hash: &Blake2b256Hash,
    ) -> Result<
        Box<dyn HistoryReader<Blake2b256Hash, P::Channel, P::Pattern, P::Datum, P::Continuation>>,
        HistoryError,
    > {
        Ok(Box::new(self.history_reader_at(state_hash)?))
    }

    fn get_history_reader_struct(
        &self,
        state_hash: &Blake2b256Hash,
    ) -> Result<
        RSpaceHistoryReaderImpl<P::Channel, P::Pattern, P::Datum, P::Continuation>,
        HistoryError,
    > {
        Ok(RSpaceHistoryReaderImpl::from_durable_reader(Arc::new(
            self.history_reader_at(state_hash)?,
        )))
    }

    fn root(&self) -> Blake2b256Hash { self.root.into() }

    fn empty_root(&self) -> Blake2b256Hash { self.genesis.into() }

    fn contains_verified_root(&self, root: &Blake2b256Hash) -> Result<bool, HistoryError> {
        let target = DurableStateRootV1::try_from(root)?;
        match self.published.read_handle(Some(target)) {
            Ok(_) => Ok(true),
            Err(DurableStateReadHandleErrorV1::Root(RootError::UnknownRootError(_))) => Ok(false),
            Err(refusal) => Err(history_error(refusal)),
        }
    }
}

pub(crate) const DAG_TRANSFER_PAGE_MAX_BYTES: u64 = 64 * 1024 * 1024;
pub(crate) const DAG_TRANSFER_PAGE_MAX_OBJECTS: u64 = 1_024;
pub(crate) const DAG_TRANSFER_SESSION_LIMIT: usize = 4;

struct DagTransferSessionV1<P: SemanticProfile> {
    root: DurableStateRootV1,
    session: DurableExportSessionV1<P>,
    served_end: u64,
    complete: bool,
    cached_position: u64,
    next_position: u64,
    last_used: u64,
}

impl<P: SemanticProfile> DagTransferSessionV1<P> {
    fn serves(&self, root: DurableStateRootV1, position: u64) -> bool {
        self.root == root && (self.complete || self.served_end >= position)
    }

    fn produce(
        &mut self,
        token: TransferTokenV1,
        limits: TransferPageLimitsV1,
    ) -> Result<(TransferTokenV1, &[u8]), StateExportError> {
        let page = self.session.page(token).map_err(transfer_refusal)?;
        let view = TransferPageViewV1::parse(page, limits).map_err(|malformed| {
            StateExportError::Store(KvStoreError::SerializationError(malformed.to_string()))
        })?;
        let next = view.next_token();
        self.cached_position = token.position();
        self.next_position = next.position();
        self.served_end = self.served_end.max(next.position());
        self.complete |= view.object_count() == 0;
        Ok((next, page))
    }

    fn advance_from_start(
        &mut self,
        position: u64,
        limits: TransferPageLimitsV1,
    ) -> Result<(), StateExportError> {
        let mut token = self.session.first_token();
        while !self.complete && self.served_end < position {
            (token, _) = self.produce(token, limits)?;
        }
        Ok(())
    }

    fn page_at(
        &mut self,
        position: u64,
        limits: TransferPageLimitsV1,
    ) -> Result<(Vec<u8>, u64, bool), StateExportError> {
        match position <= self.served_end {
            true => {
                let token = TransferTokenV1::new(self.session.binding(), position);
                let (next, page) = self.produce(token, limits)?;
                Ok((page.to_vec(), next.position(), next.position() == position))
            }
            false => Err(StateExportError::InvalidPath(format!(
                "DAG transfer position {position} lies beyond the {} objects of the state",
                self.served_end
            ))),
        }
    }
}

fn transfer_refusal(refusal: TransferExportErrorV1) -> StateExportError {
    match refusal {
        oversized @ TransferExportErrorV1::ObjectExceedsPage { .. } => {
            StateExportError::Store(KvStoreError::SerializationError(oversized.to_string()))
        }
        other => StateExportError::Store(KvStoreError::IoError(other.to_string())),
    }
}

fn open_refusal(refusal: DurableStateReadHandleErrorV1, root: &KeyHash) -> StateExportError {
    match refusal {
        DurableStateReadHandleErrorV1::Root(RootError::UnknownRootError(_)) => {
            StateExportError::MissingHistoryObject(root.clone())
        }
        other => StateExportError::Store(KvStoreError::IoError(other.to_string())),
    }
}

enum DagTransferSlotV1<P: SemanticProfile> {
    Vacant,
    Idle(Box<DagTransferSessionV1<P>>),
    Busy,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum DagTransferSlotFitV1 {
    Replaceable,
    Vacant,
    Served,
    Positioned,
}

impl<P: SemanticProfile> DagTransferSlotV1<P> {
    fn fit(
        &self,
        root: DurableStateRootV1,
        position: u64,
    ) -> Option<(DagTransferSlotFitV1, Reverse<u64>)> {
        match self {
            Self::Busy => None,
            Self::Vacant => Some((DagTransferSlotFitV1::Vacant, Reverse(0))),
            Self::Idle(held) if held.serves(root, position) => {
                match (position == held.cached_position, position == held.next_position) {
                    (false, false) => Some((DagTransferSlotFitV1::Served, Reverse(held.last_used))),
                    _ => Some((DagTransferSlotFitV1::Positioned, Reverse(held.last_used))),
                }
            }
            Self::Idle(held) => Some((DagTransferSlotFitV1::Replaceable, Reverse(held.last_used))),
        }
    }
}

struct DagTransferSlotsV1<P: SemanticProfile> {
    entries: [DagTransferSlotV1<P>; DAG_TRANSFER_SESSION_LIMIT],
    uses: u64,
}

struct DagTransferSessionSetV1<P: SemanticProfile> {
    slots: Mutex<DagTransferSlotsV1<P>>,
    released: Condvar,
}

impl<P: SemanticProfile> DagTransferSessionSetV1<P> {
    fn new() -> Self {
        Self {
            slots: Mutex::new(DagTransferSlotsV1 {
                entries: std::array::from_fn(|_| DagTransferSlotV1::Vacant),
                uses: 0,
            }),
            released: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, DagTransferSlotsV1<P>> {
        match self.slots.lock() {
            Ok(slots) => slots,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    fn check_out(&self, root: DurableStateRootV1, position: u64) -> DagTransferClaimV1<'_, P> {
        let mut slots = self.lock();
        loop {
            let fittest = slots
                .entries
                .iter()
                .enumerate()
                .filter_map(|(index, slot)| {
                    slot.fit(root, position).map(|fit| (fit, Reverse(index)))
                })
                .max();
            match fittest {
                Some((_, Reverse(index))) => {
                    slots.uses += 1;
                    let held =
                        match std::mem::replace(&mut slots.entries[index], DagTransferSlotV1::Busy)
                        {
                            DagTransferSlotV1::Idle(held) => Some(held),
                            DagTransferSlotV1::Vacant | DagTransferSlotV1::Busy => None,
                        };
                    return DagTransferClaimV1 {
                        set: self,
                        index,
                        stamp: slots.uses,
                        held,
                    };
                }
                None => {
                    slots = match self.released.wait(slots) {
                        Ok(slots) => slots,
                        Err(poisoned) => poisoned.into_inner(),
                    };
                }
            }
        }
    }
}

struct DagTransferClaimV1<'a, P: SemanticProfile> {
    set: &'a DagTransferSessionSetV1<P>,
    index: usize,
    stamp: u64,
    held: Option<Box<DagTransferSessionV1<P>>>,
}

impl<P: SemanticProfile> Drop for DagTransferClaimV1<'_, P> {
    fn drop(&mut self) {
        let released = match (std::thread::panicking(), self.held.take()) {
            (false, Some(held)) => DagTransferSlotV1::Idle(held),
            _ => DagTransferSlotV1::Vacant,
        };
        self.set.lock().entries[self.index] = released;
        self.set.released.notify_one();
    }
}

pub(crate) struct DurableRSpaceExporterV1<P: SemanticProfile>
where P::Channel: Clone + Hash + Eq
{
    published: DurablePublishedCoreV1<P>,
    limits: TransferPageLimitsV1,
    sessions: DagTransferSessionSetV1<P>,
}

impl<P: SemanticProfile> DurableRSpaceExporterV1<P>
where P::Channel: Clone + Hash + Eq
{
    fn new(published: DurablePublishedCoreV1<P>) -> Self {
        let limits =
            TransferPageLimitsV1::new(DAG_TRANSFER_PAGE_MAX_BYTES, DAG_TRANSFER_PAGE_MAX_OBJECTS)
                .expect("the DAG transfer page limits admit at least one object");
        Self::with_limits(published, limits)
    }

    pub(crate) fn with_limits(
        published: DurablePublishedCoreV1<P>,
        limits: TransferPageLimitsV1,
    ) -> Self {
        Self {
            published,
            limits,
            sessions: DagTransferSessionSetV1::new(),
        }
    }

    #[cfg(test)]
    pub(crate) fn live_sessions_for_test(&self) -> Vec<Option<(DurableStateRootV1, u64)>> {
        let slots = self.sessions.lock();
        let mut live = Vec::with_capacity(DAG_TRANSFER_SESSION_LIMIT);
        for slot in &slots.entries {
            match slot {
                DagTransferSlotV1::Vacant => {}
                DagTransferSlotV1::Idle(held) => live.push(Some((held.root, held.served_end))),
                DagTransferSlotV1::Busy => live.push(None),
            }
        }
        live
    }
}

impl<P: SemanticProfile> RSpaceExporter for DurableRSpaceExporterV1<P>
where P::Channel: Clone + Hash + Eq
{
    fn get_root(&self) -> Result<KeyHash, RootError> { Ok(self.published.current_root().into()) }

    fn transfer_format(&self) -> StateTransferFormat { StateTransferFormat::DagStreamV1 }

    fn get_transfer_page(
        &self,
        cursor: &[(KeyHash, Option<Byte>)],
    ) -> Result<StateTransferPage, StateExportError> {
        let (root_hash, position) = parse_dag_transfer_cursor(cursor)?;
        let root = DurableStateRootV1::try_from(root_hash)
            .map_err(|refusal| StateExportError::InvalidPath(refusal.to_string()))?;
        let mut claim = self.sessions.check_out(root, position);
        let stamp = claim.stamp;
        let held = match claim.held.take() {
            Some(mut held) if held.serves(root, position) => {
                held.last_used = stamp;
                claim.held.insert(held)
            }
            replaced => {
                let handle = match self.published.read_handle(Some(root)) {
                    Ok((_, handle)) => handle,
                    Err(refusal) => {
                        claim.held = replaced;
                        return Err(open_refusal(refusal, root_hash));
                    }
                };
                drop(replaced);
                let opened = claim.held.insert(Box::new(DagTransferSessionV1 {
                    root,
                    session: DurableExportSessionV1::from_read_handle(handle, self.limits),
                    served_end: 0,
                    complete: false,
                    cached_position: 0,
                    next_position: 0,
                    last_used: stamp,
                }));
                opened.advance_from_start(position, self.limits)?;
                opened
            }
        };
        let (bytes, next_position, terminal) = held.page_at(position, self.limits)?;
        Ok(StateTransferPage {
            bytes,
            next_cursor: dag_transfer_cursor(root_hash, next_position),
            terminal,
        })
    }
}

impl<P: SemanticProfile> TrieExporter for DurableRSpaceExporterV1<P>
where P::Channel: Clone + Hash + Eq
{
    fn get_page(
        &self,
        _start_path: NodePath,
        _skip: i32,
        _take: i32,
    ) -> Result<AuthenticatedTraversalPage<KeyHash>, StateExportError> {
        Err(StateExportError::BackendMismatch(AuthorityBackendMismatch::History))
    }

    fn get_history_items(
        &self,
        _keys: Vec<KeyHash>,
    ) -> Result<Vec<(KeyHash, Value)>, StateExportError> {
        Err(StateExportError::BackendMismatch(AuthorityBackendMismatch::History))
    }

    fn get_data_items(
        &self,
        _addresses: Vec<ColdLeafAddress>,
    ) -> Result<Vec<(KeyHash, Value)>, StateExportError> {
        Err(StateExportError::BackendMismatch(AuthorityBackendMismatch::Cold))
    }
}

struct UnattachedRSpaceImporterV1;

impl RSpaceImporter for UnattachedRSpaceImporterV1 {
    fn transfer_format(&self) -> StateTransferFormat { StateTransferFormat::DagStreamV1 }

    fn begin_import(
        &self,
        _spec: StateImportSpec,
    ) -> Result<Box<dyn StateImportSession>, StateImportError> {
        Err(StateImportError::BackendMismatch(AuthorityBackendMismatch::History))
    }

    fn get_history_item(
        &self,
        _hash: Blake2b256Hash,
    ) -> Result<Option<ByteVector>, StateImportError> {
        Err(StateImportError::BackendMismatch(AuthorityBackendMismatch::History))
    }
}

type DurableTransferOwnerV1<C, P, A, K> = Weak<dyn DurableViewOwnerV1<C, P, A, K>>;

fn closed_transfer_owner() -> StateImportError {
    StateImportError::DagTransfer("the durable owner of this store has closed".to_string())
}

fn transfer_import_refusal(refusal: impl std::fmt::Display) -> StateImportError {
    StateImportError::DagTransfer(refusal.to_string())
}

struct DurableRSpaceImporterV1<C, P, A, K> {
    owner: DurableTransferOwnerV1<C, P, A, K>,
}

impl<C, P, A, K> RSpaceImporter for DurableRSpaceImporterV1<C, P, A, K>
where RSpaceSemanticProfile<C, P, A, K>:
        SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>
{
    fn transfer_format(&self) -> StateTransferFormat { StateTransferFormat::DagStreamV1 }

    fn begin_import(
        &self,
        spec: StateImportSpec,
    ) -> Result<Box<dyn StateImportSession>, StateImportError> {
        let root = match spec.roots() {
            [] => return Err(StateImportError::NoTargetRoots),
            [root] => root.clone(),
            roots => return Err(StateImportError::MultipleTargetRoots { roots: roots.len() }),
        };
        let target = DurableStateRootV1::try_from(&root)?;
        let owner = self.owner.upgrade().ok_or_else(closed_transfer_owner)?;
        let limits =
            TransferPageLimitsV1::new(DAG_TRANSFER_PAGE_MAX_BYTES, DAG_TRANSFER_PAGE_MAX_OBJECTS)
                .expect("the DAG transfer page limits admit at least one object");
        let (session, resumed) = match owner.begin_transfer_import(target, limits) {
            Ok(begun) => begun,
            Err(refusal) => {
                return Err(match *refusal {
                    TransferImportErrorV1::StagingInUse { .. } => StateImportError::StagingInUse,
                    other => transfer_import_refusal(other),
                });
            }
        };
        Ok(Box::new(DurableImportStagingV1 {
            spec,
            root,
            resumed,
            session,
            owner: self.owner.clone(),
        }))
    }

    fn get_history_item(
        &self,
        _hash: Blake2b256Hash,
    ) -> Result<Option<ByteVector>, StateImportError> {
        Err(StateImportError::BackendMismatch(AuthorityBackendMismatch::History))
    }
}

struct DurableImportStagingV1<C, P, A, K>
where RSpaceSemanticProfile<C, P, A, K>:
        SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>
{
    spec: StateImportSpec,
    root: Blake2b256Hash,
    resumed: bool,
    session: DurableImportSessionV1<RSpaceSemanticProfile<C, P, A, K>>,
    owner: DurableTransferOwnerV1<C, P, A, K>,
}

impl<C, P, A, K> StateImportSession for DurableImportStagingV1<C, P, A, K>
where RSpaceSemanticProfile<C, P, A, K>:
        SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>
{
    fn spec(&self) -> &StateImportSpec { &self.spec }

    fn resume_path(&self) -> Option<NodePath> {
        match self.resumed {
            true => Some(dag_transfer_cursor(&self.root, self.session.frontier().position())),
            false => None,
        }
    }

    fn validate_and_stage_page(
        &mut self,
        page: StateImportPage,
    ) -> Result<StateImportPageReceipt, StateImportError> {
        let StateImportPage {
            start_path,
            advertised_next_path,
            history_items,
            data_items,
            ..
        } = page;
        let (key, bytes) = match (history_items.as_slice(), data_items.is_empty()) {
            ([(key, bytes)], true) => (key, bytes),
            (items, _) => {
                return Err(StateImportError::NotDagTransferPage {
                    history_items: items.len(),
                    data_items: data_items.len(),
                });
            }
        };
        if *key != self.root {
            return Err(StateImportError::PageRootOutsideImport(key.clone()));
        }
        let (cursor_root, position) = parse_dag_transfer_cursor(&start_path)
            .map_err(|refusal| StateImportError::InvalidStartPath(refusal.to_string()))?;
        if *cursor_root != self.root {
            return Err(StateImportError::PageRootOutsideImport(cursor_root.clone()));
        }
        let start = self.session.frontier().position();
        if position != start {
            return Err(StateImportError::UnexpectedStartPath(start_path));
        }
        let view = self
            .session
            .validate_page(bytes)
            .map_err(transfer_import_refusal)?;
        let authenticated = dag_transfer_cursor(&self.root, view.next_token().position());
        if advertised_next_path != authenticated {
            return Err(StateImportError::AdvertisedCursorMismatch {
                advertised: advertised_next_path,
                authenticated,
            });
        }
        match self.session.stage_page_view(view) {
            Ok(TransferStagingOutcomeV1::Staged(token)) => Ok(StateImportPageReceipt {
                next_path: dag_transfer_cursor(&self.root, token.position()),
                terminal: false,
                history_objects_staged: usize::try_from(token.position() - start)
                    .expect("a staged page holds at most the page limit's objects"),
                cold_leaves_staged: 0,
            }),
            Ok(TransferStagingOutcomeV1::Complete(token)) => Ok(StateImportPageReceipt {
                next_path: dag_transfer_cursor(&self.root, token.position()),
                terminal: true,
                history_objects_staged: 0,
                cold_leaves_staged: 0,
            }),
            Err(refusal) => Err(transfer_import_refusal(refusal)),
        }
    }

    fn seal(self: Box<Self>) -> Result<Box<dyn SealedStateImport>, StateImportError> {
        let Self {
            spec,
            session,
            owner,
            ..
        } = *self;
        let sealed = owner
            .upgrade()
            .ok_or_else(closed_transfer_owner)?
            .seal_transfer_import(session)
            .map_err(transfer_import_refusal)?;
        Ok(Box::new(DurableSealedTransferV1 {
            spec,
            sealed,
            owner,
        }))
    }
}

struct DurableSealedTransferV1<C, P, A, K>
where RSpaceSemanticProfile<C, P, A, K>:
        SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>
{
    spec: StateImportSpec,
    sealed: DurableSealedImportV1<RSpaceSemanticProfile<C, P, A, K>>,
    owner: DurableTransferOwnerV1<C, P, A, K>,
}

impl<C, P, A, K> SealedStateImport for DurableSealedTransferV1<C, P, A, K>
where RSpaceSemanticProfile<C, P, A, K>:
        SemanticProfile<Channel = C, Pattern = P, Datum = A, Continuation = K>
{
    fn spec(&self) -> &StateImportSpec { &self.spec }

    fn publish(
        self: Box<Self>,
        witness: &StateImportPublicationWitness,
    ) -> Result<StateImportPublication, StateImportError> {
        let Self {
            spec,
            sealed,
            owner,
        } = *self;
        let owner = owner.upgrade().ok_or_else(closed_transfer_owner)?;
        let (adopted, generation) = futures::executor::block_on(owner.adopt_transfer_import(
            sealed,
            spec.publication_mode(),
            witness,
        ))
        .map_err(|refusal| StateImportError::DagTransfer(format!("{refusal:?}")))?;
        let root = Blake2b256Hash::from(adopted);
        let activation = match spec.publication_mode() {
            StateImportPublicationMode::Activate(_) => Some(StateImportActivation {
                root: root.clone(),
                generation,
            }),
            StateImportPublicationMode::PreserveCurrent => None,
        };
        Ok(StateImportPublication {
            verified_roots: vec![root],
            activation,
        })
    }
}
