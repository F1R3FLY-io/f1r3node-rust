// Shared harness of the Reified RSpaces substrate tests. It has a pattern
// matcher, space constructors and a book of the charges of each commit. It
// also has the host-guided agent. The agent turns the outcome of a host
// operation into the staged space operation with the same outcome. In rigged
// replay each group of plans is one job, which declares its first operation
// and runs CHECK-READY before it stages (rules R0 to R2).
// After a peek fire the agent follows HEAD's peek path (`head_peek_path`). The
// fire removes every bound non-persistent record, as the host COMM does. Each
// non-persistent result is then produced again as a next produce of the
// transaction, as the reducer's `produce_peeks` produces it again: the agent
// stores a removed record again (the re-store, decision 45, Rule E), and it
// offers a non-persistent incoming datum again (the re-offer, FR-10, decision
// 30).
#![allow(dead_code)]

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, Mutex};

use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::hash;
use rspace_plus_plus::rspace::hot_store::{HotStore, HotStoreInstances};
use rspace_plus_plus::rspace::internal::{ConsumeCandidate, Datum, WaitingContinuation};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::operation_context::{self, OperationOrder};
use rspace_plus_plus::rspace::replay_rspace::ReplayRSpace;
use rspace_plus_plus::rspace::reporting_rspace::ReportingRspace;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::{
    ContResult, ISpace, MaybeConsumeResult, MaybeProduceResult, RSpaceResult,
};
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::space_store_handle::{
    BoxedSpaceTxn, ConsumeOutcome, OpSource, ProduceOutcome, SpaceConsume, SpaceMode,
    SpaceOpCharges, SpaceOpReceipt, SpaceOpView, SpaceProduce, SpaceStoreHandle, SpaceTxnError,
    SpaceTxnReceipt, StagedOp, bind_candidate, incoming_candidate,
};
use rspace_plus_plus::rspace::trace::event::{COMM, Consume, Event, IOEvent, Produce};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, Deserialize, Eq, Hash, Ord, PartialEq, PartialOrd, Serialize)]
pub enum Pat {
    #[default]
    Any,
    Exact(String),
}

pub struct PatMatch;

impl Match<Pat, String, String> for PatMatch {
    fn get(&self, pattern: &Pat, datum: &String) -> Option<String> {
        match pattern {
            Pat::Any => Some(datum.clone()),
            Pat::Exact(expected) => (expected == datum).then(|| datum.clone()),
        }
    }

    fn pattern_size(&self, _pattern: &Pat) -> usize { 1 }

    fn data_size(&self, datum: &String) -> usize { datum.len() }
}

pub type Space = RSpace<String, Pat, String, String>;
pub type Replay = ReplayRSpace<String, Pat, String, String>;
pub type Reporting = ReportingRspace<String, Pat, String, String>;
pub type Handle = SpaceStoreHandle<String, Pat, String, String>;
pub type Txn = BoxedSpaceTxn<String, Pat, String, String>;
pub type Receipt = SpaceTxnReceipt<String, Pat, String, String>;
pub type Candidate = ConsumeCandidate<String, String>;
pub type Commits = Vec<Result<Receipt, SpaceTxnError>>;
/// Data, continuations and joins as bytes, in request order.
pub type ChannelView = (Vec<Vec<Vec<u8>>>, Vec<Vec<Vec<u8>>>, Vec<Vec<Vec<String>>>);
/// Recorded bindings: (IO event bytes, sorted (COMM bytes, multiplicity)).
pub type Bindings = Vec<(Vec<u8>, Vec<(Vec<u8>, usize)>)>;

/// Every channel the tests use; transactions lock all of them.
pub const UNIVERSE: [&str; 6] = ["a", "b", "c", "d", "v1", "v2"];

pub fn universe() -> Vec<String> { UNIVERSE.iter().map(|channel| channel.to_string()).collect() }

pub fn s(value: &str) -> String { value.to_string() }

pub fn names(values: &[&str]) -> Vec<String> {
    values.iter().map(|value| value.to_string()).collect()
}

/// The entries of a list that the staged view shares with the store
/// (decision 163), as owned values.
pub fn owned<T: Clone>(shared: &[Arc<T>]) -> Vec<T> {
    shared.iter().map(|entry| (**entry).clone()).collect()
}

/// The channels of `values` in canonical order: sorted (non-decreasing) by
/// `stable_hash_provider::hash`, so a repeated channel stays repeated. In the
/// test universe that order is `b < d < c < a < v1 < v2`.
pub fn canonical(values: &[&str]) -> Vec<String> {
    let mut channels = names(values);
    channels.sort_by_key(hash);
    channels
}

/// The canonical-order rejection of a group, computed here independently of
/// the substrate (FR-1'): a group that is not sorted (non-decreasing) by
/// channel hash. A sorted group may repeat a channel.
pub fn group_rejection(channels: &[String]) -> Option<SpaceTxnError> {
    let keys: Vec<Blake2b256Hash> = channels.iter().map(hash).collect();
    match keys.windows(2).all(|pair| pair[0] <= pair[1]) {
        true => None,
        false => Some(SpaceTxnError::NonCanonicalChannelOrder),
    }
}

pub async fn play_space() -> Space {
    let mut stores = InMemoryStoreManager::new();
    let store = stores
        .r_space_stores()
        .await
        .expect("create the in-memory RSpace stores");
    RSpace::create(store, Arc::new(Box::new(PatMatch))).expect("create the RSpace")
}

