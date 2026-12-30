//! The Reified RSpaces hooks of the reducer (plan decisions 22 and 32, P4 design C.3, readiness
//! review §2 and §4, P5 design v3 A.8 and A.10).
//!
//! This file is the child module `reified_hooks` of `reduce.rs`, so it uses the private items of
//! the reducer. Hook H1, the term filter, is the `UseBlock` group of `eval_inner`.
//!
//! * H2, `eval_use_block` and `reified_new`: `use s { P }` evaluates `P` under the use-context
//!   of the native space `s`, and a `new` with `space_types` moves the names of its annotated
//!   binders into their spaces.
//! * H3, `reified_produce`: the produce of `eval_send`. It routes the channel and applies the
//!   rules for params and for persistent sends. The named params of a send to a collection go
//!   to the agent of its space (P5b).
//! * `reified_consume` and `reified_new`: the consume of `eval_receive` and the names of
//!   `eval_new`, under the use-context of the reducer. A receive with a query routes the channel
//!   of its bind (P5b). A `new` that puts names into a space runs one
//!   allocation job for each space of its binders (P5d, F11).
//! * H4, `reject_query_source`: a malformed query field fails closed.
//!
//! A channel that a program names without Reified syntax routes to the default space. Then each
//! hook calls the HEAD method with identical arguments, so ordinary execution does not change.
//! A space route runs one space job with `space_op`.

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use crypto::rust::hash::blake2b512_random::Blake2b512Random;
use models::rhoapi::{
    BindPattern, ListParWithRandom, New, Par, ParWithRandom, SealRecordProto, TaggedContinuation,
};
use models::rust::reified::encoding::{
    check_query_spec, check_send_params, decode_new_space, decode_use_block, encode_params, Marker,
    NewSpace, QuerySpec, ReifiedDecodeError, SendParams, UseBlock,
};
use models::rust::utils::{new_elist_par, union};
use rspace_plus_plus::rspace::space_store_handle::{
    ParkOutcome, ReplayTicket, ReplayWaker, SpaceMode,
};

use super::DebruijnInterpreter;
use crate::rust::interpreter::accounting::membrane;
use crate::rust::interpreter::accounting::rev_stack::seal;
use crate::rust::interpreter::dispatch::DispatchType;
use crate::rust::interpreter::env::Env;
use crate::rust::interpreter::errors::InterpreterError;
use crate::rust::interpreter::reified::errors::ReifiedReduceError;
use crate::rust::interpreter::reified::route::{self, classify_channel, ChannelClass, Route};
use crate::rust::interpreter::reified::runtime::JobEnd;
use crate::rust::interpreter::reified::scope::{
    call_channel, classify_space_ref, wrap_body, SpaceCtx, SpaceRef, UseKind, UseTarget,
};
use crate::rust::interpreter::reified::system_channels::{
    check_persistent_send, handle_of, is_factory_op, op_of, packs_arguments,
};
use crate::rust::interpreter::reified::system_processes::native_agent;
use crate::rust::interpreter::reified::user_agent::{
    AgentBind, AgentBinder, NewTranslation, ReceiveTranslation,
};
use crate::rust::interpreter::reified::{seq, user_agent};
use crate::rust::interpreter::spaces::agent::{
    AllocOp, Allocated, ConsumeOp, JoinBind, JoinOp, OpOrigin, ParSpaceStore, ProduceOp,
    QueryParams, SpaceAgent, SpaceEnv, SpaceFire, SpaceOp, SpaceOutcome, SpaceReissue,
};
use crate::rust::interpreter::spaces::errors::SpaceError;
use crate::rust::interpreter::spaces::namespace::{
    self, CollectionKey, NameTail, NativeSpace, RandomPurpose,
};
use crate::rust::interpreter::unwrap_option_safe;

/// A boxed reducer future, as `produce`, `consume` and `dispatch` return it.
type DispatchFuture<'a> =
    Pin<Box<dyn Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + 'a>>;

/// The dispatch data of a fired continuation: `(channel, matched datum, removed datum,
/// persistent)` for each bind.
type DispatchData = Vec<(Par, ListParWithRandom, ListParWithRandom, bool)>;

/// The target of a send after routing.
enum SendRoute {
    /// The HEAD produce on the default space.
    Host { chan: Par, data: ListParWithRandom },
    /// A produce on a collection of a native space.
    Space(ProduceOp),
}

/// The target of a receive after routing.
#[derive(Debug)]
enum ReceiveRoute {
    /// The HEAD consume on the default space.
    Host(Vec<(BindPattern, Par)>),
    /// A single-bind consume on a collection of a native space.
    Space {
        space: NativeSpace,
        key: CollectionKey,
        channel: Par,
        pattern: BindPattern,
        /// The query of the bind, or `None` (P5b). The agent checks it against the schema of
        /// its discipline.
        query: Option<QueryParams>,
    },
    /// A join whose channels all route to one native space (P5c, decision 29), with its binds
    /// in bind order. The join engine runs it.
    Join {
        space: NativeSpace,
        binds: Vec<JoinBind>,
    },
    /// A receive whose channels all route to one user agent (P8, design v2 TR-1), with its binds
    /// in bind order. The reducer translates it (T_recv).
    Agent { agent: Par, binds: Vec<AgentBind> },
}

/// A bind of a receive after its source is read and its channel is routed.
struct RoutedBind {
    /// The pattern of the bind.
    pattern: BindPattern,
    /// The channel of the bind.
    channel: Par,
    /// The query of the bind, or `None` for a bind without a query.
    query: Option<QueryParams>,
    /// The route of the channel.
    route: Route,
}

/// The spaces of the plain binders of a `new`.
enum BinderSpaces<'s> {
    /// The space of binder `i` is entry `i`. `None` keeps the name of HEAD.
    Each(&'s [Option<NativeSpace>]),
    /// Every plain binder goes to this space.
    All(NativeSpace),
}

/// The plain binders of a `new` that go to native spaces, grouped by space (P5d, F11).
struct BinderGroups {
    /// Each distinct space, in the order of its first binder, with the number of its binders.
    spaces: Vec<(NativeSpace, u64)>,
    /// The index in `spaces` of the space of each plain binder, or `None` for a binder that
    /// keeps the name of HEAD.
    of_binder: Vec<Option<usize>>,
}

impl BinderGroups {
    /// Groups the first `binders` plain binders by their spaces. A space gets the place of its
    /// first binder, so the order of the groups is deterministic.
    fn new(binders: usize, spaces: BinderSpaces<'_>) -> Result<Self, InterpreterError> {
        let mut groups = BinderGroups {
            spaces: Vec::new(),
            of_binder: Vec::with_capacity(binders),
        };
        let mut group_of_space: HashMap<NativeSpace, usize> = HashMap::new();
        for offset in 0..binders {
            let space = match spaces {
                BinderSpaces::Each(spaces) => spaces.get(offset).copied().flatten(),
                BinderSpaces::All(space) => Some(space),
            };
            let group = match space {
                None => None,
                Some(space) => {
                    let next = groups.spaces.len();
                    let group = *group_of_space.entry(space).or_insert(next);
                    match groups.spaces.get_mut(group) {
                        Some((_, count)) => {
                            *count = count.checked_add(1).ok_or_else(|| {
                                InterpreterError::BugFoundError(
                                    "the binders of one space do not fit in u64".to_string(),
                                )
                            })?;
                        }
                        None => groups.spaces.push((space, 1)),
                    }
                    Some(group)
                }
            };
            groups.of_binder.push(group);
        }
        Ok(groups)
    }
}

/// The rest of a `new` after its names are bound. It gets the reducer and the environment with
/// the names.
type AfterNew = Box<
    dyn FnOnce(
            DebruijnInterpreter,
            Env<Par>,
        )
            -> Pin<Box<dyn Future<Output = Result<(), InterpreterError>> + std::marker::Send>>
        + std::marker::Send,
>;

/// The allocation jobs of one `new` (P5d, F11), in the order of the groups.
struct NewAllocation {
    /// The agent of the jobs.
    agent: Arc<dyn SpaceAgent>,
    /// The plain binders that go to native spaces, grouped by space.
    groups: BinderGroups,
    /// The outer environment of the `new`.
    env: Env<Par>,
    /// The environment with the names that `eval_new` drew.
    bound: Env<Par>,
    /// The random state after the draws of HEAD. Each job takes it, and no job draws.
    random_state: Vec<u8>,
    /// The stored seal of the `new`. Each job carries it (cost mapping C1.3).
    stored: Option<SealRecordProto>,
    /// The result of each job that ended, in group order. `None` is the `Baseline` of a store
    /// without an allocator.
    allocated: Vec<Option<Vec<u64>>>,
    /// The environment of each job that has not ended, in group order. Under a firing, the
    /// deferral charged the first row of each job in its environment (decision D28). A job that
    /// parked resumes with its environment (R.5 of the replay design). A job without an
    /// environment here gets a new one.
    envs: VecDeque<SpaceEnv>,
}

/// What the allocation jobs of a `new` gave.
enum NewNames {
    /// Every job ended, and the environment holds the names of the body.
    Bound(Env<Par>),
    /// Rule R7 of the replay design (decision D20): the meter withheld an allocation. A job whose
    /// record ended stops the `new` too. The body of the `new` does not run.
    Stopped,
    /// In rigged replay, a job is not ready. The jobs resume from that job when the ticket wakes
    /// them (R.5 of the replay design).
    NotReady {
        allocation: NewAllocation,
        ticket: Box<ReplayTicket>,
        store: ParSpaceStore,
    },
}

impl NewAllocation {
    /// The allocation job of `count` names of `space`, with the random state after the draws and
    /// the stored seal of the `new`.
    fn op(&self, space: NativeSpace, count: u64) -> AllocOp {
        AllocOp {
            space,
            count,
            random_state: self.random_state.clone(),
            stored: self.stored.clone(),
        }
    }

    /// The environment of the body. It holds the names of `bound`, with each plain binder of a
    /// group moved into its space. A `Baseline` group keeps the draw of HEAD as the tail. An
    /// allocation gives its indices in binder order. HEAD made each draw, so the random state
    /// after the draws does not change.
    fn bind(self) -> Result<Env<Par>, InterpreterError> {
        let NewAllocation {
            groups,
            env,
            bound,
            allocated,
            ..
        } = self;
        let level = env.level();
        let width = bound
            .level()
            .checked_sub(level)
            .and_then(|width| usize::try_from(width).ok())
            .ok_or_else(|| {
                InterpreterError::BugFoundError(
                    "the environment of a new is below its outer environment".to_string(),
                )
            })?;
        let mut names = Vec::with_capacity(width);
        for at in level..bound.level() {
            names.push(user_agent::binding_at(&bound, at).ok_or_else(|| {
                InterpreterError::BugFoundError("a binder of a new has no value".to_string())
            })?);
        }
        let mut next_index = vec![0_usize; groups.spaces.len()];
        for (offset, group) in groups.of_binder.iter().enumerate() {
            let Some(group) = *group else {
                continue;
            };
            let at = binder_level(level, offset)?;
            let (space, _) = groups.spaces[group];
            let name = names.get_mut(offset).ok_or_else(|| {
                InterpreterError::BugFoundError(
                    "a new has fewer names than its plain binders".to_string(),
                )
            })?;
            let tail = match &allocated[group] {
                None => NameTail::Random(drawn_tail(name, at)?),
                Some(indices) => {
                    drawn_tail(name, at)?;
                    let index = indices.get(next_index[group]).copied().ok_or_else(|| {
                        InterpreterError::BugFoundError(
                            "an allocation has fewer names than its binders".to_string(),
                        )
                    })?;
                    next_index[group] += 1;
                    NameTail::Index(index)
                }
            };
            *name = namespace::gprivate(namespace::name_id(space, tail));
        }
        Ok(env.extended(names))
    }
}

impl DebruijnInterpreter {
    /// P7 (VR-3): starts an evaluation from `inj`, and tells whether it is a root evaluation: no
    /// dispatch scope of an evaluation runs. Only a root evaluation resets the book of the
    /// ephemeral spaces and the committed parents, and only a root evaluation sweeps at its end.
    /// The runtime holds no mirror journal (decision 98).
    ///
    /// The test reads the deferred-dispatch scope, which `inj` opens after this call.
    pub(in crate::rust::interpreter) fn begin_root_evaluation(&self) -> bool {
        let root = super::DEFERRED_DISPATCHES.try_with(|_| ()).is_err();
        if root {
            self.reified.begin_evaluation_scope();
        }
        root
    }

    /// P7 (VR-4): ends an evaluation that `begin_root_evaluation` started. A root evaluation
    /// sweeps its volatile channels on the `Ok` and the `Err` path. A sweep failure turns an `Ok`
    /// result into that failure, and an `Err` result keeps its first error.
    pub(in crate::rust::interpreter) async fn end_root_evaluation(
        &self,
        root: bool,
        result: Result<(), InterpreterError>,
    ) -> Result<(), InterpreterError> {
        if !root {
            return result;
        }
        match self.reified.sweep_volatile().await {
            Ok(()) => result,
            Err(sweep) => result.and(Err(sweep)),
        }
    }
}

