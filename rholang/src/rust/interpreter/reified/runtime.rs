//! The Reified RSpaces runtime of a reducer (P4 design C.5, I-13).
//!
//! `create_runtime` makes a `Host` runtime over the concrete space before `create_rho_env`, with
//! the cost manager of the reducer (cost mapping C1.9). The concrete space is a play, replay or
//! reporting space, so the runtime runs spaces in each mode. `DebruijnInterpreter::new` makes a
//! `Detached` runtime, in which every space operation fails closed. Host clones share all
//! state, so the handle sees the store that the reducer sees. The runtime holds no cache.
//!
//! Changed by decision 98 (File I/O oracle mode): the runtime holds no mirror journal. In play,
//! [`ReifiedRuntime::run_op`] publishes the net writes of each commit of a VectorDB space with a
//! mirror. It publishes them before the commit releases its stripes, whatever the result of the
//! deploy. Replay and reporting publish nothing.
//!
//! Each space operation runs as one job with one transaction and at most one commit (S3). A job
//! runs inline in the task of its caller, as a host operation does (decision 90). A job of
//! rigged replay that is not ready ends with [`JobEnd::NotReady`], and its caller parks it (R.5
//! of the replay design).

use std::collections::BTreeSet;
use std::future::Future;
use std::sync::Arc;

use models::rhoapi::{BindPattern, ListParWithRandom, Par, TaggedContinuation};
use rspace_plus_plus::rspace::search_charge;
use rspace_plus_plus::rspace::space_store_handle::{
    ReplayTicket, SpaceMode, SpaceStoreHandle, SpaceTxnError, SpaceTxnHost,
};

use super::charges::{self, JobCharges};
use super::seq::{self, SeqHistory};
use crate::rust::interpreter::accounting::_cost;
use crate::rust::interpreter::accounting::rev_stack::seal;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::spaces::agent::{
    self, AllocOp, Allocated, Allocation, OpOrigin, ParSpaceStore, SpaceAgent, SpaceCreation,
    SpaceEnv, SpaceOp, SpaceOutcome,
};
use crate::rust::interpreter::spaces::ephemeral::{ephemeral_space, VolatileRegistry};
use crate::rust::interpreter::spaces::errors::SpaceError;
use crate::rust::interpreter::spaces::namespace::{self, NativeSpace, ReifiedId};
use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

/// The mode of a [`ReifiedRuntime`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReifiedRuntimeMode {
    /// The host store of a play, replay or reporting runtime.
    Host,
    /// A reducer without a host store: every space operation fails with `RuntimeUnavailable`.
    Detached,
}

enum RuntimeState {
    Host { store: ParSpaceStore, cost: _cost },
    Detached,
}

/// The end of one space job.
pub enum JobEnd<T> {
    /// The job ended with this result.
    Done(T),
    /// In rigged replay, the job is not ready, and its transaction applied nothing. The caller
    /// parks the job with the ticket (R.5 of the replay design). The woken step runs the whole
    /// job again with the same environment, so the job keeps the charge of its first row.
    NotReady(Box<ReplayTicket>),
    /// In rigged replay, the commit cut the record of the job (`SpaceTxnError::RecordCut`). The
    /// job ends without an error, and `check_replay_data` reports its ticket.
    Cut,
}

/// The Reified RSpaces runtime of a reducer. The reducer holds it in
/// `DebruijnInterpreter::reified`.
pub struct ReifiedRuntime {
    state: RuntimeState,
    /// The book of the ephemeral spaces of the root evaluation (P7, VR-1).
    volatile: Arc<VolatileRegistry>,
}

impl ReifiedRuntime {
    /// The mode of the runtime.
    pub fn mode(&self) -> ReifiedRuntimeMode {
        match self.state {
            RuntimeState::Host { .. } => ReifiedRuntimeMode::Host,
            RuntimeState::Detached => ReifiedRuntimeMode::Detached,
        }
    }

