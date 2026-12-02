use std::sync::atomic::AtomicBool;

use tokio::sync::RwLock;

use super::native_epoch::{NativeReplayBoundary, NativeReplayEpoch, NativeReplayRestore};
use super::*;
use crate::rspace::hashing::native_source::{GroupKeys, StoreKey, channel_key};
use crate::rspace::hot_store::native_store::{NativeHotStore, NativeStoreState};
use crate::rspace::serializers::cold_store_decode::ColdStoreDecode;

mod publication;
mod operations;
mod result;
mod locks;
mod history;
mod installation;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in
// native replay; step 5): the cell view of the REV natives.
mod cells;
use publication::PublicationGuard;

type EpochCheckpoint<E> = <<E as NativeReplayEpoch>::Boundary as NativeReplayBoundary>::Checkpoint;

pub struct NativeSessionCheckpoint<C, P, A, K, E>
where
    C: Eq + Hash,
    P: Clone,
    A: Clone,
    K: Clone,
    E: NativeReplayEpoch,
{
    identity: Arc<()>,
    epoch: EpochCheckpoint<E>,
    // Changed by D-C2c (D-S1, DR-96): the native session uses its
    // digest-keyed store.
    // state: HotStoreState<C, P, A, K>,
    state: NativeStoreState<C, P, A, K>,
    log: Log,
    counters: BTreeMap<Produce, i32>,
    waiting: i64,
}

pub struct NativeReplaySession<C, P: Clone, A: Clone, K: Clone, E> {
    space: ReplayRSpace<C, P, A, K>,
    /// D-C2c (D-S1, DR-96): the session's digest-keyed store.
    store: Arc<NativeHotStore<C, P, A, K>>,
    root: [u8; 32],
    epoch: E,
    identity: Arc<()>,
    gate: RwLock<()>,
    unavailable: AtomicBool,
    /// Added by DR-134 (DR-70): a session for a block report logs its stored
    /// and matched operations to the logger of `space`, at the points where
    /// dev's ReplayRSpace logs them. Validation and play build no logger, so
    /// they skip every logging step.
    logging: bool,
}

#[derive(Debug)]
pub struct NativeReplayExport<E> {
    root: Blake2b256Hash,
    evidence: E,
}

impl<E> NativeReplayExport<E> {
    pub fn root(&self) -> &Blake2b256Hash { &self.root }

    pub fn evidence(&self) -> &E { &self.evidence }

    pub fn into_parts(self) -> (Blake2b256Hash, E) { (self.root, self.evidence) }
}

fn unavailable() -> RSpaceError {
    RSpaceError::InterpreterError("native replay session is closed or poisoned".to_owned())
}

fn foreign_checkpoint() -> RSpaceError {
    RSpaceError::InterpreterError("native replay checkpoint belongs to another session".to_owned())
}