impl DebruijnInterpreter {
    /// Hook H2: evaluates a use block of a process (decision 112). A block without its space or
    /// its body fails with `Malformed`.
    ///
    /// The future is boxed. The evaluation future of the reducer holds the future of each term
    /// kind, and the future of a use block holds the allocation jobs of the spaces. Unboxed, it
    /// makes the layout of every evaluation future deeper, and the release build of `node`
    /// exceeds the query depth limit of rustc.
    pub(super) fn eval_use_block<'a>(
        &'a self,
        block: models::rhoapi::UseBlock,
        env: &'a Env<Par>,
        rand: Blake2b512Random,
    ) -> Pin<Box<dyn Future<Output = Result<(), InterpreterError>> + std::marker::Send + 'a>> {
        Box::pin(async move {
            let block = decode_use_block(&block).map_err(ReifiedReduceError::Malformed)?;
            self.eval_use(block, env, rand).await
        })
    }

    /// Hook H2: evaluates a `new` with space annotations (decision 112). A `new` whose
    /// annotations do not fit its binders fails with `Malformed`. The future is boxed, as for
    /// `eval_use_block`.
    fn eval_annotated_new<'a>(
        &'a self,
        new: New,
        env: &'a Env<Par>,
        bound: Env<Par>,
        rand: Blake2b512Random,
    ) -> Pin<Box<dyn Future<Output = Result<(), InterpreterError>> + std::marker::Send + 'a>> {
        Box::pin(async move {
            let new_space = decode_new_space(&new).map_err(ReifiedReduceError::Malformed)?;
            self.eval_new_space(new_space, env, bound, rand).await
        })
    }

    /// `use s { P }`: evaluates `P` with the use-context of the space `s`. `P` gets the random
    /// state of the block, so the block is random-transparent (P4 design C.2).
    ///
    /// P8 (design v2 AG-2, AG-4): a native space must be live (DG-1). The reference of a user
    /// agent must have a call channel under the bundle rule of `eval_send` (`call_channel`), or
    /// the block fails with `HandleNotWritable`. A user agent has no liveness check, and the
    /// block enters its context (`UseKind::Agent`), whose routes translate the sends, the
    /// receives and the `new`s of `P`.
    async fn eval_use(
        &self,
        block: UseBlock,
        env: &Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        let UseBlock { space, body } = block;
        let (space, kind) = match self.space_ref(&space, env)? {
            (space, SpaceRef::Native(native)) => {
                self.reified.check_live_space(native)?;
                (space, UseKind::Native(native))
            }
            (space, SpaceRef::Agent(_)) => (space, UseKind::Agent),
        };
        let mut scoped = self.clone();
        scoped.space_ctx = Some(Arc::new(UseTarget { space, kind }));
        scoped.eval(body, env, rand).await
    }

    /// `new x_1[: s_1], … in P` (P4 design C.3, P5 design v3 A.10). `eval_new` has charged
    /// `new_bindings_cost` and drawn every name into `bound`. Then:
    ///
    /// 1. Evaluate each annotation in the outer environment and classify it. A binder without an
    ///    annotation takes the space of the use-context, or the default space without one.
    /// 2. Run one allocation job for each distinct space of the binders (`new_in_spaces`),
    ///    and move each binder into its space.
    /// 3. Evaluate `P` with the remaining random state.
    ///
    /// P8 (design v2 W4): a binder whose annotation, or whose use-context without an annotation,
    /// names a user agent is an agent binder. A `new` with agent binders runs the translation
    /// T_new (`agent_new`) instead of steps 2 and 3.
    async fn eval_new_space(
        &self,
        new_space: NewSpace,
        env: &Env<Par>,
        bound: Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        let NewSpace { annotations, new } = new_space;
        let context = self.space_ctx.as_deref();
        let mut spaces = Vec::with_capacity(annotations.len());
        let mut agents = Vec::with_capacity(annotations.len());
        for annotation in &annotations {
            let (space, agent) = match (annotation, context) {
                (Some(reference), _) => match self.space_ref(reference, env)? {
                    (_, SpaceRef::Native(native)) => (Some(native), None),
                    (space, SpaceRef::Agent(_)) => (None, Some(space)),
                },
                (
                    None,
                    Some(UseTarget {
                        kind: UseKind::Native(native),
                        ..
                    }),
                ) => (Some(*native), None),
                (
                    None,
                    Some(UseTarget {
                        space,
                        kind: UseKind::Agent,
                    }),
                ) => (None, Some(space.clone())),
                (None, None) => (None, None),
            };
            spaces.push(space);
            agents.push(agent);
        }
        if agents.iter().any(Option::is_some) {
            return self
                .agent_new(&new, env, bound, rand, &spaces, agents)
                .await;
        }
        let allocation = self.plan_allocation(
            native_agent(),
            &new,
            env,
            bound,
            &rand,
            BinderSpaces::Each(&spaces),
        )?;
        self.new_in_spaces(
            allocation,
            Box::new(move |reducer, bound| {
                Box::pin(async move {
                    let body = unwrap_option_safe(new.p)?;
                    reducer.eval(body, &bound, rand).await
                })
            }),
        )
        .await
    }

    /// Evaluates a space reference as `unbundle_receive` evaluates a source, and classifies it
    /// (P4 design C.2). A user agent must pass the write rule of `eval_send` (P8, design v2
    /// AG-4): its reference must have a call channel (`call_channel`), or the reference fails
    /// with `HandleNotWritable`. The result holds the evaluated reference and what it names.
    fn space_ref(
        &self,
        reference: &Par,
        env: &Env<Par>,
    ) -> Result<(Par, SpaceRef), InterpreterError> {
        let evaluated = self.eval_expr(reference, env)?;
        let space = self.substitute.substitute_and_charge(evaluated, 0, env)?;
        match classify_space_ref(&space) {
            Ok(SpaceRef::Native(native)) => Ok((space, SpaceRef::Native(native))),
            Ok(SpaceRef::Agent(agent)) => match call_channel(&agent) {
                Ok(_) => Ok((space, SpaceRef::Agent(agent))),
                Err(error) => Err(ReifiedReduceError::from(error).into()),
            },
            Err(error) => Err(ReifiedReduceError::from(error).into()),
        }
    }

    /// One value of a params section or a query: the evaluated expression with its variables
    /// substituted, as the data of a send.
    fn evaluated_value(&self, value: &Par, env: &Env<Par>) -> Result<Par, InterpreterError> {
        let evaluated = self.eval_expr(value, env)?;
        self.substitute.substitute_and_charge(evaluated, 0, env)
    }

    /// The evaluated params of a send (`Send.params`). `check_send_params` runs first, so a
    /// malformed section fails with `Malformed` before any value is evaluated.
    pub(super) fn evaluated_send_params(
        &self,
        params: &SendParams,
        env: &Env<Par>,
    ) -> Result<SendParams, InterpreterError> {
        check_send_params(params).map_err(ReifiedReduceError::Malformed)?;
        let positional = params
            .positional
            .iter()
            .map(|value| self.evaluated_value(value, env))
            .collect::<Result<Vec<_>, _>>()?;
        let named = params
            .named
            .iter()
            .map(|(key, value)| Ok((key.clone(), self.evaluated_value(value, env)?)))
            .collect::<Result<BTreeMap<_, _>, InterpreterError>>()?;
        Ok(SendParams { positional, named })
    }

    /// The evaluated query of a receive bind (`ReceiveBind.query_spec`). H4 checks the query in
    /// `unbundle_receive`, so this function reads it without a second check.
    pub(super) fn evaluated_query(
        &self,
        query: &QuerySpec,
        env: &Env<Par>,
    ) -> Result<QueryParams, InterpreterError> {
        let payload = query
            .payload
            .iter()
            .map(|value| self.evaluated_value(value, env))
            .collect::<Result<Vec<_>, _>>()?;
        let named = query
            .named
            .iter()
            .map(|(key, value)| Ok((key.clone(), self.evaluated_value(value, env)?)))
            .collect::<Result<BTreeMap<_, _>, InterpreterError>>()?;
        Ok(QueryParams { payload, named })
    }

    /// Hook H3: the produce of `eval_send` (P4 design C.3, readiness review §4, P5 design v3
    /// A.8).
    ///
    /// 1. The field `Send.params` is checked (`check_send_params`). A malformed field fails with
    ///    `Malformed`.
    /// 2. The channel routes with the use-context of the reducer.
    /// 3. On the default space, a persistent send to an op channel or to a handle aborts (A21).
    ///    A factory call gets its constructor as one list, and a call of `rho:lang:vector` gets
    ///    its method and operands as one list (I-18). A handle call keeps its params. Every other
    ///    channel, `rho:lang:vector` included, rejects params.
    /// 4. On a native space, the produce runs with `space_op`. Its named params go to the agent
    ///    in `ProduceOp::params` (`space_params`).
    ///    Positional params abort.
    /// 5. On a space that a user agent implements, the send becomes a call on the agent, which
    ///    routes as an ordinary send with no use-context (`route_send`).
    pub(super) fn reified_produce<'a>(
        &'a self,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        params: Option<SendParams>,
    ) -> Pin<
        Box<dyn Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + 'a>,
    > {
        // Added by decision 91: the datum carries the causal history of the task that sends
        // it, so a body that it fires knows that history (`Comm` of `SpaceCoordination.tla`).
        self.reified.record_item_history(&data.random_state);
        match self.route_send(chan, data, persistent, params) {
            Ok(route) => self.dispatch_send(route, persistent),
            Err(error) => Box::pin(std::future::ready(Err(error))),
        }
    }

    /// The operation of a routed send: the HEAD produce on the default space, or a produce on a
    /// collection of a native space.
    fn dispatch_send<'a>(
        &'a self,
        route: SendRoute,
        persistent: bool,
    ) -> Pin<
        Box<dyn Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + 'a>,
    > {
        match route {
            SendRoute::Host { chan, data } => self.produce(chan, data, persistent),
            SendRoute::Space(op) => Box::pin(self.space_op(SpaceOp::Produce(op), None)),
        }
    }

    /// DG-1 (P7): a routed channel of an ephemeral space that an ended deploy created fails
    /// before any job: a name with `DanglingName`, every other id with `DanglingHandle`, and a
    /// forged channel that the use-context of such a space routes with `DanglingHandle`.
    fn check_route_live(&self, channel: &Par, route: &Route) -> Result<(), SpaceError> {
        self.reified.check_live(channel)?;
        match route {
            Route::Space { space, .. } => self.reified.check_live_space(*space),
            Route::Default | Route::Agent { .. } => Ok(()),
        }
    }

    /// Routes one send (P4 design C.3; P8 design v2 TS-1 to TS-3).
    ///
    /// A send on a space that a user agent implements becomes the call
    /// `A'!(sink, "produce", raw, [d1, …, dk])` of [`user_agent::produce_call`]. The checks of
    /// TS-3 come first: the params, the route, DG-1, the Seq scan of the data and of `raw`,
    /// `!!` and params. The call is an ordinary send with no use-context (AG-4), so the next
    /// round of the loop routes it: R1 sends it to the default space, and R4 to an inner agent.
    /// The tag of an inner agent is a strict subterm of the tag of its outer agent, so the loop
    /// ends. A call round skips the Seq scan: its data hold only the sink, the method name, `raw`
    /// and the data that the first round scanned, and no call channel is a handle, so the scan
    /// has no exemption for the call.
    fn route_send(
        &self,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        params: Option<SendParams>,
    ) -> Result<SendRoute, InterpreterError> {
        self.route_send_from(&self.space_ctx, chan, data, persistent, false, params)
    }

    /// The loop of `route_send` from the use-context `context`. `scanned` is true for a call
    /// whose data the caller has scanned already (P8 step 3: the call of a translated receive,
    /// whose raw channels the translation scanned).
    fn route_send_from(
        &self,
        context: &SpaceCtx,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        scanned: bool,
        params: Option<SendParams>,
    ) -> Result<SendRoute, InterpreterError> {
        let seq = self.reified.seq_spaces();
        let mut ctx = context;
        let (mut chan, mut data, mut persistent) = (chan, data, persistent);
        let mut scanned = scanned;
        loop {
            let route = route::route(ctx, &chan)?;
            // A21 judges the form of the send, so it comes before the liveness check of DG-1.
            if matches!(route, Route::Default) {
                check_persistent_send(&chan, persistent)?;
            }
            self.check_route_live(&chan, &route)?;
            // SQ-2 (P7): while the evaluation holds a `seq` space, a send whose data holds one
            // of its names aborts before any mutation.
            if !seq.is_empty() && !scanned {
                seq::check_send(&chan, &data.pars, &seq)?;
                seq::check_params(&chan, &data.pars, params.as_ref(), &seq)?;
            }
            match route {
                Route::Agent { agent, raw } => {
                    // A5: the scan also covers the raw channel, which the call carries as data.
                    if !seq.is_empty() {
                        seq::check_send(&chan, std::slice::from_ref(&raw), &seq)?;
                    }
                    if persistent {
                        return Err(ReifiedReduceError::PersistentSendOnAgentSpace.into());
                    }
                    if params.is_some() {
                        return Err(ReifiedReduceError::ParamsUnsupportedOnAgentSpace.into());
                    }
                    let (call, call_data) = user_agent::produce_call(&agent, raw, data)?;
                    ctx = &NO_CONTEXT;
                    (chan, data, persistent) = (call, call_data, false);
                    scanned = true;
                }
                route => return self.route_send_off_agent(route, chan, data, persistent, params),
            }
        }
    }

    /// The route of a send to the default space or to a native space (P4 design C.3).
    fn route_send_off_agent(
        &self,
        route: Route,
        chan: Par,
        data: ListParWithRandom,
        persistent: bool,
        params: Option<SendParams>,
    ) -> Result<SendRoute, InterpreterError> {
        match route {
            Route::Default => {
                let data = match (op_of(&chan), handle_of(&chan), params) {
                    (Some(op), _, params) if is_factory_op(op) => {
                        reject_positional(params.as_ref())?;
                        pack_arguments(append_params(data, params)?)
                    }
                    (Some(op), _, None) if packs_arguments(op) => pack_arguments(data),
                    (_, Some(_), Some(params)) => {
                        reject_positional(Some(&params))?;
                        append_params(data, Some(params))?
                    }
                    (_, Some(_), None) => data,
                    (_, _, Some(_)) => return Err(ReifiedReduceError::ParamsUnsupported.into()),
                    (_, _, None) => data,
                };
                Ok(SendRoute::Host { chan, data })
            }
            Route::Space { space, key } => {
                let params = match params {
                    None => BTreeMap::new(),
                    Some(params) => space_params(params)?,
                };
                Ok(SendRoute::Space(ProduceOp {
                    space,
                    key,
                    channel: chan,
                    data,
                    persistent,
                    params,
                    reissued_ord: None,
                }))
            }
            Route::Agent { .. } => Err(InterpreterError::BugFoundError(
                "an agent route reached the route of a native send".to_string(),
            )),
        }
    }

    /// The consume of `eval_receive` (P4 design C.3, P5 design v3 A.8). It takes the parameters
    /// of `consume`.
    ///
    /// Outside a use-context, a receive whose channels all route to the default space and whose
    /// binds hold no query calls `consume` with identical arguments. Otherwise the body is wrapped
    /// in a use block of the use-context first. Then each bind is routed, and the routes decide:
    ///
    /// * Every channel on the default space and no query: `consume` with the wrapped body.
    /// * A query on the default space: `QuerySpecUnsupported`.
    /// * One channel on a native space: a consume with `space_op`, with the query of the bind.
    ///   The agent checks the query against the schema of its discipline.
    /// * Two or more channels on one native space: a join with `space_op`, with the query of each
    ///   bind (P5c, decision 29). The join engine runs it.
    /// * Every channel on one user agent: the translation T_recv (P8, design v2 TR-1 to TR-7) in
    ///   `agent_consume`, or `QuerySpecUnsupportedOnAgentSpace` when a bind has a query.
    /// * Every other join: `CrossSpaceJoin`.
    pub(in crate::rust::interpreter) fn reified_consume<'a>(
        &'a self,
        binds: Vec<(BindPattern, Par)>,
        body: ParWithRandom,
        persistent: bool,
        peek: bool,
        guard: Option<Par>,
        queries: Vec<Option<QueryParams>>,
    ) -> Pin<
        Box<dyn Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + 'a>,
    > {
        // Added by decision 91: the continuation carries the causal history of the task that
        // stores it, so its body knows that history (`Comm` of `SpaceCoordination.tla`).
        self.reified.record_item_history(&body.random_state);
        if self.space_ctx.is_none()
            && queries.iter().all(Option::is_none)
            && binds
                .iter()
                .all(|(_, channel)| routes_to_default_without_context(channel))
        {
            return self.consume(binds, body, persistent, peek, guard);
        }
        let seal = match self.continuation_seal(&body) {
            Ok(seal) => seal,
            Err(error) => return Box::pin(std::future::ready(Err(error))),
        };
        let ParWithRandom { body, random_state } = body;
        let body = ParWithRandom {
            body: body.map(|body| wrap_body(&self.space_ctx, body)),
            random_state,
        };
        match self.route_receive(binds, queries) {
            Ok(ReceiveRoute::Host(binds)) => self.consume(binds, body, persistent, peek, guard),
            Ok(ReceiveRoute::Space {
                space,
                key,
                channel,
                pattern,
                query,
            }) => Box::pin(self.space_op(
                SpaceOp::Consume(ConsumeOp {
                    space,
                    key,
                    channel,
                    pattern,
                    body,
                    persistent,
                    peek,
                    guard,
                    query,
                    seal,
                    stored: self.stored_seal(),
                    reissued_ord: None,
                }),
                None,
            )),
            Ok(ReceiveRoute::Join { space, binds }) => Box::pin(self.space_op(
                SpaceOp::Join(JoinOp {
                    space,
                    binds,
                    body,
                    persistent,
                    peek,
                    guard,
                    seal,
                    stored: self.stored_seal(),
                    reissued_ords: None,
                }),
                None,
            )),
            Ok(ReceiveRoute::Agent { agent, binds }) => {
                Box::pin(self.agent_consume(agent, binds, body, persistent, peek, guard))
            }
            Err(error) => Box::pin(std::future::ready(Err(error))),
        }
    }

    /// T_recv (P8, design v2 W3): a receive on a space that the user agent `agent` implements.
    /// The raw channels are scanned for seq names first (A5). Then the receive makes, in this
    /// order, one persistent matcher receive for each bind, the body receive, and the call on
    /// the agent (TR-7). The receives are on fresh capability ids, so they fire nothing, and the
    /// call, which can fire, comes last (F16). The call routes as
    /// an ordinary send with no use-context, and the translation scanned its data.
    async fn agent_consume(
        &self,
        agent: Par,
        binds: Vec<AgentBind>,
        body: ParWithRandom,
        persistent: bool,
        peek: bool,
        guard: Option<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        let seq = self.reified.seq_spaces();
        if !seq.is_empty() {
            for bind in &binds {
                seq::check_send(&agent, std::slice::from_ref(&bind.raw), &seq)?;
            }
        }
        let ReceiveTranslation {
            matchers,
            body,
            call_channel,
            call,
        } = user_agent::translate_receive(
            &agent,
            binds,
            body,
            persistent,
            peek,
            guard,
            self.stored_seal(),
        )?;
        for matcher in matchers {
            self.consume(
                vec![(matcher.pattern, matcher.channel)],
                matcher.continuation,
                matcher.persistent,
                false,
                None,
            )
            .await?;
        }
        self.consume(
            vec![(body.pattern, body.channel)],
            body.continuation,
            body.persistent,
            false,
            None,
        )
        .await?;
        let route = self.route_send_from(&NO_CONTEXT, call_channel, call, false, true, None)?;
        self.dispatch_send(route, false).await
    }

    /// Routes the channel of each bind, in bind order. Then the routes decide the target of the
    /// receive (`single_bind_route`, `join_route`).
    fn route_receive(
        &self,
        binds: Vec<(BindPattern, Par)>,
        queries: Vec<Option<QueryParams>>,
    ) -> Result<ReceiveRoute, InterpreterError> {
        let mut routed = Vec::with_capacity(binds.len());
        for ((pattern, channel), query) in binds.into_iter().zip(queries) {
            let route = self.route_channel(&channel)?;
            self.check_route_live(&channel, &route)?;
            routed.push(RoutedBind {
                pattern,
                channel,
                query,
                route,
            });
        }
        match <[RoutedBind; 1]>::try_from(routed) {
            Ok([bind]) => single_bind_route(bind),
            Err(routed) => join_route(routed),
        }
    }

    /// Hook of `eval_new` (P8, design v2 W4 and section 16). `eval_new` has drawn every name of
    /// the `new` into `bound`, and `rand` is the random state after the draws. A `new` with space
    /// annotations runs `eval_annotated_new`. Inside the use-context of a user agent, every plain
    /// binder is an agent binder, and the `new` runs the translation T_new (`agent_new`). Inside
    /// the use-context of a native space, every plain binder moves into that space
    /// (`new_in_spaces`). Then `P` is evaluated with the random state after the draws, as
    /// `eval_new` does. Only the Reified paths are boxed, so the evaluation future of an ordinary
    /// `new` keeps its layout.
    pub(super) async fn reified_new(
        &self,
        new: New,
        env: &Env<Par>,
        bound: Env<Par>,
        rand: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        if !new.space_types.is_empty() {
            return self.eval_annotated_new(new, env, bound, rand).await;
        }
        match self.space_ctx.as_deref() {
            None => self.eval(unwrap_option_safe(new.p)?, &bound, rand).await,
            Some(UseTarget {
                kind: UseKind::Native(space),
                ..
            }) => {
                let space = *space;
                Box::pin(async move {
                    let allocation = self.plan_allocation(
                        native_agent(),
                        &new,
                        env,
                        bound,
                        &rand,
                        BinderSpaces::All(space),
                    )?;
                    self.new_in_spaces(
                        allocation,
                        Box::new(move |reducer, bound| {
                            Box::pin(async move {
                                reducer.eval(unwrap_option_safe(new.p)?, &bound, rand).await
                            })
                        }),
                    )
                    .await
                })
                .await
            }
            Some(UseTarget {
                space,
                kind: UseKind::Agent,
            }) => {
                let binders = plain_binders(&new)?;
                let agents = vec![Some(space.clone()); binders];
                let spaces = vec![None; binders];
                Box::pin(self.agent_new(&new, env, bound, rand, &spaces, agents)).await
            }
        }
    }

    /// T_new (P8, design v2 W4, TN-1 to TN-5): a `new` with agent binders. `spaces` holds the
    /// native space of each plain binder or `None`, and `agents` holds the reference of the
    /// agent of each plain binder or `None`. A binder has at most one of the two.
    ///
    /// 1. TN-1: `eval_new` has drawn every name into `bound`. The allocation jobs of the native
    ///    spaces run (`new_in_spaces`). Native and default names equal the names of HEAD, and
    ///    the names that HEAD drew for agent binders stay unused.
    /// 2. TN-3: `P_closed` is `P` with its outer variables substituted, in the environment
    ///    shifted by the binders, and it gets the wrapper of the use-context of the `new`.
    /// 3. TN-2 and TN-4: the translation (`user_agent::translate_new`) builds the calls
    ///    `A'!(r_a, "gensym")` and the resume term under `base = Xlate.derive(R′)`, with `R′` the
    ///    random state after the draws.
    /// 4. The synthesized `Par` is evaluated with no use-context, with the state
    ///    `base.split_byte(7)`. Each call and the resume term are terms of their own, so each
    ///    gets its own random state.
    async fn agent_new(
        &self,
        new: &New,
        env: &Env<Par>,
        bound: Env<Par>,
        rand: Blake2b512Random,
        spaces: &[Option<NativeSpace>],
        agents: Vec<Option<Par>>,
    ) -> Result<(), InterpreterError> {
        let allocation = self.plan_allocation(
            native_agent(),
            new,
            env,
            bound,
            &rand,
            BinderSpaces::Each(spaces),
        )?;
        let (new, outer) = (new.clone(), env.clone());
        self.new_in_spaces(
            allocation,
            Box::new(move |reducer, bound| {
                Box::pin(async move {
                    let binders: Vec<AgentBinder> = agents
                        .into_iter()
                        .enumerate()
                        .filter_map(|(index, agent)| {
                            agent.map(|agent| AgentBinder { index, agent })
                        })
                        .collect();
                    let bind_count = usize::try_from(new.bind_count).map_err(|_| {
                        InterpreterError::ReduceError(
                            "new binding count cannot be negative".to_string(),
                        )
                    })?;
                    let body = unwrap_option_safe(new.p)?;
                    let closed = reducer.substitute.substitute_and_charge(
                        body,
                        0,
                        &outer.shift(new.bind_count),
                    )?;
                    let closed = wrap_body(&reducer.space_ctx, closed);
                    let base = RandomPurpose::Xlate.derive(&rand);
                    let NewTranslation { par, random } = user_agent::translate_new(
                        &bound,
                        outer.level(),
                        bind_count,
                        &binders,
                        closed,
                        &base,
                    )?;
                    let mut unscoped = reducer;
                    unscoped.space_ctx = None;
                    unscoped.eval(par, &Env::new(), random).await
                })
            }),
        )
        .await
    }

    /// Moves each plain binder of a `new` that has a space into it (P5d, F11). Then it runs
    /// `rest` with the names:
    ///
    /// 1. `eval_new` has drawn every name into the environment of `allocation`.
    /// 2. The plain binders that have a space form one group for each distinct space, in the
    ///    order of the first binder of each space (`plan_allocation`).
    /// 3. Each group runs one allocation job of the agent (`ReifiedRuntime::allocate`), in group
    ///    order. The job reads the config of the space, so a missing space fails with
    ///    `DanglingHandle`. Play and replay run the job too.
    /// 4. A store without an allocator answers `Baseline`. Each binder of the group keeps the
    ///    draw `r` of HEAD as its tail, and `GPrivate(r)` becomes `GPrivate(E0‖N‖sid‖r)`. An
    ///    Array or a Vector space gives one index `i` for each binder of the group, in binder
    ///    order. The name becomes `GPrivate(E0‖N‖sid‖u64_be(i))`.
    ///
    /// Each job takes the random state after the draws of HEAD, and no job draws. So the body
    /// gets the random state of HEAD. Each job carries the stored seal of the `new`, so the
    /// process pays for its allocation (cost mapping C1.3).
    ///
    /// Decision D28 (cost mapping C1.4): under a firing, the agent charges the first row of each
    /// job now ([`Self::charge_first_allocation_rows`]). Then the jobs and `rest` run as one
    /// deferred operation of the firing, as a host produce or consume runs after the firing.
    async fn new_in_spaces(
        &self,
        allocation: NewAllocation,
        rest: AfterNew,
    ) -> Result<(), InterpreterError> {
        match (allocation.groups.spaces.as_slice(), membrane::firing()) {
            ([_, ..], Some(firing)) => {
                let allocation = self.charge_first_allocation_rows(allocation).await?;
                let reducer = self.clone();
                firing.defer(Box::pin(seq::inherit(seal::within(
                    seal::current(),
                    async move {
                        let names = reducer.run_allocation(allocation).await?;
                        reducer.finish_new(names, rest).await
                    },
                ))));
                Ok(())
            }
            ([], _) | (_, None) => {
                let names = self.run_allocation(allocation).await?;
                self.clone().finish_new(names, rest).await
            }
        }
    }

    /// Steps 1 and 2 of [`Self::new_in_spaces`]. It groups the plain binders of `new` by space
    /// with the spaces `spaces`. DG-1: an ephemeral space that an ended deploy created fails
    /// before any job, in the order of the groups.
    fn plan_allocation(
        &self,
        agent: Arc<dyn SpaceAgent>,
        new: &New,
        env: &Env<Par>,
        bound: Env<Par>,
        rand: &Blake2b512Random,
        spaces: BinderSpaces<'_>,
    ) -> Result<NewAllocation, InterpreterError> {
        let groups = BinderGroups::new(plain_binders(new)?, spaces)?;
        for (space, _) in &groups.spaces {
            self.reified.check_live_space(*space)?;
        }
        let allocated = Vec::with_capacity(groups.spaces.len());
        Ok(NewAllocation {
            agent,
            groups,
            env: env.clone(),
            bound,
            random_state: rand.to_bytes(),
            stored: self.stored_seal(),
            allocated,
            envs: VecDeque::new(),
        })
    }

    /// Decision D28 (cost mapping C1.4): under a firing, the agent charges the first row of each
    /// allocation job of `allocation` now, in group order
    /// (`SpaceAgent::charge_first_allocation_row`). Each job keeps the environment of its charge,
    /// so its own charge of the first row is then a no-op (`JobCharges::charge_first`).
    async fn charge_first_allocation_rows(
        &self,
        mut allocation: NewAllocation,
    ) -> Result<NewAllocation, InterpreterError> {
        let mut envs = VecDeque::with_capacity(allocation.groups.spaces.len());
        for &(space, count) in &allocation.groups.spaces {
            let env = self.reified.space_env(OpOrigin::Program)?;
            allocation
                .agent
                .charge_first_allocation_row(&env, &allocation.op(space, count))
                .await?;
            envs.push_back(env);
        }
        allocation.envs = envs;
        Ok(allocation)
    }

    /// Step 3 of [`Self::new_in_spaces`]. It runs the allocation job of each group in group
    /// order, from the first group without a result. A job takes its environment from
    /// `allocation`, or a new one. An allocation gives exactly the binder count of its group, or
    /// the space is `Inconsistent`.
    async fn run_allocation(
        &self,
        mut allocation: NewAllocation,
    ) -> Result<NewNames, InterpreterError> {
        while let Some(&(space, count)) = allocation.groups.spaces.get(allocation.allocated.len()) {
            let env = match allocation.envs.pop_front() {
                Some(env) => env,
                None => self.reified.space_env(OpOrigin::Program)?,
            };
            let op = allocation.op(space, count);
            let end = self
                .reified
                .allocate(Arc::clone(&allocation.agent), &env, op)
                .await?;
            match end {
                JobEnd::Done(None) => allocation.allocated.push(None),
                JobEnd::Done(Some(Allocated::Names(indices))) => {
                    match u64::try_from(indices.len()) {
                        Ok(allocated) if allocated == count => {
                            allocation.allocated.push(Some(indices))
                        }
                        Ok(_) | Err(_) => {
                            return Err(SpaceError::Inconsistent(
                                "an allocation gave another number of names than its binders",
                            )
                            .into())
                        }
                    }
                }
                JobEnd::Done(Some(Allocated::Withheld)) | JobEnd::Cut => {
                    return Ok(NewNames::Stopped)
                }
                JobEnd::NotReady(ticket) => {
                    let store = env.store.clone();
                    allocation.envs.push_front(env);
                    return Ok(NewNames::NotReady {
                        allocation,
                        ticket,
                        store,
                    });
                }
            }
        }
        allocation.bind().map(NewNames::Bound)
    }

    /// Step 4 of [`Self::new_in_spaces`]. It runs `rest` with the bound names. A stopped
    /// allocation ends the `new` without an error. A job that is not ready parks the rest of the
    /// `new` (R.5 of the replay design).
    fn finish_new(
        self,
        names: NewNames,
        rest: AfterNew,
    ) -> Pin<Box<dyn Future<Output = Result<(), InterpreterError>> + std::marker::Send>> {
        Box::pin(async move {
            match names {
                NewNames::Bound(bound) => rest(self, bound).await,
                NewNames::Stopped => Ok(()),
                NewNames::NotReady {
                    allocation,
                    ticket,
                    store,
                } => {
                    let step = async move {
                        let names = self.run_allocation(allocation).await?;
                        self.finish_new(names, rest)
                            .await
                            .map(|()| DispatchType::Skip)
                    };
                    Self::park_space_step(&store, ticket, step)
                }
            }
        })
    }

    /// The names of `new` after its allocation jobs, as [`Self::new_in_spaces`] binds them. The
    /// tests read the names without a body. A test runs in play, so each job ends.
    #[cfg(test)]
    async fn allocate_in_spaces(
        &self,
        agent: Arc<dyn SpaceAgent>,
        new: &New,
        env: &Env<Par>,
        bound: Env<Par>,
        rand: &Blake2b512Random,
        spaces: BinderSpaces<'_>,
    ) -> Result<Env<Par>, InterpreterError> {
        let allocation = self.plan_allocation(agent, new, env, bound, rand, spaces)?;
        match self.run_allocation(allocation).await? {
            NewNames::Bound(bound) => Ok(bound),
            NewNames::Stopped | NewNames::NotReady { .. } => Err(InterpreterError::BugFoundError(
                "an allocation of play binds its names".to_string(),
            )),
        }
    }

    /// Runs one operation on a collection of a native space as one space job, then
    /// dispatches its fires and its re-issue (P4 design C.3). The routed sends and receives and
    /// the handle methods reach a space through this method. `then` is the work of the caller
    /// after the operation, for example the reply of a handle method. It runs as the last branch
    /// of the outcome (see `dispatch_space_outcome`).
    pub(crate) async fn space_op(
        &self,
        op: SpaceOp,
        then: Option<DispatchFuture<'static>>,
    ) -> Result<DispatchType, InterpreterError> {
        self.space_op_from(op, then, OpOrigin::Program).await
    }

    /// [`Self::space_op`] with the origin `origin` of the operation (P7, SQ-3). The re-issue
    /// branch of a dispatch runs its operation as an internal job, so the Seq rules do not count
    /// it as a use.
    ///
    /// Decision D28 (cost mapping C1.4): under a firing, the agent charges the first row of the
    /// operation now (`SpaceAgent::charge_first_row`). Then the job runs as a deferred operation
    /// of the firing, under the seal and the seq history of the caller. The job is not
    /// precharged, because its own charge of the first row is then a no-op
    /// (`JobCharges::charge_first`). A host produce or consume defers at the same point.
    async fn space_op_from(
        &self,
        op: SpaceOp,
        then: Option<DispatchFuture<'static>>,
        origin: OpOrigin,
    ) -> Result<DispatchType, InterpreterError> {
        let agent = native_agent();
        let env = self.reified.space_env(origin)?;
        match membrane::firing() {
            Some(firing) => {
                agent.charge_first_row(&env, &op).await?;
                let job = self.clone().space_job(agent, env, op, then);
                firing.defer(Box::pin(seq::inherit(seal::within(
                    seal::current(),
                    async move { job.await.map(drop) },
                ))));
                Ok(DispatchType::Skip)
            }
            None => self.clone().space_job(agent, env, op, then).await,
        }
    }

    /// Runs the job of `op` with `agent` in the environment `env`, then dispatches its outcome
    /// with `then` (R.5 of the replay design). A job whose record ends dispatches nothing. A job
    /// of rigged replay that is not ready parks a step. The step runs the job again from step 1
    /// with the same environment, which keeps the charge of the first row. A job of play never
    /// parks, so it keeps no copy of `op`.
    fn space_job(
        self,
        agent: Arc<dyn SpaceAgent>,
        env: SpaceEnv,
        op: SpaceOp,
        then: Option<DispatchFuture<'static>>,
    ) -> DispatchFuture<'static> {
        Box::pin(async move {
            let retry = match env.store.mode() {
                SpaceMode::Play => None,
                SpaceMode::Replay | SpaceMode::Reporting => Some(op.clone()),
            };
            let end = self.reified.run_op(Arc::clone(&agent), &env, op).await?;
            match end {
                JobEnd::Done(outcome) => self.dispatch_space_outcome(outcome, then).await,
                JobEnd::Cut => Ok(DispatchType::Skip),
                JobEnd::NotReady(ticket) => {
                    let op = retry.ok_or_else(|| {
                        InterpreterError::BugFoundError(
                            "a space job of play is not ready".to_string(),
                        )
                    })?;
                    let store = env.store.clone();
                    let step = self.clone().space_job(agent, env, op, then);
                    Self::park_space_step(&store, ticket, step)?;
                    Ok(DispatchType::Skip)
                }
            }
        })
    }

    /// Parks `step` on the ticket `ticket` of `store` (R.5 of the replay design). The waker of
    /// the ticket spawns `step` as a task of the deferred-dispatch scope of the caller. The
    /// commit that wakes it runs the waker in a task of that scope, so the drain of `inj` awaits
    /// the step. The step keeps the seal, the funding, the firing and the seq history of the
    /// caller. When the missing positions were used before the park, the waker runs at once.
    pub(crate) fn park_space_step<F>(
        store: &ParSpaceStore,
        ticket: Box<ReplayTicket>,
        step: F,
    ) -> Result<(), InterpreterError>
    where
        F: Future<Output = Result<DispatchType, InterpreterError>> + std::marker::Send + 'static,
    {
        let scope = super::DEFERRED_DISPATCHES
            .try_with(Arc::clone)
            .map_err(|_| {
                InterpreterError::BugFoundError(
                    "a parked space job has no dispatch scope".to_string(),
                )
            })?;
        let step = seq::inherit(seal::inherit(step));
        let waker: ReplayWaker = Box::new(move || {
            let handle = super::AbortOnDrop(tokio::spawn(
                super::DEFERRED_DISPATCHES.scope(Arc::clone(&scope), step),
            ));
            scope.push(handle);
        });
        match store.park(ticket, waker).map_err(SpaceError::from)? {
            ParkOutcome::Parked => Ok(()),
            ParkOutcome::Retry(waker) => {
                waker();
                Ok(())
            }
        }
    }

    /// Dispatches the fires of a committed space operation, runs its re-issue and then the
    /// work `then` of the caller (P4 design C.3, readiness review H6).
    ///
    /// Each fire dispatches its continuation with the matched data, as a HEAD COMM does. A peek
    /// fire removes its non-persistent records, and the agent stores each one again in the same
    /// transaction (decision 45, Rule E). So a dispatch never produces a datum again, and it
    /// makes no `produce_peeks` call.
    ///
    /// The fires, the re-issue and `then` go out as a host COMM sends its dispatch and its
    /// re-issue (`continue_produce_process`). A single fire without a re-issue and without `then`
    /// goes through `dispatch_or_defer`, and `then` without fires and without a re-issue runs
    /// directly. Otherwise each fire is a `dispatch_task`, and the re-issue (a new `space_op`)
    /// runs under `restore_scope`. A job that did not use the charge of its first row re-issues
    /// under `membrane::precharged` too (decision D13). `join_comm_tasks` runs the branches as
    /// tasks of the dispatch scope: the fires in staging order, then the re-issue, then `then`.
    pub(crate) fn dispatch_space_outcome<'a>(
        &'a self,
        outcome: SpaceOutcome,
        then: Option<DispatchFuture<'static>>,
    ) -> DispatchFuture<'a> {
        Box::pin(async move {
            // Changed by decision 98: the runtime published the mirror writes of play at the commit
            // (P6 step 7b), so a dispatch reads only the fires and the re-issue.
            let SpaceOutcome { fires, reissue, .. } = outcome;
            if fires.is_empty() && reissue.is_none() {
                return match then {
                    Some(then) => then.await,
                    None => Ok(DispatchType::Skip),
                };
            }
            let is_replay = self.space.is_replay().await;
            let fires = match (
                <[SpaceFire; 1]>::try_from(fires),
                reissue.is_some() || then.is_some(),
            ) {
                (Ok([fire]), false) => {
                    let (continuation, data) = dispatch_parts(fire);
                    return self
                        .dispatch_or_defer(continuation.into(), data, is_replay, Vec::new())
                        .await;
                }
                (Ok(fire), true) => Vec::from(fire),
                (Err(fires), _) => fires,
            };
            let mut branches: Vec<DispatchFuture<'static>> = Vec::with_capacity(
                fires.len() + usize::from(reissue.is_some()) + usize::from(then.is_some()),
            );
            for fire in fires {
                let (continuation, data) = dispatch_parts(fire);
                branches.extend(self.dispatch_task(
                    continuation.into(),
                    data,
                    is_replay,
                    Vec::new(),
                ));
            }
            if let Some(SpaceReissue {
                op,
                cause: _,
                precharged,
            }) = reissue
            {
                let reducer = self.clone();
                let restored = reissued_random_state(&op).to_vec();
                let reissued =
                    async move { reducer.space_op_from(op, None, OpOrigin::Internal).await };
                let branch: DispatchFuture<'static> = match precharged {
                    true => Box::pin(super::restore_scope(
                        &restored,
                        membrane::precharged(reissued),
                    )),
                    false => Box::pin(super::restore_scope(&restored, reissued)),
                };
                branches.push(branch);
            }
            branches.extend(then);
            super::join_comm_tasks(branches).await
        })
    }
}