/// A play space and a replay space over one history repository.
pub async fn play_and_replay() -> (Space, Replay) {
    let mut stores = InMemoryStoreManager::new();
    let store = stores
        .r_space_stores()
        .await
        .expect("create the in-memory RSpace stores");
    RSpace::create_with_replay(store, Arc::new(Box::new(PatMatch)))
        .expect("create the play and replay spaces")
}

/// A replay space over `play`'s history, with its own hot store.
pub fn replay_over(play: &Space) -> Replay {
    let history = play.get_history_repository();
    let reader = history
        .get_history_reader(&history.root())
        .expect("read the history root");
    let store = HotStoreInstances::create_from_hr(reader.base());
    ReplayRSpace::apply(history, Arc::new(store), Arc::new(Box::new(PatMatch)))
}

/// A reporting space over `play`'s history, with its own hot store.
pub fn reporting_over(play: &Space) -> Reporting {
    let history = play.get_history_repository();
    let reader = history
        .get_history_reader(&history.root())
        .expect("read the history root");
    let store = HotStoreInstances::create_from_hr(reader.base());
    ReportingRspace::apply(history, Arc::new(store), Arc::new(Box::new(PatMatch)))
}

/// A host-level operation over the test universe.
#[derive(Clone, Debug)]
pub enum Op {
    Produce {
        channel: String,
        data: String,
        persist: bool,
    },
    Consume {
        channels: Vec<String>,
        patterns: Vec<Pat>,
        continuation: String,
        persist: bool,
        peek: bool,
    },
}

impl Op {
    pub fn produce(channel: &str, data: &str, persist: bool) -> Op {
        Op::Produce {
            channel: s(channel),
            data: s(data),
            persist,
        }
    }

    pub fn consume(channels: &[&str], patterns: Vec<Pat>, continuation: &str, persist: bool) -> Op {
        Op::Consume {
            channels: names(channels),
            patterns,
            continuation: s(continuation),
            persist,
            peek: false,
        }
    }

    pub fn peek(channels: &[&str], patterns: Vec<Pat>, continuation: &str) -> Op {
        Op::Consume {
            channels: names(channels),
            patterns,
            continuation: s(continuation),
            persist: false,
            peek: true,
        }
    }

    pub fn peeks(&self) -> BTreeSet<i32> {
        match self {
            Op::Consume {
                channels,
                peek: true,
                ..
            } => (0..channels.len() as i32).collect(),
            _ => BTreeSet::new(),
        }
    }

    pub fn is_peek(&self) -> bool { matches!(self, Op::Consume { peek: true, .. }) }

    /// The error with which the substrate must reject this operation: a
    /// consume on a group that is not sorted (a permutation, or a repeat out
    /// of order).
    pub fn rejection(&self) -> Option<SpaceTxnError> {
        match self {
            Op::Consume { channels, .. } => group_rejection(channels),
            Op::Produce { .. } => None,
        }
    }

    /// The operation staged as a park (the outcome of a rejected group).
    pub fn park(&self) -> Planned {
        match self {
            Op::Consume {
                channels,
                patterns,
                continuation,
                persist,
                ..
            } => Planned::Consume {
                channels: channels.clone(),
                patterns: patterns.clone(),
                continuation: continuation.clone(),
                persist: *persist,
                peeks: self.peeks(),
                outcome: ConsumeOutcome::Park,
            },
            Op::Produce {
                channel,
                data,
                persist,
            } => Planned::Produce {
                channel: channel.clone(),
                data: data.clone(),
                persist: *persist,
                outcome: ProduceOutcome::Store,
            },
        }
    }
}

/// Outcome of a host operation.
#[derive(Clone, Debug)]
pub enum HostOutcome {
    Produced(MaybeProduceResult<String, Pat, String, String>),
    Consumed(MaybeConsumeResult<String, Pat, String, String>),
}

pub async fn run_host<S: ISpace<String, Pat, String, String>>(
    space: &S,
    op: &Op,
) -> Result<HostOutcome, RSpaceError> {
    match op {
        Op::Produce {
            channel,
            data,
            persist,
        } => space
            .produce(channel.clone(), data.clone(), *persist)
            .await
            .map(HostOutcome::Produced),
        Op::Consume {
            channels,
            patterns,
            continuation,
            persist,
            ..
        } => space
            .consume(channels.clone(), patterns.clone(), continuation.clone(), *persist, op.peeks())
            .await
            .map(HostOutcome::Consumed),
    }
}

/// A space operation with its outcome decided; clonable so one plan can
/// run in play, replay and reporting.
#[derive(Clone, Debug)]
pub enum Planned {
    Produce {
        channel: String,
        data: String,
        persist: bool,
        outcome: ProduceOutcome<String, Pat, String, String>,
    },
    Consume {
        channels: Vec<String>,
        patterns: Vec<Pat>,
        continuation: String,
        persist: bool,
        peeks: BTreeSet<i32>,
        outcome: ConsumeOutcome<String, String>,
    },
    /// An operation that the substrate must reject with `error`; staging it
    /// has no effect.
    Rejected {
        plan: Box<Planned>,
        error: SpaceTxnError,
    },
}

