use std::collections::BTreeSet;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a).
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use async_trait::async_trait;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::errors::RSpaceError;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5).
use rspace_plus_plus::rspace::internal::Datum;
use rspace_plus_plus::rspace::trace::event::Produce;

use super::NativeRuntimeReplaySession;
use crate::rust::interpreter::accounting::authority::AuthorityByteEventKind;
use crate::rust::interpreter::accounting::byte_accounting::{
    consume_introduction_identity, produce_introduction_identity,
};
// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format F6).
use crate::rust::interpreter::accounting::rev_stack::store_meter::CellView;
// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
// step 5).
use crate::rust::interpreter::accounting::rev_stack::{CellStore, RevStackError};
use crate::rust::interpreter::accounting::RuntimeBudget;
// Changed by DR-132 (P18): the deterministic scheduler is gone (D3-A).
// use crate::rust::interpreter::deterministic_reduction::scheduled_execution;
// Changed by G3 (DR-135, S6): the replay backend maps a skipped
// introduction as play does.
// use crate::rust::interpreter::execution_space::{
//     ConsumeResult, EvaluationProgress, ExecutionBackend, ExecutionSpace, ProduceResult,
// };
use crate::rust::interpreter::execution_space::{
    refused_stores_nothing, ConsumeResult, EvaluationProgress, ExecutionBackend, ExecutionSpace,
    ProduceResult,
};

type Session = NativeRuntimeReplaySession<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

struct NativeExecution {
    session: Arc<Session>,
    budget: RuntimeBudget,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): the
/// channels of a live operation while a named `Start` may refuse it, and whether its source has the
/// named digest. The channels are copied only when the limit names a `Start`.
struct RefusedStart {
    named: Option<([u8; 32], Vec<Par>)>,
    matched: AtomicBool,
}

impl RefusedStart {
    fn new(session: &Session, channels: &[Par]) -> Self {
        Self {
            named: session
                .named_start()
                .map(|digest| (digest, channels.to_vec())),
            matched: AtomicBool::new(false),
        }
    }

    fn observe(&self, hash: &[u8]) {
        if self
            .named
            .as_ref()
            .is_some_and(|(digest, _)| digest.as_slice() == hash)
        {
            self.matched.store(true, Ordering::Relaxed);
        }
    }

    fn keep<T>(self, session: &Session, produce: bool, result: &Result<T, RSpaceError>) {
        if let (Some((_, channels)), true, Err(RSpaceError::RecordingLimitExceeded)) =
            (self.named, self.matched.load(Ordering::Relaxed), result)
        {
            session.keep_refused_start(produce, channels);
        }
    }
}

