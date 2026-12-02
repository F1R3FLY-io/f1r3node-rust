use std::collections::BTreeSet;
use std::ops::Deref;
use std::sync::Arc;

use async_trait::async_trait;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hot_store::HotStore;
// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 5).
use rspace_plus_plus::rspace::rspace_interface::DeferredOperation;
use rspace_plus_plus::rspace::rspace_interface::{MaybeConsumeResult, MaybeProduceResult};
use rspace_plus_plus::rspace::trace::event::Produce;

// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6).
use super::accounting::rev_stack::store_meter::{CellView, HotStorePreState};
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5).
use super::accounting::rev_stack::{CellStore, HotStoreCells};
use super::rho_runtime::RhoISpace;

pub type ConsumeResult =
    MaybeConsumeResult<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
pub type ProduceResult =
    MaybeProduceResult<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
/// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 5): an operation
/// that the reducer defers inside a firing scope.
pub type DeferredRhoOperation =
    DeferredOperation<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

#[async_trait]
pub trait ExecutionBackend: Send + Sync {
    async fn consume(
        &self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persistent: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<ConsumeResult, RSpaceError>;

    async fn produce(
        &self,
        channel: Par,
        data: ListParWithRandom,
        persistent: bool,
    ) -> Result<ProduceResult, RSpaceError>;

    async fn get_joins(&self, channel: Par) -> Result<Vec<Vec<Par>>, RSpaceError>;
    async fn is_replay(&self) -> bool;
    async fn update_produce(&self, original: &Produce, updated: Produce)
        -> Result<(), RSpaceError>;

    /// Added by DR-132 (D2-B): the evaluation progress of native replay. No
    /// other backend counts the tasks of an evaluation.
    fn evaluation_progress(&self) -> Option<Arc<dyn EvaluationProgress>> { None }

    fn hot_store(
        &self,
    ) -> Option<Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>>
    {
        None
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
    /// step 5): the native token cells. The default wraps `hot_store()`, as each caller did, so
    /// play is unchanged.
    fn cells(&self) -> Option<Arc<dyn CellStore>> {
        self.hot_store()
            .map(|store| Arc::new(HotStoreCells(store)) as Arc<dyn CellStore>)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
    /// F6): the introduction of the native cell datum `data` on `channel`, whose identity is the
    /// produce of `source`. It stores nothing and logs no event. The default refuses.
    async fn observe_native_store(
        &self,
        _channel: Par,
        _source: ListParWithRandom,
        _data: ListParWithRandom,
    ) -> Result<(), RSpaceError> {
        Err(RSpaceError::BugFoundError(
            "observe_native_store is unsupported on this space".to_owned(),
        ))
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
    /// F6): the pre-state that the charge of a journal-closed native move reads (F9). The default
    /// reads the history of `hot_store()` at the root of its last reset.
    fn pre_state_cells(&self) -> Option<Arc<dyn CellView>> {
        self.hot_store()
            .map(|store| Arc::new(HotStorePreState::new(store)) as Arc<dyn CellView>)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 5; S3):
    /// charges the introduction of `operation`, which the reducer defers inside the firing that
    /// the COMM attempt `firing` opened, through its deferral row. `Ok(Some(d))`: the deferral row
    /// `d` holds the granted charge, and the later run of the operation names it. `Ok(None)`: the
    /// run records no journal, so no deferral row exists. The error of a refused introduction is
    /// returned unchanged, and the operation is not deferred.
    async fn observe_deferred_operation(
        &self,
        _operation: DeferredRhoOperation,
        _firing: Option<usize>,
    ) -> Result<Option<usize>, RSpaceError> {
        Err(RSpaceError::BugFoundError(
            "observe_deferred_operation is unsupported on this space".to_owned(),
        ))
    }
}

/// Added by DR-132 (D2-B): the live tasks of one evaluation, which native
/// replay counts for its stall rule (`trace/replay/progress.rs`).
pub trait EvaluationProgress: Send + Sync {
    /// Starts an evaluation with the root as its one live task.
    fn begin(&self) -> Result<(), RSpaceError>;
    /// Counts a task before its spawn.
    fn enter(&self);
    /// A counted task ended. When every remaining live task waits on a
    /// recorded operation, replay declares the stall.
    fn finish(&self);
    /// The evaluation is cancelled, so no later finish declares a stall.
    fn close(&self);
    /// The identity of the replay. A waiter compares it with the progress
    /// of its task's evaluation.
    fn identity(&self) -> usize;
}

#[derive(Clone)]
pub struct ExecutionSpace(Arc<dyn ExecutionBackend>);

impl ExecutionSpace {
    pub fn new(backend: impl ExecutionBackend + 'static) -> Self { Self(Arc::new(backend)) }
}

impl Deref for ExecutionSpace {
    type Target = dyn ExecutionBackend;

    fn deref(&self) -> &Self::Target { self.0.as_ref() }
}

impl From<RhoISpace> for ExecutionSpace {
    fn from(space: RhoISpace) -> Self { Self::new(LegacyExecution(space)) }
}

struct LegacyExecution(RhoISpace);

/// Added by G3 (DR-135, S4): RSpace refuses an introduction whose owner
/// cannot pay with `RSpaceError::IntroductionRefused`, after it recorded the
/// refusal and stored nothing (R8). The reducer sees an operation that
/// stored nothing. Only a run with owner funding refuses an introduction.
// Changed by G3 (DR-135, S6): the replay backend maps a skipped
// introduction with this function too.
// fn refused_stores_nothing<T>(
pub(crate) fn refused_stores_nothing<T>(
    result: Result<Option<T>, RSpaceError>,
) -> Result<Option<T>, RSpaceError> {
    match result {
        Err(RSpaceError::IntroductionRefused) => Ok(None),
        other => other,
    }
}

#[async_trait]
impl ExecutionBackend for LegacyExecution {
    async fn consume(
        &self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persistent: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<ConsumeResult, RSpaceError> {
        // Changed by G3 (DR-135, S4): an introduction that its owner cannot
        // pay stores nothing, and the run continues (R8).
        // self.0
        //     .consume(channels, patterns, continuation, persistent, peeks)
        //     .await
        refused_stores_nothing(
            self.0
                .consume(channels, patterns, continuation, persistent, peeks)
                .await,
        )
    }

    async fn produce(
        &self,
        channel: Par,
        data: ListParWithRandom,
        persistent: bool,
    ) -> Result<ProduceResult, RSpaceError> {
        // Changed by G3 (DR-135, S4): an introduction that its owner cannot
        // pay stores nothing, and the run continues (R8).
        // self.0.produce(channel, data, persistent).await
        refused_stores_nothing(self.0.produce(channel, data, persistent).await)
    }

    async fn get_joins(&self, channel: Par) -> Result<Vec<Vec<Par>>, RSpaceError> {
        Ok(self.0.get_joins(channel).await)
    }

    async fn is_replay(&self) -> bool { self.0.is_replay().await }

    async fn update_produce(&self, _: &Produce, updated: Produce) -> Result<(), RSpaceError> {
        self.0.update_produce(updated).await;
        Ok(())
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
    /// F6).
    async fn observe_native_store(
        &self,
        channel: Par,
        source: ListParWithRandom,
        data: ListParWithRandom,
    ) -> Result<(), RSpaceError> {
        self.0.observe_native_store(channel, source, data).await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-140 item 9; step 6, part 2 item 5; S3).
    async fn observe_deferred_operation(
        &self,
        operation: DeferredRhoOperation,
        firing: Option<usize>,
    ) -> Result<Option<usize>, RSpaceError> {
        self.0.observe_deferred_operation(operation, firing).await
    }

    fn hot_store(
        &self,
    ) -> Option<Arc<Box<dyn HotStore<Par, BindPattern, ListParWithRandom, TaggedContinuation>>>>
    {
        self.0.hot_store()
    }
}