impl Planned {
    pub fn stage(&self, txn: &mut Txn) -> Result<StagedOp, SpaceTxnError> {
        match self.clone() {
            Planned::Produce {
                channel,
                data,
                persist,
                outcome,
            } => txn.produce(SpaceProduce {
                channel,
                data,
                persist,
                outcome,
                own: false,
            }),
            Planned::Consume {
                channels,
                patterns,
                continuation,
                persist,
                peeks,
                outcome,
            } => txn.consume(SpaceConsume {
                channels,
                patterns,
                continuation,
                persist,
                peeks,
                outcome,
                own: false,
            }),
            Planned::Rejected { plan, .. } => plan.stage(txn),
        }
    }

    /// Added by rule R0 of the replay design: the source of the operation of
    /// the plan, or `None` for a plan that the substrate rejects.
    pub fn source(&self) -> Option<OpSource> {
        match self {
            Planned::Produce {
                channel,
                data,
                persist,
                ..
            } => Some(OpSource::Produce(Produce::create(channel, data, *persist))),
            Planned::Consume {
                channels,
                patterns,
                continuation,
                persist,
                ..
            } => {
                Some(OpSource::Consume(Consume::create(channels, patterns, continuation, *persist)))
            }
            Planned::Rejected { .. } => None,
        }
    }

    /// Stages the plan and checks the expected result: success, or the
    /// rejection a `Rejected` plan names.
    pub fn stage_expected(&self, txn: &mut Txn) -> Result<(), String> {
        match self {
            Planned::Rejected { plan, error } => match plan.stage(txn) {
                Err(actual) if actual == *error => Ok(()),
                other => Err(format!("expected {:?}, got {:?}", error, other)),
            },
            plan => plan
                .stage(txn)
                .map(|_| ())
                .map_err(|error| format!("stage {:?}: {:?}", plan, error)),
        }
    }

    pub fn is_rejected(&self) -> bool { matches!(self, Planned::Rejected { .. }) }

    pub fn is_fire(&self) -> bool {
        matches!(
            self,
            Planned::Produce {
                outcome: ProduceOutcome::Fire { .. },
                ..
            } | Planned::Consume {
                outcome: ConsumeOutcome::Fire { .. },
                ..
            }
        )
    }
}

/// The waiting continuation the host fired, rebuilt from its result.
pub fn fired_continuation(
    cont: &ContResult<String, Pat, String>,
) -> WaitingContinuation<Pat, String> {
    let peeks = match cont.peek {
        true => (0..cont.channels.len() as i32).collect(),
        false => BTreeSet::new(),
    };
    waiting_continuation(&cont.channels, &cont.patterns, &cont.continuation, cont.persistent, peeks)
}

/// Position of the result that binds the incoming datum of a produce: the
/// first result with the produced channel, value and persistence. A stored
/// record that equals the incoming datum has the same bytes and source, so
/// either one may take this position.
pub fn incoming_position(
    results: &[RSpaceResult<String, String>],
    channel: &String,
    data: &String,
    persist: bool,
) -> Option<usize> {
    results.iter().position(|result| {
        result.channel == *channel && result.removed_datum == *data && result.persistent == persist
    })
}

/// Candidates for the host's results, bound to the staged view of `txn`.
/// `incoming` is the produced record of a produce-triggered fire.
pub fn candidates_from_results(
    txn: &mut Txn,
    results: &[RSpaceResult<String, String>],
    incoming: Option<(&String, &String, bool)>,
) -> Vec<Candidate> {
    let incoming_at = incoming
        .and_then(|(channel, data, persist)| incoming_position(results, channel, data, persist));
    let mut claimed: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
    let mut candidates = Vec::with_capacity(results.len());
    for (index, result) in results.iter().enumerate() {
        if let (Some((channel, data, persist)), true) = (incoming, incoming_at == Some(index)) {
            candidates.push(incoming_candidate(
                result.channel.clone(),
                Produce::create(channel, data, persist),
                data.clone(),
                persist,
                result.matched_datum.clone(),
            ));
            continue;
        }
        let source = Produce::create(&result.channel, &result.removed_datum, result.persistent);
        let records = txn.data(&result.channel).expect("read the staged data");
        let claims = claimed.entry(result.channel.clone()).or_default();
        let position = records
            .iter()
            .enumerate()
            .position(|(index, record)| {
                record.a == *result.removed_datum &&
                    record.persist == result.persistent &&
                    record.source == source &&
                    (result.persistent || !claims.contains(&index))
            })
            .expect("the record the host matched is in the staged view");
        let stored = records[position].clone();
        if !result.persistent {
            claims.insert(position);
        }
        candidates.push(bind_candidate(
            result.channel.clone(),
            &stored,
            result.matched_datum.clone(),
            position as i32,
        ));
    }
    candidates
}

