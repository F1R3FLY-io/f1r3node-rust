//! Added by decision 102 (plan v4 C5): the support that the unit tests of the native spaces
//! share. [`ScriptedReplay`] answers as rigged replay from a script over a transaction of play.
//! So a unit test stages the picks of replay (rules CR-4, CR-7 and R5 of the replay design) and
//! the record end (rules CR-6 and R3) in a play store, and the commit of play applies the
//! staging. The tests of the generic space (plan v4 C4) and of each discipline (plan v4 C5) use
//! it.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use async_trait::async_trait;
use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{BindPattern, ListParWithRandom, Par, ParWithRandom, TaggedContinuation};
use rspace_plus_plus::rspace::space_store_handle::{
    OpSource, RSpaceOperationSource, SpaceConsume, SpaceMode, SpaceOpCharges, SpaceProduce,
    SpaceTxn, SpaceTxnError, StagedComm, StagedOp, TxnHold,
};
use rspace_plus_plus::rspace::trace::event::{Consume, Produce, COMM};

use super::agent::{ParSpaceReceipt, ParSpaceTxn};
use super::generic::{ParDatum, ParWaiter};

/// Added by decision 102 (plan v4 C5.3): the operation of a per-source row of a scripted
/// replay.
pub(crate) enum ScriptedSource {
    Produce(Produce),
    Consume(Consume),
}

impl ScriptedSource {
    /// True when `source` is the operation of the row.
    fn is(&self, source: RSpaceOperationSource<'_>) -> bool {
        match (self, source) {
            (ScriptedSource::Produce(row), RSpaceOperationSource::Produce(produce)) => {
                row == produce
            }
            (ScriptedSource::Consume(row), RSpaceOperationSource::Consume(consume)) => {
                row == consume
            }
            (ScriptedSource::Produce(_), RSpaceOperationSource::Consume(_)) => false,
            (ScriptedSource::Consume(_), RSpaceOperationSource::Produce(_)) => false,
        }
    }
}

/// Added by decision 102 (plan v4 C5.3): a per-source row of a scripted replay: the recorded
/// COMMs `comms` of the operation `source`.
pub(crate) struct ScriptedRow {
    pub(crate) source: ScriptedSource,
    pub(crate) comms: Option<Vec<COMM>>,
}

/// A transaction of play that answers as rigged replay from a script. Its mode is
/// `SpaceMode::Replay`. `recorded_comms` gives the `comms` of the first row of `rows` whose
/// source is the source of the call, and `comms` for every other source. After `stages` stage
/// calls, each stage call fails with `RecordEnded` (rule CR-6). `play_order` fails as in rigged
/// replay. Every other call goes to the play transaction `inner`, so the staged view, the
/// admission of a record, CHECK-READY and the commit are those of play.
pub(crate) struct ScriptedReplay {
    pub(crate) inner: ParSpaceTxn,
    pub(crate) comms: Option<Vec<COMM>>,
    pub(crate) stages: Option<usize>,
    /// Added by decision 102 (plan v4 C5.3): the per-source rows.
    pub(crate) rows: Vec<ScriptedRow>,
}

impl ScriptedReplay {
    /// The script of one stage call: `RecordEnded` after the record ended.
    fn stage_call(&mut self) -> Result<(), SpaceTxnError> {
        match self.stages.as_mut() {
            Some(0) => Err(SpaceTxnError::RecordEnded),
            Some(left) => {
                *left -= 1;
                Ok(())
            }
            None => Ok(()),
        }
    }
}

#[async_trait]
impl SpaceTxn<Par, BindPattern, ListParWithRandom, TaggedContinuation> for ScriptedReplay {
    fn mode(&self) -> SpaceMode { SpaceMode::Replay }

    fn data(&mut self, channel: &Par) -> Result<&[Arc<ParDatum>], SpaceTxnError> {
        self.inner.data(channel)
    }

    fn continuations(&mut self, channels: &[Par]) -> Result<&[Arc<ParWaiter>], SpaceTxnError> {
        self.inner.continuations(channels)
    }

    fn joins(&mut self, channel: &Par) -> Result<&[Vec<Par>], SpaceTxnError> {
        self.inner.joins(channel)
    }

    fn produce_counters(
        &mut self,
        produces: &[Produce],
    ) -> Result<BTreeMap<Produce, i32>, SpaceTxnError> {
        self.inner.produce_counters(produces)
    }

