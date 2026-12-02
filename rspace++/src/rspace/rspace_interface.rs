// See rspace/src/main/scala/coop/rchain/rspace/ISpace.scala

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::checkpoint::Checkpoint;
use super::errors::RSpaceError;
use super::gc_roots::GcRootRegistry;
use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::hot_store::HotStore;
use super::internal::{Datum, ProduceCandidate, Row, WaitingContinuation};
use super::operation_context::OperationOrder;
use super::trace::Log;
use super::trace::event::{COMM, Consume, Produce};
use crate::rspace::checkpoint::SoftCheckpoint;

#[derive(Serialize, Deserialize, Debug, Clone, Eq, PartialEq, Hash)]
pub struct RSpaceResult<C, A> {
    pub channel: C,
    pub matched_datum: A,
    pub removed_datum: A,
    pub persistent: bool,
}

// NOTE: On Scala side, they are defaulting "peek" to false
#[derive(Debug, Clone, Serialize, Deserialize, Hash, Eq, PartialEq)]
pub struct ContResult<C, P, K> {
    pub continuation: K,
    pub persistent: bool,
    pub channels: Vec<C>,
    pub patterns: Vec<P>,
    pub peek: bool,
}

pub type MaybeProduceCandidate<C, P, A, K> = Option<ProduceCandidate<C, P, A, K>>;
pub type MaybeConsumeResult<C, P, A, K> = Option<(ContResult<C, P, K>, Vec<RSpaceResult<C, A>>)>;
pub type MaybeProduceResult<C, P, A, K> =
    Option<(ContResult<C, P, K>, Vec<RSpaceResult<C, A>>, Produce)>;