/// The space operation with the host's outcome, bound to `txn`'s staged view.
pub fn plan_from_host(txn: &mut Txn, op: &Op, outcome: &HostOutcome) -> Planned {
    match (op, outcome) {
        (
            Op::Produce {
                channel,
                data,
                persist,
            },
            HostOutcome::Produced(result),
        ) => {
            let outcome = match result {
                None => ProduceOutcome::Store,
                Some((cont, results, _)) => ProduceOutcome::Fire {
                    channels: cont.channels.clone(),
                    continuation: fired_continuation(cont),
                    data: candidates_from_results(txn, results, Some((channel, data, *persist))),
                },
            };
            Planned::Produce {
                channel: channel.clone(),
                data: data.clone(),
                persist: *persist,
                outcome,
            }
        }
        (
            Op::Consume {
                channels,
                patterns,
                continuation,
                persist,
                ..
            },
            HostOutcome::Consumed(result),
        ) => {
            let outcome = match result {
                None => ConsumeOutcome::Park,
                Some((_, results)) => ConsumeOutcome::Fire {
                    data: candidates_from_results(txn, results, None),
                },
            };
            Planned::Consume {
                channels: channels.clone(),
                patterns: patterns.clone(),
                continuation: continuation.clone(),
                persist: *persist,
                peeks: op.peeks(),
                outcome,
            }
        }
        _ => panic!("the host outcome does not belong to the operation"),
    }
}

/// The most host operations that one operation may start: itself and its
/// re-produces. A re-produce follows a peek fire. That fire is the operation
/// itself (a consume) or removes a non-persistent peek waiter (a produce),
/// and it binds at most three records (two channels, one of them repeated).
/// A run of the generated groups has at most 32 operations, so at most 32
/// parked peek waiters, and one operation starts at most
/// 1 + 3 * (1 + 32) = 100 host operations, below this bound.
pub const REPRODUCE_ROUNDS: usize = 128;

/// HEAD's peek path after `op` ran with `outcome` (reduce.rs
/// `continue_produce_process` and `continue_consume_process`, which call
/// `produce_peeks`, reduce.rs:1149-1170). The host COMM of a peek fire
/// removed every bound non-persistent record, and the reducer produces each
/// non-persistent result again, in result order, with the removed data and
/// `persist = false`. Returns these re-produces. The host runs each one as
/// the reducer does. The space agent stages each one as a next produce of
/// the transaction, with the same identity: the re-store of a removed record
/// (decision 45, Rule E) or the re-offer of a non-persistent incoming datum
/// (FR-10, decision 30). The guided agent stages the host's outcome of each
/// re-produce: a store, or a fire when the re-produce completes a match. A
/// persistent result is not produced again: the fire does not remove a
/// persistent record, and the persistent-send loop produces a persistent
/// incoming datum again, as after every persistent fire, which no oracle of
/// these tests models.
pub fn head_peek_path(op: &Op, outcome: &HostOutcome) -> Vec<Op> {
    let results = match (op, outcome) {
        (Op::Produce { .. }, HostOutcome::Produced(Some((cont, results, _)))) if cont.peek => {
            results
        }
        (Op::Consume { .. }, HostOutcome::Consumed(Some((cont, results)))) if cont.peek => results,
        _ => return Vec::new(),
    };
    results
        .iter()
        .filter(|result| !result.persistent)
        .map(|result| Op::produce(&result.channel, &result.removed_datum, false))
        .collect()
}

/// The records of each channel that a fire of `op` can bind, read from the
/// store of `host`. These are the channels of a consume, or the channels of
/// each join group on the channel of a produce.
fn records_in_reach(host: &Space, op: &Op) -> BTreeMap<String, Vec<Datum<String>>> {
    let store = host.get_store();
    let channels: BTreeSet<String> = match op {
        Op::Produce { channel, .. } => store.get_joins(channel).into_iter().flatten().collect(),
        Op::Consume { channels, .. } => channels.iter().cloned().collect(),
    };
    channels
        .into_iter()
        .map(|channel| {
            let records = store.get_data(&channel);
            (channel, records)
        })
        .collect()
}

/// Added by decision D30: makes each channel of `host` on which the fire of
/// `op` binds two non-persistent stored records hold its records of `before`
/// without the bound records. The `ca-canary` host removes the bound records
/// lowest index first (`store_persistent_data` for a consume,
/// `remove_matched_datum_and_join` for a produce). Each removal shifts the
/// later records of the channel. So the second removal on one channel names a
/// shifted index. It removes another record, or it fails and keeps a bound
/// record. The step logs no event, and it does not change a channel with one
/// bound record. A root sorts the records of each channel, so the order of the
/// kept records does not change it.
fn remove_bound_records(
    host: &Space,
    op: &Op,
    outcome: &HostOutcome,
    before: &BTreeMap<String, Vec<Datum<String>>>,
) {
    let (results, incoming) = match (op, outcome) {
        (
            Op::Produce {
                channel,
                data,
                persist,
            },
            HostOutcome::Produced(Some((_, results, _))),
        ) => (results, incoming_position(results, channel, data, *persist)),
        (Op::Consume { .. }, HostOutcome::Consumed(Some((_, results)))) => (results, None),
        _ => return,
    };
    let mut bound: BTreeMap<&String, Vec<&String>> = BTreeMap::new();
    for (index, result) in results.iter().enumerate() {
        if incoming != Some(index) && !result.persistent {
            bound
                .entry(&result.channel)
                .or_default()
                .push(&result.removed_datum);
        }
    }
    let store = host.get_store();
    for (channel, values) in bound.into_iter().filter(|(_, values)| values.len() > 1) {
        let mut kept = before
            .get(channel)
            .cloned()
            .expect("the records of a channel that the fire binds");
        for value in values {
            let at = kept
                .iter()
                .position(|record| !record.persist && record.a == *value)
                .expect("the fire binds a stored record");
            kept.remove(at);
        }
        for _ in 0..store.get_data(channel).len() {
            store
                .remove_datum(channel, 0)
                .expect("remove a record of the host");
        }
        for record in kept.into_iter().rev() {
            store.put_datum(channel, record);
        }
    }
}