    fn recorded_comms(&mut self, source: RSpaceOperationSource<'_>) -> Option<Vec<COMM>> {
        match self.rows.iter().find(|row| row.source.is(source)) {
            Some(row) => row.comms.clone(),
            None => self.comms.clone(),
        }
    }

    fn admits(
        &mut self,
        comm: &COMM,
        datum: &ParDatum,
        incoming: bool,
    ) -> Result<bool, SpaceTxnError> {
        self.inner.admits(comm, datum, incoming)
    }

    fn produce(
        &mut self,
        op: SpaceProduce<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    ) -> Result<StagedOp, SpaceTxnError> {
        self.stage_call()?;
        self.inner.produce(op)
    }

    fn consume(
        &mut self,
        op: SpaceConsume<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    ) -> Result<StagedOp, SpaceTxnError> {
        self.stage_call()?;
        self.inner.consume(op)
    }

    async fn lock_phase_b(&mut self, scope_keys: &[Par]) -> Result<(), SpaceTxnError> {
        self.inner.lock_phase_b(scope_keys).await
    }

    fn set_footprint_key(&mut self, key: Par) -> Result<(), SpaceTxnError> {
        self.inner.set_footprint_key(key)
    }

    fn declare_own(&mut self, source: OpSource, config: &Par) -> Result<(), SpaceTxnError> {
        self.inner.declare_own(source, config)
    }

    fn check_ready(&mut self, anchor: Option<&Consume>) -> Result<(), SpaceTxnError> {
        self.inner.check_ready(anchor)
    }

    fn play_order(&mut self, order: Vec<usize>) -> Result<Vec<usize>, SpaceTxnError> {
        let _ = order;
        Err(SpaceTxnError::InvalidOperation(
            "only play orders the candidates of a pick",
        ))
    }

    fn set_charges(
        &mut self,
        charges: Box<dyn SpaceOpCharges<Par, BindPattern, ListParWithRandom, TaggedContinuation>>,
    ) {
        self.inner.set_charges(charges)
    }

    fn staged_comms(&self) -> Vec<StagedComm<'_, ListParWithRandom, TaggedContinuation>> {
        self.inner.staged_comms()
    }

    fn discard_staged(&mut self) -> Result<(), SpaceTxnError> { self.inner.discard_staged() }

    fn mark_leading_anchor(&mut self) { self.inner.mark_leading_anchor() }

    async fn commit(&mut self) -> Result<ParSpaceReceipt, SpaceTxnError> {
        self.inner.commit().await
    }

    async fn commit_holding(&mut self) -> Result<(ParSpaceReceipt, TxnHold), SpaceTxnError> {
        self.inner.commit_holding().await
    }
}

/// A scripted replay over the play transaction `inner` that names `comms` for every source,
/// with no record end.
pub(crate) fn replaying(inner: ParSpaceTxn, comms: Option<Vec<COMM>>) -> ParSpaceTxn {
    Box::new(ScriptedReplay {
        inner,
        comms,
        stages: None,
        // Added by decision 102 (plan v4 C5.3): no per-source rows.
        rows: Vec::new(),
    })
}

/// Added by decision 102 (plan v4 C5.3) and decision 124 (L1): a scripted replay over the play
/// transaction `inner` that answers from the per-source rows `rows`, names nothing for every
/// other source, and has no record end.
pub(crate) fn replaying_rows(inner: ParSpaceTxn, rows: Vec<ScriptedRow>) -> ParSpaceTxn {
    Box::new(ScriptedReplay {
        inner,
        comms: None,
        stages: None,
        rows,
    })
}

/// A recorded COMM of the consume `consume` that binds the produces `produces`.
pub(crate) fn recorded(consume: Consume, produces: Vec<Produce>) -> COMM {
    COMM {
        consume,
        produces,
        peeks: BTreeSet::new(),
        times_repeated: BTreeMap::new(),
    }
}

/// The handle continuation of a creation in a unit test. It has a body, as the continuation
/// of the factory has. The charges of a consume take its identity from the body
/// (`consume_id_bytes` of `ca-canary`).
pub(crate) fn handle_continuation() -> TaggedContinuation {
    TaggedContinuation {
        tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
            body: Some(Par::default()),
            random_state: Blake2b512Random::create_from_bytes(b"handle").to_bytes(),
        })),
        guard: None,
        seal: None,
    }
}

/// `canonical` with `first` moved to its head.
pub(crate) fn named_first(first: usize, canonical: &[usize]) -> Vec<usize> {
    let mut order = Vec::<usize>::with_capacity(canonical.len());
    order.push(first);
    order.extend(canonical.iter().copied().filter(|index| *index != first));
    order
}
