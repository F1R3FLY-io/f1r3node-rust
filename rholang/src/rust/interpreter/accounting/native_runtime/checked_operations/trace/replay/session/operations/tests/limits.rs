// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): the
// replay tests of a recorded evidence limit (recording-format design section 5, revision 1 and
// revision 2 Part 4, step5-design S5a rows), bound to lane K's model 6.1 (NativeAttemptReplay).
// Play and replay run the operations in orders that each test chooses.
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use futures::future::join_all;
use models::rhoapi::expr::ExprInstance;
use models::rhoapi::tagged_continuation::TaggedCont;
use models::rhoapi::{CostSignature, Expr, ParWithRandom};
use rspace_plus_plus::rspace::internal::Install;
use rspace_plus_plus::rspace::rspace_interface::{
    DeferredOperation, RSpaceOperationCompletion, RSpaceOperationSource,
};
use rspace_plus_plus::rspace::trace::event::{Event, IOEvent};
use shared::rust::u256::U256;

use super::*;
// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)): the
// owner-funded firing of the deferral rows.
use crate::rust::interpreter::accounting::authority::{
    cost_signature_to_sig, priced_cost_region, sig_to_cost_signature,
};
// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3, S4): the deferral
// rows and their runs.
use crate::rust::interpreter::accounting::byte_accounting::ByteCharge;
use crate::rust::interpreter::accounting::byte_accounting::{
    consume_introduction_identity, produce_introduction_identity,
};
use crate::rust::interpreter::accounting::firing::{self, FiringHolder, FiringPlan, FiringScope};
use crate::rust::interpreter::accounting::native_phlo_rules::{
    NativeAttemptStage, NativePhloRegionLimits,
};
// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Points 1 to 3):
// deferrals played and replayed as the reducer plays them, and the bytes of a precharge.
use crate::rust::interpreter::accounting::native_runtime::evidence::{
    deferred_completion_use, link_bytes,
};
use crate::rust::interpreter::accounting::native_runtime::evidence::{recorded_use, start_use};
use crate::rust::interpreter::accounting::native_runtime::operation_sources::NativeOperationSource;
use crate::rust::interpreter::accounting::native_runtime::operations::locked_footprint;
use crate::rust::interpreter::accounting::native_runtime::{
    comm_source_bound, comm_source_use, deferred_start_digest, EvidenceUse, NativeBudgetRecording,
    NativeObservationLink, NativeOperationRecord, NativeRuntimeConfig, RecordedFiring,
    RefusedEvent,
};
use crate::rust::interpreter::accounting::owner_funding::{
    OwnerFundingBinding, OwnerPurse, OwnerPurseSet, OwnerTable, OwnerTableEntry,
};
use crate::rust::interpreter::accounting::{precharged, Sig};
use crate::rust::interpreter::execution_space::ExecutionSpace;
use crate::rust::interpreter::rho_runtime::RhoHistoryRepository;

const PHLO: u64 = u64::MAX;
const WEIGHTS: [u64; 4] = [0, 1, 1, 0];

type Session = NativeRuntimeReplaySession<Par, BindPattern, ListParWithRandom, TaggedContinuation>;
type Outcomes = Vec<(usize, Result<bool, RSpaceError>)>;

fn trace_limits() -> NativeOperationTraceLimits {
    NativeOperationTraceLimits {
        events: 100,
        source_entries: 1000,
        source_bytes: 1_000_000,
        telemetry_items: 100,
        telemetry_bytes: 100_000,
    }
}

fn limited(limits: EvidenceUse) -> NativeRuntimeConfig {
    config(PHLO, WEIGHTS).with_evidence_limits(limits)
}

fn with_regions(limits: EvidenceUse, regions: usize) -> NativeRuntimeConfig {
    let mut settings = config(PHLO, WEIGHTS);
    settings.limits.regions = NativePhloRegionLimits {
        regions,
        ..settings.limits.regions
    };
    settings.with_evidence_limits(limits)
}

fn name(text: &str) -> Par {
    models::rust::utils::new_gstring_par(text.to_owned(), Vec::new(), false)
}

fn datum(value: u8, owners: usize) -> ListParWithRandom {
    ListParWithRandom {
        pars: vec![Par {
            exprs: vec![Expr {
                expr_instance: Some(ExprInstance::GInt(i64::from(value))),
            }],
            ..Default::default()
        }],
        random_state: vec![value; 17],
        cost_authority: Some(authority(owners)),
        ..Default::default()
    }
}

#[derive(Clone)]
enum Op {
    Send {
        channel: Par,
        data: ListParWithRandom,
    },
    Receive {
        channels: Vec<Par>,
        patterns: Vec<BindPattern>,
        continuation: TaggedContinuation,
    },
}

fn send(channel: &str, value: u8) -> Op {
    Op::Send {
        channel: name(channel),
        data: datum(value, 1),
    }
}

fn receive(channels: &[&str]) -> Op {
    let mut names = Vec::with_capacity(channels.len());
    names.extend(channels.iter().map(|channel| name(channel)));
    let mut patterns = Vec::with_capacity(channels.len());
    patterns.extend(channels.iter().map(|_| BindPattern {
        patterns: vec![models::rust::utils::new_freevar_par(0, Vec::new())],
        free_count: 1,
        remainder: None,
    }));
    Op::Receive {
        channels: names,
        patterns,
        continuation: TaggedContinuation {
            cost_authority: Some(authority(1)),
            ..Default::default()
        },
    }
}

impl Op {
    fn produce(&self) -> Option<Produce> {
        match self {
            Op::Send { channel, data } => Some(Produce::create(channel, data, false)),
            Op::Receive { .. } => None,
        }
    }

    fn introduction(&self) -> ([u8; 32], AuthorityByteEventKind, CostAuthority) {
        match self {
            Op::Send { channel, data } => (
                produce_introduction_identity(&Produce::create(channel, data, false)),
                AuthorityByteEventKind::ProduceIntroduction,
                data.cost_authority
                    .clone()
                    .expect("a datum has its authority"),
            ),
            Op::Receive {
                channels,
                patterns,
                continuation,
            } => (
                consume_introduction_identity(&Consume::create(
                    channels,
                    patterns,
                    continuation,
                    false,
                )),
                AuthorityByteEventKind::ConsumeIntroduction,
                continuation
                    .cost_authority
                    .clone()
                    .expect("a continuation has its authority"),
            ),
        }
    }

    fn digest(&self) -> [u8; 32] {
        let hash = match self {
            Op::Send { channel, data } => Produce::create(channel, data, false).hash,
            Op::Receive {
                channels,
                patterns,
                continuation,
            } => Consume::create(channels, patterns, continuation, false).hash,
        };
        hash.0
            .as_slice()
            .try_into()
            .expect("a source hash has 32 bytes")
    }
}

fn register(budget: &RuntimeBudget, op: &Op, registered: &mut BTreeSet<[u8; 32]>) {
    let (identity, kind, authority) = op.introduction();
    if registered.insert(identity) {
        budget
            .register_introduction_authority(identity, kind, &authority)
            .expect("the introduction registers");
    }
}

fn refused() -> Result<bool, RSpaceError> { Err(RSpaceError::RecordingLimitExceeded) }

fn differs() -> Result<bool, RSpaceError> {
    Err(RSpaceError::InterpreterError(
        NativeReplayError::Limit.to_string(),
    ))
}

fn values(outcomes: &Outcomes) -> Vec<Result<bool, RSpaceError>> {
    let mut values = Vec::with_capacity(outcomes.len());
    values.extend(outcomes.iter().map(|(_, outcome)| outcome.clone()));
    values
}