/// Runs `op` on `host` and stages the same outcome in `txn`, then follows
/// HEAD's peek path: each re-produce runs on the host and is staged with the
/// host's outcome as a next produce of `txn`. The re-produces of an
/// operation come right after it, in result order, each one followed by its
/// own peek path (depth first). After each host operation, the oracle removes
/// the records that its fire binds ([`remove_bound_records`], decision D30).
pub async fn guide_op(host: &Space, txn: &mut Txn, op: &Op, planned: &mut Vec<Planned>) {
    let mut pending = Vec::with_capacity(REPRODUCE_ROUNDS);
    pending.push(op.clone());
    let mut rounds = 0usize;
    while let Some(op) = pending.pop() {
        rounds += 1;
        assert!(rounds <= REPRODUCE_ROUNDS, "the re-produces of one operation do not end");
        let before = records_in_reach(host, &op);
        let outcome = run_host(host, &op).await.expect("run the host operation");
        remove_bound_records(host, &op, &outcome, &before);
        let plan = plan_from_host(txn, &op, &outcome);
        plan.stage(txn).expect("stage the planned operation");
        planned.push(plan);
        pending.extend(head_peek_path(&op, &outcome).into_iter().rev());
    }
}

/// Runs `groups` on `host` one host operation at a time and on `txn_space`
/// as one transaction per group, staged from the host outcomes. A peek fire
/// follows HEAD's peek path (`head_peek_path`), so a group's plans include
/// the re-produces: the re-stores and the re-offers. Returns the plans and
/// each group's commit result.
pub async fn run_guided(
    host: &Space,
    txn_space: &Space,
    groups: &[Vec<Op>],
) -> (Vec<Vec<Planned>>, Commits) {
    let handle = SpaceStoreHandle::new(txn_space.clone());
    let lock_keys = universe();
    let mut plans = Vec::with_capacity(groups.len());
    let mut receipts = Vec::with_capacity(groups.len());
    for group in groups {
        let mut txn = handle.begin(&lock_keys).await.expect("begin a transaction");
        let mut planned = Vec::with_capacity(group.len());
        for op in group {
            if let Some(error) = op.rejection() {
                let plan = Planned::Rejected {
                    plan: Box::new(op.park()),
                    error,
                };
                plan.stage_expected(&mut txn)
                    .expect("the substrate rejects the operation");
                planned.push(plan);
                continue;
            }
            guide_op(host, &mut txn, op, &mut planned).await;
        }
        receipts.push(txn.commit().await);
        plans.push(planned);
    }
    (plans, receipts)
}

/// Plans `groups` on scratch spaces from the empty state.
pub async fn plan_groups(groups: &[Vec<Op>]) -> Vec<Vec<Planned>> {
    let host = play_space().await;
    let txn_space = play_space().await;
    run_guided(&host, &txn_space, groups).await.0
}

/// Runs planned transactions through `handle`. Each group is one job. In
/// rigged replay the job runs CHECK-READY before it stages.
pub async fn run_plans(handle: &Handle, groups: &[Vec<Planned>]) -> Commits {
    let lock_keys = universe();
    let mut receipts = Vec::with_capacity(groups.len());
    for group in groups {
        let mut txn = handle.begin(&lock_keys).await.expect("begin a transaction");
        ready_group(&mut txn, group).expect("the job is ready");
        for plan in group {
            plan.stage_expected(&mut txn)
                .expect("stage the planned operation");
        }
        receipts.push(txn.commit().await);
    }
    receipts
}

/// Runs planned transactions through `handle` until the first failure, as a
/// deploy ends at its first error. Each group is one job with the charges of
/// `charges`. A `Rejected` plan must fail with its error, which has no effect.
///
/// Added by R.10 of the replay design: the job charges the issue of its first
/// operation before its transaction (step 1 of R.4). So a refused first charge
/// ends the run before the job begins. In rigged replay the job then runs
/// CHECK-READY. A job that is not ready parks its ticket and ends the run.
/// After a staging error the job commits its staged operations and raises the
/// error (ruling B9). An error of that commit comes first.
pub async fn run_until_failure(
    handle: &Handle,
    groups: &[Vec<Planned>],
    charges: &Charges,
) -> Commits {
    let lock_keys = universe();
    let mut commits = Vec::with_capacity(groups.len());
    for group in groups {
        let charged_first = own_source(group).is_some();
        let first = match charged_first {
            true => charges.charge(ChargeKind::Issue, 0),
            false => Ok(()),
        };
        if let Err(error) = first {
            commits.push(Err(error));
            break;
        }
        let mut txn = handle.begin(&lock_keys).await.expect("begin a transaction");
        txn.set_charges(charges.boxed(charged_first));
        if let Err(error) = ready_group(&mut txn, group) {
            drop(txn);
            if let SpaceTxnError::NotReady(ticket) = &error {
                handle
                    .park(ticket.clone(), Box::new(|| ()))
                    .expect("park a job that is not ready");
            }
            commits.push(Err(error));
            break;
        }
        let mut staged = Ok(());
        for plan in group {
            staged = match plan.is_rejected() {
                true => {
                    plan.stage_expected(&mut txn)
                        .expect("the substrate rejects the operation");
                    Ok(())
                }
                false => plan.stage(&mut txn).map(|_| ()),
            };
            if staged.is_err() {
                break;
            }
        }
        let commit = match staged {
            Ok(()) => txn.commit().await,
            Err(error) => match txn.commit().await {
                Ok(_) => Err(error),
                Err(commit_error) => Err(commit_error),
            },
        };
        let failed = commit.is_err();
        commits.push(commit);
        if failed {
            break;
        }
    }
    commits
}