#[derive(Clone, Copy, Debug)]
pub enum RSpaceOperationSource<'a> {
    Produce(&'a Produce),
    Consume(&'a Consume),
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2
/// item 5; S3): an operation that the reducer defers inside a firing. Its
/// deferral row charges its introduction at once; the operation itself runs
/// after the firing ends.
#[derive(Clone, Debug)]
pub enum DeferredOperation<C, P, A, K> {
    Produce {
        channel: C,
        data: A,
        persistent: bool,
    },
    Consume {
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persistent: bool,
        peeks: BTreeSet<i32>,
    },
}

/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2
/// item 5; S3): the deferral row of `source` in play. The row starts with no
/// footprint, no predecessors and no channel lock; `introduction` runs under
/// the row's name; the operation finishes as every observed operation does, and
/// the row completes `Deferred { firing }` when the introduction is
/// granted, else `Rejected`. `Ok(Some(d))`: `d` is the journal index of the
/// row. `Ok(None)`: no journal is recorded. The error of a refused introduction
/// is returned unchanged.
pub fn observe_deferral<C, P, A, K>(
    observer: &dyn RSpaceAccountingObserver<C, P, A, K>,
    source: RSpaceOperationSource<'_>,
    firing: Option<usize>,
    introduction: impl FnOnce() -> Result<(), RSpaceError>,
) -> Result<Option<usize>, RSpaceError> {
    let (name, row) = match observer.observe_deferred_start(source)? {
        Some((name, row)) => (Some(name), Some(row)),
        None => (None, None),
    };
    crate::rspace::operation_context::named(name, || {
        let result = introduction();
        observer.observe_operation_finish(source, match (&result, firing) {
            (Ok(()), Some(firing)) => RSpaceOperationCompletion::Deferred { firing },
            _ => RSpaceOperationCompletion::Rejected,
        });
        match (result, row, firing) {
            (Err(error), _, _) => Err(error),
            (Ok(()), Some(_), None) => {
                Err(RSpaceError::BugFoundError("a deferral row has no firing scope id".to_owned()))
            }
            (Ok(()), row, _) => Ok(row),
        }
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RSpaceOperationCompletion {
    Stored,
    Matched,
    Rejected,
    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23;
    /// step 5; recording format F6): a granted introduction of a native cell
    /// datum. The row has no COMM, logs no event and stores nothing.
    NativeStored,
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4): the
    /// deferral row of an operation that a firing deferred. Its
    /// introduction (the precharge) is granted, it has no COMM and stores
    /// nothing, and `firing` is the index of the COMM attempt that
    /// opened the firing (journal V4 completion 4).
    Deferred {
        firing: usize,
    },
}

#[derive(Clone, Debug)]
pub enum ReplayOperationDirective {
    Store,
    RejectedIntroduction,
    AcceptedComm(std::sync::Arc<COMM>),
    RejectedComm(std::sync::Arc<COMM>),
}

impl RSpaceOperationCompletion {
    pub fn from_result<T>(result: &Result<Option<T>, RSpaceError>) -> Self {
        match result {
            Ok(Some(_)) => Self::Matched,
            Ok(None) => Self::Stored,
            Err(_) => Self::Rejected,
        }
    }
}

pub trait RSpaceAccountingObserver<C, P, A, K>: Send + Sync {
    fn replay_operation_directive(
        &self,
        _source: RSpaceOperationSource<'_>,
    ) -> Result<Option<ReplayOperationDirective>, RSpaceError> {
        Ok(None)
    }

    // Changed by DR-132: the start hook returns the name of the recorded
    // operation, and RSpace runs the rest of the locked operation under it.
    // Racing evaluation sets no outer name.
    // ) -> Result<(), RSpaceError> {
    //     Ok(())
    // }
    fn observe_operation_start(
        &self,
        _source: RSpaceOperationSource<'_>,
        _channels: &[C],
        _joins: &[Vec<C>],
    ) -> Result<Option<OperationOrder>, RSpaceError> {
        Ok(None)
    }

    fn observe_operation_finish(
        &self,
        _source: RSpaceOperationSource<'_>,
        _completion: RSpaceOperationCompletion,
    ) {
    }
    /// Added by the ca-canary merge of 2026-11-25 (DR-140; step 6; S3, S4):
    /// starts the deferral row of `source`, an operation that the running
    /// firing defers. The row has no footprint, no predecessors and no
    /// channel lock. The result is the name of the row and its journal
    /// index. The caller observes the introduction (the precharge) under the
    /// name and finishes the row with `Deferred { firing }` when the
    /// introduction is granted, or `Rejected`.
    fn observe_deferred_start(
        &self,
        _source: RSpaceOperationSource<'_>,
    ) -> Result<Option<(OperationOrder, usize)>, RSpaceError> {
        Ok(None)
    }

    fn observe_produce(
        &self,
        source: &Produce,
        channel: &C,
        data: &A,
        persistent: bool,
    ) -> Result<(), RSpaceError>;

    fn observe_consume(
        &self,
        source: &Consume,
        channels: &[C],
        patterns: &[P],
        continuation: &K,
        persistent: bool,
        peeks: &BTreeSet<i32>,
    ) -> Result<(), RSpaceError>;

    fn observe_comm(
        &self,
        comm: &COMM,
        continuation: &K,
        continuation_persistent: bool,
        data: &[(&A, bool)],
    ) -> Result<(), RSpaceError>;

    /// Added by G3 (DR-135, S5): whether the observer checks owners in the
    /// running operation (R5, R6). Without owner funding it is false, and
    /// RSpace matches as on dev.
    fn owner_checks_active(&self) -> bool { false }

    /// Added by G3 (DR-135, S5): whether a continuation may take `datum` as
    /// one item of a match, before the other items are known (R5). A false
    /// result makes the datum a miss of its pattern.
    fn admit_item(
        &self,
        _continuation: &K,
        _continuation_persistent: bool,
        _channel_count: usize,
        _datum: &A,
        _datum_persistent: bool,
    ) -> Result<bool, RSpaceError> {
        Ok(true)
    }

    /// Added by G3 (DR-135, S5): `observe_comm` with the channel and the
    /// stored value of each datum (R9). The default observes the COMM as
    /// `observe_comm` does.
    fn observe_comm_participants(
        &self,
        comm: &COMM,
        continuation: &K,
        continuation_persistent: bool,
        participants: &[CommParticipant<'_, C, A>],
    ) -> Result<(), RSpaceError> {
        let mut data = Vec::with_capacity(participants.len());
        data.extend(
            participants
                .iter()
                .map(|participant| (participant.matched, participant.persistent)),
        );
        self.observe_comm(comm, continuation, continuation_persistent, &data)
    }
}

/// Added by G3 (DR-135, S5): one datum of a COMM: its channel, the value that
/// the continuation binds, the value that the store held, and whether the
/// datum is persistent. A peek restores the stored value (R9).
pub struct CommParticipant<'a, C, A> {
    pub channel: &'a C,
    pub matched: &'a A,
    pub stored: &'a A,
    pub persistent: bool,
}

/// Added by DR-132: the accounting observer of a locked operation and the
/// name of its recorded row. The rest of the operation runs under the name.
pub type AccountingStart<C, P, A, K> =
    (Option<std::sync::Arc<dyn RSpaceAccountingObserver<C, P, A, K>>>, Option<OperationOrder>);

/** The interface for RSpace
 *
 * @tparam C a type representing a channel
 * @tparam P a type representing a pattern
 * @tparam A a type representing an arbitrary piece of data and match result
 * @tparam K a type representing a continuation
 *
 * The traits 'Tuplespace' and 'IReplayRSpace' have been combined into this
 * trait
 *
 */
#[async_trait]
pub trait ISpace<
    C: Eq + std::hash::Hash + Send + Sync,
    P: Clone + Send + Sync,
    A: Clone + Send + Sync,
    K: Clone + Send + Sync,
>: Send + Sync
{
    fn set_accounting_observer(
        &self,
        observer: Option<std::sync::Arc<dyn RSpaceAccountingObserver<C, P, A, K>>>,
    );

    /** Creates a checkpoint.
     *
     * @return A [[Checkpoint]]
     */
    async fn create_checkpoint(&self) -> Result<Checkpoint, RSpaceError>;

    async fn get_data(&self, channel: &C) -> Vec<Datum<A>>;

    fn hot_store(&self) -> Option<std::sync::Arc<Box<dyn HotStore<C, P, A, K>>>>
    where C: Clone {
        None
    }

    /// Reads `channel` as it was at `checkpoint`, without reverting to it.
    async fn get_data_at(
        &self,
        checkpoint: &SoftCheckpoint<C, P, A, K>,
        channel: &C,
    ) -> Vec<Datum<A>>;

    async fn get_waiting_continuations(&self, channels: Vec<C>) -> Vec<WaitingContinuation<P, K>>;

    async fn get_joins(&self, channel: C) -> Vec<Vec<C>>;

    async fn remove_all_data(&self, channel: &C) -> Result<(), RSpaceError>;

    async fn remove_data_at(&self, channel: &C, index: i32) -> Result<(), RSpaceError>;

    async fn remove_data_at_recorded(
        &self,
        channel: &C,
        index: i32,
        operation_id: &[u8],
    ) -> Result<(), RSpaceError>;

    async fn remove_all_continuations(&self, channels: Vec<C>) -> Result<(), RSpaceError>;

    /** Clears the store.  Does not affect the history trie.
     */
    async fn clear(&self) -> Result<(), RSpaceError>;

    /// Delete every hot-store entry keyed on a channel in
    /// `trapped_channels`:
    ///
    /// - single-channel data rows keyed on a trapped channel are drained;
    /// - continuations whose channel list contains any trapped channel are
    ///   drained, and their sibling join registrations on every channel in the
    ///   list are pruned;
    /// - join index entries keyed on a trapped channel are pruned.
    ///
    /// Default is a no-op. `RSpace` and `ReplayRSpace` override with the
    /// real sweep. Deletions flow through the normal hot-store delete path
    /// and land in the radix trie on the next `create_checkpoint`.
    async fn sweep_channels(&self, _trapped_channels: Vec<C>) -> Result<(), RSpaceError>
    where C: 'async_trait {
        Ok(())
    }

    /// Return the GC root registry for this space. Pinning a key here causes
    /// `sweep_channels` to skip any trapped channel whose extracted key is
    /// pinned. Default returns a fresh empty registry (never pins anything),
    /// which matches the no-op default `sweep_channels`. `RSpace` and
    /// `ReplayRSpace` override to return the space's owned registry.
    fn gc_roots(&self) -> Arc<GcRootRegistry> { GcRootRegistry::new() }

    /// Return current history root hash without creating a checkpoint.
    async fn get_root(&self) -> Blake2b256Hash;

    /** Resets the store to the given root.
     *
     * @param root A BLAKE2b256 Hash representing the checkpoint
     */
    async fn reset(&self, root: &Blake2b256Hash) -> Result<(), RSpaceError>;

    async fn consume_result(
        &self,
        channel: Vec<C>,
        pattern: Vec<P>,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError>;

    // TODO: this should not be exposed - OLD
    async fn to_map(&self) -> HashMap<Vec<C>, Row<P, A, K>>;

    /**
    Allows to create a "soft" checkpoint which doesn't persist the checkpointed data into history.
    This operation is significantly faster than {@link #createCheckpoint()} because the computationally
    expensive operation of creating the history trie is avoided.
    */
    async fn create_soft_checkpoint(&self) -> SoftCheckpoint<C, P, A, K>;

    /// Drain and return the in-memory event log without cloning the hot-store
    /// snapshot. This is a lightweight alternative when only logs are
    /// needed.
    async fn take_event_log(&self) -> Log;

    /**
    Reverts the ISpace to the state checkpointed using {@link #createSoftCheckpoint()}
    */
    async fn revert_to_soft_checkpoint(
        &self,
        checkpoint: SoftCheckpoint<C, P, A, K>,
    ) -> Result<(), RSpaceError>;

    /* TUPLESPACE */

    /** Searches the store for data matching all the given patterns at the
     * given channels.
     *
     * If no match is found, then the continuation and patterns are put in
     * the store at the given channels.
     *
     * If a match is found, then the continuation is returned along with the
     * matching data.
     *
     * Matching data stored with the `persist` flag set to `true` will not
     * be removed when it is retrieved. See below for more information
     * about using the `persist` flag.
     *
     * '''NOTE''':
     *
     * A call to [[consume]] that is made with the persist flag set to
     * `true` only persists when there is no matching data.
     *
     * This means that in order to make a continuation "stick" in the store,
     * the user will have to continue to call [[consume]] until a `None`
     * is received.
     *
     * @param channels A Seq of channels on which to search for matching
     * data @param patterns A Seq of patterns with which to search for
     * matching data @param continuation A continuation
     * @param persist Whether or not to attempt to persist the data
     */
    async fn consume(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
        persist: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<MaybeConsumeResult<C, P, A, K>, RSpaceError>;

    /** Searches the store for a continuation that has patterns that match
     * the given data at the given channel.
     *
     * If no match is found, then the data is put in the store at the given
     * channel.
     *
     * If a match is found, then the continuation is returned along with the
     * matching data.
     *
     * Matching data or continuations stored with the `persist` flag set to
     * `true` will not be removed when they are retrieved. See below for
     * more information about using the `persist` flag.
     *
     * '''NOTE''':
     *
     * A call to [[produce]] that is made with the persist flag set to
     * `true` only persists when there are no matching continuations.
     *
     * This means that in order to make a piece of data "stick" in the
     * store, the user will have to continue to call [[produce]] until a
     * `None` is received.
     *
     * @param channel A channel on which to search for matching
     * continuations and/or store data @param data A piece of data
     * @param persist Whether or not to attempt to persist the data
     */
    async fn produce(
        &self,
        channel: C,
        data: A,
        persist: bool,
    ) -> Result<MaybeProduceResult<C, P, A, K>, RSpaceError>;

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23;
    /// step 5; recording format F6): observes the introduction of a native cell
    /// datum `data` on `channel` under the channel's lock, with the hooks of a
    /// produce: the start of an operation whose source is the non-persistent
    /// produce of `source` on `channel`, the produce observation of `data`,
    /// and the finish (`NativeStored`, or `Rejected` on an error). It stores
    /// nothing, matches nothing and logs no event.
    async fn observe_native_store(
        &self,
        _channel: C,
        _source: A,
        _data: A,
    ) -> Result<(), RSpaceError>
    where
        C: 'async_trait,
        A: 'async_trait,
    {
        Err(RSpaceError::BugFoundError(
            "observe_native_store is unsupported on this space".to_owned(),
        ))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part
    /// 2 item 5; S3): writes the deferral row of `operation`, which the
    /// reducer defers inside the firing that the COMM attempt `firing`
    /// opened (`observe_deferral`). It stores nothing, matches nothing and
    /// logs no event.
    async fn observe_deferred_operation(
        &self,
        _operation: DeferredOperation<C, P, A, K>,
        _firing: Option<usize>,
    ) -> Result<Option<usize>, RSpaceError>
    where
        C: 'async_trait,
        P: 'async_trait,
        A: 'async_trait,
        K: 'async_trait,
    {
        Err(RSpaceError::BugFoundError(
            "observe_deferred_operation is unsupported on this space".to_owned(),
        ))
    }

    async fn install(
        &self,
        channels: Vec<C>,
        patterns: Vec<P>,
        continuation: K,
    ) -> Result<Option<(K, Vec<A>)>, RSpaceError>;

    /* REPLAY */

    async fn rig_and_reset(&self, start_root: Blake2b256Hash, log: Log) -> Result<(), RSpaceError>;

    async fn rig(&self, log: Log) -> Result<(), RSpaceError>;

    async fn check_replay_data(&self) -> Result<(), RSpaceError>;

    async fn is_replay(&self) -> bool;

    async fn update_produce(&self, produce: Produce) -> ();

    /// Mark the reporting phase that the next flushed segment belongs to
    async fn set_report_phase(&self, _phase: super::reporting_rspace::ReportPhase) {}
}