struct Played {
    history: RhoHistoryRepository,
    recording: NativeBudgetRecording,
    rows: Arc<[NativeOperationRecord]>,
    log: Vec<Event>,
    outcomes: Outcomes,
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): plays the operations `ops`
/// in the order `order`, each under its own operation context.
async fn play(ops: &[Op], order: &[usize], settings: NativeRuntimeConfig) -> Played {
    let mut stores = InMemoryStoreManager::new();
    let (space, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("the stores open"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("the space opens");
    space
        .create_checkpoint()
        .await
        .expect("the empty state checkpoints");
    let history = space.get_history_repository();
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(settings)
        .expect("native execution starts");
    let _scope = budget.enter_comm_accounting_scope();
    space.set_accounting_observer(Some(test_accounting_observer(budget.clone())));
    let mut registered = BTreeSet::new();
    let mut outcomes = Vec::with_capacity(order.len());
    for (position, &index) in order.iter().enumerate() {
        let op = &ops[index];
        register(&budget, op, &mut registered);
        let context = OperationOrder {
            session: budget.deploy_id(),
            path: vec![(u64::try_from(position).expect("a small position"), 0)].into(),
        };
        let outcome = operation_context::scope(context, async {
            match op {
                Op::Send { channel, data } => space
                    .produce(channel.clone(), data.clone(), false)
                    .await
                    .map(|fired| fired.is_some()),
                Op::Receive {
                    channels,
                    patterns,
                    continuation,
                } => space
                    .consume(
                        channels.clone(),
                        patterns.clone(),
                        continuation.clone(),
                        false,
                        BTreeSet::new(),
                    )
                    .await
                    .map(|fired| fired.is_some()),
            }
        })
        .await;
        outcomes.push((index, outcome));
    }
    outcomes.sort_by_key(|(index, _)| *index);
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("the run records");
    let rows = budget
        .native_operation_recording()
        .expect("the journal is complete")
        .expect("the run journals");
    let log = space.create_soft_checkpoint().await.log;
    Played {
        history,
        recording,
        rows,
        log,
        outcomes,
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): checks the record and binds a
/// replay session under `settings`. An error is check 2.
fn bind(
    history: &RhoHistoryRepository,
    recording: &NativeBudgetRecording,
    rows: Arc<[NativeOperationRecord]>,
    log: Vec<Event>,
    settings: NativeRuntimeConfig,
) -> Result<(Arc<Session>, RuntimeBudget), RSpaceError> {
    let trace = with_contract(PHLO, WEIGHTS, |contract| {
        contract
            .check_operation_journal(recording.session, recording, rows, journal_limits())
            .expect("the journal checks")
    })
    .bind_trace(log.into(), trace_limits())
    .expect("the trace binds");
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(settings)
        .expect("native execution starts");
    let session = trace.into_runtime_session_with_logger(
        Arc::clone(history),
        Arc::new(Box::new(Matcher)),
        Vec::<(Vec<Par>, Install<BindPattern, TaggedContinuation>)>::new(),
        budget.clone(),
        None,
    )?;
    Ok((Arc::new(session), budget))
}

fn bind_played(played: &Played, settings: NativeRuntimeConfig) -> (Arc<Session>, RuntimeBudget) {
    bind(
        &played.history,
        &played.recording,
        Arc::clone(&played.rows),
        played.log.clone(),
        settings,
    )
    .expect("check 2 accepts the record")
}

async fn run(space: &ExecutionSpace, op: &Op) -> Result<bool, RSpaceError> {
    match op {
        Op::Send { channel, data } => space
            .produce(channel.clone(), data.clone(), false)
            .await
            .map(|fired| fired.is_some()),
        Op::Receive {
            channels,
            patterns,
            continuation,
        } => space
            .consume(
                channels.clone(),
                patterns.clone(),
                continuation.clone(),
                false,
                BTreeSet::new(),
            )
            .await
            .map(|fired| fired.is_some()),
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): replays `order` one operation
/// at a time. An operation that waited would time out, so each refusal of an unrecorded operation
/// is shown to come at once.
async fn replay_in_order(
    session: &Arc<Session>,
    budget: &RuntimeBudget,
    ops: &[Op],
    order: &[usize],
) -> Outcomes {
    let space = session.execution_space(budget.clone());
    let _scope = budget.enter_comm_accounting_scope();
    let mut registered = BTreeSet::new();
    let mut outcomes = Vec::with_capacity(order.len());
    for &index in order {
        register(budget, &ops[index], &mut registered);
        let outcome = tokio::time::timeout(Duration::from_secs(10), run(&space, &ops[index]))
            .await
            .expect("a replayed operation never waits on an unrecorded one");
        outcomes.push((index, outcome));
    }
    outcomes.sort_by_key(|(index, _)| *index);
    outcomes
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): replays `order` concurrently,
/// so a recorded operation waits for its predecessors.
async fn replay_concurrently(
    session: &Arc<Session>,
    budget: &RuntimeBudget,
    ops: &[Op],
    order: &[usize],
) -> Outcomes {
    let space = session.execution_space(budget.clone());
    let _scope = budget.enter_comm_accounting_scope();
    let mut registered = BTreeSet::new();
    for &index in order {
        register(budget, &ops[index], &mut registered);
    }
    let mut pending = Vec::with_capacity(order.len());
    pending.extend(order.iter().map(|&index| {
        let space = &space;
        async move { (index, run(space, &ops[index]).await) }
    }));
    let mut outcomes = tokio::time::timeout(Duration::from_secs(30), join_all(pending))
        .await
        .expect("the replay drains");
    outcomes.sort_by_key(|(index, _)| *index);
    outcomes
}

fn permutations(count: usize) -> Vec<Vec<usize>> {
    let mut all = Vec::with_capacity((1..=count).product());
    let mut current = Vec::with_capacity(count);
    current.extend(0..count);
    loop {
        all.push(current.clone());
        let Some(pivot) = (1..current.len())
            .rev()
            .find(|&i| current[i - 1] < current[i])
        else {
            break;
        };
        let pivot = pivot - 1;
        let successor = (pivot + 1..current.len())
            .rev()
            .find(|&j| current[j] > current[pivot])
            .expect("a larger element follows the pivot");
        current.swap(pivot, successor);
        current[pivot + 1..].reverse();
    }
    all
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a): a named event that a run without
/// owner funding reaches, with its operations, its play order, its limits, and the limits under
/// which the named event fits.
struct Scenario {
    ops: Vec<Op>,
    order: Vec<usize>,
    limits: EvidenceUse,
    fitting: EvidenceUse,
}

fn start_scenario() -> Scenario {
    Scenario {
        ops: vec![send("a", 1), receive(&["x", "y", "z"]), send("b", 2)],
        order: vec![0, 1, 2],
        limits: EvidenceUse {
            sources: 4,
            ..EvidenceUse::UNBOUNDED
        },
        fitting: EvidenceUse {
            sources: 8,
            ..EvidenceUse::UNBOUNDED
        },
    }
}

fn introduction_scenario() -> Scenario {
    Scenario {
        ops: vec![send("a", 1), send("b", 2)],
        order: vec![0, 1],
        limits: EvidenceUse {
            occurrences: 1,
            ..EvidenceUse::UNBOUNDED
        },
        fitting: EvidenceUse {
            occurrences: 2,
            ..EvidenceUse::UNBOUNDED
        },
    }
}

fn comm_attempt_scenario() -> Scenario {
    Scenario {
        ops: vec![send("a", 1), receive(&["a"])],
        order: vec![0, 1],
        limits: EvidenceUse {
            occurrences: 2,
            ..EvidenceUse::UNBOUNDED
        },
        fitting: EvidenceUse {
            occurrences: 3,
            ..EvidenceUse::UNBOUNDED
        },
    }
}

fn comm_source_scenario() -> Scenario {
    Scenario {
        ops: vec![receive(&["a"]), send("a", 1)],
        order: vec![0, 1],
        limits: EvidenceUse {
            sources: 8,
            ..EvidenceUse::UNBOUNDED
        },
        fitting: EvidenceUse {
            sources: 9,
            ..EvidenceUse::UNBOUNDED
        },
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// lane K 6.1 `HonestLimitAccepted` and `AcceptedStatesReachable`, and the control
/// `UnnamedRefusal` (Rocq `limit_check_picked_accepts_every_play`, `refusal_takes_over_source`):
/// replay reproduces a recorded limit of each kind that a run without owner funding reaches. In
/// the run with a named `Start`, replay meets an unrecorded start that would fit before the named
/// one; it is refused without a check (step5-design :2174).
#[tokio::test]
async fn replay_reproduces_a_recorded_limit() {
    let start = start_scenario();
    let played = play(&start.ops, &start.order, limited(start.limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Start {
            source: start.ops[1].digest()
        })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused(), refused()]);
    let fitting_unrecorded = EvidenceUse {
        sources: 1,
        ..EvidenceUse::default()
    };
    let (used, _) = recorded_use(&played.recording, &played.rows, None).expect("the record sums");
    assert!(used.admits(&fitting_unrecorded, &start.limits));
    let (session, budget) = bind_played(&played, limited(start.limits));
    let replayed = replay_in_order(&session, &budget, &start.ops, &[0, 2, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the honest Start limit is accepted");
    session
        .completed_evidence()
        .await
        .expect("the evidence of the honest run completes");

    let introduction = introduction_scenario();
    let played = play(
        &introduction.ops,
        &introduction.order,
        limited(introduction.limits),
    )
    .await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    assert!(played.rows[1].introduction.is_none());
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    let (session, budget) = bind_played(&played, limited(introduction.limits));
    let replayed = replay_in_order(&session, &budget, &introduction.ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the honest introduction limit is accepted");

    let comm = comm_attempt_scenario();
    let played = play(&comm.ops, &comm.order, limited(comm.limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::Comm,
        })
    );
    assert!(played.rows[1]
        .comm
        .as_ref()
        .is_some_and(|comm| comm.observation.is_none()));
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    let (session, budget) = bind_played(&played, limited(comm.limits));
    let replayed = replay_in_order(&session, &budget, &comm.ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the honest COMM attempt limit is accepted");

    let source = comm_source_scenario();
    let played = play(&source.ops, &source.order, limited(source.limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::CommSource { row: 1 })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    let (session, budget) = bind_played(&played, limited(source.limits));
    let replayed = replay_in_order(&session, &budget, &source.ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the honest COMM source limit is accepted");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// lane K 6.1 `ForgedLimitRejected` and the control `UncheckedLimit` (Rocq
/// `limit_check_picked_rejects_a_fitting_name`): a record whose named event fits is rejected, for
/// each kind of named event. The record is replayed under limits that admit its named event, as a
/// forged refusal would be.
#[tokio::test]
async fn replay_rejects_a_limit_whose_named_event_fits() {
    let start = start_scenario();
    let played = play(&start.ops, &start.order, limited(start.limits)).await;
    let (session, budget) = bind_played(&played, limited(start.fitting));
    let replayed = replay_in_order(&session, &budget, &start.ops, &[0, 1, 2]).await;
    assert_eq!(replayed, played.outcomes);
    assert_eq!(
        session.check_complete().await,
        Err(RSpaceError::InterpreterError(
            NativeReplayError::Limit.to_string()
        ))
    );
    assert!(session.completed_evidence().await.is_err());

    for scenario in [
        introduction_scenario(),
        comm_attempt_scenario(),
        comm_source_scenario(),
    ] {
        let played = play(&scenario.ops, &scenario.order, limited(scenario.limits)).await;
        let (session, budget) = bind_played(&played, limited(scenario.fitting));
        let replayed = replay_in_order(&session, &budget, &scenario.ops, &scenario.order).await;
        assert_eq!(values(&replayed), [Ok(false), differs()]);
        assert!(session.check_complete().await.is_err());
        assert!(session.completed_evidence().await.is_err());
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// lane K 6.1 `ForgedLimitRejected` and `EveryRunHasAnOutcome`: a named `Start` that no replayed
/// operation meets is rejected after the drain.
#[tokio::test]
async fn replay_rejects_a_limit_whose_named_event_never_occurs() {
    let start = start_scenario();
    let played = play(&start.ops, &start.order, limited(start.limits)).await;
    let mut recording = played.recording.clone();
    recording.limit = Some(RefusedEvent::Start { source: [0xA5; 32] });
    let (session, budget) = bind(
        &played.history,
        &recording,
        Arc::clone(&played.rows),
        played.log.clone(),
        limited(start.limits),
    )
    .expect("check 2 accepts the record");
    let replayed = replay_in_order(&session, &budget, &start.ops, &[0, 1, 2]).await;
    assert_eq!(replayed, played.outcomes);
    assert_eq!(
        session.check_complete().await,
        Err(RSpaceError::InterpreterError(
            NativeReplayError::Limit.to_string()
        ))
    );
    assert!(session.completed_evidence().await.is_err());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// step5-design :2174 (no `Stalled`): after a limit, an operation without a row is refused at
/// once, both when no row has its source and when every row with its source is taken. Each
/// replayed operation runs alone under a timeout, so a wait would fail the test.
#[tokio::test]
async fn replay_refuses_unrecorded_operations_without_waiting_after_a_limit() {
    let ops = [send("a", 1), send("a", 2), send("a", 1)];
    let limits = EvidenceUse {
        rows: 1,
        ..EvidenceUse::UNBOUNDED
    };
    let played = play(&ops, &[0, 1, 2], limited(limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Start {
            source: ops[1].digest()
        })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused(), refused()]);
    for order in [[0, 1, 2], [1, 0, 2], [0, 2, 1]] {
        let (session, budget) = bind_played(&played, limited(limits));
        let replayed = replay_in_order(&session, &budget, &ops, &order).await;
        assert_eq!(replayed, played.outcomes);
        session
            .check_complete()
            .await
            .expect("the unrecorded operations are refused, and the limit is accepted");
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// step5-design :2174 (`Source`, as today): without a recorded limit, an operation without a row
/// still fails, with `Source` when no row has its source and `Unavailable` when its rows are taken.
/// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended; after the operation without
/// a row, in both orders, the completion check and the completed evidence fail).
#[tokio::test]
async fn replay_without_a_limit_still_fails_an_unrecorded_source() {
    let ops = [send("a", 1), send("b", 2), send("a", 1)];
    let played = play(&ops[..1], &[0], limited(EvidenceUse::UNBOUNDED)).await;
    assert_eq!(played.recording.limit, None);
    let (session, budget) = bind_played(&played, limited(EvidenceUse::UNBOUNDED));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(values(&replayed), [
        Ok(false),
        Err(RSpaceError::InterpreterError(
            NativeReplayError::Source.to_string()
        )),
    ]);
    let source = session.check_complete().await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): the test keeps the
    // error of the completed evidence. It was:
    // let source_evidence_fails = session.completed_evidence().await.is_err();
    let source_evidence = session.completed_evidence().await.err();
    let (session, budget) = bind_played(&played, limited(EvidenceUse::UNBOUNDED));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 2]).await;
    assert_eq!(values(&replayed), [
        Ok(false),
        Err(RSpaceError::InterpreterError(
            NativeReplayError::Unavailable.to_string()
        )),
    ]);
    let taken = session.check_complete().await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): the completion check
    // and the completed evidence fail with `Unrecorded`. It was:
    // let taken_evidence_fails = session.completed_evidence().await.is_err();
    // assert!(
    //     matches!(&source, Err(RSpaceError::InterpreterError(_)))
    //         && matches!(&taken, Err(RSpaceError::InterpreterError(_))),
    //     "the completion check fails after an operation without a row: after `Source` {source:?}, \
    //      after `Unavailable` {taken:?}"
    // );
    // assert!(
    //     source_evidence_fails && taken_evidence_fails,
    //     "the completed evidence fails after an operation without a row: after `Source` \
    //      {source_evidence_fails}, after `Unavailable` {taken_evidence_fails}"
    // );
    let taken_evidence = session.completed_evidence().await.err();
    let unrecorded = || RSpaceError::InterpreterError(NativeReplayError::Unrecorded.to_string());
    assert_eq!(
        (source, taken),
        (Err(unrecorded()), Err(unrecorded())),
        "the completion check fails with `Unrecorded` after `Source` and after `Unavailable`"
    );
    assert_eq!(
        (source_evidence, taken_evidence),
        (Some(unrecorded()), Some(unrecorded())),
        "the completed evidence fails with `Unrecorded` after `Source` and after `Unavailable`"
    );
}

/// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended; without a recorded limit, a
/// live deferral that has no deferral row fails with `Deferral`, and then the completion check and
/// the completed evidence fail).
#[tokio::test]
async fn replay_without_a_limit_fails_completion_after_a_deferral_without_a_row() {
    let script = Script {
        before: &[],
        deferred: &[2],
        after: &[],
    };
    let observed = play_observed(script, limited(EvidenceUse::UNBOUNDED)).await;
    assert_eq!(observed.played.recording.limit, None);
    assert_eq!(observed.deferrals, vec![Ok(Some(2))]);
    let (session, budget) = bind_owned(
        &observed.played,
        limited(EvidenceUse::UNBOUNDED),
        &observed.binding,
    );
    let (outcomes, deferrals) = replay_observed(
        &session,
        &budget,
        Script {
            deferred: &[2, 3],
            ..script
        },
        observed.firing,
        LiveScopes {
            send: None,
            deferral: live_scope(observed.firing),
        },
    )
    .await;
    assert_eq!(values(&outcomes), values(&observed.played.outcomes));
    assert_eq!(deferrals, vec![
        Ok(Some(2)),
        Err(RSpaceError::InterpreterError(
            NativeReplayError::Deferral.to_string()
        )),
    ]);
    let completion = session.check_complete().await;
    // Changed by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended): the completion check
    // and the completed evidence fail with `Unrecorded`. It was:
    // let evidence_fails = session.completed_evidence().await.is_err();
    // assert!(
    //     matches!(&completion, Err(RSpaceError::InterpreterError(_))),
    //     "the completion check fails after a deferral without a row: {completion:?}"
    // );
    // assert!(
    //     evidence_fails,
    //     "the completed evidence fails after a deferral without a row"
    // );
    let evidence = session.completed_evidence().await.err();
    let unrecorded = || RSpaceError::InterpreterError(NativeReplayError::Unrecorded.to_string());
    assert_eq!(
        completion,
        Err(unrecorded()),
        "the completion check fails with `Unrecorded` after a deferral without a row"
    );
    assert_eq!(
        evidence,
        Some(unrecorded()),
        "the completed evidence fails with `Unrecorded` after a deferral without a row"
    );
}

/// Added by the ca-canary merge of 2026-12-01 (DR-139 item 15, amended; honest operations with one
/// source race in every play order and every replay order, and the replay completes and never
/// meets `Unavailable`).
#[tokio::test]
async fn racing_operations_with_one_source_replay_completely_without_unavailable() {
    let ops = [send("a", 1), send("a", 1), receive(&["a"])];
    assert_eq!(ops[0].digest(), ops[1].digest());
    let unavailable = Err(RSpaceError::InterpreterError(
        NativeReplayError::Unavailable.to_string(),
    ));
    let fired = |outcomes: &Outcomes| {
        outcomes
            .iter()
            .filter(|(_, outcome)| matches!(outcome, Ok(true)))
            .count()
    };
    for order in permutations(ops.len()) {
        let played = play(&ops, &order, limited(EvidenceUse::UNBOUNDED)).await;
        assert_eq!(played.recording.limit, None);
        assert!(played.outcomes.iter().all(|(_, outcome)| outcome.is_ok()));
        for replay_order in permutations(ops.len()) {
            let (session, budget) = bind_played(&played, limited(EvidenceUse::UNBOUNDED));
            let replayed = replay_concurrently(&session, &budget, &ops, &replay_order).await;
            assert!(
                replayed.iter().all(|(_, outcome)| *outcome != unavailable),
                "play {order:?}, replay {replay_order:?}: {replayed:?}"
            );
            assert!(
                replayed.iter().all(|(_, outcome)| outcome.is_ok())
                    && fired(&replayed) == fired(&played.outcomes),
                "play {order:?} gave {:?}, replay {replay_order:?} gave {replayed:?}",
                played.outcomes
            );
            let completion = session.check_complete().await;
            assert!(
                completion.is_ok(),
                "play {order:?}, replay {replay_order:?}: {completion:?}"
            );
            assert!(
                session.completed_evidence().await.is_ok(),
                "play {order:?}, replay {replay_order:?}"
            );
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F3, lane K 6.1 `PickRecordedBeforeCandidateCost` and the control
/// `ReplayCanonicalPickUnsafe` (Rocq `nc_canonical_pick_rejects_an_honest_limit`,
/// `nc_unrecorded_pick_unverifiable`): play shuffles the two candidates of a refused COMM, and
/// replay forces the recorded pick of its source-only COMM over every play.
#[tokio::test]
async fn replay_forces_the_recorded_pick_of_a_refused_comm() {
    let ops = [send("a", 1), send("a", 2), receive(&["a"])];
    let limits = EvidenceUse {
        occurrences: 3,
        ..EvidenceUse::UNBOUNDED
    };
    let first = ops[0].produce().expect("a send").hash;
    let second = ops[1].produce().expect("a send").hash;
    let mut picked = [false; 2];
    for _ in 0..32 {
        let played = play(&ops, &[0, 1, 2], limited(limits)).await;
        assert_eq!(
            played.recording.limit,
            Some(RefusedEvent::Attempt {
                row: 2,
                stage: NativeAttemptStage::Comm,
            })
        );
        let comm = played.rows[2]
            .comm
            .as_ref()
            .expect("the refused COMM keeps its source");
        assert!(comm.observation.is_none());
        let pick = comm.source.produces[0].hash;
        picked[0] |= pick.as_slice() == first.0.as_slice();
        picked[1] |= pick.as_slice() == second.0.as_slice();
        let (session, budget) = bind_played(&played, limited(limits));
        let replayed = replay_in_order(&session, &budget, &ops, &[0, 1, 2]).await;
        assert_eq!(replayed, played.outcomes);
        session
            .check_complete()
            .await
            .expect("replay forces the recorded pick");
    }
    assert_eq!(picked, [true, true], "play picked both candidates");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F3, lane K 6.1 `ForgedLimitRejected`: a source-only COMM whose source matches
/// no live candidate is rejected.
#[tokio::test]
async fn replay_rejects_a_source_only_comm_that_matches_no_candidate() {
    let comm = comm_attempt_scenario();
    let played = play(&comm.ops, &comm.order, limited(comm.limits)).await;
    let mut rows = played.rows.to_vec();
    let record = rows[1]
        .comm
        .as_mut()
        .expect("the refused COMM keeps its source");
    let mut source = (*record.source).clone();
    let mut produces = source.produces.to_vec();
    produces[0].hash[0] ^= 1;
    source.produces = produces.into();
    record.source = Arc::new(source);
    let (session, budget) = bind(
        &played.history,
        &played.recording,
        rows.into(),
        played.log.clone(),
        limited(comm.limits),
    )
    .expect("check 2 accepts the record");
    let replayed = replay_in_order(&session, &budget, &comm.ops, &comm.order).await;
    assert_eq!(replayed[0].1, Ok(false));
    assert!(replayed[1].1.is_err());
    assert_ne!(replayed[1].1, refused());
    assert!(session.check_complete().await.is_err());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F3, lane K 6.1 `BoundCoversCandidate` and `MarginOnlyDifference`, and the
/// controls `BoundFromPickUnsafe` and `BoundInUsedUnsafe` (Rocq `comm_source_bound_ge_candidate`,
/// `margin_only_difference`): a refused COMM source is justified by B(k) of the row's binds, in
/// either admission order, although the actual source of the pick would fit. `used` holds no
/// bound.
#[tokio::test]
async fn refused_comm_source_is_justified_from_the_row_record() {
    let scenario = comm_source_scenario();
    for order in [[0, 1], [1, 0]] {
        let played = play(&scenario.ops, &order, limited(scenario.limits)).await;
        assert_eq!(
            played.recording.limit,
            Some(RefusedEvent::CommSource { row: 1 })
        );
        let (used, _) =
            recorded_use(&played.recording, &played.rows, None).expect("the record sums");
        assert_eq!(used.sources, 4);
        assert!(!used.admits(&comm_source_bound(1), &scenario.limits));
        let channel = played.rows[0].footprint[0].clone();
        assert_eq!(
            played.rows[1].footprint.as_ref(),
            std::slice::from_ref(&channel)
        );
        let (session, budget) = bind_played(&played, limited(scenario.limits));
        let replayed = replay_in_order(&session, &budget, &scenario.ops, &order).await;
        assert_eq!(replayed, played.outcomes);
        session
            .check_complete()
            .await
            .expect("B(k) of the row justifies the refusal");
    }
    let played = play(&scenario.ops, &[0, 1], limited(EvidenceUse::UNBOUNDED)).await;
    let source = &played.rows[1]
        .comm
        .as_ref()
        .expect("the unlimited run fires")
        .source;
    let base = EvidenceUse {
        sources: 4,
        ..EvidenceUse::default()
    };
    assert!(base.admits(&comm_source_use(source), &scenario.limits));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F3, lane K 6.1 `ForgedLimitRejected`: a `CommSource` refusal on a row whose
/// operation has no candidate in replay is rejected. The record is forged from a stored produce.
#[tokio::test]
async fn replay_rejects_a_comm_source_limit_without_a_candidate() {
    let ops = [send("a", 1)];
    let played = play(&ops, &[0], limited(EvidenceUse::UNBOUNDED)).await;
    assert!(matches!(
        played.rows[0].completion,
        RSpaceOperationCompletion::Stored
    ));
    let produce = ops[0].produce().expect("a send");
    let mut rows = played.rows.to_vec();
    rows[0].completion = RSpaceOperationCompletion::Rejected;
    let mut recording = played.recording.clone();
    recording.limit = Some(RefusedEvent::CommSource { row: 0 });
    let mut log = played.log.clone();
    log.retain(|event| {
        !matches!(event, Event::IoEvent(IOEvent::Produce(stored)) if stored.hash == produce.hash)
    });
    let (session, budget) = bind(
        &played.history,
        &recording,
        rows.into(),
        log,
        limited(EvidenceUse::UNBOUNDED),
    )
    .expect("check 2 accepts the record");
    let replayed = replay_in_order(&session, &budget, &ops, &[0]).await;
    assert!(replayed[0].1.is_err());
    assert_ne!(replayed[0].1, refused());
    assert!(session.check_complete().await.is_err());
}

fn join_scenario() -> (Vec<Op>, EvidenceUse) {
    (vec![receive(&["a", "b"]), send("a", 1)], EvidenceUse {
        footprint_entries: 3,
        ..EvidenceUse::UNBOUNDED
    })
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F3, lane K 6.1 `HonestLimitAccepted` and the control `TruncatedPredecessorUnsafe`
/// (Rocq `deferred_start_cost_equals_play`): a refused start is checked after the drain, with the
/// joins and the predecessors that play saw, also when replay meets it before the join that widens
/// its footprint.
#[tokio::test]
async fn refused_start_is_checked_after_the_evaluation_drains() {
    let (ops, limits) = join_scenario();
    let played = play(&ops, &[0, 1], limited(limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Start {
            source: ops[1].digest()
        })
    );
    for order in [[1, 0], [0, 1]] {
        let (session, budget) = bind_played(&played, limited(limits));
        let replayed = replay_in_order(&session, &budget, &ops, &order).await;
        assert_eq!(replayed, played.outcomes);
        session
            .check_complete()
            .await
            .expect("the drained footprint justifies the refused start");
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F3, the control `StartCostAtMeetUnsafe` (Rocq `nc_start_cost_at_meet_differs`):
/// replay meets the refused start before the stored join that play saw. A check at the meet
/// would take the footprint without that join, where the start fits, and reject the honest limit.
/// The check after the drain accepts it.
#[tokio::test]
async fn start_check_at_meet_rejects_an_honest_limit() {
    let (ops, limits) = join_scenario();
    let played = play(&ops, &[0, 1], limited(limits)).await;
    let (session, budget) = bind_played(&played, limited(limits));
    let refused_start = replay_in_order(&session, &budget, &ops, &[1]).await;
    assert_eq!(refused_start[0].1, refused());
    let channel = name("a");
    let joins_at_meet = session.get_joins(&channel).await.expect("the joins read");
    assert!(joins_at_meet.is_empty());
    let footprint = locked_footprint(std::slice::from_ref(&channel), &joins_at_meet)
        .expect("the footprint encodes");
    let produce = ops[1].produce().expect("a send");
    let source = NativeOperationSource::capture(RSpaceOperationSource::Produce(&produce))
        .expect("the source captures");
    let (used, _) = recorded_use(&played.recording, &played.rows, None).expect("the record sums");
    assert!(used.admits(&start_use(&source, &footprint, 1), &limits));
    let stored_join = replay_in_order(&session, &budget, &ops, &[0]).await;
    assert_eq!(stored_join[0].1, Ok(false));
    session
        .check_complete()
        .await
        .expect("the check after the drain accepts the honest limit");
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// lane K 6.1 `HonestLimitAccepted` and the control `FootprintCountBoundUnsafe` (Rocq
/// `limit_check_picked_accepts_every_play`): over every play order of three operations, the
/// recorded limit is accepted by every concurrent replay order.
#[tokio::test]
async fn limit_check_is_independent_of_admission_order() {
    let ops = [receive(&["a", "b"]), send("a", 1), send("b", 2)];
    let limits = EvidenceUse {
        footprint_entries: 3,
        ..EvidenceUse::UNBOUNDED
    };
    let orders = permutations(ops.len());
    assert_eq!(orders.len(), 6);
    for play_order in &orders {
        let played = play(&ops, play_order, limited(limits)).await;
        assert!(played.recording.limit.is_some());
        for replay_order in &orders {
            let (session, budget) = bind_played(&played, limited(limits));
            let replayed = replay_concurrently(&session, &budget, &ops, replay_order).await;
            assert_eq!(replayed, played.outcomes);
            session
                .check_complete()
                .await
                .expect("the limit is accepted in every order");
        }
    }
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// check 2, lane K 6.1 `RecordWithinCaps` (Rocq `admitted_prefix_within_caps_picked`): a record
/// whose `used`, recomputed from the record, exceeds the limits is rejected when replay binds it.
#[tokio::test]
async fn replay_rejects_a_recorded_use_over_the_limits() {
    let ops = [send("a", 1), receive(&["a"])];
    let played = play(&ops, &[0, 1], limited(EvidenceUse::UNBOUNDED)).await;
    assert_eq!(played.recording.limit, None);
    let within = EvidenceUse {
        rows: 2,
        ..EvidenceUse::UNBOUNDED
    };
    assert!(bind(
        &played.history,
        &played.recording,
        Arc::clone(&played.rows),
        played.log.clone(),
        limited(within),
    )
    .is_ok());
    let over = EvidenceUse {
        rows: 1,
        ..EvidenceUse::UNBOUNDED
    };
    assert!(matches!(
        bind(
            &played.history,
            &played.recording,
            Arc::clone(&played.rows),
            played.log.clone(),
            limited(over),
        ),
        Err(RSpaceError::InterpreterError(message)) if message == NativeReplayError::Limit.to_string()
    ));
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F5, Rocq `unpreparable_never_fits` and the control `UncheckedLimit`: an
/// introduction named as unpreparable is accepted when its live observation is unpreparable, and
/// rejected when replay prepares a fitting observation.
#[tokio::test]
async fn replay_rejects_an_unpreparable_name_on_a_fitting_observation() {
    let ops = [send("a", 1)];
    let played = play(&ops, &[0], with_regions(EvidenceUse::UNBOUNDED, 0)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 0,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    assert_eq!(values(&played.outcomes), [refused()]);
    let (session, budget) = bind_played(&played, with_regions(EvidenceUse::UNBOUNDED, 0));
    let replayed = replay_in_order(&session, &budget, &ops, &[0]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("an unpreparable observation never fits");
    let (session, budget) = bind_played(&played, limited(EvidenceUse::UNBOUNDED));
    let replayed = replay_in_order(&session, &budget, &ops, &[0]).await;
    assert_eq!(values(&replayed), [differs()]);
    assert!(session.check_complete().await.is_err());
}

/// Added by the ca-canary merge of 2026-11-25 (DR-139 item 21; step 5; S5a; replay step 5a):
/// recording format F5, Rocq `unpreparable_never_fits`: a COMM whose observation exceeds the
/// region limit, while both introductions fit it, is named `Attempt{row, Comm}` under no evidence
/// limit. Replay accepts it, and rejects it when its observation is preparable.
#[tokio::test]
async fn replay_accepts_an_unpreparable_comm_named_as_an_attempt() {
    let ops = [
        Op::Send {
            channel: name("a"),
            data: datum(1, 2),
        },
        receive(&["a"]),
    ];
    let played = play(&ops, &[0, 1], with_regions(EvidenceUse::UNBOUNDED, 1)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 1,
            stage: NativeAttemptStage::Comm,
        })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    let (session, budget) = bind_played(&played, with_regions(EvidenceUse::UNBOUNDED, 1));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the unpreparable COMM is accepted as named");
    let (session, budget) = bind_played(&played, limited(EvidenceUse::UNBOUNDED));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(values(&replayed), [Ok(false), differs()]);
    assert!(session.check_complete().await.is_err());
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)): the
/// firing limit and the price of the owner that seals the receive of the deferral tests.
const DEFERRAL_BOUND: u64 = 1_000;
const DEFERRAL_PRICE: u64 = 2;

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)): the
/// owner that seals the receive of the deferral tests.
fn deferral_owner() -> CostSignature {
    sig_to_cost_signature(&Sig::Ground(vec![0xD0, 1])).expect("a ground signature")
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)): the
/// purse locator of the deferral tests: each signature is one purse, whose custody is the lane of
/// the signature.
fn deferral_purse(signature: &CostSignature) -> Option<OwnerPurseSet> {
    let custody = cost_signature_to_sig(signature).ok()?.lane_hash();
    Some(OwnerPurseSet::Single(OwnerPurse {
        custody,
        signature: signature.clone(),
    }))
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)): the
/// owner funding of a run of `budget` in the deferral tests. The client lane is the lane of the
/// signer of `budget`, and the table lists the owner of the sealed receive.
fn deferral_binding(budget: &RuntimeBudget) -> Arc<OwnerFundingBinding> {
    let owner = deferral_owner();
    let custody = cost_signature_to_sig(&owner)
        .expect("a canonical signature")
        .lane_hash();
    let table = OwnerTable::new(
        vec![(custody, OwnerTableEntry {
            budget: U256::from_u64(1_000_000),
            funded: false,
        })],
        1,
    )
    .expect("one entry within the room");
    Arc::new(OwnerFundingBinding::new(
        [budget.signature().lane_hash()].into_iter().collect(),
        deferral_purse,
        table,
    ))
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)): the
/// plan of the firing that the COMM of the sealed receive opens: the owner holds the bound at its
/// price and pays.
fn deferral_plan() -> FiringPlan {
    let owner = deferral_owner();
    let custody = cost_signature_to_sig(&owner)
        .expect("a canonical signature")
        .lane_hash();
    FiringPlan {
        bound: DEFERRAL_BOUND,
        payer: custody,
        holders: Arc::from([FiringHolder {
            custody,
            purses: deferral_purse(&owner).expect("the owner locates"),
            signature: owner,
            price: U256::from_u64(DEFERRAL_PRICE),
        }]),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)): a
/// receive on `channel` whose continuation the owner of the deferral tests seals with the firing
/// limit `DEFERRAL_BOUND`, so that the COMM that fires it opens a firing (firing.rs
/// `firing_plan`).
fn sealed_receive(channel: &str) -> Op {
    let mut region = priced_cost_region(
        &deferral_owner(),
        b"sealed receive",
        0,
        U256::from_u64(DEFERRAL_PRICE),
    )
    .expect("a priced region");
    region.firing_limit = Some(DEFERRAL_BOUND);
    Op::Receive {
        channels: vec![name(channel)],
        patterns: vec![BindPattern {
            patterns: vec![models::rust::utils::new_freevar_par(0, Vec::new())],
            free_count: 1,
            remainder: None,
        }],
        continuation: TaggedContinuation {
            tagged_cont: Some(TaggedCont::ParBody(ParWithRandom {
                body: Some(Par::default()),
                random_state: vec![9; 17],
            })),
            cost_authority: Some(CostAuthority {
                regions: vec![region],
            }),
            ..Default::default()
        },
    }
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3, S4): plays a
/// receive and a send that fire on "x". Then, for each value of `deferred`, it plays the deferral
/// row of a send of that value on "d" in the firing of that COMM, and the run of the deferred
/// send. Then it starts the deferral row of the send of `refused`, when given. It returns the
/// record, the firing and the result of that start.
// Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a), (c)
// and (f)): a deferral row needs the scope flag of its firing on its precharge and a firing of the
// owner fold, so the run is owner funded, the owner seals the receive with a firing limit, the
// COMM opens the firing of that seal, and the deferral rows are written inside its scope. The run
// also returns its binding. The signature was:
// async fn play_deferrals(
//     deferred: &[u8],
//     refused: Option<u8>,
//     settings: NativeRuntimeConfig,
// ) -> (Played, usize, Option<Result<(), InterpreterError>>) {
async fn play_deferrals(
    deferred: &[u8],
    refused: Option<u8>,
    settings: NativeRuntimeConfig,
) -> (
    Played,
    usize,
    Option<Result<(), InterpreterError>>,
    Arc<OwnerFundingBinding>,
) {
    let mut stores = InMemoryStoreManager::new();
    let (space, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("the stores open"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("the space opens");
    space
        .create_checkpoint()
        .await
        .expect("the empty state checkpoints");
    let history = space.get_history_repository();
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)).
    let binding = deferral_binding(&budget);
    budget
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2
        // (a)): the run is owner funded. It was:
        // .reset_for_native_execution(settings)
        .reset_for_native_execution(settings.with_owner_funding(Arc::clone(&binding)))
        .expect("native execution starts");
    let _scope = budget.enter_comm_accounting_scope();
    space.set_accounting_observer(Some(test_accounting_observer(budget.clone())));
    let mut registered = BTreeSet::new();
    // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)):
    // the owner seals the receive. It was:
    // let ops = [receive(&["x"]), send("x", 1)];
    let ops = [sealed_receive("x"), send("x", 1)];
    let mut outcomes = Vec::with_capacity(ops.len() + deferred.len());
    let mut position = 0_u64;
    for (index, op) in ops.iter().enumerate() {
        register(&budget, op, &mut registered);
        let context = OperationOrder {
            session: budget.deploy_id(),
            path: vec![(position, 0)].into(),
        };
        position += 1;
        let outcome = operation_context::scope(context, async {
            match op {
                Op::Send { channel, data } => space
                    .produce(channel.clone(), data.clone(), false)
                    .await
                    .map(|fired| fired.is_some()),
                Op::Receive {
                    channels,
                    patterns,
                    continuation,
                } => space
                    .consume(
                        channels.clone(),
                        patterns.clone(),
                        continuation.clone(),
                        false,
                        BTreeSet::new(),
                    )
                    .await
                    .map(|fired| fired.is_some()),
            }
        })
        .await;
        outcomes.push((index, outcome));
    }
    let firing = budget
        .native_budget_recording()
        .expect("the recording is valid")
        .expect("the run records")
        .attempts
        .iter()
        .position(|attempt| attempt.occurrence.stage == NativeAttemptStage::Comm && attempt.granted)
        .expect("the send fires");
    // Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)):
    // the COMM records the plan of the sealed receive, and the deferral rows are written in the
    // scope of its firing.
    assert_eq!(
        budget
            .native_budget_recording()
            .expect("the recording is valid")
            .expect("the run records")
            .attempts[firing]
            .firing,
        RecordedFiring::of_plan(&deferral_plan()),
        "the COMM opens the firing of the sealed receive"
    );
    let scope = Arc::new(FiringScope::opened_by(deferral_plan(), firing));
    for (offset, &value) in deferred.iter().enumerate() {
        let channel = name("d");
        let data = datum(value, 1);
        let produce = Produce::create(&channel, &data, false);
        let context = OperationOrder {
            session: budget.deploy_id(),
            path: vec![(position, 0)].into(),
        };
        position += 1;
        // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2
        // (a)): the deferral row is written in the scope of the firing. It was:
        // let row = operation_context::scope(context, async {
        let row = firing::scope(
            Arc::clone(&scope),
            operation_context::scope(context, async {
                let reference = RSpaceOperationSource::Produce(&produce);
                let (name, row) = budget
                    .start_native_deferral(reference)
                    .expect("the deferral starts")
                    .0
                    .expect("native accounting names each deferral row");
                operation_context::sync_scope(name, || {
                    budget
                        .reserve_produce_introduction_measured(
                            produce_introduction_identity(&produce),
                            &authority(1),
                            ByteCharge {
                                introduction_bytes: 0,
                                transfer_bytes: 1,
                                trace_bytes: 0,
                            },
                            false,
                        )
                        .expect("the precharge is granted");
                    budget
                        .finish_native_operation(reference, RSpaceOperationCompletion::Deferred {
                            firing,
                        });
                });
                row
            }),
        )
        .await;
        let run = Op::Send {
            channel: channel.clone(),
            data: data.clone(),
        };
        register(&budget, &run, &mut registered);
        let context = OperationOrder {
            session: budget.deploy_id(),
            path: vec![(position, 0)].into(),
        };
        position += 1;
        let outcome = precharged(
            row,
            operation_context::scope(context, async {
                space
                    .produce(channel.clone(), data.clone(), false)
                    .await
                    .map(|fired| fired.is_some())
            }),
        )
        .await;
        outcomes.push((ops.len() + offset, outcome));
    }
    let start = match refused {
        Some(value) => {
            let produce = Produce::create(&name("d"), &datum(value, 1), false);
            let context = OperationOrder {
                session: budget.deploy_id(),
                path: vec![(position, 0)].into(),
            };
            // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2,
            // Point 2 (a)): the start is in the scope of the firing. It was:
            // Some(
            //     operation_context::scope(context, async {
            //         budget
            //             .start_native_deferral(RSpaceOperationSource::Produce(&produce))
            //             .map(|_| ())
            //     })
            //     .await,
            // )
            Some(
                firing::scope(
                    Arc::clone(&scope),
                    operation_context::scope(context, async {
                        budget
                            .start_native_deferral(RSpaceOperationSource::Produce(&produce))
                            .map(|_| ())
                    }),
                )
                .await,
            )
        }
        None => None,
    };
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("the run records");
    let rows = budget
        .native_operation_recording()
        .expect("the journal is complete")
        .expect("the run journals");
    let log = space.create_soft_checkpoint().await.log;
    // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)):
    // the run also returns its binding. It was:
    // (
    //     Played {
    //         history,
    //         recording,
    //         rows,
    //         log,
    //         outcomes,
    //     },
    //     firing,
    //     start,
    // )
    (
        Played {
            history,
            recording,
            rows,
            log,
            outcomes,
        },
        firing,
        start,
        binding,
    )
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (c), (d)
/// and (f)): `bind_played` for an owner-funded run: the journal check folds the firings with
/// `binding`, and the replay budget runs with it.
fn bind_owned(
    played: &Played,
    settings: NativeRuntimeConfig,
    binding: &Arc<OwnerFundingBinding>,
) -> (Arc<Session>, RuntimeBudget) {
    bind_owned_at(played, PHLO, settings, binding)
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (b)):
/// `bind_owned` for a run under the bound `phlo`, which the journal check uses too.
fn bind_owned_at(
    played: &Played,
    phlo: u64,
    settings: NativeRuntimeConfig,
    binding: &Arc<OwnerFundingBinding>,
) -> (Arc<Session>, RuntimeBudget) {
    let trace = with_contract(phlo, WEIGHTS, |contract| {
        contract
            .check_operation_journal_with_owners(
                played.recording.session,
                &played.recording,
                Arc::clone(&played.rows),
                journal_limits(),
                Some(binding),
            )
            .expect("the journal checks")
    })
    .bind_trace(played.log.clone().into(), trace_limits())
    .expect("the trace binds");
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    budget
        .reset_for_native_execution(settings.with_owner_funding(Arc::clone(binding)))
        .expect("native execution starts");
    let session = trace
        .into_runtime_session_with_logger(
            Arc::clone(&played.history),
            Arc::new(Box::new(Matcher)),
            Vec::<(Vec<Par>, Install<BindPattern, TaggedContinuation>)>::new(),
            budget.clone(),
            None,
        )
        .expect("check 2 accepts the record");
    (Arc::new(session), budget)
}

/// Added by the ca-canary merge of 2026-11-28 (ruling 1 of 10:32 UTC; step 6; S3, S4; lane K 6.1
/// `HonestLimitAccepted`, NativeAttemptReplay `Fits(w)`): the step-6 journal bytes count toward
/// the evidence limit, in play and in replay. The operation-byte limit leaves room for the record
/// of two deferral rows and their runs and for one byte less than the next deferral start, so
/// play refuses that start at admission, and it would fit if the firing indices of completion 4
/// and the deferral-row indices of tag 3 were not counted. Replay recounts them from the record
/// and accepts the recorded refusal (check 3). Control: with 8 bytes more room the start fits, so
/// replay rejects the same record.
#[tokio::test]
async fn deferral_rows_crossing_the_limit_are_refused_and_replay_accepts_the_refusal() {
    let deferred = [2_u8, 3];
    // Changed by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (a)):
    // the owner-funded run returns its binding, which the recount, the base and the replay use. It
    // was:
    // let (open, firing, none) =
    //     play_deferrals(&deferred, None, limited(EvidenceUse::UNBOUNDED)).await;
    let (open, firing, none, binding) =
        play_deferrals(&deferred, None, limited(EvidenceUse::UNBOUNDED)).await;
    assert!(none.is_none());
    assert_eq!(values(&open.outcomes), vec![
        Ok(false),
        Ok(true),
        Ok(false),
        Ok(false)
    ]);
    assert_eq!(
        open.rows[2].completion,
        RSpaceOperationCompletion::Deferred { firing }
    );
    assert_eq!(
        open.rows[3].introduction,
        Some(NativeObservationLink::Precharged(2))
    );
    // Changed by the ca-canary merge of 2026-11-28 (B2): the recount and the base take the binding.
    // They were:
    // let (used, _) = recorded_use(&open.recording, &open.rows, None).expect("the record sums");
    // ...
    //         .reset_for_native_execution(limited(EvidenceUse::UNBOUNDED))
    let (used, _) =
        recorded_use(&open.recording, &open.rows, Some(&binding)).expect("the record sums");
    let base = {
        let probe = RuntimeBudget::new(Cost::unsafe_max());
        probe
            .reset_for_native_execution(
                limited(EvidenceUse::UNBOUNDED).with_owner_funding(Arc::clone(&binding)),
            )
            .expect("native execution starts");
        probe
            .native_evidence_terms()
            .expect("native execution is active")
            .1
    };
    let refused = send("d", 4);
    let produce = refused.produce().expect("a send has a produce");
    let source = NativeOperationSource::capture(RSpaceOperationSource::Produce(&produce))
        .expect("a produce source");
    let start = start_use(&source, &[], 0).operation_bytes;
    let fields = 16 * u64::try_from(deferred.len()).expect("a small count");
    let room = base.operation_bytes + used.operation_bytes + start - 1;
    assert!(base.operation_bytes + used.operation_bytes - fields + start <= room);
    let limits = EvidenceUse {
        operation_bytes: room,
        ..EvidenceUse::UNBOUNDED
    };
    // Changed by the ca-canary merge of 2026-11-28 (B2): the run returns its binding. It was:
    // let (played, played_firing, result) = play_deferrals(&deferred, Some(4), limited(limits)).await;
    let (played, played_firing, result, played_binding) =
        play_deferrals(&deferred, Some(4), limited(limits)).await;
    assert_eq!(played_firing, firing);
    assert!(matches!(
        result,
        Some(Err(InterpreterError::RecordingLimitExceeded))
    ));
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::Start {
            source: deferred_start_digest(&refused.digest())
        })
    );
    // Changed by the ca-canary merge of 2026-11-28 (B2): the recount and the replay take the
    // binding. They were:
    // assert_eq!(
    //     recorded_use(&played.recording, &played.rows, None).map(|(used, _)| used),
    //     Some(used)
    // );
    // let (session, _budget) = bind_played(&played, limited(limits));
    assert_eq!(
        recorded_use(&played.recording, &played.rows, Some(&played_binding)).map(|(used, _)| used),
        Some(used)
    );
    let (session, _budget) = bind_owned(&played, limited(limits), &played_binding);
    assert!(session
        .limit_replay
        .reserve_deferral(RSpaceOperationSource::Produce(&produce), firing)
        .is_err());
    assert!(session.limit_replay.refused_deferral());
    assert!(matches!(
        session.limit_replay.check_refused_start(&[]),
        Ok(())
    ));
    let wider = EvidenceUse {
        operation_bytes: room + 8,
        ..EvidenceUse::UNBOUNDED
    };
    // Changed by the ca-canary merge of 2026-11-28 (B2): the replay takes the binding. It was:
    // let (session, _budget) = bind_played(&played, limited(wider));
    let (session, _budget) = bind_owned(&played, limited(wider), &played_binding);
    assert!(session
        .limit_replay
        .reserve_deferral(RSpaceOperationSource::Produce(&produce), firing)
        .is_err());
    assert!(matches!(
        session.limit_replay.check_refused_start(&[]),
        Err(NativeReplayError::Limit)
    ));
}

// Added by the ca-canary merge of 2026-11-28 (coordinator 12:45 UTC, item 1; step 5; S5a, round 3
// arbitration F1): the potential parts under the measured limits of production.
mod potential_parts;

// Added by the ca-canary merge of 2026-11-28 (coordinator follow-up of 19:47 UTC, item 3a; lane K3
// handback task 4, K3-1 "Tests"): the controls of the potential parts.
mod potential_part_controls;

// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC): the
// candidate search of a truncated row on a guarded continuation.
mod comm_source_guards;

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Points 1 to 3):
/// the operations of a run of `play_observed`: `before`, the sealed receive and the send that fire
/// on "x", the deferral of a send of each value of `deferred` on "d" in the firing of that COMM
/// with the run of each deferral row, and then `after`.
#[derive(Clone, Copy)]
struct Script<'a> {
    before: &'a [Op],
    deferred: &'a [u8],
    after: &'a [Op],
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c)): the
/// live firing scopes of a replay of a `Script`: the scope of the send that fires on "x", which
/// play runs outside any scope, and the scope of the deferrals, which play runs in the firing of
/// that COMM.
struct LiveScopes {
    send: Option<Arc<FiringScope>>,
    deferral: Option<Arc<FiringScope>>,
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Points 1 to 3): a
/// run of `play_observed`: the run, the COMM attempt that opens the firing of the sealed receive,
/// the binding, and the result of each deferral.
struct Observed {
    played: Played,
    firing: usize,
    binding: Arc<OwnerFundingBinding>,
    deferrals: Vec<Result<Option<usize>, RSpaceError>>,
}

/// Added by the ca-canary merge of 2026-11-28 (B2): the operation context at `position`.
fn order_at(budget: &RuntimeBudget, position: u64) -> OperationOrder {
    OperationOrder {
        session: budget.deploy_id(),
        path: vec![(position, 0)].into(),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2): the live scope of the firing that the COMM
/// attempt `firing` opens with the plan of the sealed receive.
fn live_scope(firing: usize) -> Option<Arc<FiringScope>> {
    Some(Arc::new(FiringScope::opened_by(deferral_plan(), firing)))
}

/// Added by the ca-canary merge of 2026-11-28 (B2): `op` on the play space.
async fn play_op(
    space: &RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>,
    op: &Op,
) -> Result<bool, RSpaceError> {
    match op {
        Op::Send { channel, data } => space
            .produce(channel.clone(), data.clone(), false)
            .await
            .map(|fired| fired.is_some()),
        Op::Receive {
            channels,
            patterns,
            continuation,
        } => space
            .consume(
                channels.clone(),
                patterns.clone(),
                continuation.clone(),
                false,
                BTreeSet::new(),
            )
            .await
            .map(|fired| fired.is_some()),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2): the send of `value` on "d" as the reducer
/// defers it in a firing (reduce.rs `defer_produce`).
fn deferred_send(
    value: u8,
) -> DeferredOperation<Par, BindPattern, ListParWithRandom, TaggedContinuation> {
    DeferredOperation::Produce {
        channel: name("d"),
        data: datum(value, 1),
        persistent: false,
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2): runs `future` in the live firing scope
/// `scope`, or outside any scope.
async fn within<F: Future>(scope: Option<Arc<FiringScope>>, future: F) -> F::Output {
    match scope {
        Some(scope) => firing::scope(scope, future).await,
        None => future.await,
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2): a replayed step, which never waits on an
/// unrecorded one.
async fn timed<F: Future>(future: F) -> F::Output {
    tokio::time::timeout(Duration::from_secs(10), future)
        .await
        .expect("a replayed operation never waits on an unrecorded one")
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Points 1 to 3):
/// plays `script` under `settings` with the owner funding of `deferral_binding`. Each deferral is
/// played as the reducer plays it: `observe_deferred_operation` with the id of the firing, in the
/// scope of the firing. The run of each written deferral row is marked with the row
/// (`precharged`). The outcomes are numbered in the order of the operations that run.
async fn play_observed(script: Script<'_>, settings: NativeRuntimeConfig) -> Observed {
    let mut stores = InMemoryStoreManager::new();
    let (space, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("the stores open"),
        Arc::new(Box::new(Matcher)),
    )
    .expect("the space opens");
    space
        .create_checkpoint()
        .await
        .expect("the empty state checkpoints");
    let history = space.get_history_repository();
    let budget = RuntimeBudget::new(Cost::unsafe_max());
    let binding = deferral_binding(&budget);
    budget
        .reset_for_native_execution(settings.with_owner_funding(Arc::clone(&binding)))
        .expect("native execution starts");
    let _accounting = budget.enter_comm_accounting_scope();
    space.set_accounting_observer(Some(test_accounting_observer(budget.clone())));
    let mut registered = BTreeSet::new();
    let firing_ops = [sealed_receive("x"), send("x", 1)];
    let mut outcomes = Vec::with_capacity(
        script.before.len() + firing_ops.len() + script.deferred.len() + script.after.len(),
    );
    let mut position = 0_u64;
    for op in script.before.iter().chain(firing_ops.iter()) {
        register(&budget, op, &mut registered);
        let outcome =
            operation_context::scope(order_at(&budget, position), play_op(&space, op)).await;
        position += 1;
        outcomes.push((outcomes.len(), outcome));
    }
    let firing = budget
        .native_budget_recording()
        .expect("the recording is valid")
        .expect("the run records")
        .attempts
        .iter()
        .position(|attempt| attempt.firing.is_some())
        .expect("the COMM of the sealed receive opens a firing");
    let scope = Arc::new(FiringScope::opened_by(deferral_plan(), firing));
    let mut deferrals = Vec::with_capacity(script.deferred.len());
    for &value in script.deferred {
        let run = send("d", value);
        register(&budget, &run, &mut registered);
        let deferral = firing::scope(
            Arc::clone(&scope),
            operation_context::scope(
                order_at(&budget, position),
                space.observe_deferred_operation(deferred_send(value), Some(firing)),
            ),
        )
        .await;
        position += 1;
        if let Ok(Some(row)) = &deferral {
            let outcome = precharged(
                *row,
                operation_context::scope(order_at(&budget, position), play_op(&space, &run)),
            )
            .await;
            position += 1;
            outcomes.push((outcomes.len(), outcome));
        }
        deferrals.push(deferral);
    }
    for op in script.after {
        register(&budget, op, &mut registered);
        let outcome =
            operation_context::scope(order_at(&budget, position), play_op(&space, op)).await;
        position += 1;
        outcomes.push((outcomes.len(), outcome));
    }
    let recording = budget
        .native_budget_recording()
        .expect("the recording is complete")
        .expect("the run records");
    let rows = budget
        .native_operation_recording()
        .expect("the journal is complete")
        .expect("the run journals");
    let log = space.create_soft_checkpoint().await.log;
    Observed {
        played: Played {
            history,
            recording,
            rows,
            log,
            outcomes,
        },
        firing,
        binding,
        deferrals,
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Points 1 to 3):
/// replays `script` on `session` in the order of play. The send that fires on "x" runs in the live
/// scope `scopes.send`. Each deferral runs in the live scope `scopes.deferral` and names the
/// recorded firing `firing`, as the reducer names the id of its scope. The run of each deferral
/// row that replay writes is marked with the row. The outcomes are numbered as `play_observed`
/// numbers them.
async fn replay_observed(
    session: &Arc<Session>,
    budget: &RuntimeBudget,
    script: Script<'_>,
    firing: usize,
    scopes: LiveScopes,
) -> (Outcomes, Vec<Result<Option<usize>, RSpaceError>>) {
    let space = session.execution_space(budget.clone());
    let _accounting = budget.enter_comm_accounting_scope();
    let mut registered = BTreeSet::new();
    let receive = sealed_receive("x");
    let fire = send("x", 1);
    let mut outcomes =
        Vec::with_capacity(script.before.len() + 2 + script.deferred.len() + script.after.len());
    for op in script.before.iter().chain(std::iter::once(&receive)) {
        register(budget, op, &mut registered);
        let outcome = timed(run(&space, op)).await;
        outcomes.push((outcomes.len(), outcome));
    }
    register(budget, &fire, &mut registered);
    let outcome = timed(within(scopes.send, run(&space, &fire))).await;
    outcomes.push((outcomes.len(), outcome));
    let mut deferrals = Vec::with_capacity(script.deferred.len());
    for &value in script.deferred {
        let deferred = send("d", value);
        register(budget, &deferred, &mut registered);
        let deferral = timed(within(
            scopes.deferral.clone(),
            space.observe_deferred_operation(deferred_send(value), Some(firing)),
        ))
        .await;
        if let Ok(Some(row)) = &deferral {
            let outcome = timed(precharged(*row, run(&space, &deferred))).await;
            outcomes.push((outcomes.len(), outcome));
        }
        deferrals.push(deferral);
    }
    for op in script.after {
        register(budget, op, &mut registered);
        let outcome = timed(run(&space, op)).await;
        outcomes.push((outcomes.len(), outcome));
    }
    (outcomes, deferrals)
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 1 (c);
/// ruling 3 of 10:32 UTC: a recorded scope flag is checked, not ignored): native replay requires
/// the live firing scope of each attempt to have the id that the attempt's recorded scope flag
/// gives (`NativeReplayError::Scope`). The run defers a send in the firing of the sealed receive,
/// so the precharge of the deferral row carries the flag of that firing and no other attempt
/// carries one. Replay in the scopes of play accepts the record. Replay rejects it when the send
/// that fires runs in a live scope although its attempts carry no flag, and when the deferral runs
/// outside any live scope or in the live scope of another firing although it names the recorded
/// firing.
#[tokio::test]
async fn replay_rejects_a_scope_flag_differing_from_the_live_scope() {
    let script = Script {
        before: &[],
        deferred: &[2],
        after: &[],
    };
    let observed = play_observed(script, limited(EvidenceUse::UNBOUNDED)).await;
    let firing = observed.firing;
    assert_eq!(observed.deferrals, vec![Ok(Some(2))]);
    assert_eq!(values(&observed.played.outcomes), vec![
        Ok(false),
        Ok(true),
        Ok(false)
    ]);
    let precharge = match observed.played.rows[2].introduction {
        Some(NativeObservationLink::Attempt(index)) => index,
        ref other => panic!("the deferral row links its precharge: {other:?}"),
    };
    for (index, attempt) in observed.played.recording.attempts.iter().enumerate() {
        assert_eq!(
            attempt.scope,
            (index == precharge).then_some(firing),
            "attempt {index}"
        );
    }
    let scope_error = RSpaceError::InterpreterError(NativeReplayError::Scope.to_string());
    let unbounded = || limited(EvidenceUse::UNBOUNDED);

    let (session, budget) = bind_owned(&observed.played, unbounded(), &observed.binding);
    let (outcomes, deferrals) = replay_observed(&session, &budget, script, firing, LiveScopes {
        send: None,
        deferral: live_scope(firing),
    })
    .await;
    assert_eq!(values(&outcomes), values(&observed.played.outcomes));
    assert_eq!(deferrals, observed.deferrals);
    session
        .check_complete()
        .await
        .expect("replay in the scopes of play accepts the record");

    let (session, budget) = bind_owned(&observed.played, unbounded(), &observed.binding);
    let (outcomes, _) = replay_observed(
        &session,
        &budget,
        Script {
            deferred: &[],
            ..script
        },
        firing,
        LiveScopes {
            send: live_scope(firing),
            deferral: None,
        },
    )
    .await;
    assert_eq!(values(&outcomes), vec![Ok(false), Err(scope_error.clone())]);

    for deferral in [None, live_scope(firing + 1)] {
        let (session, budget) = bind_owned(&observed.played, unbounded(), &observed.binding);
        let (outcomes, deferrals) =
            replay_observed(&session, &budget, script, firing, LiveScopes {
                send: None,
                deferral,
            })
            .await;
        assert_eq!(values(&outcomes), vec![Ok(false), Ok(true)]);
        assert_eq!(deferrals, vec![Err(scope_error.clone())]);
        assert!(session.check_complete().await.is_err());
    }
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (d) and
/// Point 3, S1; lane K 6.1 `HonestLimitAccepted`): a deferral row needs its run row only when the
/// record has no limit. The run of the deferred send matches a receive that waits on "d". A limit
/// that refuses a later introduction leaves the run row whole: the journal check accepts the record
/// with its run row, and replay reproduces play and accepts the recorded refusal.
#[tokio::test]
async fn run_row_under_a_later_limit_is_accepted() {
    let before = [receive(&["d"])];
    let after = [send("z", 1)];
    let script = Script {
        before: &before,
        deferred: &[2],
        after: &after,
    };
    let open = play_observed(script, limited(EvidenceUse::UNBOUNDED)).await;
    assert_eq!(open.played.recording.limit, None);
    assert_eq!(open.played.recording.attempts.len(), 7);
    let limits = EvidenceUse {
        occurrences: 6,
        ..EvidenceUse::UNBOUNDED
    };
    let observed = play_observed(script, limited(limits)).await;
    let firing = observed.firing;
    assert_eq!(firing, 3);
    assert_eq!(
        observed.played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 5,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    assert_eq!(observed.deferrals, vec![Ok(Some(3))]);
    let run_row = &observed.played.rows[4];
    assert_eq!(
        run_row.introduction,
        Some(NativeObservationLink::Precharged(3))
    );
    assert_eq!(run_row.completion, RSpaceOperationCompletion::Matched);
    assert_eq!(values(&observed.played.outcomes), vec![
        Ok(false),
        Ok(false),
        Ok(true),
        Ok(true),
        refused()
    ]);
    let (session, budget) = bind_owned(&observed.played, limited(limits), &observed.binding);
    let (outcomes, deferrals) = replay_observed(&session, &budget, script, firing, LiveScopes {
        send: None,
        deferral: live_scope(firing),
    })
    .await;
    assert_eq!(values(&outcomes), values(&observed.played.outcomes));
    assert_eq!(deferrals, observed.deferrals);
    session
        .check_complete()
        .await
        .expect("the run row under a later limit is accepted");
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (d) and
/// Point 3, S1; lane K 6.1 `HonestLimitAccepted`): after a sticky refusal an honest record holds at
/// most one run row per accepted deferral, and that row may be truncated. A limit that refuses the
/// COMM attempt of the run truncates the run row: the row keeps its tag-3 link, its COMM has no
/// observation, and it completes `Rejected`. A limit that refuses the start of the run leaves the
/// deferral row without a run row. The journal check accepts both records, and replay reproduces
/// play and accepts each recorded refusal.
#[tokio::test]
async fn truncated_run_row_under_a_limit_is_accepted() {
    let before = [receive(&["d"])];
    let after = [send("z", 1)];
    let script = Script {
        before: &before,
        deferred: &[2],
        after: &after,
    };
    let at_comm = EvidenceUse {
        occurrences: 5,
        ..EvidenceUse::UNBOUNDED
    };
    let observed = play_observed(script, limited(at_comm)).await;
    let firing = observed.firing;
    assert_eq!(
        observed.played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 4,
            stage: NativeAttemptStage::Comm,
        })
    );
    assert_eq!(observed.deferrals, vec![Ok(Some(3))]);
    let run_row = &observed.played.rows[4];
    assert_eq!(
        run_row.introduction,
        Some(NativeObservationLink::Precharged(3))
    );
    assert!(run_row
        .comm
        .as_ref()
        .is_some_and(|comm| comm.observation.is_none()));
    assert_eq!(run_row.completion, RSpaceOperationCompletion::Rejected);
    assert_eq!(values(&observed.played.outcomes), vec![
        Ok(false),
        Ok(false),
        Ok(true),
        refused(),
        refused()
    ]);
    let (session, budget) = bind_owned(&observed.played, limited(at_comm), &observed.binding);
    let (outcomes, deferrals) = replay_observed(&session, &budget, script, firing, LiveScopes {
        send: None,
        deferral: live_scope(firing),
    })
    .await;
    assert_eq!(values(&outcomes), values(&observed.played.outcomes));
    assert_eq!(deferrals, observed.deferrals);
    session
        .check_complete()
        .await
        .expect("the truncated run row is accepted");

    let at_start = EvidenceUse {
        rows: 4,
        ..EvidenceUse::UNBOUNDED
    };
    let observed = play_observed(script, limited(at_start)).await;
    assert_eq!(
        observed.played.recording.limit,
        Some(RefusedEvent::Start {
            source: send("d", 2).digest()
        })
    );
    assert_eq!(observed.deferrals, vec![Ok(Some(3))]);
    assert_eq!(
        observed.played.rows.len(),
        4,
        "the deferral row has no run row"
    );
    assert_eq!(values(&observed.played.outcomes), vec![
        Ok(false),
        Ok(false),
        Ok(true),
        refused(),
        refused()
    ]);
    let (session, budget) = bind_owned(&observed.played, limited(at_start), &observed.binding);
    let (outcomes, deferrals) = replay_observed(&session, &budget, script, firing, LiveScopes {
        send: None,
        deferral: live_scope(firing),
    })
    .await;
    assert_eq!(values(&outcomes), values(&observed.played.outcomes));
    assert_eq!(deferrals, observed.deferrals);
    session
        .check_complete()
        .await
        .expect("the missing run row under a limit is accepted");
}

/// Added by the ca-canary merge of 2026-11-28 (B2; recording-format revision 2, Point 2 (b), S3;
/// ruling 1 of 10:32 UTC; lane K 6.1 `HonestLimitAccepted`, control `UncheckedLimit`): S5a tests the
/// precharge of a deferral row together with the firing index that completion 4 adds (8 bytes), so
/// a precharge that would fit without that index is refused. The refused precharge leaves an
/// ordinary truncated row: no introduction, no COMM, `Rejected`, no firing index, and no run row.
/// Replay tests its deferral reservation in the same way and accepts the recorded refusal.
/// Control: with 8 bytes more room the precharge fits, so replay rejects the record (`Limit`).
/// When the bound denies the precharge instead, the row completes `Rejected` with the denied
/// attempt and has no run row, and replay accepts the record.
#[tokio::test]
async fn refused_deferral_precharge_is_an_ordinary_truncated_row() {
    let script = Script {
        before: &[],
        deferred: &[2],
        after: &[],
    };
    let bare = play_observed(
        Script {
            deferred: &[],
            ..script
        },
        limited(EvidenceUse::UNBOUNDED),
    )
    .await;
    let (used, _) = recorded_use(
        &bare.played.recording,
        &bare.played.rows,
        Some(&bare.binding),
    )
    .expect("the record sums");
    let base = {
        let probe = RuntimeBudget::new(Cost::unsafe_max());
        probe
            .reset_for_native_execution(
                limited(EvidenceUse::UNBOUNDED).with_owner_funding(Arc::clone(&bare.binding)),
            )
            .expect("native execution starts");
        probe
            .native_evidence_terms()
            .expect("native execution is active")
            .1
    };
    let produce = Produce::create(&name("d"), &datum(2, 1), false);
    let source = NativeOperationSource::capture(RSpaceOperationSource::Produce(&produce))
        .expect("a produce source");
    let before_precharge =
        base.operation_bytes + used.operation_bytes + start_use(&source, &[], 0).operation_bytes;
    let precharge = link_bytes(NativeAttemptStage::ProduceIntroduction);
    let room = before_precharge + precharge + deferred_completion_use().operation_bytes - 1;
    assert!(
        before_precharge + precharge <= room,
        "the precharge fits without the firing index of completion 4"
    );
    let limits = EvidenceUse {
        operation_bytes: room,
        ..EvidenceUse::UNBOUNDED
    };
    let observed = play_observed(script, limited(limits)).await;
    let firing = observed.firing;
    assert_eq!(observed.deferrals, vec![Err(
        RSpaceError::RecordingLimitExceeded
    )]);
    assert_eq!(
        observed.played.recording.limit,
        Some(RefusedEvent::Attempt {
            row: 2,
            stage: NativeAttemptStage::ProduceIntroduction,
        })
    );
    let row = &observed.played.rows[2];
    assert!(row.introduction.is_none() && row.comm.is_none(), "{row:?}");
    assert_eq!(row.completion, RSpaceOperationCompletion::Rejected);
    assert_eq!(observed.played.rows.len(), 3, "no run row");
    assert_eq!(
        observed.played.recording.attempts.len(),
        3,
        "the refused precharge records no attempt"
    );
    let (session, budget) = bind_owned(&observed.played, limited(limits), &observed.binding);
    let (outcomes, deferrals) = replay_observed(&session, &budget, script, firing, LiveScopes {
        send: None,
        deferral: live_scope(firing),
    })
    .await;
    assert_eq!(values(&outcomes), values(&observed.played.outcomes));
    assert_eq!(deferrals, observed.deferrals);
    session
        .check_complete()
        .await
        .expect("the honest refusal of the precharge is accepted");
    let wider = EvidenceUse {
        operation_bytes: room + 8,
        ..EvidenceUse::UNBOUNDED
    };
    let (session, budget) = bind_owned(&observed.played, limited(wider), &observed.binding);
    let (_, deferrals) = replay_observed(&session, &budget, script, firing, LiveScopes {
        send: None,
        deferral: live_scope(firing),
    })
    .await;
    assert_eq!(deferrals, vec![Err(RSpaceError::InterpreterError(
        NativeReplayError::Limit.to_string()
    ))]);
    assert!(session.check_complete().await.is_err());

    let honest = play_observed(script, limited(EvidenceUse::UNBOUNDED)).await;
    assert_eq!(honest.deferrals, vec![Ok(Some(2))]);
    let client_total = with_contract(PHLO, WEIGHTS, |contract| {
        contract
            .check_operation_journal_with_owners(
                honest.played.recording.session,
                &honest.played.recording,
                Arc::clone(&honest.played.rows),
                journal_limits(),
                Some(&honest.binding),
            )
            .expect("the journal checks")
            .budget_evidence()
            .client_total()
    });
    let phlo = client_total
        .checked_sub(1)
        .expect("the run charges its client part");
    let bounded = || config(phlo, WEIGHTS).with_evidence_limits(EvidenceUse::UNBOUNDED);
    let denied = play_observed(script, bounded()).await;
    assert!(denied.deferrals[0].is_err(), "{:?}", denied.deferrals);
    let row = &denied.played.rows[2];
    let attempt = match row.introduction {
        Some(NativeObservationLink::Attempt(index)) => index,
        ref other => panic!("the denied precharge is linked: {other:?}"),
    };
    assert!(!denied.played.recording.attempts[attempt].granted);
    assert_eq!(row.completion, RSpaceOperationCompletion::Rejected);
    assert_eq!(denied.played.rows.len(), 3, "no run row");
    let (session, budget) = bind_owned_at(&denied.played, phlo, bounded(), &denied.binding);
    let (outcomes, deferrals) =
        replay_observed(&session, &budget, script, denied.firing, LiveScopes {
            send: None,
            deferral: live_scope(denied.firing),
        })
        .await;
    assert_eq!(values(&outcomes), values(&denied.played.outcomes));
    assert!(deferrals[0].is_err(), "{deferrals:?}");
    session
        .check_complete()
        .await
        .expect("the bound's denial of the precharge is accepted");
}