    /// Starts a root evaluation (FR-5', readiness review S4). In the `Host` mode the handle
    /// forgets the parent orders that committed before. So a deploy that the runtime evaluates
    /// again commits under the same parent orders. The call only resets an in-memory tracker. It
    /// makes no event, no charge and no random draw. A detached runtime does nothing.
    pub fn begin_evaluation_scope(&self) {
        // The book of the ephemeral spaces starts empty (P7, VR-3). The sweep of the previous
        // root evaluation drained its channels.
        self.volatile.clear();
        match &self.state {
            RuntimeState::Host { store, .. } => store.begin_evaluation_scope(),
            RuntimeState::Detached => {}
        }
    }

    /// Records the ephemeral space `space` in the book of the current root evaluation. A
    /// durable space is not recorded. Since decision 83 the creation job records a space itself
    /// (`GenericSpace::prepare_create`, VR-2), so only the unit tests that build the book
    /// directly call this.
    pub fn record_ephemeral_space(&self, space: NativeSpace, qualifier: SpaceQualifier) {
        self.volatile.record_created(space, qualifier);
    }

    /// DG-1 for a space reference: an ephemeral space that the current root evaluation did not
    /// create belongs to an ended deploy and fails with `DanglingHandle`. A durable space
    /// passes; its first operation reads its config (DG-2).
    pub fn check_live_space(&self, space: NativeSpace) -> Result<(), SpaceError> {
        match space.durability {
            namespace::Durability::Durable => Ok(()),
            namespace::Durability::Ephemeral if self.volatile.is_live(&space.sid) => Ok(()),
            namespace::Durability::Ephemeral => {
                Err(SpaceError::DanglingHandle { space: space.sid })
            }
        }
    }

    /// DG-1 for a routed channel: a name of an ephemeral space that the current root
    /// evaluation did not create fails with `DanglingName`, and every other id of such a space
    /// (its handle, or a storage id) fails with `DanglingHandle`. The check reads only the book
    /// of the evaluation, so it costs nothing beyond the evaluation that reaches it (DG-4).
    pub fn check_live(&self, channel: &Par) -> Result<(), SpaceError> {
        let Some(id) = namespace::sole_gprivate_id(channel) else {
            return Ok(());
        };
        match ephemeral_space(id) {
            Some(space) if !self.volatile.is_live(&space.sid) => {
                Err(match namespace::decode_reified_id(id) {
                    Some(ReifiedId::Name(..)) => SpaceError::DanglingName { space: space.sid },
                    _ => SpaceError::DanglingHandle { space: space.sid },
                })
            }
            Some(_) | None => Ok(()),
        }
    }

    /// The qualifier of the ephemeral space `sid` when the current root evaluation created it.
    pub fn ephemeral_qualifier(&self, sid: &namespace::SpaceId) -> Option<SpaceQualifier> {
        self.volatile.qualifier(sid)
    }

    /// Sweeps the volatile channels of the root evaluation that ends (P7, VR-4 to VR-8). It
    /// runs after the drain of the evaluation, when no task of the evaluation runs. With no
    /// volatile channel it calls nothing, so ordinary execution is unchanged (VR-5). A caller
    /// takes a checkpoint only after the evaluation returns, so no checkpoint interleaves with
    /// the sweep (VR-6). A failure of the sweep breaks an invariant of P7: it is a
    /// `BugFoundError` (VR-8).
    ///
    /// Changed by decision 90 (DR-132): the boundary guard of the scheduler's coordinator is
    /// gone. The drain of `inj` gives the same exclusion.
    pub async fn sweep_volatile(&self) -> Result<(), InterpreterError> {
        if !self.volatile.has_channels() {
            return Ok(());
        }
        let channels = self.volatile.take_channels();
        let failed = |error: String| {
            InterpreterError::BugFoundError(format!("reified: the volatile sweep failed: {error}"))
        };
        let store = self.store().map_err(|error| failed(error.to_string()))?;
        store
            .sweep_volatile(&channels)
            .await
            .map(drop)
            .map_err(|error| failed(error.to_string()))
    }