impl Session {
    pub(crate) fn execution_space(self: &Arc<Self>, budget: RuntimeBudget) -> ExecutionSpace {
        // Changed by DR-132 (P18): the native execution space runs without
        // the scheduler wrapper.
        // scheduled_execution(ExecutionSpace::new(NativeExecution {
        //     session: self.clone(),
        //     budget,
        // }))
        ExecutionSpace::new(NativeExecution {
            session: self.clone(),
            budget,
        })
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
    /// step 5): the token cells of the session's cell view, for the REV natives of a replayed
    /// evaluation and for the hold and the journal around it.
    pub(crate) fn cells(self: &Arc<Self>) -> Arc<dyn CellStore> {
        Arc::new(SessionCells(Arc::clone(self)))
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
/// step 5): the token cells of native replay, read and written through the session's cell
/// view. A read on an invalid session gives no data and a failed write leaves the session
/// invalid; the native acts on that until its next session operation fails (review finding V2).
/// A failed removal maps its error as `HotStoreCells` does.
pub(crate) struct SessionCells(Arc<Session>);

impl CellStore for SessionCells {
    fn get_data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.0.inner.cell_data(channel).unwrap_or_default()
    }

    fn put_datum(&self, channel: &Par, datum: Datum<ListParWithRandom>) {
        let _ = self.0.inner.put_cell(channel, datum);
    }

    fn remove_datum(&self, channel: &Par, index: i32) -> Result<(), RevStackError> {
        self.0
            .inner
            .remove_cell(channel, index)
            .map_err(|e| RevStackError::Store(e.to_string()))
    }
}

#[async_trait]
impl ExecutionBackend for NativeExecution {
    async fn consume(
        &self,
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
        persistent: bool,
        peeks: BTreeSet<i32>,
    ) -> Result<ConsumeResult, RSpaceError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
        // the channels of an operation that a named `Start` may refuse.
        let start = RefusedStart::new(&self.session, &channels);
        // Changed by G3 (DR-135, S6): a skipped introduction stores nothing,
        // and the run continues, as in play (R8). The result is mapped below.
        // self.session
        //     .inner
        //     .consume_with_authority(
        let result = self
            .session
            .inner
            .consume_with_authority(
                channels,
                patterns,
                continuation,
                persistent,
                peeks,
                // Changed by D-F2 (DR-118): the resolved introduction is the
                // record, so the observer can reuse the reducer's measurement.
                // |source| {
                //     self.budget
                //         .introduction_authority(
                //             consume_introduction_identity(source),
                //             AuthorityByteEventKind::ConsumeIntroduction,
                //         )
                //         .map_err(Into::into)
                // },
                |source| {
                    // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a;
                    // replay step 5a).
                    start.observe(&source.hash.0);
                    self.budget
                        .introduction(
                            consume_introduction_identity(source),
                            AuthorityByteEventKind::ConsumeIntroduction,
                        )
                        .map_err(Into::into)
                },
            )
            // Changed by G3 (DR-135, S6): the result is mapped below.
            // .await
            .await;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a).
        start.keep(&self.session, false, &result);
        // Added by G3 (DR-135, S6).
        refused_stores_nothing(result)
    }