impl<C, P, A, K, E> NativeReplaySession<C, P, A, K, E>
where
    C: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + Hash
        + Ord
        + Eq
        + 'static
        + Sync
        + Send,
    P: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    A: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    K: Clone
        + Debug
        + Default
        + Serialize
        + serde::de::DeserializeOwned
        + ColdStoreDecode
        + 'static
        + Sync
        + Send,
    E: NativeReplayEpoch,
{
    // Changed by DR-134 (DR-70): the body moved to `new_with_logger`, which
    // builds the space with a logger when it has one.
    pub fn new(
        history: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        epoch: E,
    ) -> Result<Self, RSpaceError> {
        Self::new_with_logger(history, matcher, epoch, None)
    }

    /// Added by DR-134 (DR-70): `new` with an optional logger. Without a
    /// logger the session is exactly the session of `new` before this change.
    pub fn new_with_logger(
        history: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        epoch: E,
        logger: Option<Box<dyn RSpaceLogger<C, P, A, K>>>,
    ) -> Result<Self, RSpaceError> {
        let reader = history.get_current_history_reader_native();
        let root = reader.root().0.try_into().map_err(|_| {
            RSpaceError::BugFoundError("the native replay root is not 32 bytes".to_owned())
        })?;
        let base = reader.base();
        let store = HotStoreInstances::create_from_hr(base);
        let logging = logger.is_some();
        let space = match logger {
            Some(logger) => {
                ReplayRSpace::apply_with_logger(history, Arc::new(store), matcher, logger)
            }
            None => ReplayRSpace::apply(history, Arc::new(store), matcher),
        };
        Ok(Self {
            space,
            store: Arc::new(NativeHotStore::new()),
            root,
            epoch,
            identity: Arc::new(()),
            gate: RwLock::new(()),
            unavailable: AtomicBool::new(false),
            logging,
        })
    }

    // Changed by DR-134 (DR-70): the body moved to
    // `new_with_installs_and_logger`.
    pub fn new_with_installs(
        history: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        epoch: E,
        installations: impl IntoIterator<Item = (Vec<C>, Install<P, K>)>,
    ) -> Result<Self, RSpaceError> {
        Self::new_with_installs_and_logger(history, matcher, epoch, installations, None)
    }

    /// Added by DR-134 (DR-70): `new_with_installs` with an optional logger.
    pub fn new_with_installs_and_logger(
        history: Arc<Box<dyn HistoryRepository<C, P, A, K> + Send + Sync + 'static>>,
        matcher: Arc<Box<dyn Match<P, A, K>>>,
        epoch: E,
        installations: impl IntoIterator<Item = (Vec<C>, Install<P, K>)>,
        logger: Option<Box<dyn RSpaceLogger<C, P, A, K>>>,
    ) -> Result<Self, RSpaceError> {
        let session = Self::new_with_logger(history, matcher, epoch, logger)?;
        for (channels, install) in installations {
            session.install(channels, install)?;
        }
        Ok(session)
    }

    fn ensure_open(&self) -> Result<(), RSpaceError> {
        if self.unavailable.load(Ordering::Acquire) {
            Err(unavailable())
        } else {
            Ok(())
        }
    }

    /// Changed by DR-131 S6: the produce source of dev, `Produce::create`.
    fn produce_source(&self, channel: &C, data: &A, persist: bool) -> Result<Produce, RSpaceError> {
        self.ensure_open()?;
        Ok(Produce::create(channel, data, persist))
    }

    /// The consume source and the store keys of its channels, in channel
    /// order (D-C2c, D-S1, DR-96).
    fn consume_source(
        &self,
        channels: &[C],
        patterns: &[P],
        continuation: &K,
        persist: bool,
    ) -> Result<(Consume, Vec<StoreKey>), RSpaceError> {
        self.ensure_open()?;
        // Changed by D-C2c (D-S1, DR-96): the source also returns the keys of
        // its channels.
        // crate::rspace::hashing::native_source::consume(
        crate::rspace::hashing::native_source::consume_keys(
            channels,
            patterns,
            continuation,
            persist,
        )
    }

    pub async fn checkpoint(&self) -> Result<NativeSessionCheckpoint<C, P, A, K, E>, RSpaceError> {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        let boundary = self.epoch.begin_boundary()?;
        // Changed by D-C2c (D-S1, DR-96): the native session uses its
        // digest-keyed store.
        // let (shards, bytes) = HotStoreState::<C, P, A, K>::snapshot_layout();
        let log = self.space.event_log.lock().expect("native replay log");
        let counters = self
            .space
            .produce_counter
            .lock()
            .expect("native replay counters");
        Ok(NativeSessionCheckpoint {
            identity: Arc::clone(&self.identity),
            epoch: boundary.checkpoint(),
            // Changed by D-C2c (D-S1, DR-96): the native session uses its
            // digest-keyed store.
            // state: self.space.get_store().snapshot(),
            state: self.store.snapshot(),
            log: log.clone(),
            counters: counters.clone(),
            waiting: self
                .space
                .replay_waiting_continuations_estimate
                .load(Ordering::Relaxed),
        })
    }

    pub async fn restore(
        &self,
        checkpoint: NativeSessionCheckpoint<C, P, A, K, E>,
    ) -> Result<(), RSpaceError> {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        if !Arc::ptr_eq(&self.identity, &checkpoint.identity) {
            return Err(foreign_checkpoint());
        }
        let restore = self
            .epoch
            .begin_boundary()?
            .prepare_restore(&checkpoint.epoch)?;
        // Changed by D-C2c (D-S1, DR-96): the native session uses its
        // digest-keyed store.
        // let store = self.space.get_store();
        let mut log = self.space.event_log.lock().expect("native replay log");
        let mut counters = self
            .space
            .produce_counter
            .lock()
            .expect("native replay counters");
        let publication =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        // store.set_state(checkpoint.state);
        self.store.restore(checkpoint.state);
        *log = checkpoint.log;
        *counters = checkpoint.counters;
        self.space
            .replay_waiting_continuations_estimate
            .store(checkpoint.waiting, Ordering::Relaxed);
        restore.publish();
        publication.complete();
        Ok(())
    }

    pub async fn check_complete(&self) -> Result<(), RSpaceError> {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        self.epoch.begin_boundary()?.check_complete()
    }

    pub async fn completed_usage(&self) -> Result<u64, RSpaceError> {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        self.epoch.begin_boundary()?.completed_usage()
    }

    pub async fn completed_evidence(
        &self,
    ) -> Result<<E::Boundary as NativeReplayBoundary>::Evidence, RSpaceError> {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        let boundary = self.epoch.begin_boundary()?;
        boundary.check_complete()?;
        boundary.completed_evidence()
    }

    pub async fn export(
        &self,
    ) -> Result<NativeReplayExport<<E::Boundary as NativeReplayBoundary>::Evidence>, RSpaceError>
    {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        let boundary = self.epoch.begin_boundary()?;
        boundary.check_complete()?;
        let evidence = boundary.completed_evidence()?;
        let preparation =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        // Added by the ca-canary merge of 2026-11-25 (issue #1061): the shared
        // side of the prune guard covers the preparation, which skips nodes
        // already stored, through the commit that writes the others.
        let history = self.space.get_history_repository();
        let prune_guard = history.prune_guard();
        let _prune_write = prune_guard.enter_write();
        let prepared_result = (|| {
            // Changed by D-C2c (D-S1, DR-96): the native session uses its
            // digest-keyed store.
            // let changes =
            //     self.space
            //         .get_store()
            //         .changes_metered(&|operations, scanned, backing| {
            //             self.history_reserve(operations, scanned, backing)
            //         })?;
            // Changed by D-C3 (D-S3, DR-97): the export borrows cached values
            // and emits dirty keys only.
            // let changes = self.store.changes(&|operations, scanned, backing| {
            //     self.history_reserve(operations, scanned, backing)
            // })?;
            // let history = self.space.get_history_repository();
            // let prepared = history
            //     .prepare_native_checkpoint(changes, &|operations, scanned, backing| {
            //         self.history_reserve(operations, scanned, backing)
            //     })?;
            let dirty = self.store.dirty_entries();
            let changes = dirty.actions();
            // Changed by the ca-canary merge of 2026-11-25: the history
            // repository is taken with the prune guard above.
            // let history = self.space.get_history_repository();
            let prepared = history.prepare_native_checkpoint_borrowed(&changes)?;
            let root = prepared
                .root
                .as_ref()
                .map_or(self.root.as_slice(), |root| root.0.as_slice());
            let export_root = Blake2b256Hash::from_bytes(root.to_vec());
            // Changed by the ca-canary merge of 2026-11-25: `history` lives
            // outside the preparation.
            // Ok::<_, RSpaceError>((history, prepared, export_root))
            Ok::<_, RSpaceError>((prepared, export_root))
        })();
        preparation.complete();
        // let (history, prepared, root) = prepared_result?;
        let (prepared, root) = prepared_result?;
        let export = NativeReplayExport { root, evidence };
        let publication =
            PublicationGuard::with_invalidation(&self.unavailable, || self.epoch.invalidate());
        history.commit_native_checkpoint(prepared)?;
        self.unavailable.store(true, Ordering::Release);
        boundary.close();
        publication.complete();
        Ok(export)
    }

    pub async fn validate_produce_update(
        &self,
        original: &Produce,
        updated: &Produce,
    ) -> Result<(), RSpaceError> {
        let _shared = self.gate.read().await;
        self.ensure_open()?;
        if super::native_directive::exact_produce(original, updated) {
            Ok(())
        } else {
            Err(RSpaceError::InterpreterError(
                "native replay external output differs from recorded output".to_owned(),
            ))
        }
    }

    pub async fn close(&self) -> Result<(), RSpaceError> {
        let _exclusive = self.gate.write().await;
        self.ensure_open()?;
        let boundary = self.epoch.begin_boundary()?;
        self.unavailable.store(true, Ordering::Release);
        boundary.close();
        Ok(())
    }

    pub async fn get_data(&self, channel: &C) -> Result<Vec<Datum<A>>, RSpaceError> {
        let _shared = self.gate.read().await;
        self.ensure_open()?;
        // Changed by D-O1 (DR-108): block accounting charges inline bytes
        // once per enclosing block.
        // crate::rspace::native_backing::inspect(channel, &reserve)?;
        let hashes = [striped_locks::channel_hash(channel)];
        let _channels = self.consume_lock(&hashes).await?;
        self.ensure_open()?;
        // Changed by D-C2c (D-S1, DR-96): the store reads by the channel key.
        // self.read_data_with(channel, &reserve)
        let key = channel_key(channel)?;
        self.read_data_with(channel, key)
    }

    pub async fn get_joins(&self, channel: &C) -> Result<Vec<Vec<C>>, RSpaceError> {
        let _shared = self.gate.read().await;
        self.ensure_open()?;
        // Changed by D-O1 (DR-108): block accounting charges inline bytes
        // once per enclosing block.
        // crate::rspace::native_backing::inspect(
        //     channel,
        //     &|operations, scanned, backing| {
        //         self.history_reserve(operations, scanned, backing)
        //     },
        // )?;
        let hashes = [striped_locks::channel_hash(channel)];
        let _channels = self.consume_lock(&hashes).await?;
        self.ensure_open()?;
        // Changed by D-C2c (D-S1, DR-96): the store reads by the channel key.
        // self.read_joins(channel)
        let key = channel_key(channel)?;
        self.read_joins(channel, key)
    }

    pub async fn get_continuations(
        &self,
        channels: &[C],
    ) -> Result<Vec<WaitingContinuation<P, K>>, RSpaceError> {
        let _shared = self.gate.read().await;
        self.ensure_open()?;
        let hashes = self.channel_hashes(channels, channels.len());
        let _channels = self.consume_lock(&hashes).await?;
        self.ensure_open()?;
        // Changed by D-C2c (D-S1, DR-96): the store reads by the group keys.
        // self.read_continuations(channels)
        let keys = GroupKeys::build(channels)?;
        self.read_continuations(channels, &keys)
    }
}

#[cfg(test)]
mod tests;