    /// The store of a host runtime. A detached runtime has none.
    fn store(&self) -> Result<&ParSpaceStore, SpaceError> {
        match &self.state {
            RuntimeState::Host { store, .. } => Ok(store),
            RuntimeState::Detached => Err(SpaceError::RuntimeUnavailable),
        }
    }

    /// Fails as every space entry point fails when this runtime cannot run a space job. Only a
    /// detached runtime fails.
    pub fn ensure_available(&self) -> Result<(), SpaceError> { self.store().map(drop) }

    /// Added by decision 91: the causal history of a fired body, the union of the histories of
    /// its continuation (random state `continuation`) and of its data (`Comm` of
    /// `SpaceCoordination.tla`). `None` when the book holds no item history, so a deploy without
    /// a seq use runs its bodies as before.
    pub fn fired_body_history(
        &self,
        continuation: &[u8],
        data: &[ListParWithRandom],
    ) -> Option<SeqHistory> {
        match self.volatile.has_item_histories() {
            false => None,
            true => Some(
                self.volatile.union_of_items(
                    std::iter::once(continuation)
                        .chain(data.iter().map(|datum| datum.random_state.as_slice())),
                ),
            ),
        }
    }

    /// Added by decision 91: records the causal history of the current task as the history of
    /// the item with the random state `random_state`, when the history is not empty. The
    /// reducer calls it for each datum and continuation that a task stores, so a body that the
    /// item fires knows the history of the task.
    pub fn record_item_history(&self, random_state: &[u8]) {
        let history = seq::current_history();
        if !history.is_empty() {
            self.volatile.record_item(random_state, history);
        }
    }

    /// The `seq` spaces of the current root evaluation (P7, SQ-1), for the payload scan of
    /// SQ-2. With no `seq` space the set is empty and nothing is scanned.
    pub fn seq_spaces(&self) -> BTreeSet<namespace::SpaceId> {
        match self.volatile.has_seq_space() {
            true => self.volatile.seq_spaces(),
            false => BTreeSet::new(),
        }
    }

    /// The environment of a space job with the origin `origin` (P7, SQ-3). The job gets the cost
    /// manager of the reducer and fresh charges (cost mapping C1.1). Each transaction of the job
    /// sets these charges (`SpaceEnv::begin_phase_a`). So its commit charges its rows as a host
    /// operation charges them.
    pub fn space_env(&self, origin: OpOrigin) -> Result<SpaceEnv, SpaceError> {
        match &self.state {
            RuntimeState::Host { store, cost } => Ok(SpaceEnv {
                store: store.clone(),
                cost: cost.clone(),
                charges: JobCharges::new(),
                volatile: Arc::clone(&self.volatile),
                origin,
            }),
            RuntimeState::Detached => Err(SpaceError::RuntimeUnavailable),
        }
    }

    /// Runs a collection operation with `agent` in the environment `env` as one job: one
    /// transaction and one commit. The origin of `env` tells the Seq rules whether the program
    /// started the operation or the runtime re-issues it (P7, SQ-3). A caller that parks the job
    /// runs it again with the same `env`, so the job keeps the charge of its first row.
    ///
    /// Changed by decision 98: in play it publishes the writes of the commit before the hold
    /// drops. The writes come as the effect of the outcome, and the effect publishes itself
    /// (`CommitEffect::publish`, decision 138). Replay and reporting publish nothing.
    pub async fn run_op(
        &self,
        agent: Arc<dyn SpaceAgent>,
        env: &SpaceEnv,
        op: SpaceOp,
    ) -> Result<JobEnd<SpaceOutcome>, InterpreterError> {
        let end = run_job(env, agent::run_op_holding(agent.as_ref(), env, op)).await?;
        match end {
            JobEnd::Done((mut outcome, hold)) => {
                match (env.store.mode(), outcome.effect.take()) {
                    (SpaceMode::Play, Some(effect)) => effect.publish(),
                    (SpaceMode::Play, None) | (SpaceMode::Replay | SpaceMode::Reporting, _) => {}
                }
                drop(hold);
                Ok(JobEnd::Done(outcome))
            }
            JobEnd::NotReady(ticket) => Ok(JobEnd::NotReady(ticket)),
            JobEnd::Cut => Ok(JobEnd::Cut),
        }
    }