/// Runs `ops` as host operations.
pub async fn run_host_ops<S: ISpace<String, Pat, String, String>>(space: &S, ops: &[Op]) {
    for op in ops {
        run_host(space, op).await.expect("run the host operation");
    }
}

/// The maximum number of fresh host replay spaces in [`paired_host_replay`].
/// For a consume with two recorded COMMs, a draw tries them in the order of the
/// log with a chance of one half, and that order pairs both. The draws are
/// independent.
pub const HOST_REPLAY_DRAWS: usize = 1024;

/// Replays `ops` from `start` with the recorded `log` on fresh spaces from
/// `fresh`, and returns the first space that pairs every recorded COMM.
/// Decision 89 adds it for DR-129.
///
/// Legacy host replay tries the recorded COMMs of one consume in the iteration
/// order of a hash map (`MultisetMultiMap`). A COMM that binds a persistent
/// record can pair at any time (`was_repeated_enough_times`). A consume can
/// fire twice in a log of random host play: first on a non-persistent record,
/// and later on a persistent twin. Then the later COMM can pair first, and the
/// produce counter of the earlier COMM is stale when the consume comes again.
/// That COMM stays unpaired. Each fresh space has a new hash order. A draw that
/// fails keeps its error for the report of the last draw.
pub async fn paired_host_replay<S, F>(
    fresh: F,
    start: &Blake2b256Hash,
    log: &[Event],
    ops: &[Op],
) -> Result<S, String>
where
    S: ISpace<String, Pat, String, String>,
    F: Fn() -> S,
{
    let mut last = String::new();
    for _ in 0..HOST_REPLAY_DRAWS {
        let space = fresh();
        space
            .rig_and_reset(start.clone(), log.to_vec())
            .await
            .expect("rig a host replay space");
        let ran: Result<(), RSpaceError> = async {
            for op in ops {
                run_host(&space, op).await?;
            }
            Ok(())
        }
        .await;
        match ran {
            Ok(()) => match space.check_replay_data().await {
                Ok(()) => return Ok(space),
                Err(error) => last = format!("{error:?}"),
            },
            Err(error) => last = format!("{error:?}"),
        }
    }
    Err(format!(
        "no host replay of {HOST_REPLAY_DRAWS} draws pairs every recorded COMM; last: {last}"
    ))
}

/// The host-executable operations of `groups`: every operation the
/// substrate does not reject, in order.
pub fn flatten(groups: &[Vec<Op>]) -> Vec<Op> {
    groups
        .iter()
        .flatten()
        .filter(|op| op.rejection().is_none())
        .cloned()
        .collect()
}

/// Events as tagged bincode bytes (`Event` itself is not serializable).
pub fn event_bytes(log: &[Event]) -> Vec<Vec<u8>> {
    log.iter()
        .map(|event| match event {
            Event::IoEvent(io_event) => {
                let mut bytes = vec![0u8];
                bytes.extend(bincode::serialize(io_event).expect("serialize an IO event"));
                bytes
            }
            Event::Comm(comm) => {
                let mut bytes = vec![1u8];
                bytes.extend(comm_bytes_of(comm));
                bytes
            }
        })
        .collect()
}

pub fn comms_of(log: &[Event]) -> Vec<COMM> {
    log.iter()
        .filter_map(|event| match event {
            Event::Comm(comm) => Some(comm.clone()),
            Event::IoEvent(_) => None,
        })
        .collect()
}

/// Non-empty hot-store entries, records as bincode bytes in list order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogicalState {
    pub data: BTreeMap<String, Vec<Vec<u8>>>,
    pub continuations: BTreeMap<Vec<String>, Vec<Vec<u8>>>,
    pub joins: BTreeMap<String, Vec<Vec<String>>>,
}

impl LogicalState {
    /// The same state with every list sorted: the view of headline H2
    /// (`EventCorrelation.v`), where the lists of a channel or a group agree
    /// up to permutation. Since DR-129 the host picks at random among
    /// candidates, so it can take another copy of a byte-identical record
    /// than the plan, which takes the first copy (decision 89). The
    /// `ca-canary` hot store keeps byte-identical continuations
    /// (`put_continuation` does not remove duplicates). So a fire can also
    /// take another copy of a continuation.
    pub fn sorted(&self) -> LogicalState {
        let mut sorted = self.clone();
        sorted.data.values_mut().for_each(|records| records.sort());
        sorted
            .continuations
            .values_mut()
            .for_each(|records| records.sort());
        sorted.joins.values_mut().for_each(|groups| groups.sort());
        sorted
    }
}

