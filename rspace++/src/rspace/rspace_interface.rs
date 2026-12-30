// See rspace/src/main/scala/coop/rchain/rspace/ISpace.scala

use std::collections::{BTreeSet, HashMap};
use std::hash::{Hash, Hasher};
use std::ops::Deref;
use std::sync::Arc;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use super::checkpoint::Checkpoint;
use super::errors::RSpaceError;
use super::gc_roots::GcRootRegistry;
use super::hashing::blake2b256_hash::Blake2b256Hash;
use super::hot_store::HotStore;
use super::internal::{Datum, ProduceCandidate, Row, WaitingContinuation};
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

/// The continuation of a COMM: taken out of the space, or shared with the
/// receive that stays there.
#[derive(Debug, Clone)]
pub enum FiredContinuation<P, K> {
    Taken(K),
    Shared(Arc<WaitingContinuation<P, K>>),
}

impl<P, K: Clone> FiredContinuation<P, K> {
    pub fn into_owned(self) -> K {
        match self {
            FiredContinuation::Taken(continuation) => continuation,
            FiredContinuation::Shared(waiting) => waiting.continuation.clone(),
        }
    }
}

impl<P, K> Deref for FiredContinuation<P, K> {
    type Target = K;

    fn deref(&self) -> &K {
        match self {
            FiredContinuation::Taken(continuation) => continuation,
            FiredContinuation::Shared(waiting) => &waiting.continuation,
        }
    }
}

impl<P, K> From<K> for FiredContinuation<P, K> {
    fn from(continuation: K) -> Self { FiredContinuation::Taken(continuation) }
}

impl<P, K: PartialEq> PartialEq for FiredContinuation<P, K> {
    fn eq(&self, other: &Self) -> bool { **self == **other }
}

impl<P, K: Eq> Eq for FiredContinuation<P, K> {}

impl<P, K: PartialEq> PartialEq<K> for FiredContinuation<P, K> {
    fn eq(&self, other: &K) -> bool { **self == *other }
}

impl<P, K: Hash> Hash for FiredContinuation<P, K> {
    fn hash<H: Hasher>(&self, state: &mut H) { (**self).hash(state) }
}

// NOTE: On Scala side, they are defaulting "peek" to false
#[derive(Debug, Clone, Hash, Eq, PartialEq)]
pub struct ContResult<C, P, K> {
    pub continuation: FiredContinuation<P, K>,
    pub persistent: bool,
    pub channels: Vec<C>,
    pub patterns: Vec<P>,
    pub peek: bool,
}

pub type MaybeProduceCandidate<C, P, A, K> = Option<ProduceCandidate<C, P, A, K>>;
pub type MaybeConsumeResult<C, P, A, K> = Option<(ContResult<C, P, K>, Vec<RSpaceResult<C, A>>)>;
/// Observer invoked synchronously on every RSpace mutation.  The
/// production observer (fileio's `host_work::ReductionCoordinator`)
/// uses `observe_*` to track per-dimension host-work usage; triage
/// has no observer wired in yet, so the trait is landed as
/// scaffolding and the default `set_accounting_observer` is a no-op.
///
/// `Send + Sync` because the ISpace is often shared across tokio
/// tasks and the observer must be callable from any of them.
pub trait RSpaceAccountingObserver<C, P, A, K>: Send + Sync {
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
}

pub type MaybeProduceResult<C, P, A, K> =
    Option<(ContResult<C, P, K>, Vec<RSpaceResult<C, A>>, Produce)>;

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
    /// Install (or clear) the per-ISpace accounting observer.  Called
    /// at runtime boot after the ReductionCoordinator mints the
    /// observer; `None` disables accounting (default, triage-mode).
    ///
    /// Default no-op so existing ISpace impls on triage don't
    /// require changes; the `RSpace` / `ReplayRSpace` /
    /// `ReportingRspace` impls will override once the production
    /// consumer lands.
    fn set_accounting_observer(
        &self,
        _observer: Option<std::sync::Arc<dyn RSpaceAccountingObserver<C, P, A, K>>>,
    ) {
    }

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

    /// Remove every datum stored on `channel`.  Default: returns
    /// `BugFoundError` — triage hasn't ported the removal path yet.
    /// Needed by `deterministic_reduction`'s hot-store compaction;
    /// implementors (RSpace / ReplayRSpace / ReportingRspace) will
    /// override once that slice lands.
    async fn remove_all_data(&self, _channel: &C) -> Result<(), RSpaceError> {
        Err(RSpaceError::BugFoundError(
            "ISpace::remove_all_data not yet ported to triage".to_string(),
        ))
    }

    /// Remove the datum at `index` on `channel`.  Default: see
    /// `remove_all_data`.
    async fn remove_data_at(&self, _channel: &C, _index: i32) -> Result<(), RSpaceError> {
        Err(RSpaceError::BugFoundError(
            "ISpace::remove_data_at not yet ported to triage".to_string(),
        ))
    }

    /// Record-oriented variant: remove the datum at `index` and
    /// log an operation with `operation_id`.  Default: see
    /// `remove_all_data`.
    async fn remove_data_at_recorded(
        &self,
        _channel: &C,
        _index: i32,
        _operation_id: &[u8],
    ) -> Result<(), RSpaceError> {
        Err(RSpaceError::BugFoundError(
            "ISpace::remove_data_at_recorded not yet ported to triage".to_string(),
        ))
    }

    /// Remove every continuation registered on `channels`.
    /// Default: see `remove_all_data`.
    async fn remove_all_continuations(&self, _channels: Vec<C>) -> Result<(), RSpaceError>
    where C: 'async_trait {
        Err(RSpaceError::BugFoundError(
            "ISpace::remove_all_continuations not yet ported to triage".to_string(),
        ))
    }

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

    /// Makes every later search on this space fail unless a charging scope
    /// pays for it. A space that does not charge searches, such as replay's,
    /// has nothing to require.
    fn require_search_charging(&self);

    /// The work of each search a deploy's term paid for in play, one entry
    /// per charge, recomputed from `term_log`, the term's events in the rigged
    /// log, from `pre_state`, the state the term started from. Replay only.
    async fn search_work(
        &self,
        pre_state: &SoftCheckpoint<C, P, A, K>,
        term_log: std::ops::Range<usize>,
    ) -> Result<Vec<crate::rspace::search_charge::SearchWork>, RSpaceError>;

    async fn is_replay(&self) -> bool;

    async fn update_produce(&self, produce: Produce) -> ();

    /// Mark the reporting phase that the next flushed segment belongs to
    async fn set_report_phase(&self, _phase: super::reporting_rspace::ReportPhase) {}
}