    /// Creates a space with `agent` as one job (P4 design C.7, steps 4 to 7). The job runs inline
    /// in the task of the caller (decision 90).
    pub async fn create_space(
        &self,
        agent: Arc<dyn SpaceAgent>,
        creation: SpaceCreation,
    ) -> Result<JobEnd<()>, InterpreterError> {
        let env = self.space_env(OpOrigin::Program)?;
        run_job(&env, async {
            agent.prepare_create(&env, creation).await?.commit().await
        })
        .await
    }

    /// Allocates the index names of `op` with `agent` in the environment `env` as one job (P5d,
    /// F11). These are the names of a `new` inside a `use` block of an Array or Vector space, or
    /// the name of its handle method `gensym`. An outer store without an allocator answers
    /// [`Allocation::Baseline`]. The job then commits nothing, and the result is `None`. So the
    /// reducer draws the names as it does for every `new`.
    ///
    /// Rule R7 of the replay design (decision D20): when the meter refuses the hold of the COMMs
    /// of the allocation, the result is [`Allocated::Withheld`].
    pub async fn allocate(
        &self,
        agent: Arc<dyn SpaceAgent>,
        env: &SpaceEnv,
        op: AllocOp,
    ) -> Result<JobEnd<Option<Allocated>>, InterpreterError> {
        run_job(env, async {
            match agent.allocate(env, op).await? {
                Allocation::Baseline => Ok(None),
                Allocation::Indices(prepared) => Ok(Some(prepared.commit().await?)),
            }
        })
        .await
    }

    /// Reads the config map of `space` with `agent`. The read commits nothing (readiness review
    /// S3), and it runs inline in the task of the caller (decision 90).
    pub async fn read_config(
        &self,
        agent: Arc<dyn SpaceAgent>,
        space: NativeSpace,
    ) -> Result<Par, InterpreterError> {
        let env = self.space_env(OpOrigin::Program)?;
        Ok(agent.read_config(&env, space).await?)
    }
}

/// Runs the space job `job` in the environment `env` (R.4 and R.5 of the replay design). The
/// job runs in the scope of the search charger of `env` (cost mapping C1.5). So each search of
/// its transactions calls `searches_are_free` and then `charge(search_cost(work))`, as
/// `ChargingRSpace` does for a host search. A job of rigged replay that is not ready ends with
/// [`JobEnd::NotReady`]. A job whose commit cuts its record ends with [`JobEnd::Cut`].
///
/// The job has its own seal table. A parked waiter keeps the random state and the seal of its
/// body inside an envelope, and the table of the run finds body facts by these two values. The
/// facts of the envelope must not serve the body that fires after the job.
async fn run_job<T>(
    env: &SpaceEnv,
    job: impl Future<Output = Result<T, SpaceError>>,
) -> Result<JobEnd<T>, InterpreterError> {
    let charged = search_charge::charged(charges::search_charger(&env.cost), job);
    match seal::funded_by(seal::meter(), charged).await {
        Ok(result) => Ok(JobEnd::Done(result)),
        Err(SpaceError::Substrate(SpaceTxnError::NotReady(ticket))) => Ok(JobEnd::NotReady(ticket)),
        Err(SpaceError::Substrate(SpaceTxnError::RecordCut)) => Ok(JobEnd::Cut),
        Err(error) => Err(error.into()),
    }
}

/// A `Host` runtime over the concrete space `host` and the cost manager `cost` of the reducer
/// (cost mapping C1.9). The space is a play, replay or reporting space.
pub fn for_host<T>(host: T, cost: _cost) -> Arc<ReifiedRuntime>
where T: SpaceTxnHost<Par, BindPattern, ListParWithRandom, TaggedContinuation> + 'static {
    Arc::new(ReifiedRuntime {
        state: RuntimeState::Host {
            store: SpaceStoreHandle::new(host),
            cost,
        },
        volatile: Arc::new(VolatileRegistry::default()),
    })
}