    async fn produce(
        &self,
        channel: Par,
        data: ListParWithRandom,
        persistent: bool,
    ) -> Result<ProduceResult, RSpaceError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
        // the channel of a produce that a named `Start` may refuse.
        let start = RefusedStart::new(&self.session, std::slice::from_ref(&channel));
        // Changed by DR-114: the result is checked before it is returned.
        let result = self
            .session
            .inner
            // Changed by D-F2 (DR-118): the resolved introduction is the record,
            // so the observer can reuse the reducer's measurement.
            // .produce_with_authority(channel, data, persistent, |source| {
            //     self.budget
            //         .introduction_authority(
            //             produce_introduction_identity(source),
            //             AuthorityByteEventKind::ProduceIntroduction,
            //         )
            //         .map_err(Into::into)
            // })
            .produce_with_authority(channel, data, persistent, |source| {
                // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay
                // step 5a).
                start.observe(&source.hash.0);
                self.budget
                    .introduction(
                        produce_introduction_identity(source),
                        AuthorityByteEventKind::ProduceIntroduction,
                    )
                    .map_err(Into::into)
            })
            // Changed by G3 (DR-135, S6): a skipped introduction stores
            // nothing, and the run continues, as in play (R8).
            // .await?;
            .await;
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a).
        start.keep(&self.session, true, &result);
        let result = refused_stores_nothing(result)?;
        // Added by DR-114 (E2): a returned produce may carry a record only when
        // it fires a non-persistent call of a recorded process. Otherwise a
        // block could hand a forged record to the user's code.
        if let Some((continuation, _, produce)) = result.as_ref() {
            let recorded_call = !persistent
                && matches!(
                    continuation.continuation.tagged_cont.as_ref(),
                    Some(models::rhoapi::tagged_continuation::TaggedCont::ScalaBodyRef(body_ref))
                        if crate::rust::interpreter::system_processes::is_native_recorded_op(*body_ref)
                );
            if !produce.output_value.is_empty() && !recorded_call {
                return Err(RSpaceError::InterpreterError(
                    "native replay found a recorded output on an unrecorded call".to_string(),
                ));
            }
        }
        Ok(result)
    }

    async fn get_joins(&self, channel: Par) -> Result<Vec<Vec<Par>>, RSpaceError> {
        self.session.get_joins(&channel).await
    }

    async fn is_replay(&self) -> bool { true }

    /// Added by DR-132 (D2-B): native replay counts the tasks of each
    /// evaluation for its stall rule.
    fn evaluation_progress(&self) -> Option<Arc<dyn EvaluationProgress>> {
        Some(self.session.evaluation_progress())
    }

    async fn update_produce(
        &self,
        original: &Produce,
        updated: Produce,
    ) -> Result<(), RSpaceError> {
        self.session
            .inner
            .validate_produce_update(original, &updated)
            .await
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 24, REV natives in native replay;
    /// step 5): the REV natives of a replayed evaluation use the session's cell view.
    fn cells(&self) -> Option<Arc<dyn CellStore>> { Some(self.session.cells()) }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 item 23; step 5; recording format F6):
    /// a native-store row replays its introduction through the session and stores nothing.
    async fn observe_native_store(
        &self,
        channel: Par,
        source: ListParWithRandom,
        data: ListParWithRandom,
    ) -> Result<(), RSpaceError> {
        // Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
        // the channel of a native store that a named `Start` may refuse.
        let start = RefusedStart::new(&self.session, std::slice::from_ref(&channel));
        let result = self
            .session
            .inner
            .native_store_with_authority(channel, source, data, |source| {
                start.observe(&source.hash.0);
                self.budget
                    .introduction(
                        produce_introduction_identity(source),
                        AuthorityByteEventKind::ProduceIntroduction,
                    )
                    .map_err(Into::into)
            })
            .await;
        start.keep(&self.session, true, &result);
        result
    }

    /// Added by the ca-canary merge of 2026-11-28 (DR-140 item 9; step 6, part 2 item 5; S3, S4;
    /// request R7 of S6): a deferral row replays its introduction (the precharge) through the
    /// session in the firing that the COMM attempt `firing` opened, and stores nothing.
    async fn observe_deferred_operation(
        &self,
        operation: crate::rust::interpreter::execution_space::DeferredRhoOperation,
        firing: Option<usize>,
    ) -> Result<Option<usize>, RSpaceError> {
        use rspace_plus_plus::rspace::rspace_interface::RSpaceOperationSource;
        let Some(firing) = firing else {
            return Err(RSpaceError::BugFoundError(
                "a replayed deferral has no firing scope id".to_owned(),
            ));
        };
        self.session
            .inner
            .defer_with_authority(operation, firing, |source| {
                let (identity, kind) = match source {
                    RSpaceOperationSource::Produce(source) => (
                        produce_introduction_identity(source),
                        AuthorityByteEventKind::ProduceIntroduction,
                    ),
                    RSpaceOperationSource::Consume(source) => (
                        consume_introduction_identity(source),
                        AuthorityByteEventKind::ConsumeIntroduction,
                    ),
                };
                self.budget.introduction(identity, kind).map_err(Into::into)
            })
            .await
            .map(Some)
    }

    /// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
    /// F6): the pre-state of native replay is the history at the session's root (F9).
    fn pre_state_cells(&self) -> Option<Arc<dyn CellView>> {
        Some(Arc::new(SessionPreState(Arc::clone(&self.session))))
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 items 18 and 23; step 5; recording format
/// F6): the pre-state of native replay, read from history at the session's root. A read error gives
/// no data and leaves the session invalid, as `SessionCells` does (review finding V2).
pub(crate) struct SessionPreState(Arc<Session>);

impl CellView for SessionPreState {
    fn data(&self, channel: &Par) -> Vec<Datum<ListParWithRandom>> {
        self.0.inner.history_data(channel).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests;