pub fn store_state(store: &dyn HotStore<String, Pat, String, String>) -> LogicalState {
    let snapshot = store.snapshot();
    LogicalState {
        data: snapshot
            .data_flat()
            .into_iter()
            .filter(|(_, records)| !records.is_empty())
            .map(|(channel, records)| {
                let bytes = records
                    .iter()
                    .map(|record| bincode::serialize(record).expect("serialize a datum"))
                    .collect();
                (channel, bytes)
            })
            .collect(),
        continuations: snapshot
            .continuations_flat()
            .into_iter()
            .filter(|(_, waiting)| !waiting.is_empty())
            .map(|(group, waiting)| {
                let bytes = waiting
                    .iter()
                    .map(|wk| bincode::serialize(wk).expect("serialize a continuation"))
                    .collect();
                (group, bytes)
            })
            .collect(),
        joins: snapshot
            .joins_flat()
            .into_iter()
            .filter(|(_, groups)| !groups.is_empty())
            .collect(),
    }
}

pub fn logical_state(space: &Space) -> LogicalState { store_state(&**space.get_store()) }

pub fn replay_state(space: &Replay) -> LogicalState { store_state(&**space.get_store()) }

/// The contents of `channels` and `groups` through the `ISpace` getters.
pub async fn channel_view<S: ISpace<String, Pat, String, String>>(
    space: &S,
    channels: &[String],
    groups: &[Vec<String>],
) -> ChannelView {
    let mut data = Vec::with_capacity(channels.len());
    let mut joins = Vec::with_capacity(channels.len());
    for channel in channels {
        data.push(
            space
                .get_data(channel)
                .await
                .iter()
                .map(|record| bincode::serialize(record).expect("serialize a datum"))
                .collect(),
        );
        joins.push(space.get_joins(channel.clone()).await);
    }
    let mut continuations = Vec::with_capacity(groups.len());
    for group in groups {
        continuations.push(
            space
                .get_waiting_continuations(group.clone())
                .await
                .iter()
                .map(|wk| bincode::serialize(wk).expect("serialize a continuation"))
                .collect(),
        );
    }
    (data, continuations, joins)
}

/// Every join group of the universe in the given spaces, plus the singletons.
pub async fn groups_of(spaces: &[&Space]) -> Vec<Vec<String>> {
    let mut groups: BTreeSet<Vec<String>> = universe().into_iter().map(|c| vec![c]).collect();
    for space in spaces {
        for channel in universe() {
            groups.extend(space.get_joins(channel).await);
        }
    }
    groups.into_iter().collect()
}

pub async fn checkpoint<S: ISpace<String, Pat, String, String>>(space: &S) -> Checkpoint {
    space
        .create_checkpoint()
        .await
        .expect("create a checkpoint")
}

/// Rigs `replay` with the bindings of `log` and resets it to `start`.
pub async fn rig(replay: &Replay, start: &Blake2b256Hash, log: &[Event]) {
    replay
        .rig_and_reset(start.clone(), log.to_vec())
        .await
        .expect("rig the replay space");
}

/// The recorded bindings of a replay space, sorted.
pub fn replay_bindings(replay: &Replay) -> Bindings {
    let replay_data = replay.replay_data.lock().expect("replay data lock");
    let mut bindings: Bindings = replay_data
        .map
        .iter()
        .map(|entry| {
            let mut comms: Vec<(Vec<u8>, usize)> = entry
                .value()
                .iter()
                .map(|(comm, count)| (comm_bytes_of(comm), *count))
                .collect();
            comms.sort();
            (bincode::serialize(entry.key()).expect("serialize an IO event"), comms)
        })
        .collect();
    bindings.sort();
    bindings
}

pub fn receipts_ok(receipts: Commits) -> Vec<Receipt> {
    receipts
        .into_iter()
        .map(|receipt| receipt.expect("commit the transaction"))
        .collect()
}

/// Every continuation key of the hot store, including the keys whose list
/// is empty (a read leaves such an entry).
pub fn continuation_keys(
    store: &dyn HotStore<String, Pat, String, String>,
) -> BTreeSet<Vec<String>> {
    store.snapshot().continuations_flat().into_keys().collect()
}

/// `log` without any IO event equal to `removed`.
pub fn without_event(log: &[Event], removed: &IOEvent) -> Vec<Event> {
    log.iter()
        .filter(|event| !matches!(event, Event::IoEvent(io_event) if io_event == removed))
        .cloned()
        .collect()
}

/// The message of a caught panic.
pub fn panic_text(payload: Box<dyn std::any::Any + Send>) -> String {
    match payload.downcast::<String>() {
        Ok(text) => *text,
        Err(payload) => match payload.downcast::<&'static str>() {
            Ok(text) => text.to_string(),
            Err(_) => "<a panic without a message>".to_string(),
        },
    }
}

/// The bincode bytes of a COMM. `COMM` is not serializable on `ca-canary`, so
/// the bytes come from its parts.
pub fn comm_bytes_of(comm: &COMM) -> Vec<u8> {
    bincode::serialize(&(&comm.consume, &comm.produces, &comm.peeks, &comm.times_repeated))
        .expect("serialize a COMM")
}

/// A waiting continuation as the host stores it, with the pattern sizes of
/// `PatMatch` and no guard size.
pub fn waiting_continuation(
    channels: &Vec<String>,
    patterns: &Vec<Pat>,
    continuation: &String,
    persist: bool,
    peeks: BTreeSet<i32>,
) -> WaitingContinuation<Pat, String> {
    let sizes: Vec<usize> = patterns
        .iter()
        .map(|pattern| PatMatch.pattern_size(pattern))
        .collect();
    WaitingContinuation::create(channels, patterns, continuation, persist, peeks, sizes, None)
}