#[cfg(test)]
impl DebruijnInterpreter {
    /// Runs `future` in a deferred-dispatch scope, as `inj` runs a deploy term. Then it awaits
    /// the deferred tasks of the scope until none is left. It returns the result of `future` and
    /// the errors of the deferred tasks in the order of the drain.
    pub(crate) async fn with_dispatch_scope<T>(
        future: impl Future<Output = T>,
    ) -> (T, Vec<InterpreterError>) {
        let scope = Arc::new(super::DeferredDispatches::default());
        let _close_on_drop = super::CloseOnDrop(scope.clone());
        let result = super::DEFERRED_DISPATCHES
            .scope(scope.clone(), future)
            .await;
        let mut errors = Vec::new();
        while let Some(handle) = scope.pop() {
            match handle.await {
                Ok(Err(error)) => errors.push(error),
                Err(join) => errors.push(super::join_error(join)),
                Ok(Ok(_)) => {}
            }
        }
        (result, errors)
    }
}

/// Hook H4: checks the query of a receive bind before `unbundle_receive` checks its bundle. A
/// malformed query fails with `Malformed`. Every other bind passes, and the query travels with
/// its bind to `reified_consume` (P5 design v3 A.8).
pub(super) fn reject_query_source(query: Option<&QuerySpec>) -> Result<(), InterpreterError> {
    match query {
        Some(query) => {
            check_query_spec(query).map_err(|error| ReifiedReduceError::Malformed(error).into())
        }
        None => Ok(()),
    }
}

/// True when `channel` routes to the default space outside every `use` block: every class except
/// a space name (R3) and an agent-tagged name (R4). The check allocates nothing.
fn routes_to_default_without_context(channel: &Par) -> bool {
    !matches!(
        classify_channel(channel),
        ChannelClass::SpaceName(_) | ChannelClass::AgentTagged
    )
}

/// The target of a receive with one bind. A query on the default space has no meaning, so it
/// fails with `QuerySpecUnsupported`. A bind on a user agent is translated (P8, design v2 TR-1),
/// and a query on it fails with `QuerySpecUnsupportedOnAgentSpace` (TR-2).
fn single_bind_route(bind: RoutedBind) -> Result<ReceiveRoute, InterpreterError> {
    match bind {
        RoutedBind {
            pattern,
            channel,
            query: None,
            route: Route::Default,
        } => Ok(ReceiveRoute::Host(vec![(pattern, channel)])),
        RoutedBind {
            query: Some(_),
            route: Route::Default,
            ..
        } => Err(ReifiedReduceError::QuerySpecUnsupported.into()),
        RoutedBind {
            pattern,
            channel,
            query,
            route: Route::Space { space, key },
        } => Ok(ReceiveRoute::Space {
            space,
            key,
            channel,
            pattern,
            query,
        }),
        RoutedBind {
            pattern,
            channel: _,
            query: None,
            route: Route::Agent { agent, raw },
        } => Ok(ReceiveRoute::Agent {
            agent,
            binds: vec![AgentBind { pattern, raw }],
        }),
        RoutedBind {
            query: Some(_),
            route: Route::Agent { .. },
            ..
        } => Err(ReifiedReduceError::QuerySpecUnsupportedOnAgentSpace.into()),
    }
}

/// The target of a receive with any number of binds other than one. When every channel routes
/// to the default space, the receive is the HEAD consume, or `QuerySpecUnsupported` when a bind
/// has a query. When every channel routes to one native space, the receive is a join of that
/// space, with the query of each bind (P5c, decision 29). When every channel routes to one user
/// agent, the receive is translated (P8, design v2 TR-1), or it fails with
/// `QuerySpecUnsupportedOnAgentSpace` when a bind has a query (TR-2). Every other join fails
/// with `CrossSpaceJoin`.
fn join_route(routed: Vec<RoutedBind>) -> Result<ReceiveRoute, InterpreterError> {
    match (
        routed
            .iter()
            .all(|bind| matches!(bind.route, Route::Default)),
        routed.iter().any(|bind| bind.query.is_some()),
    ) {
        (true, false) => Ok(ReceiveRoute::Host(
            routed
                .into_iter()
                .map(|bind| (bind.pattern, bind.channel))
                .collect(),
        )),
        (true, true) => Err(ReifiedReduceError::QuerySpecUnsupported.into()),
        (false, _) => match one_space(&routed) {
            Some(space) => {
                let width = routed.len();
                let binds: Vec<JoinBind> = routed.into_iter().filter_map(join_bind).collect();
                match binds.len() == width {
                    true => Ok(ReceiveRoute::Join { space, binds }),
                    false => Err(InterpreterError::BugFoundError(
                        "a join on one space has a bind of another route".to_string(),
                    )),
                }
            }
            None => match one_agent(&routed) {
                Some(_) if routed.iter().any(|bind| bind.query.is_some()) => {
                    Err(ReifiedReduceError::QuerySpecUnsupportedOnAgentSpace.into())
                }
                Some(agent) => Ok(ReceiveRoute::Agent {
                    agent,
                    binds: routed.into_iter().filter_map(agent_bind).collect(),
                }),
                None => Err(ReifiedReduceError::CrossSpaceJoin.into()),
            },
        },
    }
}

/// The agent of a join whose channels all route to one user agent, or `None` (P8, design v2
/// TR-1). Two routes name one agent when their references are equal (AG-3). The references
/// come from substituted terms, which are sorted, so the comparison is the comparison of sorted
/// `Par`s.
fn one_agent(routed: &[RoutedBind]) -> Option<Par> {
    let first = match routed.first().map(|bind| &bind.route) {
        Some(Route::Agent { agent, .. }) => agent,
        Some(Route::Default | Route::Space { .. }) | None => return None,
    };
    for bind in &routed[1..] {
        match &bind.route {
            Route::Agent { agent, .. } => {
                if agent != first {
                    return None;
                }
            }
            Route::Default | Route::Space { .. } => return None,
        }
    }
    Some(first.clone())
}

/// The bind of a translated receive of a bind that routes to a user agent, or `None` for
/// another route.
fn agent_bind(bind: RoutedBind) -> Option<AgentBind> {
    match bind.route {
        Route::Agent { raw, .. } => Some(AgentBind {
            pattern: bind.pattern,
            raw,
        }),
        Route::Default | Route::Space { .. } => None,
    }
}

/// The bind of a join of a bind that routes to a native space, or `None` for another route.
fn join_bind(bind: RoutedBind) -> Option<JoinBind> {
    match bind.route {
        Route::Space { key, .. } => Some(JoinBind {
            key,
            channel: bind.channel,
            pattern: bind.pattern,
            query: bind.query,
        }),
        Route::Default | Route::Agent { .. } => None,
    }
}

/// The space of a join whose channels all route to one native space, or `None`.
fn one_space(routed: &[RoutedBind]) -> Option<NativeSpace> {
    let first = match routed.first().map(|bind| &bind.route) {
        Some(Route::Space { space, .. }) => *space,
        Some(Route::Default | Route::Agent { .. }) | None => return None,
    };
    routed
        .iter()
        .all(|bind| matches!(&bind.route, Route::Space { space, .. } if *space == first))
        .then_some(first)
}

/// Added by decision 112 (O-1): the EParams value of a send that a factory or a handle reads.
fn append_params(
    mut data: ListParWithRandom,
    params: Option<SendParams>,
) -> Result<ListParWithRandom, InterpreterError> {
    let trailing = params
        .as_ref()
        .map(encode_params)
        .transpose()
        .map_err(|error| {
            InterpreterError::BugFoundError(format!("checked params do not encode: {error}"))
        })?
        .flatten();
    data.pars.extend(trailing);
    Ok(data)
}

/// The params of a send on a factory or a handle can be named only.
fn reject_positional(params: Option<&SendParams>) -> Result<(), InterpreterError> {
    match params {
        Some(SendParams { positional, .. }) if !positional.is_empty() => {
            Err(SpaceError::PositionalParamsUnsupported.into())
        }
        Some(_) | None => Ok(()),
    }
}

/// The named params of a send to a collection of a native space (P5 design v3 A.8, C.1 item
/// 29). They go to the agent in `ProduceOp::params`. The params never enter the datum, so the
/// record holds the payload only. The agent checks their keys against
/// the schema of its discipline, and then their values, before the bump. So a queue, which takes
/// no send param, still fails with `UnknownParam`. Positional params abort, as on a factory or a
/// handle. An empty `SendParams` is an erased form, which the send hook rejects with `Malformed`.
fn space_params(params: SendParams) -> Result<BTreeMap<String, Par>, InterpreterError> {
    let SendParams { positional, named } = params;
    match (positional.is_empty(), named.is_empty()) {
        (false, _) => Err(SpaceError::PositionalParamsUnsupported.into()),
        (true, false) => Ok(named),
        (true, true) => Err(ReifiedReduceError::Malformed(
            ReifiedDecodeError::EmptyCanonicalForm {
                marker: Marker::Params,
            },
        )
        .into()),
    }
}

/// Packs the arguments of a call into `[ret, [x…]]`, so the process has the fixed arity 2
/// (I-18): a factory call, whose list holds its constructor with the params value
/// (`append_params`), and a call of `rho:lang:vector`, whose list holds its method and its
/// operands. A send without arguments is unchanged.
fn pack_arguments(data: ListParWithRandom) -> ListParWithRandom {
    let ListParWithRandom {
        pars,
        random_state,
        seal,
    } = data;
    let mut arguments = pars.into_iter();
    let pars = match arguments.next() {
        None => Vec::new(),
        Some(ret) => {
            let constructor: Vec<Par> = arguments.collect();
            let (locally_free, connective_used) = constructor.iter().fold(
                (Vec::new(), false),
                |(locally_free, connective_used), par| {
                    (
                        union(locally_free, par.locally_free.clone()),
                        connective_used || par.connective_used,
                    )
                },
            );
            vec![
                ret,
                new_elist_par(
                    constructor,
                    locally_free.clone(),
                    connective_used,
                    None,
                    locally_free,
                    connective_used,
                ),
            ]
        }
    };
    ListParWithRandom {
        pars,
        random_state,
        seal,
    }
}

/// The random state of the record that a re-issue stores again, as `restore_scope` takes it.
fn reissued_random_state(op: &SpaceOp) -> &[u8] {
    match op {
        SpaceOp::Produce(op) => &op.data.random_state,
        SpaceOp::Consume(op) => &op.body.random_state,
        SpaceOp::Join(op) => &op.body.random_state,
        SpaceOp::Settle(op) => &op.random_state,
    }
}

/// The continuation and the dispatch data of a fire.
fn dispatch_parts(fire: SpaceFire) -> (TaggedContinuation, DispatchData) {
    let SpaceFire {
        continuation,
        results,
    } = fire;
    let data = results
        .into_iter()
        .map(|result| {
            (
                result.channel,
                result.matched_datum,
                result.removed_datum,
                result.persistent,
            )
        })
        .collect();
    (continuation, data)
}

/// The number of plain binders of a `new` that `eval_new` accepted.
fn plain_binders(new: &New) -> Result<usize, InterpreterError> {
    usize::try_from(new.bind_count)
        .ok()
        .and_then(|binders| binders.checked_sub(new.uri.len()))
        .ok_or_else(|| {
            InterpreterError::ReduceError(
                "new URI binding count exceeds the total binding count".to_string(),
            )
        })
}