/// A `Detached` runtime.
pub fn unavailable() -> Arc<ReifiedRuntime> {
    Arc::new(ReifiedRuntime {
        state: RuntimeState::Detached,
        volatile: Arc::new(VolatileRegistry::default()),
    })
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use async_trait::async_trait;
    use crypto::rust::hash::blake2b512_random::Blake2b512Random;
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{
        cost_signature, CostSignature, CostSignedTerm, ElaboratedSeal, ParWithRandom,
    };
    use models::rust::space_factory_urn::SpaceFactoryUrn;
    use models::rust::utils::{new_gint_par, new_gstring_par};
    use rspace_plus_plus::rspace::operation_context::{self, CausalPath, OperationOrder};
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
    use rspace_plus_plus::rspace::space_store_handle::{
        ProduceOutcome, SpaceMode, SpaceProduce, SpaceTxnError,
    };

    use super::*;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::rev_stack::seal::{Origin, SealRecord};
    use crate::rust::interpreter::accounting::rev_stack::WalletOwner;
    use crate::rust::interpreter::accounting::CostManager;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::spaces::agent::{
        ConsumeOp, JoinOp, Prepared, ProduceOp, SettleOp,
    };
    use crate::rust::interpreter::spaces::namespace::{
        CollectionKey, Durability, NameTail, SpaceId, SID_LEN,
    };
    use crate::rust::interpreter::spaces::record::wrap_continuation;

    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

    fn cost() -> _cost { CostManager::new(Cost::unsafe_max()) }

    fn space() -> NativeSpace {
        NativeSpace {
            sid: [1; SID_LEN],
            durability: Durability::Durable,
        }
    }

    async fn rspace() -> ParRSpace {
        let mut stores = InMemoryStoreManager::new();
        RSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space")
    }

    fn datum(par: Par) -> ListParWithRandom {
        ListParWithRandom {
            pars: vec![par],
            random_state: vec![2],
            seal: None,
        }
    }

    fn produce_op(par: Par) -> SpaceOp {
        SpaceOp::Produce(ProduceOp {
            space: space(),
            key: CollectionKey::from_bytes(vec![1]).expect("a key"),
            channel: new_gint_par(1, Vec::new(), false),
            data: datum(par),
            persistent: false,
            params: BTreeMap::new(),
            reissued_ord: None,
        })
    }

    /// The owners of a fired body do not come from its parked envelope. The envelope keeps the
    /// random state and the seal of the body, so the body facts of one seal table would serve both.
    #[tokio::test]
    async fn a_job_does_not_leave_the_facts_of_a_parked_envelope_to_its_body() {
        let signer = WalletOwner::Unforgeable(vec![5; 32]);
        let seal_record = SealRecord::deployment(signer.clone(), Origin {
            envelope: vec![1],
            signers: vec![signer.clone()],
            phlo_price: 1,
            phlo_limit: 100,
        });
        let body = TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(Par {
                    cost_signed_terms: vec![CostSignedTerm {
                        body: Some(new_gint_par(1, Vec::new(), false)),
                        signature: Some(CostSignature {
                            value: Some(cost_signature::Value::Signer(0)),
                        }),
                        seal: Some(ElaboratedSeal {
                            kind: 1,
                            origin: seal_record.origin_digest().to_vec(),
                            phlo_limit: 100,
                        }),
                    }],
                    ..Par::default()
                }),
                random_state: vec![7],
            })),
            guard: None,
            seal: Some(seal_record.to_proto()),
        };
        let envelope = wrap_continuation(0, &body).expect("a parked record");
        let owners = seal::firing_owners(&body, &seal_record);
        assert!(owners.contains(&signer), "the body has its own seal");
        assert_ne!(seal::firing_owners(&envelope, &seal_record), owners);

        let cost = cost();
        let runtime = for_host(rspace().await, cost);
        let env = runtime
            .space_env(OpOrigin::Program)
            .expect("a host runtime");
        let fired = seal::funded_by(None, async {
            let end = run_job(&env, async {
                seal::firing_owners(&envelope, &seal_record);
                Ok(())
            })
            .await
            .expect("the job ends");
            assert!(matches!(end, JobEnd::Done(())));
            seal::firing_owners(&body, &seal_record)
        })
        .await;
        assert_eq!(fired, owners);
    }

    /// An agent that keeps one datum on the config channel: a produce or a creation stores
    /// it, and `read_config` returns its first par.
    struct ConfigAgent;

    impl ConfigAgent {
        async fn store<T: Send + 'static>(
            env: &SpaceEnv,
            space: NativeSpace,
            data: ListParWithRandom,
            result: T,
        ) -> Result<Prepared<T>, SpaceError> {
            let channel = namespace::gprivate(namespace::config_channel(space));
            let mut txn = env.store.begin(std::slice::from_ref(&channel)).await?;
            txn.produce(SpaceProduce {
                channel,
                data,
                persist: true,
                outcome: ProduceOutcome::Store,
                own: false,
            })?;
            Ok(Prepared::new(txn, move |_| Ok(result)))
        }
    }

    #[async_trait]
    impl SpaceAgent for ConfigAgent {
        async fn prepare_produce(
            &self,
            env: &SpaceEnv,
            op: ProduceOp,
        ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
            Self::store(env, op.space, op.data, SpaceOutcome::default()).await
        }

        async fn prepare_consume(
            &self,
            _env: &SpaceEnv,
            _op: ConsumeOp,
        ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
            Err(SpaceError::Inconsistent("the test agent does not consume"))
        }

        async fn prepare_settle(
            &self,
            _env: &SpaceEnv,
            _op: SettleOp,
        ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
            Err(SpaceError::Inconsistent("the test agent does not settle"))
        }

        async fn prepare_join(
            &self,
            _env: &SpaceEnv,
            _op: JoinOp,
        ) -> Result<Prepared<SpaceOutcome>, SpaceError> {
            Err(SpaceError::Inconsistent("the test agent does not join"))
        }

        async fn charge_first_row(&self, _env: &SpaceEnv, _op: &SpaceOp) -> Result<(), SpaceError> {
            Ok(())
        }

        async fn charge_first_allocation_row(
            &self,
            _env: &SpaceEnv,
            _op: &AllocOp,
        ) -> Result<(), SpaceError> {
            Ok(())
        }

        async fn allocate(&self, _env: &SpaceEnv, _op: AllocOp) -> Result<Allocation, SpaceError> {
            Ok(Allocation::Baseline)
        }

        async fn prepare_create(
            &self,
            env: &SpaceEnv,
            creation: SpaceCreation,
        ) -> Result<Prepared<()>, SpaceError> {
            Self::store(env, creation.space, datum(creation.config), ()).await
        }

        async fn read_config(&self, env: &SpaceEnv, space: NativeSpace) -> Result<Par, SpaceError> {
            let channel = namespace::gprivate(namespace::config_channel(space));
            let mut txn = env.store.begin(std::slice::from_ref(&channel)).await?;
            match txn.data(&channel)?.first() {
                Some(datum) => datum
                    .a
                    .pars
                    .first()
                    .cloned()
                    .ok_or(SpaceError::Inconsistent("an empty config datum")),
                None => Err(SpaceError::DanglingHandle { space: space.sid }),
            }
        }

        fn gensym(
            &self,
            space: NativeSpace,
            _random: &Blake2b512Random,
        ) -> Result<Par, SpaceError> {
            Ok(namespace::gprivate(namespace::name_id(
                space,
                NameTail::Index(0),
            )))
        }
    }

    fn alloc_op() -> AllocOp {
        AllocOp {
            space: space(),
            count: 2,
            random_state: vec![1],
            stored: None,
        }
    }

    fn creation(config: Par) -> SpaceCreation {
        SpaceCreation {
            space: space(),
            config,
            handle_pattern: BindPattern::default(),
            handle_continuation: TaggedContinuation::default(),
            random: Blake2b512Random::create_from_bytes(b"factory call"),
            stored: None,
            family: SpaceFactoryUrn::HASHMAP_QUEUE,
        }
    }

    async fn fails_closed(runtime: Arc<ReifiedRuntime>, code: &str) {
        runtime.begin_evaluation_scope();
        let agent: Arc<dyn SpaceAgent> = Arc::new(ConfigAgent);
        let expected = |message: String| {
            assert!(
                message.starts_with(&format!("reified:{code}: ")),
                "{message}"
            );
        };
        for result in [
            runtime
                .space_env(OpOrigin::Program)
                .map(drop)
                .map_err(InterpreterError::from),
            runtime
                .create_space(Arc::clone(&agent), creation(Par::default()))
                .await
                .map(drop),
            runtime
                .read_config(Arc::clone(&agent), space())
                .await
                .map(drop),
        ] {
            match result {
                Err(InterpreterError::ReduceError(message)) => expected(message),
                other => panic!("a space job ran in a runtime without spaces: {other:?}"),
            }
        }
    }

    #[tokio::test]
    async fn detached_runtime_fails_closed() {
        let runtime = unavailable();
        assert_eq!(runtime.mode(), ReifiedRuntimeMode::Detached);
        assert_eq!(
            runtime.space_env(OpOrigin::Program).err(),
            Some(SpaceError::RuntimeUnavailable)
        );
        assert_eq!(
            runtime.ensure_available(),
            Err(SpaceError::RuntimeUnavailable)
        );
        fails_closed(runtime, "RuntimeUnavailable").await;
    }

    /// A host runtime has a space environment in each mode (cost mapping C1.9).
    #[tokio::test]
    async fn host_runtime_is_available() {
        let runtime = for_host(rspace().await, cost());
        assert_eq!(runtime.ensure_available(), Ok(()));
        assert!(runtime.space_env(OpOrigin::Program).is_ok());
    }

    #[tokio::test]
    async fn host_runtime_begin_evaluation_scope_resets_the_committed_parents() {
        let runtime = for_host(rspace().await, cost());
        assert_eq!(runtime.mode(), ReifiedRuntimeMode::Host);
        let env = runtime
            .space_env(OpOrigin::Program)
            .expect("a host runtime has a space environment");
        assert_eq!(env.store.mode(), SpaceMode::Play);
        let lock = namespace::gprivate(namespace::config_channel(space()));
        let order = OperationOrder {
            session: [4; 32],
            path: CausalPath::from(vec![(0, 0)]),
        };
        let commit = || {
            let store = env.store.clone();
            let lock = lock.clone();
            operation_context::scope(order.clone(), async move {
                let mut txn = store.begin(std::slice::from_ref(&lock)).await?;
                txn.commit().await.map(|receipt| receipt.ops.len())
            })
        };
        assert_eq!(commit().await, Ok(0));
        assert_eq!(commit().await, Err(SpaceTxnError::ParentOrderReused));
        runtime.begin_evaluation_scope();
        assert_eq!(commit().await, Ok(0));
    }

    /// Changed by decision 90 (DR-132): the jobs run inline in the task of the caller. Before,
    /// the test ran them under the scheduler root (`host_runtime_runs_space_jobs_under_the_
    /// scheduler`, with a `RhoISpace` session over the host).
    #[tokio::test]
    async fn host_runtime_runs_space_jobs_inline() {
        let host = rspace().await;
        let runtime = for_host(host, cost());
        let agent: Arc<dyn SpaceAgent> = Arc::new(ConfigAgent);
        let config = new_gstring_par("config".to_string(), Vec::new(), false);
        let outcome = async {
            let JobEnd::Done(()) = runtime
                .create_space(Arc::clone(&agent), creation(config.clone()))
                .await?
            else {
                panic!("a job of play is done");
            };
            let read = runtime.read_config(Arc::clone(&agent), space()).await?;
            let env = runtime.space_env(OpOrigin::Program)?;
            let JobEnd::Done(outcome) = runtime
                .run_op(
                    Arc::clone(&agent),
                    &env,
                    produce_op(new_gint_par(5, Vec::new(), false)),
                )
                .await?
            else {
                panic!("a job of play is done");
            };
            // An agent without an allocator answers the baseline, and the job commits nothing.
            let env = runtime.space_env(OpOrigin::Program)?;
            let JobEnd::Done(allocated) = runtime
                .allocate(Arc::clone(&agent), &env, alloc_op())
                .await?
            else {
                panic!("a job of play is done");
            };
            Ok::<_, InterpreterError>((read, outcome, allocated))
        }
        .await
        .expect("the space jobs run");
        assert_eq!(outcome, (config, SpaceOutcome::default(), None));
        let missing = NativeSpace {
            sid: [2; SID_LEN],
            durability: Durability::Durable,
        };
        match runtime.read_config(agent, missing).await {
            Err(InterpreterError::ReduceError(message)) => {
                assert!(message.starts_with("reified:DanglingHandle: "), "{message}");
            }
            other => panic!("a missing config read returned {other:?}"),
        }
    }

    /// `dead_ephemeral_dangling` (P7-2 of VolatileSweep.v, design v3 DG-1): an id of an
    /// ephemeral space that the evaluation did not create fails, a name with `DanglingName` and
    /// every other id with `DanglingHandle`, and the ids of a created space and of every durable
    /// space pass. A new root evaluation forgets the created spaces.
    #[test]
    fn prop_dead_ephemeral_dangling() {
        use std::collections::BTreeSet;

        use proptest::collection::btree_set;
        use proptest::prelude::{any, prop_assert, prop_assert_eq};
        use proptest::test_runner::{Config, RngSeed, TestRunner};

        let sids = btree_set(any::<[u8; SID_LEN]>(), 2..6);
        let mut runner = TestRunner::new(Config {
            cases: 64,
            rng_seed: RngSeed::Fixed(0x0E0D_2026_1009_0007),
            failure_persistence: None,
            ..Config::default()
        });
        runner
            .run(&(sids, 1usize..5), |(sids, created)| {
                let runtime = unavailable();
                let sids: Vec<SpaceId> = sids.into_iter().collect();
                let created = created.min(sids.len() - 1);
                let (live, dead) = sids.split_at(created);
                for sid in live {
                    let space = NativeSpace {
                        sid: *sid,
                        durability: Durability::Ephemeral,
                    };
                    runtime.record_ephemeral_space(space, SpaceQualifier::Temp);
                }
                let live: BTreeSet<SpaceId> = live.iter().copied().collect();
                for sid in &sids {
                    for durability in [Durability::Ephemeral, Durability::Durable] {
                        let space = NativeSpace {
                            sid: *sid,
                            durability,
                        };
                        let passes = durability == Durability::Durable || live.contains(sid);
                        let ids = [
                            (namespace::handle_channel(space), false),
                            (namespace::config_channel(space), false),
                            (
                                namespace::data_channel(
                                    space,
                                    &CollectionKey::from_bytes(vec![7]).expect("a key"),
                                ),
                                false,
                            ),
                            (namespace::name_id(space, NameTail::Random([3; 32])), true),
                            (namespace::name_id(space, NameTail::Index(1)), true),
                        ];
                        for (id, is_name) in ids {
                            let checked = runtime.check_live(&namespace::gprivate(id));
                            let expected = match (passes, is_name) {
                                (true, _) => Ok(()),
                                (false, true) => Err(SpaceError::DanglingName { space: *sid }),
                                (false, false) => Err(SpaceError::DanglingHandle { space: *sid }),
                            };
                            prop_assert_eq!(checked, expected);
                        }
                        let expected = match passes {
                            true => Ok(()),
                            false => Err(SpaceError::DanglingHandle { space: *sid }),
                        };
                        prop_assert_eq!(runtime.check_live_space(space), expected);
                    }
                }
                prop_assert!(dead.iter().all(|sid| !live.contains(sid)));
                runtime.begin_evaluation_scope();
                for sid in live {
                    let space = NativeSpace {
                        sid,
                        durability: Durability::Ephemeral,
                    };
                    prop_assert_eq!(
                        runtime.check_live_space(space),
                        Err(SpaceError::DanglingHandle { space: sid })
                    );
                }
                Ok(())
            })
            .expect("the live check of DG-1 holds");
    }
}