/// Added by rules R0 to R2 of the replay design: the channel of the config
/// record of a test job. No test stores a record on it.
pub const CONFIG: &str = "cfg";

/// Added by rules R0 to R2 of the replay design: makes the job of `txn` ready
/// in rigged replay. The job declares its own first operation `own` and runs
/// CHECK-READY. Play needs neither step.
pub fn ready_own(txn: &mut Txn, own: OpSource) -> Result<(), SpaceTxnError> {
    match txn.mode() {
        SpaceMode::Play => Ok(()),
        SpaceMode::Replay | SpaceMode::Reporting => {
            txn.declare_own(own, &s(CONFIG))?;
            txn.check_ready(None)
        }
    }
}

/// Added by rule R0 of the replay design: the source of the first plan of
/// `group` that the substrate stages.
pub fn own_source(group: &[Planned]) -> Option<OpSource> { group.iter().find_map(Planned::source) }

/// Added by rules R0 to R2 of the replay design: makes the job of `group`
/// ready in rigged replay (see [`ready_own`]). A group that stages nothing
/// needs no step.
pub fn ready_group(txn: &mut Txn, group: &[Planned]) -> Result<(), SpaceTxnError> {
    match own_source(group) {
        Some(own) => ready_own(txn, own),
        None => Ok(()),
    }
}

/// Added by R.10 of the replay design: the kind of a charge call. The commit
/// calls `issue` before an operation logs its event, and `result` after the
/// operation applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChargeKind {
    Issue,
    Result,
}

/// Added by R.10 of the replay design: one charge call, with the index of its
/// staged operation and the operation order that the call reads.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Charge {
    pub kind: ChargeKind,
    pub index: usize,
    pub order: Option<OperationOrder>,
}

#[derive(Default)]
struct ChargeBook {
    records: Vec<Charge>,
    refused: Option<usize>,
}

/// Added by R.10 of the replay design: a shared book of the charge calls of a
/// run. It keeps each call in order. A book that refuses the position `n`
/// refuses the call at that position with `OutOfPhlogistons`, as a meter
/// without phlo does. The transactions of a pricing book pay for their
/// searches (decision D29).
#[derive(Clone, Default)]
pub struct Charges {
    book: Arc<Mutex<ChargeBook>>,
    prices_searches: bool,
}

impl Charges {
    /// A book that refuses no call.
    pub fn recording() -> Self { Self::default() }

    /// A book that refuses no call, for transactions that pay for their
    /// searches. Their commits compute the search works of play.
    pub fn pricing() -> Self {
        Self {
            prices_searches: true,
            ..Self::default()
        }
    }

    /// A book that refuses its call at the position `n`.
    pub fn refusing(n: usize) -> Self {
        Self {
            book: Arc::new(Mutex::new(ChargeBook {
                records: Vec::new(),
                refused: Some(n),
            })),
            prices_searches: false,
        }
    }

    /// The calls of the book, in call order.
    pub fn records(&self) -> Vec<Charge> {
        self.book.lock().expect("charge book lock").records.clone()
    }

    /// The operation orders of the issue calls, in call order.
    pub fn issue_orders(&self) -> Vec<Option<OperationOrder>> {
        self.records()
            .into_iter()
            .filter(|charge| charge.kind == ChargeKind::Issue)
            .map(|charge| charge.order)
            .collect()
    }

    /// Keeps one call, and refuses it at the refused position.
    pub fn charge(&self, kind: ChargeKind, index: usize) -> Result<(), SpaceTxnError> {
        let mut book = self.book.lock().expect("charge book lock");
        let position = book.records.len();
        book.records.push(Charge {
            kind,
            index,
            order: operation_context::current(),
        });
        match book.refused == Some(position) {
            true => Err(SpaceTxnError::Host(RSpaceError::OutOfPhlogistons)),
            false => Ok(()),
        }
    }

    /// The charges of one transaction. When `charged_first` holds, the job
    /// charged the issue of its first operation before its transaction. So the
    /// commit skips that issue.
    pub fn boxed(
        &self,
        charged_first: bool,
    ) -> Box<dyn SpaceOpCharges<String, Pat, String, String>> {
        Box::new(TxnCharges {
            charges: self.clone(),
            charged_first,
        })
    }
}

struct TxnCharges {
    charges: Charges,
    charged_first: bool,
}

impl SpaceOpCharges<String, Pat, String, String> for TxnCharges {
    fn issue(
        &mut self,
        index: usize,
        _op: SpaceOpView<'_, String, Pat, String, String>,
    ) -> Result<(), SpaceTxnError> {
        match (self.charged_first, index) {
            (true, 0) => Ok(()),
            _ => self.charges.charge(ChargeKind::Issue, index),
        }
    }

    fn result(
        &mut self,
        index: usize,
        _op: SpaceOpView<'_, String, Pat, String, String>,
        _receipt: &SpaceOpReceipt<String, Pat, String, String>,
    ) -> Result<(), SpaceTxnError> {
        self.charges.charge(ChargeKind::Result, index)
    }

    fn prices_searches(&self) -> bool { self.charges.prices_searches }
}