/// The environment level of plain binder `offset` of a `new` whose outer environment has the
/// level `level`. `eval_new` puts the plain binders first, from that level upward.
fn binder_level(level: i32, offset: usize) -> Result<i32, InterpreterError> {
    i32::try_from(offset)
        .ok()
        .and_then(|offset| level.checked_add(offset))
        .ok_or_else(|| {
            InterpreterError::BugFoundError("a new binder level does not fit in i32".to_string())
        })
}

/// The 32-byte id `r` of the name `name` that `eval_new` drew at `level`.
fn drawn_tail(name: &Par, level: i32) -> Result<[u8; 32], InterpreterError> {
    namespace::sole_gprivate_id(name)
        .and_then(|id| <[u8; 32]>::try_from(id).ok())
        .ok_or_else(|| {
            InterpreterError::BugFoundError(format!(
                "the new name at level {level} is not a 32-byte private name"
            ))
        })
}

/// No use-context: the context of a call on a user agent (P8, design v2 AG-4).
static NO_CONTEXT: SpaceCtx = None;

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, HashMap};

    use models::create_bit_vector;
    use models::rhoapi::expr::ExprInstance;
    use models::rhoapi::tagged_continuation::TaggedCont;
    use models::rhoapi::{
        Bundle, EEq, EList, ETuple, Expr, ReceiveBind, SealRecordProto, Send as SendProcess,
    };
    use models::rust::reified::builders::{new_space, query_spec, send_params, use_block};
    use models::rust::reified::params::SendParam;
    use models::rust::space_factory_urn::SpaceFactoryUrn;
    use models::rust::utils::{
        new_boundvar_par, new_bundle_par, new_etuple_par, new_freevar_par, new_gint_par,
        new_gstring_par,
    };
    use proptest::prelude::{any, prop_assert_eq, prop_oneof, Just, ProptestConfig, Strategy};
    use proptest::test_runner::{RngSeed, TestRunner};
    use prost::Message;
    use rspace_plus_plus::rspace::rspace::RSpace;
    use rspace_plus_plus::rspace::rspace_interface::{ISpace, RSpaceResult};
    use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
    use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;

    use super::*;
    use crate::rust::interpreter::accounting::cost_accounting::CostAccounting;
    use crate::rust::interpreter::accounting::costs::Cost;
    use crate::rust::interpreter::accounting::rev_stack::seal::{self, Origin, SealRecord};
    use crate::rust::interpreter::accounting::rev_stack::WalletOwner;
    use crate::rust::interpreter::external_services::ExternalServices;
    use crate::rust::interpreter::matcher::r#match::Matcher;
    use crate::rust::interpreter::reduce::DebruijnInterpreter;
    use crate::rust::interpreter::reified::costs::ReissueCause;
    use crate::rust::interpreter::reified::factory::handle_pattern;
    use crate::rust::interpreter::reified::route::route;
    use crate::rust::interpreter::reified::scope::SpaceCtx;
    use crate::rust::interpreter::reified::system_channels::MATCHER_OP_PROCESS;
    use crate::rust::interpreter::rho_runtime::{create_rho_runtime, RhoISpace};
    use crate::rust::interpreter::spaces::agent::SpaceCreation;
    use crate::rust::interpreter::spaces::namespace::{
        Durability, ReifiedId, AGENT_TAG, GET_SPACE_AGENT, HANDLE_OP, SID_LEN,
    };
    use crate::rust::interpreter::spaces::record::unwrap_datum;
    use crate::rust::interpreter::spaces::types::config::SpaceConfig;
    use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

    type ParRSpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

    /// A reducer over a fresh in-memory host, and the host.
    struct Fixture {
        host: ParRSpace,
        reducer: Arc<DebruijnInterpreter>,
    }

    async fn host() -> ParRSpace {
        let mut stores = InMemoryStoreManager::new();
        RSpace::create(
            stores.r_space_stores().await.expect("in-memory stores"),
            Arc::new(Box::new(Matcher)),
        )
        .expect("an in-memory space")
    }

    /// A reducer with the `Detached` runtime of `DebruijnInterpreter::new`.
    async fn detached() -> Fixture {
        let host = host().await;
        let session: RhoISpace = Arc::new(Box::new(host.clone()));
        let cost = CostAccounting::empty_cost();
        let reducer = DebruijnInterpreter::new(
            session,
            Arc::new(HashMap::new()),
            Arc::new(tokio::sync::RwLock::new(HashMap::new())),
            Arc::new(HashMap::new()),
            cost.clone(),
        );
        cost.set(Cost::create(i64::MAX, "reified hooks test".to_string()));
        Fixture { host, reducer }
    }

    /// The reducer of a runtime with a `Host` runtime over the host.
    async fn hosted() -> Fixture {
        let host = host().await;
        let runtime = create_rho_runtime(
            host.clone(),
            Arc::new(HashMap::new()),
            false,
            &mut Vec::new(),
            ExternalServices::noop(),
        )
        .await
        .expect("create the rho runtime");
        runtime
            .cost
            .set(Cost::create(i64::MAX, "reified hooks test".to_string()));
        Fixture {
            host,
            reducer: runtime.reducer,
        }
    }

    fn rand(seed: &[u8]) -> Blake2b512Random { Blake2b512Random::create_from_bytes(seed) }

    /// The environment of `new` as `eval_new` draws it: one draw of `random` for each plain
    /// binder, from the level of `env` upward, then the injection of each URI binder.
    fn drawn_bindings(new: &New, env: &Env<Par>, random: &mut Blake2b512Random) -> Env<Par> {
        let plain = plain_binders(new).expect("a new with valid binder counts");
        let draws: Vec<Par> = (0..plain)
            .map(|_| namespace::gprivate(random.next().iter().map(|&x| x as u8).collect()))
            .collect();
        new.uri.iter().fold(env.extended(draws), |bound, uri| {
            bound.put(
                new.injections
                    .get(uri)
                    .cloned()
                    .expect("an injection for each URI binder"),
            )
        })
    }

    /// Runs the hook of `new` as `eval_new` runs it: the names of HEAD are drawn from `random`
    /// in `env`, and `reified_new` gets the random state after the draws.
    async fn hooked_new(
        reducer: &DebruijnInterpreter,
        new: New,
        env: &Env<Par>,
        random: Blake2b512Random,
    ) -> Result<(), InterpreterError> {
        let mut random = random;
        let bound = drawn_bindings(&new, env, &mut random);
        reducer.reified_new(new, env, bound, random).await
    }

    fn int(value: i64) -> Par { new_gint_par(value, Vec::new(), false) }

    fn string(value: &str) -> Par { new_gstring_par(value.to_string(), Vec::new(), false) }

    fn private(seed: u8) -> Par { namespace::gprivate(vec![seed; SID_LEN]) }

    fn bound(index: i32) -> Par { new_boundvar_par(index, Vec::new(), false) }

    fn list(ps: Vec<Par>) -> Par {
        let connective_used = ps.iter().any(|par| par.connective_used);
        new_elist_par(
            ps,
            Vec::new(),
            connective_used,
            None,
            Vec::new(),
            connective_used,
        )
    }

    /// `chan!(data…)` with the flags of the normalizer.
    fn send(chan: Par, data: Vec<Par>) -> Par {
        let connective_used = chan.connective_used || data.iter().any(|par| par.connective_used);
        Par {
            sends: vec![SendProcess {
                chan: Some(chan),
                data,
                persistent: false,
                locally_free: Vec::new(),
                connective_used,
                params: None,
            }],
            connective_used,
            ..Par::default()
        }
    }

    fn native(seed: u8) -> NativeSpace {
        NativeSpace {
            sid: [seed; SID_LEN],
            durability: Durability::Durable,
        }
    }

    fn handle(space: NativeSpace) -> Par { namespace::gprivate(namespace::handle_channel(space)) }

    fn space_name(space: NativeSpace, tail: [u8; 32]) -> Par {
        namespace::gprivate(namespace::name_id(space, NameTail::Random(tail)))
    }

    fn datum(pars: Vec<Par>) -> ListParWithRandom {
        ListParWithRandom {
            pars,
            random_state: rand(b"datum").to_bytes(),
            seal: None,
        }
    }

    fn bind(channel: Par) -> (BindPattern, Par) {
        (
            BindPattern {
                patterns: vec![new_freevar_par(0, Vec::new())],
                remainder: None,
                free_count: 1,
            },
            channel,
        )
    }

    fn body(par: Par) -> ParWithRandom {
        ParWithRandom {
            body: Some(par),
            random_state: rand(b"body").to_bytes(),
        }
    }

    /// The reducer with the use-context of the user agent `agent` (P8).
    fn agent_scoped(reducer: &DebruijnInterpreter, agent: Par) -> DebruijnInterpreter {
        let mut core = reducer.clone();
        core.space_ctx = Some(Arc::new(UseTarget {
            space: agent,
            kind: UseKind::Agent,
        }));
        core
    }

    /// The reducer with the use-context of `space`.
    fn scoped(reducer: &DebruijnInterpreter, space: NativeSpace) -> DebruijnInterpreter {
        let mut core = reducer.clone();
        core.space_ctx = Some(Arc::new(UseTarget {
            space: handle(space),
            kind: UseKind::Native(space),
        }));
        core
    }

    fn sole_tuple(par: &Par) -> &ETuple {
        match par.exprs.as_slice() {
            [Expr {
                expr_instance: Some(ExprInstance::ETupleBody(tuple)),
            }] => tuple,
            other => panic!("the Par holds {other:?} instead of one tuple"),
        }
    }

    fn env_of(value: Par) -> Env<Par> { Env::new().put(value) }

    /// The bindings of `env` in level order.
    fn bindings(env: &Env<Par>) -> Vec<Par> {
        let mut values =
            Vec::with_capacity(usize::try_from(env.level()).expect("a level fits in usize"));
        for level in 0..env.level() {
            values.push(user_agent::binding_at(env, level).expect("a binding at each level"));
        }
        values
    }

    /// The `reified:<Code>` of a failed hook.
    fn code<T>(result: Result<T, InterpreterError>) -> Option<String> {
        match result {
            Err(InterpreterError::ReduceError(message)) => message
                .strip_prefix("reified:")
                .and_then(|rest| rest.split(':').next())
                .map(str::to_string),
            Ok(_) | Err(_) => None,
        }
    }

    fn expected(code: &str) -> Option<String> { Some(code.to_string()) }

    async fn stored(host: &ParRSpace, channel: &Par) -> Vec<Vec<Par>> {
        let mut values: Vec<Vec<Par>> = host
            .get_data(channel)
            .await
            .into_iter()
            .map(|datum| datum.a.pars)
            .collect();
        values.sort_by_key(|pars| pars.iter().map(Message::encode_to_vec).collect::<Vec<_>>());
        values
    }

    fn next_tail(random: &mut Blake2b512Random) -> [u8; 32] {
        let mut tail = [0; 32];
        for (byte, value) in tail.iter_mut().zip(random.next()) {
            *byte = value as u8;
        }
        tail
    }

    /// Creates `space` with the config of `hashmap:queue` in the runtime of `reducer`.
    async fn create(
        reducer: &DebruijnInterpreter,
        space: NativeSpace,
    ) -> Result<(), InterpreterError> {
        let creation = SpaceCreation {
            space,
            config: SpaceConfig::new(space.sid, "hashmap", "queue", SpaceQualifier::Default)
                .to_par(),
            handle_pattern: bind(Par::default()).0,
            handle_continuation: TaggedContinuation {
                tagged_cont: Some(TaggedCont::ParBody(body(Par::default()))),
                guard: None,
                seal: None,
            },
            random: rand(&space.sid),
            stored: None,
            family: SpaceFactoryUrn::HASHMAP_QUEUE,
        };
        match reducer
            .reified
            .create_space(native_agent(), creation)
            .await?
        {
            JobEnd::Done(()) => Ok(()),
            JobEnd::NotReady(_) | JobEnd::Cut => panic!("a creation of play is done"),
        }
    }

    // ── H3: sends ──────────────────────────────────────────────────────────────────────────────

    /// On terms without Reified syntax, the hooks equal the HEAD methods. They make the same
    /// data, the same continuations and the same names with the same random draws.
    #[tokio::test]
    async fn reducer_space_routing_hooks_match_head_on_ordinary_terms() {
        let hooked = detached().await;
        let head = detached().await;
        for (channel, persistent) in [(private(9), false), (string("rrs-4c-forged"), true)] {
            hooked
                .reducer
                .reified_produce(channel.clone(), datum(vec![int(1)]), persistent, None)
                .await
                .expect("an ordinary send runs");
            head.reducer
                .produce(channel.clone(), datum(vec![int(1)]), persistent)
                .await
                .expect("the HEAD send runs");
            assert_eq!(
                hooked.host.get_data(&channel).await,
                head.host.get_data(&channel).await
            );
        }
        let channels = vec![private(10), string("rrs-4c-join")];
        let binds: Vec<(BindPattern, Par)> = channels.iter().cloned().map(bind).collect();
        let stored_body = body(send(private(11), vec![bound(0)]));
        hooked
            .reducer
            .reified_consume(
                binds.clone(),
                stored_body.clone(),
                false,
                true,
                None,
                vec![None; binds.len()],
            )
            .await
            .expect("an ordinary receive runs");
        head.reducer
            .consume(binds, stored_body, false, true, None)
            .await
            .expect("the HEAD receive runs");
        assert_eq!(
            hooked
                .host
                .get_waiting_continuations(channels.clone())
                .await,
            head.host.get_waiting_continuations(channels).await
        );
        let out = private(12);
        let new_body = send(out.clone(), vec![bound(0), bound(1), bound(2), bound(3)]);
        let new = New {
            bind_count: 3,
            p: Some(new_body.clone()),
            uri: vec!["rho:test:reified".to_string()],
            injections: BTreeMap::from([("rho:test:reified".to_string(), int(5))]),
            locally_free: Vec::new(),
            space_types: Vec::new(),
        };
        let env = env_of(int(0));
        let mut hooked_rand = rand(b"new");
        let mut head_rand = rand(b"new");
        let hooked_env = drawn_bindings(&new, &env, &mut hooked_rand);
        let head_env = drawn_bindings(&new, &env, &mut head_rand);
        hooked
            .reducer
            .reified_new(new, &env, hooked_env, hooked_rand)
            .await
            .expect("the new runs");
        head.reducer
            .eval(new_body, &head_env, head_rand)
            .await
            .expect("the HEAD body runs");
        assert_eq!(stored(&hooked.host, &out).await.len(), 1);
        assert_eq!(
            hooked.host.get_data(&out).await,
            head.host.get_data(&out).await
        );
    }

    /// A persistent send to an op channel that takes calls, or to a handle, aborts (A21). The
    /// same send without persistence runs, and so does a persistent send to another name.
    #[tokio::test]
    async fn reducer_space_routing_persistent_calls_abort() {
        let fixture = detached().await;
        let space = native(4);
        let ephemeral = NativeSpace {
            durability: Durability::Ephemeral,
            ..space
        };
        for (channel, abort) in [
            (
                namespace::gprivate(namespace::op_channel(0x01)),
                "PersistentFactoryCall",
            ),
            (
                namespace::gprivate(namespace::op_channel(GET_SPACE_AGENT)),
                "PersistentOpCall",
            ),
            (
                namespace::gprivate(namespace::op_channel(HANDLE_OP)),
                "PersistentOpCall",
            ),
            (handle(space), "PersistentHandleCall"),
            (handle(ephemeral), "PersistentHandleCall"),
        ] {
            let call = datum(vec![private(1)]);
            assert_eq!(
                code(
                    fixture
                        .reducer
                        .reified_produce(channel.clone(), call.clone(), true, None)
                        .await
                ),
                expected(abort)
            );
            assert!(fixture.host.get_data(&channel).await.is_empty());
            // P7 (DG-1): the evaluation did not create the ephemeral space, so a call without
            // persistence on its handle fails with `DanglingHandle` and stores nothing.
            if channel == handle(ephemeral) {
                assert_eq!(
                    code(
                        fixture
                            .reducer
                            .reified_produce(channel.clone(), call, false, None)
                            .await
                    ),
                    expected("DanglingHandle")
                );
                assert!(fixture.host.get_data(&channel).await.is_empty());
                continue;
            }
            fixture
                .reducer
                .reified_produce(channel.clone(), call, false, None)
                .await
                .expect("a call without persistence runs");
            assert_eq!(fixture.host.get_data(&channel).await.len(), 1);
        }
        for channel in [Marker::Use.par(), private(2), string("rrs-4c-persistent")] {
            fixture
                .reducer
                .reified_produce(channel.clone(), datum(vec![int(1)]), true, None)
                .await
                .expect("a persistent send to another name runs");
            assert_eq!(fixture.host.get_data(&channel).await.len(), 1);
        }
    }

    /// A factory call gets its constructor as one list, and a handle call keeps its named params.
    /// Every other default channel rejects params. A collection of a native space rejects
    /// positional params at the hook and passes its named params to the agent (P5b), which the
    /// detached runtime does not run.
    #[tokio::test]
    async fn reducer_space_routing_send_params_follow_the_route() {
        let fixture = detached().await;
        let named = send_params(vec![SendParam::Named("k".to_string(), int(1))])
            .expect("named params build")
            .expect("params are not empty");
        let positional = send_params(vec![SendParam::Positional(int(2))])
            .expect("positional params build")
            .expect("params are not empty");
        let ret = private(3);
        let forwarded = |params: &SendParams| {
            encode_params(params)
                .expect("the params encode")
                .expect("the params are not empty")
        };
        let send_to = |channel: Par, pars: Vec<Par>, params: Option<SendParams>| {
            fixture
                .reducer
                .reified_produce(channel, datum(pars), false, params)
        };

        let factory = namespace::gprivate(namespace::op_channel(0x01));
        send_to(
            factory.clone(),
            vec![ret.clone(), string("default")],
            Some(named.clone()),
        )
        .await
        .expect("a factory call runs");
        assert_eq!(stored(&fixture.host, &factory).await, vec![vec![
            ret.clone(),
            list(vec![string("default"), forwarded(&named)]),
        ]]);
        let bare = namespace::gprivate(namespace::op_channel(0x02));
        send_to(bare.clone(), vec![ret.clone()], None)
            .await
            .expect("a factory call without a constructor runs");
        assert_eq!(stored(&fixture.host, &bare).await, vec![vec![
            ret.clone(),
            list(Vec::new()),
        ]]);
        assert_eq!(
            code(send_to(factory.clone(), vec![ret.clone()], Some(positional.clone())).await),
            expected("PositionalParamsUnsupported")
        );
        assert_eq!(fixture.host.get_data(&factory).await.len(), 1);

        let this = handle(native(5));
        let call = vec![ret.clone(), string("produce"), int(4)];
        send_to(this.clone(), call.clone(), Some(named.clone()))
            .await
            .expect("a handle call runs");
        let stored_call = [call, vec![forwarded(&named)]].concat();
        assert_eq!(stored(&fixture.host, &this).await, vec![stored_call]);
        assert_eq!(
            code(send_to(this.clone(), vec![ret.clone()], Some(positional.clone())).await),
            expected("PositionalParamsUnsupported")
        );

        for channel in [
            private(4),
            string("rrs-4c-params"),
            namespace::gprivate(namespace::op_channel(GET_SPACE_AGENT)),
            Marker::Use.par(),
        ] {
            assert_eq!(
                code(send_to(channel.clone(), vec![int(1)], Some(named.clone())).await),
                expected("ParamsUnsupported")
            );
            assert!(fixture.host.get_data(&channel).await.is_empty());
        }

        let name = space_name(native(6), [1; 32]);
        assert_eq!(
            code(send_to(name.clone(), vec![int(1)], Some(positional.clone())).await),
            expected("PositionalParamsUnsupported")
        );
        // The hook passes the named params of a collection to the agent, which checks them
        // before the bump. The detached runtime runs no agent, so the send fails closed.
        assert_eq!(
            code(send_to(name, vec![int(1)], Some(named.clone())).await),
            expected("RuntimeUnavailable")
        );

        assert_eq!(
            code(
                fixture
                    .reducer
                    .evaluated_send_params(&SendParams::default(), &Env::new())
            ),
            expected("Malformed")
        );
    }

    /// A space name routes to its space in every context, and a forged channel routes to the
    /// space of the use-context. The operation fails closed without a host runtime, and with a
    /// host runtime it reaches the agent, which reports the missing space.
    #[tokio::test]
    async fn reducer_space_routing_space_routes_reach_the_runtime() {
        let fixture = detached().await;
        let space = native(7);
        let name = space_name(space, [1; 32]);
        let forged = string("rrs-4c-forged");
        let core = scoped(&fixture.reducer, space);
        assert_eq!(
            code(
                fixture
                    .reducer
                    .reified_produce(name.clone(), datum(vec![int(1)]), false, None)
                    .await
            ),
            expected("RuntimeUnavailable")
        );
        assert_eq!(
            code(
                fixture
                    .reducer
                    .reified_consume(
                        vec![bind(name.clone())],
                        body(Par::default()),
                        true,
                        false,
                        None,
                        vec![None]
                    )
                    .await
            ),
            expected("RuntimeUnavailable")
        );
        assert_eq!(
            code(
                core.reified_produce(forged.clone(), datum(vec![int(1)]), true, None)
                    .await
            ),
            expected("RuntimeUnavailable")
        );
        assert_eq!(
            code(
                core.reified_consume(
                    vec![bind(forged.clone())],
                    body(Par::default()),
                    false,
                    true,
                    None,
                    vec![None]
                )
                .await
            ),
            expected("RuntimeUnavailable")
        );
        for channel in [&name, &forged] {
            assert!(fixture.host.get_data(channel).await.is_empty());
            assert!(fixture
                .host
                .get_waiting_continuations(vec![channel.clone()])
                .await
                .is_empty());
        }

        let hosted = hosted().await;
        assert_eq!(
            code(
                hosted
                    .reducer
                    .reified_produce(name.clone(), datum(vec![int(1)]), false, None)
                    .await
            ),
            expected("DanglingName")
        );
        assert_eq!(
            code(
                hosted
                    .reducer
                    .reified_consume(
                        vec![bind(name.clone())],
                        body(Par::default()),
                        false,
                        false,
                        None,
                        vec![None]
                    )
                    .await
            ),
            expected("DanglingName")
        );
        assert_eq!(
            code(
                scoped(&hosted.reducer, space)
                    .reified_produce(forged.clone(), datum(vec![int(1)]), false, None)
                    .await
            ),
            expected("DanglingHandle")
        );
        assert!(hosted.host.get_data(&name).await.is_empty());
    }

    /// `(AGENT_TAG, agent, raw)`: the tuple of an agent-minted name.
    fn agent_tagged(agent: Par, raw: Par) -> Par {
        new_etuple_par(vec![
            namespace::gprivate(namespace::op_channel(AGENT_TAG)),
            agent,
            raw,
        ])
    }

    /// The method name `"produce"` of a call.
    fn produce_method() -> Par { string("produce") }

    /// The random state of the call of a send whose datum has the random state `random`
    /// (design v2 TS-1): `Xlate.derive(random).split_byte(1)`.
    fn call_random(random: &Blake2b512Random) -> Blake2b512Random {
        namespace::RandomPurpose::Xlate
            .derive(random)
            .split_byte(user_agent::SEND_CALL_BRANCH)
    }

    /// P8 step 2 (design v2 TS-1, AG-4): a send on an agent-tagged name becomes the call
    /// `A'!(sink, "produce", raw, [d…])`, which routes as an ordinary send with no use-context.
    /// The call datum takes the derived random state and keeps the seal of the send. A
    /// call on an agent whose reference is itself an agent-minted name is a send on that name,
    /// so it becomes a call on the inner agent in turn.
    #[tokio::test]
    async fn reducer_space_routing_agent_send_makes_the_call() {
        let fixture = detached().await;
        let sink = user_agent::sink_channel();
        let tagged = agent_tagged(string("agent"), int(1));
        fixture
            .reducer
            .reified_produce(tagged.clone(), datum(vec![int(7), int(8)]), false, None)
            .await
            .expect("the call is produced");
        assert_eq!(stored(&fixture.host, &string("agent")).await, vec![vec![
            sink.clone(),
            produce_method(),
            int(1),
            list(vec![int(7), int(8)]),
        ]]);
        let call = fixture.host.get_data(&string("agent")).await;
        assert_eq!(
            call[0].a.random_state,
            call_random(&rand(b"datum")).to_bytes()
        );
        assert!(fixture.host.get_data(&tagged).await.is_empty());

        let outer = agent_tagged(
            new_bundle_par(agent_tagged(string("inner"), int(5)), true, true),
            int(9),
        );
        fixture
            .reducer
            .reified_produce(outer, datum(vec![int(3)]), false, None)
            .await
            .expect("the calls are produced");
        let first = list(vec![int(3)]);
        assert_eq!(stored(&fixture.host, &string("inner")).await, vec![vec![
            sink.clone(),
            produce_method(),
            int(5),
            list(vec![sink.clone(), produce_method(), int(9), first]),
        ]]);
        let inner = fixture.host.get_data(&string("inner")).await;
        assert_eq!(
            inner[0].a.random_state,
            call_random(&call_random(&rand(b"datum"))).to_bytes()
        );
    }

    /// P8 step 2 (design v2 AG-1, AG-4): under the use-context of an agent, a send on a forged
    /// channel becomes a call on the agent with the channel as `raw`, and a send on a space
    /// name of a native space keeps its own space (R3).
    #[tokio::test]
    async fn reducer_space_routing_agent_context_send_makes_the_call() {
        let fixture = detached().await;
        let core = agent_scoped(
            &fixture.reducer,
            new_bundle_par(string("agent"), true, false),
        );
        core.reified_produce(string("x"), datum(vec![int(2)]), false, None)
            .await
            .expect("the call is produced");
        assert_eq!(stored(&fixture.host, &string("agent")).await, vec![vec![
            user_agent::sink_channel(),
            produce_method(),
            string("x"),
            list(vec![int(2)]),
        ]]);
        assert!(fixture.host.get_data(&string("x")).await.is_empty());
    }

    /// P8 step 2 (design v2 TS-3): the checks of a send on an agent space, in their order: `!!`,
    /// then params, then the write rule of the call (AG-4). No check stores a datum.
    #[tokio::test]
    async fn reducer_space_routing_agent_send_checks() {
        let fixture = detached().await;
        let tagged = agent_tagged(string("agent"), int(1));
        let params = send_params(vec![SendParam::Named("k".to_string(), int(2))])
            .expect("named params encode")
            .expect("one named param");
        let cases = [
            (None, true, "PersistentSendOnAgentSpace"),
            (Some(params.clone()), true, "PersistentSendOnAgentSpace"),
            (Some(params), false, "ParamsUnsupportedOnAgentSpace"),
        ];
        for (params, persistent, error) in cases {
            assert_eq!(
                code(
                    fixture
                        .reducer
                        .reified_produce(tagged.clone(), datum(vec![int(1)]), persistent, params)
                        .await
                ),
                expected(error)
            );
        }
        let read_only = agent_tagged(new_bundle_par(string("agent"), false, true), int(1));
        assert_eq!(
            code(
                fixture
                    .reducer
                    .reified_produce(read_only, datum(vec![int(1)]), false, None)
                    .await
            ),
            expected("HandleNotWritable")
        );
        assert!(fixture.host.get_data(&string("agent")).await.is_empty());
        assert!(fixture.host.get_data(&tagged).await.is_empty());
    }

    /// The elements of a `Par` that holds exactly one list.
    fn list_items(par: &Par) -> &[Par] {
        match par.exprs.as_slice() {
            [Expr {
                expr_instance: Some(ExprInstance::EListBody(EList { ps, .. })),
            }] => ps,
            other => panic!("the Par holds {other:?} instead of one list"),
        }
    }

    /// The body of a one-bundle `Par`.
    fn bundle_body(par: &Par) -> &Par {
        match par.bundles.as_slice() {
            [Bundle {
                body: Some(body), ..
            }] => body,
            other => panic!("the Par holds {other:?} instead of one bundle"),
        }
    }

    /// A receive with the binds `binds` (one free variable each), the body `Nil`, the
    /// arrow flags `persistent` and `peek`, and the guard `guard`.
    async fn agent_receive(
        core: &DebruijnInterpreter,
        channels: Vec<Par>,
        (persistent, peek): (bool, bool),
        guard: Option<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        let queries = vec![None; channels.len()];
        core.reified_consume(
            channels.into_iter().map(bind).collect(),
            body(Par::default()),
            persistent,
            peek,
            guard,
            queries,
        )
        .await
    }

    /// The parts of the call of a translated receive on the string agent `agent`: the matcher
    /// capabilities with their raw channels, the arrow and the body capability.
    async fn receive_call(host: &ParRSpace, agent: &str) -> (Vec<(Par, Par)>, Par, Par) {
        let calls = stored(host, &string(agent)).await;
        let [call] = calls.as_slice() else {
            panic!("the agent got {} calls", calls.len());
        };
        let [sink, method, pairs, arrow, body] = call.as_slice() else {
            panic!("a call has five values: {call:?}");
        };
        assert_eq!(*sink, user_agent::sink_channel());
        assert_eq!(*method, string("consume"));
        let pairs = list_items(pairs)
            .iter()
            .map(|pair| match sole_tuple(pair).ps.as_slice() {
                [matcher, raw] => (bundle_body(matcher).clone(), raw.clone()),
                other => panic!("a pair has two values: {other:?}"),
            })
            .collect();
        (pairs, arrow.clone(), bundle_body(body).clone())
    }

    /// P8 step 3 (design v2 TR-3 to TR-7): a receive on an agent-tagged name makes one
    /// persistent matcher receive, the body receive, and then the call
    /// `A'!(sink, "consume", [(bundle+{m}, raw)], "<-", bundle+{b})`. The matcher id holds the
    /// state of the bind, its receive forwards each call to `MATCHER_OP`, and the body receive
    /// binds the env map and keeps the body and its random state.
    #[tokio::test]
    async fn reducer_space_routing_agent_receive_makes_the_call() {
        let fixture = detached().await;
        agent_receive(
            &fixture.reducer,
            vec![agent_tagged(string("agent"), int(1))],
            (false, false),
            None,
        )
        .await
        .expect("the receive is translated");
        let (pairs, arrow, body_id) = receive_call(&fixture.host, "agent").await;
        assert_eq!(arrow, string("<-"));
        let [(matcher, raw)] = pairs.as_slice() else {
            panic!("one bind gives one pair");
        };
        assert_eq!(*raw, int(1));
        let state = user_agent::matcher_state_of(matcher)
            .expect("the decode runs")
            .expect("a translation state");
        let base = namespace::RandomPurpose::Xlate
            .derive(&Blake2b512Random::from_bytes(&rand(b"body").to_bytes()));
        let mut tag = base.split_byte(user_agent::RECEIVE_TAG_BRANCH);
        let expected_tag: Vec<u8> = tag.next().into_iter().map(|byte| byte as u8).collect();
        assert_eq!(state.receive_tag.to_vec(), expected_tag);
        assert_eq!(
            (state.bind, state.offset, state.total, state.binds),
            (0, 0, 1, 1)
        );
        assert_eq!(state.pattern, bind(Par::default()).0);
        assert_eq!(state.guard, None);
        let matchers = fixture
            .host
            .get_waiting_continuations(vec![matcher.clone()])
            .await;
        let [waiter] = matchers.as_slice() else {
            panic!("one matcher receive");
        };
        assert!(waiter.persist);
        assert_eq!(waiter.patterns, vec![handle_pattern()]);
        match &waiter.continuation.tagged_cont {
            Some(TaggedCont::ParBody(ParWithRandom { body, random_state })) => {
                let send = &body.as_ref().expect("a forwarder body").sends[0];
                assert_eq!(send.chan, Some(MATCHER_OP_PROCESS.channel()));
                assert_eq!(send.data[0], *matcher);
                assert_eq!(
                    *random_state,
                    base.split_byte(user_agent::MATCHER_CONTINUATION_BRANCH)
                        .split_short(0)
                        .to_bytes()
                );
            }
            other => panic!("the matcher continuation is {other:?}"),
        }
        assert!(matches!(
            namespace::reified_id_of(&body_id),
            Some(ReifiedId::Body(..))
        ));
        let bodies = fixture
            .host
            .get_waiting_continuations(vec![body_id.clone()])
            .await;
        let [waiter] = bodies.as_slice() else {
            panic!("one body receive");
        };
        assert!(!waiter.persist);
        assert_eq!(waiter.patterns[0].free_count, 1);
        match &waiter.continuation.tagged_cont {
            Some(TaggedCont::ParBody(continuation)) => {
                assert_eq!(*continuation, body(Par::default()));
            }
            other => panic!("the body continuation is {other:?}"),
        }
    }

    /// P8 step 3 (design v2 TR-1, TR-3): a join of two channels of one agent is one call with
    /// two pairs, whose states give the offsets 0 and 1 of 2 binders. Every other mix of routes
    /// is a `CrossSpaceJoin`, two agents included, and stores nothing on the agents.
    #[tokio::test]
    async fn reducer_space_routing_agent_join_and_mixes() {
        let fixture = detached().await;
        agent_receive(
            &fixture.reducer,
            vec![
                agent_tagged(string("agent"), int(1)),
                agent_tagged(string("agent"), int(2)),
            ],
            (false, false),
            None,
        )
        .await
        .expect("the join is translated");
        let (pairs, _, _) = receive_call(&fixture.host, "agent").await;
        let states: Vec<_> = pairs
            .iter()
            .map(|(matcher, _)| {
                user_agent::matcher_state_of(matcher)
                    .expect("the decode runs")
                    .expect("a translation state")
            })
            .collect();
        assert_eq!(
            states
                .iter()
                .map(|state| (state.bind, state.offset, state.total, state.binds))
                .collect::<Vec<_>>(),
            vec![(0, 0, 2, 2), (1, 1, 2, 2)]
        );
        assert_eq!(states[0].receive_tag, states[1].receive_tag);
        assert_eq!(
            pairs.iter().map(|(_, raw)| raw.clone()).collect::<Vec<_>>(),
            vec![int(1), int(2)]
        );
        for channels in [
            vec![agent_tagged(string("other"), int(1)), private(1)],
            vec![
                space_name(native(8), [2; 32]),
                agent_tagged(string("other"), int(1)),
            ],
            vec![
                agent_tagged(string("other"), int(1)),
                agent_tagged(string("third"), int(1)),
            ],
        ] {
            assert_eq!(
                code(agent_receive(&fixture.reducer, channels, (false, false), None).await),
                expected("CrossSpaceJoin")
            );
        }
        assert!(stored(&fixture.host, &string("other")).await.is_empty());
        assert!(stored(&fixture.host, &string("third")).await.is_empty());
    }

    /// `BoundVar(index)` with its locally-free set.
    fn guard_var(index: i32) -> Par {
        new_boundvar_par(
            index,
            create_bit_vector(&[usize::try_from(index).expect("an index")]),
            false,
        )
    }

    /// The guard `left == right`.
    fn guard_eq(left: Par, right: Par) -> Par {
        Par::default().with_exprs(vec![Expr {
            expr_instance: Some(ExprInstance::EEqBody(EEq {
                p1: Some(left),
                p2: Some(right),
            })),
        }])
    }

    /// P8 step 3 (design v2 TR-4): with two binds of one binder each, `BoundVar(0)` reads the
    /// binder of bind 1 and `BoundVar(1)` the binder of bind 0. The guard goes to the one bind
    /// that owns its binders, a guard with only an outer index goes to bind 0, and a guard over
    /// both binds aborts with `AgentGuardSpansJoin`.
    #[tokio::test]
    async fn reducer_space_routing_agent_guard_placement() {
        let channels = || {
            vec![
                agent_tagged(string("agent"), int(1)),
                agent_tagged(string("agent"), int(2)),
            ]
        };
        for (guard, owner) in [
            (guard_eq(guard_var(0), int(1)), 1),
            (guard_eq(guard_var(1), int(1)), 0),
            (guard_eq(guard_var(5), int(1)), 0),
            (guard_eq(int(1), int(1)), 0),
        ] {
            let fixture = detached().await;
            agent_receive(
                &fixture.reducer,
                channels(),
                (false, false),
                Some(guard.clone()),
            )
            .await
            .expect("the guarded join is translated");
            let (pairs, _, _) = receive_call(&fixture.host, "agent").await;
            for (index, (matcher, _)) in pairs.iter().enumerate() {
                let state = user_agent::matcher_state_of(matcher)
                    .expect("the decode runs")
                    .expect("a translation state");
                let expected_guard = (index == owner).then(|| guard.clone());
                assert_eq!(state.guard, expected_guard, "bind {index}");
            }
        }
        let fixture = detached().await;
        assert_eq!(
            code(
                agent_receive(
                    &fixture.reducer,
                    channels(),
                    (false, false),
                    Some(guard_eq(guard_var(0), guard_var(1))),
                )
                .await
            ),
            expected("AgentGuardSpansJoin")
        );
        assert!(stored(&fixture.host, &string("agent")).await.is_empty());
    }

    /// P8 step 3 (design v2 TR-6, TR-7): `<=` makes a persistent body receive and the arrow
    /// `"<="`, and `<<-` the arrow `"<<-"` with a linear body receive.
    #[tokio::test]
    async fn reducer_space_routing_agent_receive_arrows() {
        for ((persistent, peek), arrow, persistent_body) in
            [((true, false), "<=", true), ((false, true), "<<-", false)]
        {
            let fixture = detached().await;
            agent_receive(
                &fixture.reducer,
                vec![agent_tagged(string("agent"), int(1))],
                (persistent, peek),
                None,
            )
            .await
            .expect("the receive is translated");
            let (_, call_arrow, body_id) = receive_call(&fixture.host, "agent").await;
            assert_eq!(call_arrow, string(arrow));
            let bodies = fixture.host.get_waiting_continuations(vec![body_id]).await;
            assert_eq!(bodies.len(), 1);
            assert_eq!(bodies[0].persist, persistent_body, "{arrow}");
        }
    }

    // ── Receives ───────────────────────────────────────────────────────────────────────────────

    /// A receive with one bind for each channel and a `Nil` body.
    async fn receive(
        core: &DebruijnInterpreter,
        channels: Vec<Par>,
    ) -> Result<DispatchType, InterpreterError> {
        let queries = vec![None; channels.len()];
        core.reified_consume(
            channels.into_iter().map(bind).collect(),
            body(Par::default()),
            false,
            false,
            None,
            queries,
        )
        .await
    }

    /// A receive with one bind for each channel, the query `queries` of each bind and a `Nil`
    /// body.
    async fn query_receive(
        core: &DebruijnInterpreter,
        channels: Vec<Par>,
        queries: Vec<Option<QueryParams>>,
    ) -> Result<DispatchType, InterpreterError> {
        core.reified_consume(
            channels.into_iter().map(bind).collect(),
            body(Par::default()),
            false,
            false,
            None,
            queries,
        )
        .await
    }

    /// A join with a channel on a native space: a join whose channels all route to one native
    /// space routes to the join engine (P5c, decision 29) with its binds in bind order, and
    /// without a host runtime it fails closed with `RuntimeUnavailable`. Every other mix gives
    /// `CrossSpaceJoin`. The P4 version of this test expected `OrderedJoinUnsupported` (A3) for
    /// the joins on one space.
    #[tokio::test]
    async fn reducer_space_routing_receive_joins_route_by_space() {
        let fixture = detached().await;
        let first = native(9);
        let second = native(10);
        let name = |space, seed| space_name(space, [seed; 32]);
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        for (channels, failure) in [
            (vec![name(first, 1), private(1)], "CrossSpaceJoin"),
            (vec![private(1), name(first, 1)], "CrossSpaceJoin"),
            (vec![name(first, 1), name(second, 1)], "CrossSpaceJoin"),
        ] {
            assert_eq!(code(receive(reducer, channels).await), expected(failure));
        }
        for channels in [vec![name(first, 1), name(first, 2)], vec![
            name(first, 1),
            name(first, 1),
        ]] {
            assert_eq!(
                route_join(reducer, channels.clone(), vec![None; channels.len()]),
                (
                    first,
                    channels
                        .iter()
                        .map(|channel| join_bind_of(channel, None))
                        .collect()
                )
            );
            assert_eq!(
                code(receive(reducer, channels).await),
                expected("RuntimeUnavailable")
            );
        }
        let core = scoped(reducer, first);
        for channels in [vec![string("rrs-4c-a"), string("rrs-4c-b")], vec![
            string("rrs-4c-a"),
            name(first, 3),
        ]] {
            assert_eq!(
                route_join(&core, channels.clone(), vec![None; channels.len()]),
                (
                    first,
                    channels
                        .iter()
                        .map(|channel| join_bind_of(channel, None))
                        .collect()
                )
            );
            assert_eq!(
                code(receive(&core, channels).await),
                expected("RuntimeUnavailable")
            );
        }
        for (channels, failure) in [
            (vec![string("rrs-4c-a"), private(2)], "CrossSpaceJoin"),
            (vec![string("rrs-4c-a"), name(second, 3)], "CrossSpaceJoin"),
        ] {
            assert_eq!(code(receive(&core, channels).await), expected(failure));
        }
        for channel in [private(1), private(2), string("rrs-4c-a")] {
            assert!(fixture
                .host
                .get_waiting_continuations(vec![channel])
                .await
                .is_empty());
        }
    }

    /// Under a use-context, a receive on the default space stores its body inside the USE
    /// tuple of the context. The stored body keeps its random state.
    #[tokio::test]
    async fn reducer_space_routing_use_context_wraps_stored_bodies() {
        let fixture = detached().await;
        let core = scoped(&fixture.reducer, native(11));
        let channel = private(12);
        let original = send(private(13), vec![bound(0)]);
        core.reified_consume(
            vec![bind(channel.clone())],
            body(original.clone()),
            true,
            false,
            None,
            vec![None],
        )
        .await
        .expect("the receive parks");
        let waiting = fixture.host.get_waiting_continuations(vec![channel]).await;
        let [waiter] = waiting.as_slice() else {
            panic!("the channel holds {} continuations", waiting.len());
        };
        assert!(waiter.persist);
        match &waiter.continuation.tagged_cont {
            Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(stored),
                random_state,
            })) => {
                assert_eq!(*stored, wrap_body(&core.space_ctx, original.clone()));
                assert_ne!(*stored, original);
                assert_eq!(*random_state, body(Par::default()).random_state);
            }
            other => panic!("the continuation is {other:?}"),
        }
    }

    // ── Names ──────────────────────────────────────────────────────────────────────────────────

    /// Under a use-context each plain binder of `new` becomes a name of the context space with
    /// the random draws of HEAD. URI binders keep their values. The allocation job of the space
    /// reads its config first (P5d, F11): a HashMap space answers `Baseline` and commits nothing,
    /// a missing space fails with `DanglingHandle`, and the detached runtime fails closed. A
    /// `new` without plain binders runs no job.
    #[tokio::test]
    async fn reducer_space_routing_allocate_stamps_plain_binders_in_context() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(14);
        in_root(reducer, create(reducer, space))
            .await
            .expect("create the space");
        fixture.host.take_event_log().await;
        let new = New {
            bind_count: 3,
            p: Some(Par::default()),
            uri: vec!["rho:test:reified".to_string()],
            injections: BTreeMap::from([("rho:test:reified".to_string(), int(5))]),
            locally_free: Vec::new(),
            space_types: Vec::new(),
        };
        let env = env_of(int(0));
        let mut head_rand = rand(b"stamp");
        let head = drawn_bindings(&new, &env, &mut head_rand);
        let mut stamped_rand = rand(b"stamp");
        let drawn = drawn_bindings(&new, &env, &mut stamped_rand);
        let stamped = in_root(
            reducer,
            reducer.allocate_in_spaces(
                native_agent(),
                &new,
                &env,
                drawn,
                &stamped_rand,
                BinderSpaces::All(space),
            ),
        )
        .await
        .expect("the names are allocated");
        assert!(
            fixture.host.take_event_log().await.is_empty(),
            "the job of a HashMap space commits nothing"
        );
        let mut draws = rand(b"stamp");
        for offset in 0..2 {
            let level = env.level() + offset;
            let tail = next_tail(&mut draws);
            assert_eq!(
                user_agent::binding_at(&head, level),
                Some(namespace::gprivate(tail.to_vec()))
            );
            assert_eq!(
                user_agent::binding_at(&stamped, level),
                Some(space_name(space, tail))
            );
        }
        assert_eq!(
            user_agent::binding_at(&stamped, env.level() + 2),
            user_agent::binding_at(&head, env.level() + 2)
        );
        assert_eq!(stamped.level(), head.level());
        assert_eq!(stamped_rand.next(), head_rand.next());
        let mut negative = new.clone();
        negative.bind_count = 0;
        assert_eq!(
            reducer
                .allocate_in_spaces(
                    native_agent(),
                    &negative,
                    &env,
                    env.clone(),
                    &rand(b"stamp"),
                    BinderSpaces::All(space),
                )
                .await
                .err(),
            Some(InterpreterError::ReduceError(
                "new URI binding count exceeds the total binding count".to_string()
            ))
        );
        let missing = native(15);
        let mut missing_rand = rand(b"stamp");
        let missing_env = drawn_bindings(&new, &env, &mut missing_rand);
        assert_eq!(
            code(
                in_root(
                    reducer,
                    scoped(reducer, missing).reified_new(
                        new.clone(),
                        &env,
                        missing_env,
                        missing_rand
                    ),
                )
                .await
            ),
            expected("DanglingHandle")
        );
        let uris_only = New {
            bind_count: 1,
            ..new.clone()
        };
        let mut uri_rand = rand(b"stamp");
        let uri_env = drawn_bindings(&uris_only, &env, &mut uri_rand);
        let uri_names = in_root(
            reducer,
            reducer.allocate_in_spaces(
                native_agent(),
                &uris_only,
                &env,
                uri_env.clone(),
                &uri_rand,
                BinderSpaces::All(missing),
            ),
        )
        .await
        .expect("a new without plain binders runs no job");
        assert_eq!(bindings(&uri_names), bindings(&uri_env));
        in_root(
            reducer,
            scoped(reducer, missing).reified_new(uris_only, &env, uri_env, uri_rand),
        )
        .await
        .expect("a new without plain binders runs no job in a use-context");
        let detached = detached().await;
        let mut detached_rand = rand(b"stamp");
        let detached_env = drawn_bindings(&new, &env, &mut detached_rand);
        assert_eq!(
            code(
                scoped(&detached.reducer, space)
                    .reified_new(new, &env, detached_env, detached_rand)
                    .await
            ),
            expected("RuntimeUnavailable")
        );
    }
    // ── H2: USE and NEWSPACE ───────────────────────────────────────────────────────────────────

    /// `use s` takes a bare or writable handle, and evaluates its body in the context of the
    /// space. Every other reference fails closed with the code of `classify_space_ref`, and a
    /// value that is not a Reified id is a user agent (P8). From P8 step 4 the block of an agent
    /// evaluates its body in the context of the agent.
    #[tokio::test]
    async fn reducer_handle_unwrap_use_classifies_its_space() {
        let fixture = detached().await;
        let space = native(15);
        let forged = string("rrs-4c-use");
        let use_body = send(forged.clone(), vec![int(1)]);
        for (reference, result) in [
            (Par::default(), "EmptySpaceRef"),
            (
                new_bundle_par(handle(space), false, true),
                "HandleNotWritable",
            ),
            (
                namespace::gprivate(namespace::config_channel(space)),
                "NotASpaceRef",
            ),
            (
                namespace::gprivate(namespace::op_channel(0x01)),
                "NotASpaceRef",
            ),
            (handle(space), "RuntimeUnavailable"),
            (
                new_bundle_par(handle(space), true, false),
                "RuntimeUnavailable",
            ),
        ] {
            let block = use_block(reference, use_body.clone());
            assert_eq!(
                code(
                    fixture
                        .reducer
                        .eval_use_block(block, &Env::new(), rand(b"use"))
                        .await
                ),
                expected(result)
            );
        }
        assert!(fixture.host.get_data(&forged).await.is_empty());
        // P8 step 4 (design v2 AG-2, TS-1): the block of a user agent enters its context, so the
        // forged channel of the body routes to the agent, and the send becomes the call
        // `"agent"!(sink, "produce", "rrs-4c-use", [1])`.
        fixture
            .reducer
            .eval_use_block(
                use_block(string("agent"), use_body.clone()),
                &Env::new(),
                rand(b"use"),
            )
            .await
            .expect("the block of an agent evaluates its body");
        let calls = stored(&fixture.host, &string("agent")).await;
        let [call] = calls.as_slice() else {
            panic!("one call on the agent, not {calls:?}");
        };
        assert_eq!(call[0], user_agent::sink_channel());
        assert_eq!(call[1], produce_method());
        assert_eq!(call[2], forged);
        assert_eq!(list_items(&call[3]), [int(1)]);
        assert!(fixture.host.get_data(&forged).await.is_empty());
        let x = private(16);
        fixture
            .reducer
            .eval_use_block(
                use_block(handle(space), send(x.clone(), vec![int(2)])),
                &Env::new(),
                rand(b"use"),
            )
            .await
            .expect("a default channel in a use block reaches the host");
        assert_eq!(stored(&fixture.host, &x).await, vec![vec![int(2)]]);
        let short = models::rhoapi::UseBlock {
            space: None,
            body: Some(int(1)),
        };
        assert_eq!(
            code(
                fixture
                    .reducer
                    .eval_use_block(short, &Env::new(), rand(b"use"))
                    .await
            ),
            expected("Malformed")
        );
    }

    /// NEWSPACE moves each annotated binder into its space, and each other binder into the
    /// space of the use-context, or leaves it in the default space. The names use the random
    /// draws of `new`. Each distinct space runs one allocation job first (P5d, F11): the HashMap
    /// spaces answer `Baseline`, so the names keep the draws of HEAD. On the detached runtime
    /// the job fails closed, and an annotation that names no native space fails before any job.
    #[tokio::test]
    async fn reducer_space_routing_newspace_moves_annotated_binders() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let annotated = native(17);
        let context = native(18);
        for space in [annotated, context] {
            in_root(reducer, create(reducer, space))
                .await
                .expect("create the space");
        }
        let tuple_to = |out: &Par, annotation: Par| {
            new_space(
                New {
                    bind_count: 2,
                    p: Some(send(out.clone(), vec![bound(1), bound(0)])),
                    uri: Vec::new(),
                    injections: BTreeMap::new(),
                    locally_free: Vec::new(),
                    space_types: Vec::new(),
                },
                vec![Some(annotation), None],
            )
            .expect("a NEWSPACE tuple builds")
        };
        let mut draws = rand(b"newspace");
        let first = next_tail(&mut draws);
        let second = next_tail(&mut draws);

        let out = private(19);
        let env = Env::new();
        in_root(
            reducer,
            hooked_new(
                reducer,
                tuple_to(&out, handle(annotated)),
                &env,
                rand(b"newspace"),
            ),
        )
        .await
        .expect("the NEWSPACE tuple evaluates");
        assert_eq!(stored(&fixture.host, &out).await, vec![vec![
            space_name(annotated, first),
            namespace::gprivate(second.to_vec()),
        ]]);

        let scoped_out = private(20);
        in_root(
            reducer,
            hooked_new(
                &scoped(reducer, context),
                tuple_to(&scoped_out, new_bundle_par(handle(annotated), true, false)),
                &env,
                rand(b"newspace"),
            ),
        )
        .await
        .expect("the NEWSPACE tuple evaluates in a context");
        assert_eq!(stored(&fixture.host, &scoped_out).await, vec![vec![
            space_name(annotated, first),
            space_name(context, second),
        ]]);

        let detached = detached().await;
        let rejected = private(21);
        for (annotation, failure) in [
            (Par::default(), "EmptySpaceRef"),
            (
                new_bundle_par(handle(annotated), false, true),
                "HandleNotWritable",
            ),
            (handle(annotated), "RuntimeUnavailable"),
        ] {
            assert_eq!(
                code(
                    hooked_new(
                        &detached.reducer,
                        tuple_to(&rejected, annotation),
                        &env,
                        rand(b"newspace"),
                    )
                    .await
                ),
                expected(failure)
            );
        }
        assert!(detached.host.get_data(&rejected).await.is_empty());
        assert_eq!(
            code(
                in_root(
                    reducer,
                    hooked_new(
                        reducer,
                        tuple_to(&rejected, handle(native(22))),
                        &env,
                        rand(b"newspace"),
                    ),
                )
                .await
            ),
            expected("DanglingHandle")
        );
        assert!(fixture.host.get_data(&rejected).await.is_empty());
    }

    /// The tuple of `ps` with the derived bit sets of the reducer: the union of the
    /// `locally_free` sets and the disjunction of the `connective_used` flags of its elements.
    fn derived_tuple(ps: Vec<Par>) -> Par {
        let locally_free = ps.iter().fold(Vec::new(), |bits, par| {
            models::rust::utils::union(bits, par.locally_free.clone())
        });
        let connective_used = ps.iter().any(|par| par.connective_used);
        Par {
            exprs: vec![models::rust::utils::new_etuple_expr(
                ps,
                locally_free.clone(),
                connective_used,
            )],
            locally_free,
            connective_used,
            ..Par::default()
        }
    }

    /// The reply name `r_a` of the agent binder `a` of a translated `new` under `base` (design
    /// v2 TN-2): `GPrivate(base.split_byte(5).split_short(a).next())`.
    fn reply_name(base: &Blake2b512Random, binder: i16) -> Par {
        namespace::gprivate(
            base.split_byte(user_agent::REPLY_NAME_BRANCH)
                .split_short(binder)
                .next()
                .into_iter()
                .map(|byte| byte as u8)
                .collect(),
        )
    }

    /// The one waiting continuation on `channel`: its patterns, its body and its persistence.
    async fn sole_waiter(host: &ParRSpace, channel: &Par) -> (Vec<Par>, i32, Par, bool) {
        let waiting = host.get_waiting_continuations(vec![channel.clone()]).await;
        let [waiter] = waiting.as_slice() else {
            panic!("one waiter on the channel, not {waiting:?}");
        };
        let [bind] = waiter.patterns.as_slice() else {
            panic!("a waiter of one bind");
        };
        match &waiter.continuation.tagged_cont {
            Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(body), ..
            })) => (
                bind.patterns.clone(),
                bind.free_count,
                body.clone(),
                waiter.persist,
            ),
            other => panic!("the waiter holds {other:?}"),
        }
    }

    /// P8 step 4 (design v2 W4, TN-1 to TN-4): a `new` with agent binders draws every name of
    /// HEAD, makes one call `A'!(r_a, "gensym")` for each agent binder, and parks the resume
    /// term. A default binder keeps the name of HEAD (TN-1), each reply name derives from
    /// `base.split_byte(5).split_short(a)` (TN-2), and the resume receives nest in the order of
    /// the agent binders. Their match binds each binder, in its order, to its agent-minted name
    /// or to the name of HEAD, and runs the body after the substitution of its outer variables
    /// and in the wrapper of its context (TN-3).
    #[tokio::test]
    async fn reducer_space_routing_agent_new_makes_the_calls() {
        let fixture = detached().await;
        let agent = string("agent");
        let out = private(23);
        // `new x : "agent", y in { out!(x, y) }`: binder 0 is an agent binder, binder 1 keeps
        // the name of HEAD.
        let annotated = new_space(
            New {
                bind_count: 2,
                p: Some(send(out.clone(), vec![bound(1), bound(0)])),
                uri: Vec::new(),
                injections: BTreeMap::new(),
                locally_free: Vec::new(),
                space_types: Vec::new(),
            },
            vec![Some(agent.clone()), None],
        )
        .expect("a NEWSPACE tuple builds");
        hooked_new(&fixture.reducer, annotated, &Env::new(), rand(b"agent new"))
            .await
            .expect("the translated new evaluates");
        let mut draws = rand(b"agent new");
        next_tail(&mut draws);
        let second = next_tail(&mut draws);
        let base = namespace::RandomPurpose::Xlate.derive(&draws);
        let reply = reply_name(&base, 0);
        assert_eq!(stored(&fixture.host, &agent).await, vec![vec![
            reply.clone(),
            string("gensym")
        ]]);
        let (patterns, free_count, resume, persistent) = sole_waiter(&fixture.host, &reply).await;
        assert_eq!(patterns, vec![new_freevar_par(0, Vec::new())]);
        assert_eq!(free_count, 1);
        assert!(!persistent);
        let [matched] = resume.matches.as_slice() else {
            panic!("the resume body is one match, not {resume:?}");
        };
        assert_eq!(
            matched.target,
            Some(derived_tuple(vec![
                user_agent::agent_minted_name(agent.clone(), bound(0)),
                namespace::gprivate(second.to_vec()),
            ]))
        );
        let [case] = matched.cases.as_slice() else {
            panic!("one case");
        };
        assert_eq!(
            case.pattern,
            Some(derived_tuple(vec![
                new_freevar_par(0, Vec::new()),
                new_freevar_par(1, Vec::new()),
            ]))
        );
        assert_eq!(case.free_count, 2);
        assert_eq!(
            case.source,
            Some(send(out.clone(), vec![bound(1), bound(0)]))
        );
        assert!(fixture.host.get_data(&out).await.is_empty());

        // `new x, y in { out!(x, y) }` in the context of the agent: both binders are agent
        // binders. Each gets a call, and the resume receives nest in binder order, so `v_0` is
        // `BoundVar(1)` and `v_1` is `BoundVar(0)` inside them. The body keeps the wrapper of the
        // context.
        let fixture = detached().await;
        let new = New {
            bind_count: 2,
            p: Some(send(out.clone(), vec![bound(1), bound(0)])),
            uri: Vec::new(),
            injections: BTreeMap::new(),
            locally_free: Vec::new(),
            space_types: Vec::new(),
        };
        let core = agent_scoped(&fixture.reducer, agent.clone());
        hooked_new(&core, new, &Env::new(), rand(b"agent context new"))
            .await
            .expect("the translated new evaluates");
        let mut draws = rand(b"agent context new");
        next_tail(&mut draws);
        next_tail(&mut draws);
        let base = namespace::RandomPurpose::Xlate.derive(&draws);
        let replies = [reply_name(&base, 0), reply_name(&base, 1)];
        let mut calls = stored(&fixture.host, &agent).await;
        calls.sort_by_cached_key(|call| format!("{call:?}"));
        let mut expected = vec![vec![replies[0].clone(), string("gensym")], vec![
            replies[1].clone(),
            string("gensym"),
        ]];
        expected.sort_by_cached_key(|call| format!("{call:?}"));
        assert_eq!(calls, expected);
        let (_, _, inner, _) = sole_waiter(&fixture.host, &replies[0]).await;
        assert!(fixture
            .host
            .get_waiting_continuations(vec![replies[1].clone()])
            .await
            .is_empty());
        let [nested] = inner.receives.as_slice() else {
            panic!("the first resume receive holds the second, not {inner:?}");
        };
        assert_eq!(nested.binds[0].source, Some(replies[1].clone()));
        assert_eq!(nested.locally_free, create_bit_vector(&[0]));
        let resume = nested.body.as_ref().expect("a resume body");
        let [matched] = resume.matches.as_slice() else {
            panic!("the innermost resume body is one match");
        };
        assert_eq!(
            matched.target,
            Some(derived_tuple(vec![
                user_agent::agent_minted_name(agent.clone(), bound(1)),
                user_agent::agent_minted_name(agent.clone(), bound(0)),
            ]))
        );
        assert_eq!(
            matched.cases[0].source,
            Some(wrap_body(
                &core.space_ctx,
                send(out.clone(), vec![bound(1), bound(0)])
            ))
        );
    }

    // ── H4 and the routing of query sources ────────────────────────────────────────────────────

    /// H4 accepts a well-formed query field and a bind without a query. Only a malformed query
    /// field fails, with `Malformed`.
    #[test]
    fn reducer_space_routing_h4_rejects_only_malformed_queries() {
        let query = query_spec(vec![int(1)], Vec::new()).expect("a query builds");
        assert_eq!(reject_query_source(Some(&query)), Ok(()));
        for malformed in [QuerySpec::default(), QuerySpec {
            payload: Vec::new(),
            named: BTreeMap::from([("not a key".to_string(), int(2))]),
        }] {
            assert_eq!(
                code(reject_query_source(Some(&malformed))),
                expected("Malformed")
            );
        }
        assert_eq!(reject_query_source(None), Ok(()));
    }

    /// The query params of a bind: the payload `payload` and the named params `named`.
    fn query_params(payload: Vec<Par>, named: &[(&str, Par)]) -> QueryParams {
        QueryParams {
            payload,
            named: named
                .iter()
                .map(|(key, value)| ((*key).to_string(), value.clone()))
                .collect(),
        }
    }

    /// The route of a receive with one bind on `channel` and the query `query`.
    fn route_one(
        core: &DebruijnInterpreter,
        channel: Par,
        query: Option<QueryParams>,
    ) -> Result<ReceiveRoute, InterpreterError> {
        core.route_receive(vec![bind(channel)], vec![query])
    }

    /// The space and the binds of the join route of a receive with one bind of `bind` on each
    /// of `channels`, with the query of each bind.
    fn route_join(
        core: &DebruijnInterpreter,
        channels: Vec<Par>,
        queries: Vec<Option<QueryParams>>,
    ) -> (NativeSpace, Vec<JoinBind>) {
        match core.route_receive(channels.into_iter().map(bind).collect(), queries) {
            Ok(ReceiveRoute::Join { space, binds }) => (space, binds),
            other => panic!("the receive does not route to a join: {other:?}"),
        }
    }

    /// A receive bind on `source` with the pattern of `bind` and no query.
    fn receive_bind(source: Par) -> ReceiveBind {
        ReceiveBind {
            patterns: vec![new_freevar_par(0, Vec::new())],
            source: Some(source),
            remainder: None,
            free_count: 1,
            cost_signature: None,
            query_spec: None,
        }
    }

    /// The bind of a join on `channel` with the pattern of `bind` and the query `query`.
    fn join_bind_of(channel: &Par, query: Option<QueryParams>) -> JoinBind {
        let (pattern, _) = bind(channel.clone());
        JoinBind {
            key: CollectionKey::of_channel(channel).expect("a key"),
            channel: channel.clone(),
            pattern,
            query,
        }
    }

    /// The space, the channel and the query of a route to a native space.
    fn space_route(
        route: Result<ReceiveRoute, InterpreterError>,
    ) -> (NativeSpace, CollectionKey, Par, Option<QueryParams>) {
        match route {
            Ok(ReceiveRoute::Space {
                space,
                key,
                channel,
                query,
                ..
            }) => (space, key, channel, query),
            other => panic!("the receive does not route to a space: {other:?}"),
        }
    }

    /// A query is a field of its bind (decision 112). Its route decides: a space gets the query,
    /// the default space fails with `QuerySpecUnsupported`, and a user agent fails closed. A bind
    /// without a query keeps its route of P4, and joins keep their errors. The read rule of a
    /// bundle runs in `unbundle_receive` first.
    #[tokio::test]
    async fn reducer_space_routing_query_routes_the_inner_channel() {
        let fixture = detached().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(23);
        let context = native(24);
        let name = space_name(space, [6; 32]);
        let host = string("rrs-p5-query-host");
        let wanted = query_params(vec![int(1)], &[("k", int(2))]);

        let key = CollectionKey::of_channel(&name).expect("a key");
        for core in [reducer.clone(), scoped(reducer, context)] {
            assert_eq!(
                space_route(route_one(&core, name.clone(), Some(wanted.clone()))),
                (space, key.clone(), name.clone(), Some(wanted.clone()))
            );
        }
        assert_eq!(
            code(route_one(reducer, host.clone(), Some(wanted.clone()))),
            expected("QuerySpecUnsupported")
        );
        assert_eq!(
            space_route(route_one(
                &scoped(reducer, context),
                host.clone(),
                Some(wanted.clone())
            )),
            (
                context,
                CollectionKey::of_channel(&host).expect("a key"),
                host.clone(),
                Some(wanted.clone())
            )
        );
        assert_eq!(
            reducer.unbundle_receive(
                &receive_bind(new_bundle_par(name.clone(), false, true)),
                &Env::new()
            ),
            Ok(name.clone())
        );
        assert_eq!(
            reducer
                .unbundle_receive(
                    &receive_bind(new_bundle_par(name.clone(), true, false)),
                    &Env::new()
                )
                .err(),
            Some(InterpreterError::ReduceError(
                "Trying to read from non-readable channel.".to_string()
            ))
        );
        let tagged = new_etuple_par(vec![
            namespace::gprivate(namespace::op_channel(AGENT_TAG)),
            string("agent"),
            int(1),
        ]);
        // Changed by P8 step 3 (design v2 TR-2): a query on an agent route aborts with its own
        // code. The P4 code was AgentSpacesUnavailable.
        assert_eq!(
            code(route_one(reducer, tagged, Some(wanted.clone()))),
            expected("QuerySpecUnsupportedOnAgentSpace")
        );
        let bare = query_params(vec![int(7)], &[]);
        assert_eq!(
            space_route(route_one(reducer, name.clone(), Some(bare.clone()))),
            (space, key.clone(), name.clone(), Some(bare))
        );

        assert_eq!(
            space_route(route_one(reducer, name.clone(), None)),
            (space, key, name.clone(), None)
        );
        match route_one(reducer, host.clone(), None) {
            Ok(ReceiveRoute::Host(binds)) => {
                assert_eq!(binds, vec![bind(host.clone())]);
            }
            other => panic!("a host channel routes to {other:?}"),
        }

        for (channels, queries, failure) in [
            (
                vec![host.clone(), string("rrs-p5-query-other")],
                vec![Some(wanted.clone()), None],
                "QuerySpecUnsupported",
            ),
            (
                vec![name.clone(), private(2)],
                vec![Some(wanted.clone()), None],
                "CrossSpaceJoin",
            ),
        ] {
            assert_eq!(
                code(reducer.route_receive(channels.into_iter().map(bind).collect(), queries)),
                expected(failure)
            );
        }
        // A join on one space keeps the query of each bind (P5c): the first bind has the query,
        // and the second has none. The P4 version expected `OrderedJoinUnsupported`.
        let other = space_name(space, [7; 32]);
        assert_eq!(
            route_join(reducer, vec![name.clone(), other.clone()], vec![
                Some(wanted.clone()),
                None
            ]),
            (space, vec![
                join_bind_of(&name, Some(wanted.clone())),
                join_bind_of(&other, None),
            ])
        );

        assert_eq!(
            code(query_receive(reducer, vec![host.clone()], vec![Some(wanted.clone())]).await),
            expected("QuerySpecUnsupported")
        );
        assert_eq!(
            code(query_receive(reducer, vec![name.clone()], vec![Some(wanted)]).await),
            expected("RuntimeUnavailable")
        );
        assert!(fixture
            .host
            .get_waiting_continuations(vec![host.clone()])
            .await
            .is_empty());
    }

    /// The config of the pure properties of this module: the fixed seed and the case count of
    /// the pure properties of the P5 suites (`rholang/tests/support/props.rs`), with no failure
    /// persistence.
    fn pure_config() -> ProptestConfig {
        ProptestConfig {
            cases: 64,
            rng_seed: RngSeed::Fixed(0x0E0D_2026_1006_0005),
            failure_persistence: None,
            ..ProptestConfig::default()
        }
    }

    /// One generated receive source: a channel, an optional bundle around it with its write and
    /// read flags, an optional query, and an optional use-context.
    #[derive(Clone, Debug)]
    struct SourceCase {
        channel: Par,
        bundle: Option<(bool, bool)>,
        query: Option<(Vec<Par>, Vec<(String, Par)>)>,
        context: bool,
    }

    /// The channels of the property: forged, unforgeable, the names of two spaces, a handle
    /// (a default object), and an agent-tagged name.
    fn arb_channel() -> impl Strategy<Value = Par> {
        prop_oneof![
            any::<u8>().prop_map(|seed| string(&format!("rrs-p5-prop-{seed}"))),
            any::<u8>().prop_map(private),
            any::<u8>().prop_map(|tail| space_name(native(40), [tail; 32])),
            any::<u8>().prop_map(|tail| space_name(native(41), [tail; 32])),
            Just(handle(native(40))),
            Just(new_etuple_par(vec![
                namespace::gprivate(namespace::op_channel(AGENT_TAG)),
                string("agent"),
                int(1),
            ])),
        ]
    }

    fn arb_source_case() -> impl Strategy<Value = SourceCase> {
        let query = (
            proptest::collection::vec(any::<i8>().prop_map(|value| int(i64::from(value))), 0..3),
            proptest::sample::subsequence(vec!["k", "priority", "w"], 0..=2),
            any::<i8>(),
        )
            .prop_map(|(mut payload, keys, value)| {
                let named: Vec<(String, Par)> = keys
                    .into_iter()
                    .map(|key| (key.to_string(), int(i64::from(value))))
                    .collect();
                if payload.is_empty() && named.is_empty() {
                    payload.push(int(i64::from(value)));
                }
                (payload, named)
            });
        (
            arb_channel(),
            proptest::option::of(any::<(bool, bool)>()),
            proptest::option::of(query),
            any::<bool>(),
        )
            .prop_map(|(channel, bundle, query, context)| SourceCase {
                channel,
                bundle,
                query,
                context,
            })
    }

    /// The target of a receive, as a comparable value. A receive with one bind never routes to
    /// a join (P5c).
    #[derive(Clone, Debug, PartialEq)]
    enum Target {
        Host(Vec<(BindPattern, Par)>),
        Space(NativeSpace, CollectionKey, Par, Option<QueryParams>),
        Join(NativeSpace, Vec<JoinBind>),
        // P8 step 3: a receive on a user agent is translated.
        Agent(Par, Vec<AgentBind>),
        Failed(InterpreterError),
    }

    fn target_of(route: Result<ReceiveRoute, InterpreterError>) -> Target {
        match route {
            Ok(ReceiveRoute::Host(binds)) => Target::Host(binds),
            Ok(ReceiveRoute::Space {
                space,
                key,
                channel,
                query,
                ..
            }) => Target::Space(space, key, channel, query),
            Ok(ReceiveRoute::Join { space, binds }) => Target::Join(space, binds),
            Ok(ReceiveRoute::Agent { agent, binds }) => Target::Agent(agent, binds),
            Err(error) => Target::Failed(error),
        }
    }

    /// The model of `query_source_routes_inner_channel` (`SpaceRefs.v`): the route of the
    /// channel `channel` under the context `ctx`, with the query `query`.
    fn model_target(ctx: &SpaceCtx, channel: Par, query: Option<QueryParams>) -> Target {
        match (route(ctx, &channel), query) {
            (Ok(Route::Default), None) => Target::Host(vec![bind(channel)]),
            (Ok(Route::Default), Some(_)) => {
                Target::Failed(ReifiedReduceError::QuerySpecUnsupported.into())
            }
            (Ok(Route::Space { space, key }), query) => Target::Space(space, key, channel, query),
            (Ok(Route::Agent { agent, raw }), None) => {
                let (pattern, _) = bind(channel);
                Target::Agent(agent, vec![AgentBind { pattern, raw }])
            }
            (Ok(Route::Agent { .. }), Some(_)) => {
                Target::Failed(ReifiedReduceError::QuerySpecUnsupportedOnAgentSpace.into())
            }
            (Err(error), _) => Target::Failed(error.into()),
        }
    }

    /// Property of `query_source_routes_inner_channel` (`SpaceRefs.v`, P5b). A bind with a query
    /// reads its channel under the read rule of `unbundle_receive`: a bundle without the read
    /// flag fails with the text of HEAD, and otherwise the target is the route of the channel,
    /// with the query. H4 accepts the query field. A bind without a query keeps the route of P4,
    /// with no query.
    #[tokio::test]
    async fn prop_query_bind_routes_inner_channel() {
        let fixture = detached().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let scoped_core = scoped(reducer, native(42));
        TestRunner::new(pure_config())
            .run(&arb_source_case(), |case| {
                let core = match case.context {
                    true => &scoped_core,
                    false => reducer,
                };
                let wrapped = match case.bundle {
                    Some((write, read)) => new_bundle_par(case.channel.clone(), write, read),
                    None => case.channel.clone(),
                };
                let (target, expected) = match &case.query {
                    Some((payload, named)) => {
                        let keyed: Vec<(&str, Par)> = named
                            .iter()
                            .map(|(key, value)| (key.as_str(), value.clone()))
                            .collect();
                        let query = query_spec(
                            payload.clone(),
                            named
                                .iter()
                                .map(|(key, value)| SendParam::Named(key.clone(), value.clone()))
                                .collect(),
                        )
                        .expect("a query builds");
                        prop_assert_eq!(reject_query_source(Some(&query)), Ok(()));
                        let target =
                            match core.unbundle_receive(&receive_bind(wrapped), &Env::new()) {
                                Ok(channel) => target_of(route_one(
                                    core,
                                    channel,
                                    Some(query_params(payload.clone(), &keyed)),
                                )),
                                Err(error) => Target::Failed(error),
                            };
                        let expected = match case.bundle {
                            Some((_, false)) => Target::Failed(InterpreterError::ReduceError(
                                "Trying to read from non-readable channel.".to_string(),
                            )),
                            Some((_, true)) | None => model_target(
                                &core.space_ctx,
                                case.channel.clone(),
                                Some(query_params(payload.clone(), &keyed)),
                            ),
                        };
                        (target, expected)
                    }
                    None => {
                        let expected = model_target(&core.space_ctx, wrapped.clone(), None);
                        (target_of(route_one(core, wrapped, None)), expected)
                    }
                };
                prop_assert_eq!(target, expected);
                Ok(())
            })
            .unwrap_or_else(|failure| panic!("{failure}"));
    }

    /// With a host runtime, a query on a collection of a queue space reaches the agent, which
    /// rejects it with `QuerySpecUnsupported` before the bump. A query on a name of a missing
    /// space fails in the agent with `DanglingName`, which shows that the query is routed.
    #[tokio::test]
    async fn reducer_space_routing_query_reaches_the_agent() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(25);
        let name = space_name(space, [8; 32]);
        in_root(reducer, create(reducer, space))
            .await
            .expect("create the space");
        let key = CollectionKey::of_channel(&name).expect("a key");
        let counter = namespace::gprivate(namespace::collection_counter(space, &key));
        let collection = namespace::gprivate(namespace::data_channel(space, &key));
        for query in [
            query_params(vec![int(1)], &[]),
            query_params(Vec::new(), &[("priority", int(0))]),
        ] {
            assert_eq!(
                in_root(
                    reducer,
                    query_receive(reducer, vec![name.clone()], vec![Some(query)])
                )
                .await
                .err(),
                Some(InterpreterError::from(SpaceError::QuerySpecUnsupported))
            );
        }
        assert!(fixture.host.get_data(&counter).await.is_empty());
        assert!(fixture
            .host
            .get_waiting_continuations(vec![collection])
            .await
            .is_empty());
        let missing = space_name(native(26), [9; 32]);
        assert_eq!(
            code(
                in_root(
                    reducer,
                    query_receive(reducer, vec![missing], vec![Some(query_params(
                        vec![int(1)],
                        &[]
                    ))])
                )
                .await
            ),
            expected("DanglingName")
        );
    }

    /// With a host runtime, the named params of a send to a collection reach the agent (P5b).
    /// The queue takes no send param, so its agent fails with `UnknownParam` and no suggestion,
    /// before the bump. A name of a missing space fails in the agent with `DanglingName`, and
    /// positional params still abort at the hook. This replaces the hook-level `UnknownParam` of
    /// P4.
    #[tokio::test]
    async fn reducer_space_routing_named_params_reach_the_agent() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(27);
        let name = space_name(space, [10; 32]);
        in_root(reducer, create(reducer, space))
            .await
            .expect("create the space");
        let named = send_params(vec![SendParam::Named("k".to_string(), int(1))])
            .expect("named params build")
            .expect("params are not empty");
        let positional = send_params(vec![SendParam::Positional(int(2))])
            .expect("positional params build")
            .expect("params are not empty");
        match reducer.route_send(
            name.clone(),
            datum(vec![int(1)]),
            false,
            Some(named.clone()),
        ) {
            Ok(SendRoute::Space(op)) => {
                assert_eq!(op.params, BTreeMap::from([("k".to_string(), int(1))]));
                assert_eq!(op.data.pars, vec![int(1)]);
            }
            Ok(SendRoute::Host { .. }) => panic!("a space name routes to the host"),
            Err(error) => panic!("the send does not route: {error:?}"),
        }
        for persistent in [false, true] {
            assert_eq!(
                in_root(
                    reducer,
                    reducer.reified_produce(
                        name.clone(),
                        datum(vec![int(1)]),
                        persistent,
                        Some(named.clone())
                    ),
                )
                .await
                .err(),
                Some(InterpreterError::from(SpaceError::UnknownParam {
                    key: "k".to_string(),
                    suggestion: None,
                }))
            );
        }
        let key = CollectionKey::of_channel(&name).expect("a key");
        for channel in [
            namespace::collection_counter(space, &key),
            namespace::data_channel(space, &key),
        ] {
            assert!(fixture
                .host
                .get_data(&namespace::gprivate(channel))
                .await
                .is_empty());
        }
        let missing = space_name(native(28), [11; 32]);
        for (params, failure) in [
            (named, "DanglingName"),
            (positional, "PositionalParamsUnsupported"),
        ] {
            assert_eq!(
                code(
                    in_root(
                        reducer,
                        reducer.reified_produce(
                            missing.clone(),
                            datum(vec![int(1)]),
                            false,
                            Some(params)
                        ),
                    )
                    .await
                ),
                expected(failure)
            );
        }
    }

    // ── Allocation jobs (P5d, F11) ─────────────────────────────────────────────────────────────

    /// A deployment seal whose owner and envelope are made of `byte`.
    fn seal_record(byte: u8) -> SealRecord {
        SealRecord::deployment(WalletOwner::Unforgeable(vec![byte; 32]), Origin {
            envelope: vec![byte],
            signers: Vec::new(),
            phlo_price: 1,
            phlo_limit: 0,
        })
    }

    /// The names of `new` with the plain binders `spaces` and the allocation agent of the tests,
    /// evaluated by a process under the seal `record`.
    async fn allocate_with(
        reducer: &DebruijnInterpreter,
        spaces: &[Option<NativeSpace>],
        seed: &[u8],
        record: Option<SealRecord>,
    ) -> Result<Env<Par>, InterpreterError> {
        use crate::rust::interpreter::reified::handle::alloc_harness::TestFamilies;

        let new = New {
            bind_count: i32::try_from(spaces.len()).expect("a small binder count"),
            p: Some(Par::default()),
            uri: Vec::new(),
            injections: BTreeMap::new(),
            locally_free: Vec::new(),
            space_types: Vec::new(),
        };
        let env = env_of(int(0));
        let mut random = rand(seed);
        let bound = drawn_bindings(&new, &env, &mut random);
        in_root(
            reducer,
            seal::within(
                record,
                reducer.allocate_in_spaces(
                    TestFamilies::agent(),
                    &new,
                    &env,
                    bound,
                    &random,
                    BinderSpaces::Each(spaces),
                ),
            ),
        )
        .await
    }

    /// An allocating store gives index names (P5d, F11). The plain binders of one space take the
    /// next indices in binder order, each distinct space runs one job in the order of its first
    /// binder, a HashMap space keeps the draws of HEAD, and a binder without a space keeps its
    /// name. Each job stores the allocator record with the seal of the process that evaluates
    /// the `new` (P4 design B.7, cost mapping C1.3).
    #[tokio::test]
    async fn reducer_space_routing_allocation_jobs_give_index_names() {
        use std::sync::atomic::Ordering;

        use rspace_plus_plus::rspace::internal::Datum;

        use crate::rust::interpreter::reified::handle::alloc_harness::{
            allocator, allocator_values, counted_creation, TestFamilies,
        };

        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        reducer.seal_records.store(true, Ordering::Relaxed);
        let first = native(29);
        let second = native(30);
        let plain = native(31);
        for space in [first, second] {
            let JobEnd::Done(()) = in_root(
                reducer,
                reducer
                    .reified
                    .create_space(TestFamilies::agent(), counted_creation(space, &space.sid)),
            )
            .await
            .expect("create the counted space") else {
                panic!("a creation of play is done");
            };
        }
        in_root(reducer, create(reducer, plain))
            .await
            .expect("create the HashMap space");
        let spaces = [Some(first), None, Some(second), Some(first), Some(plain)];
        let new = New {
            bind_count: 5,
            p: Some(Par::default()),
            uri: Vec::new(),
            injections: BTreeMap::new(),
            locally_free: Vec::new(),
            space_types: Vec::new(),
        };
        let env = env_of(int(0));
        let head = drawn_bindings(&new, &env, &mut rand(b"alloc"));
        let names = allocate_with(reducer, &spaces, b"alloc", Some(seal_record(7)))
            .await
            .expect("the names are allocated");
        let index_name =
            |space, index| namespace::gprivate(namespace::name_id(space, NameTail::Index(index)));
        let mut draws = rand(b"alloc");
        let tails: Vec<[u8; 32]> = (0..5).map(|_| next_tail(&mut draws)).collect();
        let level = |offset: i32| env.level() + offset;
        let at = |names: &Env<Par>, offset: i32| user_agent::binding_at(names, level(offset));
        assert_eq!(at(&names, 0), Some(index_name(first, 0)));
        assert_eq!(at(&names, 1), at(&head, 1));
        assert_eq!(at(&names, 2), Some(index_name(second, 0)));
        assert_eq!(at(&names, 3), Some(index_name(first, 1)));
        assert_eq!(at(&names, 4), Some(space_name(plain, tails[4])));
        assert_eq!(names.level(), head.level());
        for (space, value) in [(first, 2), (second, 1)] {
            assert_eq!(
                allocator_values(&fixture.host.get_data(&allocator(space)).await),
                vec![value]
            );
        }
        // Each job stores the allocator record with the seal of the process that evaluates the
        // `new`, so the allocator record names the process that allocated last.
        let seals = |records: Vec<Datum<ListParWithRandom>>| -> Vec<Option<SealRecordProto>> {
            records.into_iter().map(|datum| datum.a.seal).collect()
        };
        for space in [first, second] {
            assert_eq!(seals(fixture.host.get_data(&allocator(space)).await), vec![
                Some(seal_record(7).to_proto())
            ]);
        }
        assert!(fixture.host.get_data(&allocator(plain)).await.is_empty());

        let again = allocate_with(reducer, &[Some(first)], b"again", Some(seal_record(8))).await;
        assert_eq!(
            at(&again.expect("the names are allocated"), 0),
            Some(index_name(first, 2))
        );
        assert_eq!(
            allocator_values(&fixture.host.get_data(&allocator(first)).await),
            vec![3]
        );
        assert_eq!(seals(fixture.host.get_data(&allocator(first)).await), vec![
            Some(seal_record(8).to_proto())
        ]);
    }

    /// The `Baseline` job of a HashMap space makes no event and charges no phlo, as a `new`
    /// outside every `use` block runs no job. The job names the names in the space, so the two
    /// environments differ.
    #[tokio::test]
    async fn reducer_space_routing_baseline_job_makes_no_event_and_charges_no_phlo() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(34);
        in_root(reducer, create(reducer, space))
            .await
            .expect("create the space");
        fixture.host.take_event_log().await;
        let new = New {
            bind_count: 2,
            p: Some(Par::default()),
            uri: Vec::new(),
            injections: BTreeMap::new(),
            locally_free: Vec::new(),
            space_types: Vec::new(),
        };
        let env = env_of(int(0));
        let mut random = rand(b"usage");
        let without = drawn_bindings(&new, &env, &mut random);
        let phlo = reducer.cost.get().value;
        let with = in_root(
            reducer,
            reducer.allocate_in_spaces(
                native_agent(),
                &new,
                &env,
                without.clone(),
                &random,
                BinderSpaces::All(space),
            ),
        )
        .await
        .expect("the names are allocated");
        assert_ne!(
            bindings(&with),
            bindings(&without),
            "the job names the names in the space"
        );
        assert!(fixture.host.take_event_log().await.is_empty());
        assert_eq!(reducer.cost.get().value, phlo);
    }

    /// The jobs of one `new` run in the order of the first binder of each space, and each job
    /// commits before the next one runs. So a missing space fails with `DanglingHandle` after
    /// the jobs of the spaces before it, as the equivalent sequential program does, and the
    /// failed deploy is reverted as a whole. Every job fails closed in a detached runtime.
    #[tokio::test]
    async fn reducer_space_routing_allocation_jobs_fail_closed() {
        use crate::rust::interpreter::reified::handle::alloc_harness::{
            allocator, allocator_values, counted_creation, TestFamilies,
        };

        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let counted = native(32);
        let missing = native(33);
        let JobEnd::Done(()) = in_root(
            reducer,
            reducer
                .reified
                .create_space(TestFamilies::agent(), counted_creation(counted, b"fail")),
        )
        .await
        .expect("create the counted space") else {
            panic!("a creation of play is done");
        };
        let names = allocate_with(reducer, &[Some(counted), Some(missing)], b"fail", None).await;
        assert_eq!(code(names), expected("DanglingHandle"));
        assert_eq!(
            allocator_values(&fixture.host.get_data(&allocator(counted)).await),
            vec![1]
        );
        let names = allocate_with(reducer, &[Some(missing), Some(counted)], b"fail", None).await;
        assert_eq!(code(names), expected("DanglingHandle"));
        assert_eq!(
            allocator_values(&fixture.host.get_data(&allocator(counted)).await),
            vec![1]
        );

        let detached = detached().await;
        let names = allocate_with(&detached.reducer, &[Some(counted)], b"fail", None).await;
        assert_eq!(code(names), expected("RuntimeUnavailable"));
        let names = allocate_with(&detached.reducer, &[None, None], b"fail", None).await;
        assert!(names.is_ok(), "a new without a space runs no job");
    }

    // ── Dispatch of space outcomes ─────────────────────────────────────────────────────────────

    fn fire_with(body_par: Par, value: i64) -> SpaceFire {
        SpaceFire {
            continuation: TaggedContinuation {
                tagged_cont: Some(TaggedCont::ParBody(body(body_par))),
                guard: None,
                seal: None,
            },
            results: vec![RSpaceResult {
                channel: string("rrs-4c-collection"),
                matched_datum: datum(vec![int(value)]),
                removed_datum: datum(vec![int(value)]),
                persistent: false,
            }],
        }
    }

    /// A fire whose body sends the matched value on `out`.
    fn fire_to(out: &Par, value: i64) -> SpaceFire {
        fire_with(send(out.clone(), vec![bound(0)]), value)
    }

    /// Two fires whose bodies fail with different errors: a send on a read-only bundle, then an
    /// unbound variable.
    fn failing_fires() -> Vec<SpaceFire> {
        vec![
            fire_with(
                send(
                    new_bundle_par(string("rrs-4c-read-only"), false, true),
                    vec![int(1)],
                ),
                1,
            ),
            fire_with(send(string("rrs-4c-unbound"), vec![bound(5)]), 2),
        ]
    }

    fn assert_failures_in_index_order(result: Result<DispatchType, InterpreterError>) {
        match result {
            Err(InterpreterError::AggregateError { interpreter_errors }) => {
                match interpreter_errors.as_slice() {
                    [InterpreterError::ReduceError(first), InterpreterError::ReduceError(second)] =>
                    {
                        assert!(first.contains("non-writeable"), "{first}");
                        assert!(second.starts_with("Unbound variable"), "{second}");
                    }
                    other => panic!("the failures are {other:?}"),
                }
            }
            Err(other) => panic!("the dispatch failed with {other:?}"),
            Ok(_) => panic!("failing fires dispatched without an error"),
        }
    }

    /// Runs `step` in a deferred-dispatch scope, as `inj` runs a deploy term, and awaits the
    /// deferred tasks of the scope until none is left. Returns the result of `step` and the
    /// errors of the deferred tasks in the order of the drain.
    async fn in_dispatch_scope<T>(step: impl Future<Output = T>) -> (T, Vec<InterpreterError>) {
        DebruijnInterpreter::with_dispatch_scope(step).await
    }

    /// Runs `step` as one root evaluation and returns its result. As `inj` does, the step
    /// begins a new evaluation scope of the spaces and runs in a deferred-dispatch scope, which
    /// drains before the result returns. The deferred reductions must not fail.
    async fn in_root<T>(reducer: &DebruijnInterpreter, step: impl Future<Output = T>) -> T {
        reducer.reified.begin_evaluation_scope();
        let (result, errors) = in_dispatch_scope(step).await;
        assert!(
            errors.is_empty(),
            "the deferred reductions failed: {errors:?}"
        );
        result
    }

    /// A branch `then` that records the number of data on `channel` when it runs.
    fn observing_then(
        host: &ParRSpace,
        channel: &Par,
        seen: &Arc<std::sync::Mutex<Option<usize>>>,
    ) -> DispatchFuture<'static> {
        let host = host.clone();
        let channel = channel.clone();
        let seen = Arc::clone(seen);
        Box::pin(async move {
            let count = host.get_data(&channel).await.len();
            *seen.lock().expect("the observation lock") = Some(count);
            Ok(DispatchType::Skip)
        })
    }

    /// A branch `then` that sends `value` on `channel` through the reducer: an operation after
    /// the dispatch of the fires.
    fn sending_then(
        reducer: &Arc<DebruijnInterpreter>,
        channel: &Par,
        value: i64,
    ) -> DispatchFuture<'static> {
        let reducer = Arc::clone(reducer);
        let channel = channel.clone();
        Box::pin(async move {
            reducer
                .reified_produce(channel, datum(vec![int(value)]), false, None)
                .await
        })
    }

    /// Readiness review H6: without a deferred-dispatch scope, `join_comm_tasks` starts the
    /// branches as tasks and awaits them in index order, so their errors aggregate in index
    /// order and every branch has run when the dispatch returns. The branches run concurrently,
    /// so `then` may run before the fires end. A single fire dispatches inline.
    #[tokio::test]
    async fn reducer_space_routing_dispatch_without_a_scope_awaits_the_branches_in_index_order() {
        let fixture = detached().await;
        assert!(super::super::DEFERRED_DISPATCHES.try_with(|_| ()).is_err());
        let out = private(30);
        fixture
            .reducer
            .dispatch_space_outcome(
                SpaceOutcome {
                    fires: vec![fire_to(&out, 1), fire_to(&out, 2)],
                    reissue: None,
                    effect: None,
                },
                None,
            )
            .await
            .expect("both fires dispatch");
        assert_eq!(stored(&fixture.host, &out).await, vec![vec![int(1)], vec![
            int(2)
        ]]);
        assert_failures_in_index_order(
            fixture
                .reducer
                .dispatch_space_outcome(
                    SpaceOutcome {
                        fires: failing_fires(),
                        reissue: None,
                        effect: None,
                    },
                    None,
                )
                .await,
        );
        let single = private(31);
        fixture
            .reducer
            .dispatch_space_outcome(
                SpaceOutcome {
                    fires: vec![fire_to(&single, 3)],
                    reissue: None,
                    effect: None,
                },
                None,
            )
            .await
            .expect("one fire dispatches directly");
        assert_eq!(stored(&fixture.host, &single).await, vec![vec![int(3)]]);
        assert!(matches!(
            fixture
                .reducer
                .dispatch_space_outcome(SpaceOutcome::default(), None)
                .await,
            Ok(DispatchType::Skip)
        ));
        let after = private(35);
        let seen = Arc::new(std::sync::Mutex::new(None));
        fixture
            .reducer
            .dispatch_space_outcome(
                SpaceOutcome {
                    fires: vec![fire_to(&after, 10), fire_to(&after, 11)],
                    reissue: None,
                    effect: None,
                },
                Some(observing_then(&fixture.host, &after, &seen)),
            )
            .await
            .expect("the fires and then run");
        assert!(seen.lock().expect("the observation lock").is_some());
        assert_eq!(stored(&fixture.host, &after).await, vec![
            vec![int(10)],
            vec![int(11)]
        ]);
    }

    /// In a deferred-dispatch scope each fire is a deferred task of the scope
    /// (`dispatch_task`). The dispatch returns when it has started them, and the errors of the
    /// fires reach the drain in index order.
    #[tokio::test]
    async fn reducer_space_routing_dispatch_in_a_scope_runs_the_branches_as_tasks() {
        let fixture = detached().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let out = private(32);
        let dispatched = in_root(reducer, async {
            assert!(super::super::DEFERRED_DISPATCHES.try_with(|_| ()).is_ok());
            reducer
                .dispatch_space_outcome(
                    SpaceOutcome {
                        fires: vec![fire_to(&out, 4), fire_to(&out, 5)],
                        reissue: None,
                        effect: None,
                    },
                    None,
                )
                .await
        })
        .await;
        assert!(matches!(dispatched, Ok(DispatchType::Skip)));
        assert_eq!(stored(&fixture.host, &out).await, vec![vec![int(4)], vec![
            int(5)
        ]]);
        let (failed, errors) = in_dispatch_scope(reducer.dispatch_space_outcome(
            SpaceOutcome {
                fires: failing_fires(),
                reissue: None,
                effect: None,
            },
            None,
        ))
        .await;
        assert!(matches!(failed, Ok(DispatchType::Skip)));
        assert_failures_in_index_order(super::super::aggregate_evaluator_errors(errors));
    }

    /// `then` runs as the last branch of the outcome, so its operation runs as its own task and
    /// succeeds. Without fires and re-issue `then` runs directly.
    #[tokio::test]
    async fn reducer_space_routing_then_runs_as_the_last_branch() {
        let fixture = detached().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let core = Arc::clone(&fixture.reducer);
        let out = private(36);
        for fires in [vec![fire_to(&out, 12)], vec![
            fire_to(&out, 13),
            fire_to(&out, 14),
        ]] {
            let count = fires.len();
            let dispatched = in_root(
                reducer,
                reducer.dispatch_space_outcome(
                    SpaceOutcome {
                        fires,
                        reissue: None,
                        effect: None,
                    },
                    Some(sending_then(&core, &out, 15 + count as i64)),
                ),
            )
            .await;
            assert!(matches!(dispatched, Ok(DispatchType::Skip)));
        }
        assert_eq!(stored(&fixture.host, &out).await, vec![
            vec![int(12)],
            vec![int(13)],
            vec![int(14)],
            vec![int(16)],
            vec![int(17)]
        ]);
        let alone = private(37);
        let direct = in_root(
            reducer,
            reducer.dispatch_space_outcome(
                SpaceOutcome::default(),
                Some(sending_then(&core, &alone, 18)),
            ),
        )
        .await;
        assert!(matches!(direct, Ok(DispatchType::Skip)));
        assert_eq!(stored(&fixture.host, &alone).await, vec![vec![int(18)]]);
    }

    /// The re-issue of an outcome is the last branch, a new space operation. In a runtime
    /// without spaces it fails closed after the fire has dispatched.
    #[tokio::test]
    async fn reducer_space_routing_dispatch_runs_the_reissue_last() {
        let fixture = detached().await;
        let out = private(33);
        let space = native(34);
        let name = space_name(space, [3; 32]);
        let reissue = SpaceReissue {
            op: SpaceOp::Produce(ProduceOp {
                space,
                key: CollectionKey::of_channel(&name).expect("a key"),
                channel: name,
                data: datum(vec![int(6)]),
                persistent: true,
                params: BTreeMap::new(),
                reissued_ord: Some(0),
            }),
            cause: ReissueCause::DivergentPair,
            precharged: false,
        };
        for reissue_only in [false, true] {
            let fires = match reissue_only {
                true => Vec::new(),
                false => vec![fire_to(&out, 6)],
            };
            assert_eq!(
                code(
                    fixture
                        .reducer
                        .dispatch_space_outcome(
                            SpaceOutcome {
                                fires,
                                reissue: Some(reissue.clone()),
                                effect: None,
                            },
                            None,
                        )
                        .await
                ),
                expected("RuntimeUnavailable")
            );
        }
        assert_eq!(stored(&fixture.host, &out).await, vec![vec![int(6)]]);
    }

    // ── A native space end to end ──────────────────────────────────────────────────────────────

    /// FR-5': the root entry `inj` of the reducer begins an evaluation scope of the spaces. A
    /// root opens no order scope, so the creation and both runs admit no parent order, and both
    /// runs commit.
    #[tokio::test]
    async fn reducer_space_routing_each_root_entry_begins_an_evaluation_scope() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(42);
        let name = space_name(space, [5; 32]);
        in_root(reducer, create(reducer, space))
            .await
            .expect("create the space");
        let term = send(name.clone(), vec![int(1)]);
        for run in 0..2 {
            reducer
                .inj(term.clone(), rand(b"p7-sweep"))
                .await
                .unwrap_or_else(|error| panic!("run {run} of the send failed: {error:?}"));
        }
        let collection = namespace::gprivate(namespace::data_channel(
            space,
            &CollectionKey::of_channel(&name).expect("a key"),
        ));
        assert_eq!(fixture.host.get_data(&collection).await.len(), 2);
    }

    // ── P7: the volatile sweep at each root entry ──────────────────────────────────────────────

    /// The volatile channels with records, and the volatile channels with waiting continuations
    /// or join entries, in the hot store of `host`. The soft checkpoint takes the event log of
    /// `host`, so a test calls this check only after it no longer needs that log.
    ///
    /// Changed by the base change to ca-canary (owner ruling B10): the sweep removes records
    /// only, so the check gives the records and the waiters apart.
    async fn volatile_entries<S>(host: &S) -> (Vec<Par>, Vec<Par>)
    where S: ISpace<Par, BindPattern, ListParWithRandom, TaggedContinuation> {
        use crate::rust::interpreter::spaces::ephemeral::ephemeral_space;

        let state = host.create_soft_checkpoint().await.cache_snapshot;
        let volatile = |channel: &Par| {
            namespace::sole_gprivate_id(channel).is_some_and(|id| ephemeral_space(id).is_some())
        };
        let mut records: Vec<Par> = Vec::new();
        for shard in state.data.iter() {
            for (channel, data) in shard.iter() {
                if !data.is_empty() {
                    records.push(channel.clone());
                }
            }
        }
        let mut waiters: Vec<Par> = Vec::new();
        for shard in state.continuations.iter() {
            for (group, entries) in shard.iter() {
                if !entries.is_empty() {
                    waiters.extend(group.iter().cloned());
                }
            }
        }
        for shard in state.joins.iter() {
            for (channel, joins) in shard.iter() {
                if !joins.is_empty() {
                    waiters.push(channel.clone());
                    waiters.extend(joins.iter().flatten().cloned());
                }
            }
        }
        records.retain(&volatile);
        waiters.retain(&volatile);
        (records, waiters)
    }

    /// P7 (VR-4): the root entry `inj` of the reducer sweeps the volatile records of its
    /// evaluation, on the `Ok` path (the records of a `temp` bag) and on the `Err` path (a `temp`
    /// cell that receives two records aborts with `CellOccupied`).
    ///
    /// Changed by the base change to ca-canary (owner ruling B10): the sweep removes records
    /// only, as the sweep of `ca-canary` does. The waiting continuations stay as dead entries,
    /// with their join entries: the handle forwarder of each `temp` space on its handle channel,
    /// and the parked waiter of the `temp` bag on its data channel. The failed send of the cell
    /// parks nothing, because its anchor fired before the cell check.
    #[tokio::test]
    async fn reified_sweep_runs_at_each_entry_point_of_the_reducer() {
        use crate::rust::interpreter::compiler::compiler::Compiler;

        let ok = r#"new factory(`rho:space:hashmap:bag`) in {
  for (s <- factory!?("temp")) {
    for (x <- s!?("gensym")) { x!(1) | x!(2) | for (@"never" <- x) { Nil } }
  }
}"#;
        let err = r#"new factory(`rho:space:hashmap:cell`) in {
  for (s <- factory!?("temp")) {
    for (x <- s!?("gensym")) { x!(1) | x!(2) }
  }
}"#;
        for (source, fails) in [(ok, false), (err, true)] {
            let fixture = hosted().await;
            let reducer: &DebruijnInterpreter = &fixture.reducer;
            let term = Compiler::source_to_adt(source).expect("the program parses");
            let result = reducer.inj(term, rand(b"p7-sweep")).await;
            assert_eq!(result.is_err(), fails, "{result:?}");
            if fails {
                let message = format!("{result:?}");
                assert!(message.contains("CellOccupied"), "{message}");
            }
            let (records, waiters) = volatile_entries(&fixture.host).await;
            assert_eq!(
                records,
                Vec::<Par>::new(),
                "the root entry sweeps the records (failing: {fails})"
            );
            let kinds: std::collections::BTreeSet<&str> = waiters
                .iter()
                .map(|channel| match namespace::reified_id_of(channel) {
                    Some(ReifiedId::Data(..)) => "data",
                    Some(ReifiedId::Handle(..)) => "handle",
                    _ => "other",
                })
                .collect();
            let expected = match fails {
                false => std::collections::BTreeSet::from(["data", "handle"]),
                true => std::collections::BTreeSet::from(["handle"]),
            };
            assert_eq!(
                kinds, expected,
                "the waiters that stay (failing: {fails}): {waiters:?}"
            );
        }
    }

    /// P7 (VR-3): only a call with no reduction context starts a root evaluation. A nested call
    /// neither resets the book of the ephemeral spaces nor sweeps: a `temp` space that the book
    /// holds stays live across a nested call (the control of the mutant `reset-not-guarded`).
    #[tokio::test]
    async fn reified_sweep_root_predicate_excludes_nested_calls() {
        use crate::rust::interpreter::spaces::types::qualifier::SpaceQualifier;

        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        assert!(
            reducer.begin_root_evaluation(),
            "a call outside a reduction is a root"
        );
        let space = NativeSpace {
            sid: [0x7E; namespace::SID_LEN],
            durability: namespace::Durability::Ephemeral,
        };
        let (nested, live) = in_root(reducer, async {
            reducer
                .reified
                .record_ephemeral_space(space, SpaceQualifier::Temp);
            let nested = reducer.begin_root_evaluation();
            (nested, reducer.reified.check_live_space(space))
        })
        .await;
        assert!(!nested, "a call inside a reduction is no root");
        assert_eq!(
            live,
            Ok(()),
            "a nested call keeps the book of the root evaluation"
        );
    }

    /// With a host runtime, the hooks run the operations of a space name on its collection. A
    /// forged channel in a use block also reaches the space. The fired bodies dispatch.
    #[tokio::test]
    async fn reducer_space_routing_space_operations_fire_through_the_space() {
        let fixture = hosted().await;
        let reducer: &DebruijnInterpreter = &fixture.reducer;
        let space = native(40);
        let name = space_name(space, [4; 32]);
        let out = private(41);
        let forged = string("rrs-4c-in-space");
        let waiter = || body(send(out.clone(), vec![bound(0)]));
        in_root(reducer, create(reducer, space))
            .await
            .expect("create the space");
        in_root(
            reducer,
            reducer.reified_consume(
                vec![bind(name.clone())],
                waiter(),
                false,
                false,
                None,
                vec![None],
            ),
        )
        .await
        .expect("park the waiter");
        in_root(
            reducer,
            reducer.reified_produce(name.clone(), datum(vec![int(7)]), false, None),
        )
        .await
        .expect("fire the waiter");
        in_root(
            reducer,
            reducer.reified_produce(name.clone(), datum(vec![int(8)]), false, None),
        )
        .await
        .expect("store the datum");
        in_root(
            reducer,
            reducer.reified_consume(
                vec![bind(name.clone())],
                waiter(),
                false,
                false,
                None,
                vec![None],
            ),
        )
        .await
        .expect("take the datum");
        in_root(
            reducer,
            reducer.eval_use_block(
                use_block(handle(space), send(forged.clone(), vec![int(9)])),
                &Env::new(),
                rand(b"use"),
            ),
        )
        .await
        .expect("send in the use block");
        assert_eq!(stored(&fixture.host, &out).await, vec![vec![int(7)], vec![
            int(8)
        ]]);
        let collection = |channel: &Par| {
            namespace::gprivate(namespace::data_channel(
                space,
                &CollectionKey::of_channel(channel).expect("a key"),
            ))
        };
        let names = collection(&name);
        assert!(fixture.host.get_data(&names).await.is_empty());
        assert!(fixture
            .host
            .get_waiting_continuations(vec![names])
            .await
            .is_empty());
        let records = fixture.host.get_data(&collection(&forged)).await;
        let [record] = records.as_slice() else {
            panic!("the forged collection holds {} records", records.len());
        };
        assert_eq!(
            unwrap_datum(&record.a).expect("a datum record").datum.pars,
            vec![int(9)]
        );
        for channel in [&name, &forged] {
            assert!(fixture.host.get_data(channel).await.is_empty());
        }
    }

    /// PL112 M-3 (decision 120 O-1): a handle send with params routes the datum with the
    /// EParams value after its data to `produce`, so `produce` charges the datum that the store
    /// holds. A handle send without params routes its datum unchanged.
    #[tokio::test]
    async fn handle_send_with_params_charges_the_stored_datum() {
        let fixture = detached().await;
        let this = handle(native(43));
        let named = send_params(vec![SendParam::Named("k".to_string(), int(1))])
            .expect("named params build")
            .expect("params are not empty");
        let route = |params: Option<SendParams>| {
            fixture.reducer.route_send(
                this.clone(),
                datum(vec![private(3), string("produce")]),
                false,
                params,
            )
        };
        match route(Some(named.clone())) {
            Ok(SendRoute::Host { data, .. }) => {
                assert_eq!(data.pars.len(), 3);
                assert_eq!(
                    data.pars.last(),
                    Some(
                        &encode_params(&named)
                            .expect("the params encode")
                            .expect("not empty")
                    )
                );
            }
            Ok(SendRoute::Space(_)) => panic!("a handle call routes to a space"),
            Err(error) => panic!("the send does not route: {error:?}"),
        }
        match route(None) {
            Ok(SendRoute::Host { data, .. }) => {
                assert_eq!(data, datum(vec![private(3), string("produce")]));
            }
            Ok(SendRoute::Space(_)) => panic!("a handle call routes to a space"),
            Err(error) => panic!("the send does not route: {error:?}"),
        }
    }

    /// Decision 120 O-5: `eval_new` applies the fs-native filter before the annotated branch, so
    /// an annotated `new` with an fs-native URN fails with the `ReduceError` of `urn_refusal`.
    #[tokio::test]
    async fn an_annotated_new_with_an_fs_native_urn_fails() {
        let fixture = detached().await;
        let new = new_space(
            New {
                bind_count: 2,
                p: Some(Par::default()),
                uri: vec!["rho:io:fs:native:read".to_string()],
                injections: BTreeMap::new(),
                locally_free: Vec::new(),
                space_types: Vec::new(),
            },
            vec![Some(handle(native(44))), None],
        )
        .expect("an annotated new builds");
        match fixture
            .reducer
            .eval_new(std::borrow::Cow::Owned(new), Env::new(), rand(b"fs new"))
            .await
        {
            Err(InterpreterError::ReduceError(message)) => {
                assert!(message.contains("rho:io:fs:native:read"), "{message}");
            }
            other => panic!("an annotated new with an fs-native URN returned {other:?}"),
        }
    }
}
