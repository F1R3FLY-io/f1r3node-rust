// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling of 08:03 UTC, amended at
// 12:12 UTC; recfmt-arbitration.md, its last two sections): the COMM-stage candidate search of a
// row that the recorded limit truncated after a granted introduction and before a COMM source,
// named or not, counts a continuation whose commit can veto by its spatial and item match and
// does not evaluate its guard (DR-129 E3-a applied; residual R1). The bound check stays on the
// named row, and the Stored check keeps the skip. The tests are bound to lane K's model 6.1
// (NativeAttemptReplay): `NamedCheck4` for a named row and `LiveRow4` for an unnamed one, over the
// guard-free candidates `Admissible4` of its scope note.
use std::sync::{Condvar, Mutex};

use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::rspace_interface::{
    CommParticipant, RSpaceAccountingObserver, ReplayOperationDirective,
};
use rspace_plus_plus::rspace::trace::event::COMM;

use super::*;

const HOLD_DEADLINE: Duration = Duration::from_secs(10);

type PlayMatcher = Arc<Box<dyn Match<BindPattern, ListParWithRandom, TaggedContinuation>>>;
type PlaySpace = RSpace<Par, BindPattern, ListParWithRandom, TaggedContinuation>;

fn guarded(op: Op, passes: bool) -> Op {
    match op {
        Op::Receive {
            channels,
            patterns,
            continuation,
        } => Op::Receive {
            channels,
            patterns,
            continuation: TaggedContinuation {
                guard: Some(models::rust::utils::new_gbool_par(
                    passes,
                    Vec::new(),
                    false,
                )),
                ..continuation
            },
        },
        Op::Send { .. } => panic!("only a receive has a guard"),
    }
}

fn expecting(op: Op, value: i64) -> Op {
    match op {
        Op::Receive {
            channels,
            continuation,
            ..
        } => Op::Receive {
            channels,
            patterns: vec![BindPattern {
                patterns: vec![Par {
                    exprs: vec![Expr {
                        expr_instance: Some(ExprInstance::GInt(value)),
                    }],
                    ..Default::default()
                }],
                free_count: 0,
                remainder: None,
            }],
            continuation,
        },
        Op::Send { .. } => panic!("only a receive has patterns"),
    }
}

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC): the
/// matcher of a play that passes every guard. It stands for a producer that names a COMM source on
/// a continuation whose guard vetoes.
struct GuardBlindMatcher;

impl Match<BindPattern, ListParWithRandom, TaggedContinuation> for GuardBlindMatcher {
    fn get(&self, pattern: &BindPattern, data: &ListParWithRandom) -> Option<ListParWithRandom> {
        Matcher.get(pattern, data)
    }

    fn check_commit(&self, _: &TaggedContinuation, _: &[ListParWithRandom]) -> bool { true }

    fn commit_may_veto(&self, continuation: &TaggedContinuation) -> bool {
        Matcher.commit_may_veto(continuation)
    }

    fn check_commit_by_reference(&self, _: &TaggedContinuation, _: &[&ListParWithRandom]) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    Before,
    Holding,
    Released,
}

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC; review
/// trace of the unnamed row): the accounting observer of play, which holds the produce `held` after
/// its granted introduction until the test releases it. Racing evaluation (DR-132) interleaves
/// operations on other channels in that window.
struct HoldingObserver {
    inner:
        Arc<dyn RSpaceAccountingObserver<Par, BindPattern, ListParWithRandom, TaggedContinuation>>,
    held: Option<Produce>,
    hold: Mutex<Hold>,
    changed: Condvar,
}

impl HoldingObserver {
    fn state(&self) -> Hold { *self.hold.lock().expect("the hold") }

    fn release(&self) {
        *self.hold.lock().expect("the hold") = Hold::Released;
        self.changed.notify_all();
    }

    fn hold_here(&self) {
        let mut hold = self.hold.lock().expect("the hold");
        let Hold::Before = *hold else {
            return;
        };
        *hold = Hold::Holding;
        self.changed.notify_all();
        let _released = self
            .changed
            .wait_timeout_while(hold, HOLD_DEADLINE, |hold| *hold != Hold::Released)
            .expect("the hold waits");
    }
}

impl RSpaceAccountingObserver<Par, BindPattern, ListParWithRandom, TaggedContinuation>
    for HoldingObserver
{
    fn replay_operation_directive(
        &self,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Option<ReplayOperationDirective>, RSpaceError> {
        self.inner.replay_operation_directive(source)
    }

    fn observe_operation_start(
        &self,
        source: RSpaceOperationSource<'_>,
        channels: &[Par],
        joins: &[Vec<Par>],
    ) -> Result<Option<OperationOrder>, RSpaceError> {
        self.inner.observe_operation_start(source, channels, joins)
    }

    fn observe_operation_finish(
        &self,
        source: RSpaceOperationSource<'_>,
        completion: RSpaceOperationCompletion,
    ) {
        self.inner.observe_operation_finish(source, completion);
    }

    fn observe_deferred_start(
        &self,
        source: RSpaceOperationSource<'_>,
    ) -> Result<Option<(OperationOrder, usize)>, RSpaceError> {
        self.inner.observe_deferred_start(source)
    }

    fn observe_produce(
        &self,
        source: &Produce,
        channel: &Par,
        data: &ListParWithRandom,
        persistent: bool,
    ) -> Result<(), RSpaceError> {
        let observed = self
            .inner
            .observe_produce(source, channel, data, persistent);
        match (&observed, &self.held) {
            (Ok(()), Some(held)) if held.hash == source.hash => self.hold_here(),
            _ => {}
        }
        observed
    }

    fn observe_consume(
        &self,
        source: &Consume,
        channels: &[Par],
        patterns: &[BindPattern],
        continuation: &TaggedContinuation,
        persistent: bool,
        peeks: &BTreeSet<i32>,
    ) -> Result<(), RSpaceError> {
        self.inner
            .observe_consume(source, channels, patterns, continuation, persistent, peeks)
    }

    fn observe_comm(
        &self,
        comm: &COMM,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        data: &[(&ListParWithRandom, bool)],
    ) -> Result<(), RSpaceError> {
        self.inner
            .observe_comm(comm, continuation, continuation_persistent, data)
    }

    fn owner_checks_active(&self) -> bool { self.inner.owner_checks_active() }

    fn admit_item(
        &self,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        channel_count: usize,
        datum: &ListParWithRandom,
        datum_persistent: bool,
    ) -> Result<bool, RSpaceError> {
        self.inner.admit_item(
            continuation,
            continuation_persistent,
            channel_count,
            datum,
            datum_persistent,
        )
    }

    fn observe_comm_participants(
        &self,
        comm: &COMM,
        continuation: &TaggedContinuation,
        continuation_persistent: bool,
        participants: &[CommParticipant<'_, Par, ListParWithRandom>],
    ) -> Result<(), RSpaceError> {
        self.inner.observe_comm_participants(
            comm,
            continuation,
            continuation_persistent,
            participants,
        )
    }
}

async fn play_op(space: &PlaySpace, op: &Op) -> Result<bool, RSpaceError> {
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

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC): `play`
/// with the matcher `matcher`. With `held`, the send at that position of `order` runs on its own
/// task and holds after its granted introduction, and every later operation of `order` runs in
/// that window, before the test releases it.
async fn play_on(
    ops: &[Op],
    order: &[usize],
    settings: NativeRuntimeConfig,
    matcher: PlayMatcher,
    held: Option<usize>,
) -> Played {
    let mut stores = InMemoryStoreManager::new();
    let (space, _) = RSpace::create_with_replay(
        stores.r_space_stores().await.expect("the stores open"),
        matcher,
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
    let observer = Arc::new(HoldingObserver {
        inner: test_accounting_observer(budget.clone()),
        held: held.map(|position| {
            ops[order[position]]
                .produce()
                .expect("the held operation sends")
        }),
        hold: Mutex::new(Hold::Before),
        changed: Condvar::new(),
    });
    space.set_accounting_observer(Some(observer.clone()));
    let mut registered = BTreeSet::new();
    let mut outcomes = Vec::with_capacity(order.len());
    let mut holding = None;
    for (position, &index) in order.iter().enumerate() {
        let op = ops[index].clone();
        register(&budget, &op, &mut registered);
        let context = OperationOrder {
            session: budget.deploy_id(),
            path: vec![(u64::try_from(position).expect("a small position"), 0)].into(),
        };
        match held == Some(position) {
            true => {
                let space = space.clone();
                let task = tokio::spawn(operation_context::scope(context, async move {
                    play_op(&space, &op).await
                }));
                holding = Some((index, task));
                let deadline = tokio::time::Instant::now() + HOLD_DEADLINE;
                while observer.state() != Hold::Holding {
                    assert!(
                        tokio::time::Instant::now() < deadline,
                        "the held send holds after its granted introduction"
                    );
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            }
            false => {
                let outcome = tokio::time::timeout(
                    2 * HOLD_DEADLINE,
                    operation_context::scope(context, play_op(&space, &op)),
                )
                .await
                .expect("an operation on other channels runs while the held send holds");
                outcomes.push((index, outcome));
            }
        }
    }
    if let Some((index, task)) = holding {
        observer.release();
        outcomes.push((index, task.await.expect("the held send joins")));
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

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC, test 1):
/// lane K 6.1 `HonestLimitAccepted` (`NamedCheck4`, kind `CommSource`: `Admissible4(r) # {}`): an
/// honest `CommSource` refusal whose pick was a guarded continuation replays. Play tested the guard
/// on its pick, and replay counts the continuation by its spatial and item match.
#[tokio::test]
async fn an_honest_comm_source_on_a_guarded_continuation_replays() {
    let scenario = comm_source_scenario();
    let ops = [guarded(receive(&["a"]), true), send("a", 1)];
    let played = play(&ops, &[0, 1], limited(scenario.limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::CommSource { row: 1 })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    assert_eq!(played.rows[1].comm, None);
    let (session, budget) = bind_played(&played, limited(scenario.limits));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the honest CommSource on a guarded continuation is accepted");
}

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC, test 2):
/// residual R1 of DR-129 as the ruling extends it, and the scope note of lane K 6.1 (`NamedCheck4`,
/// kind `CommSource`, over the guard-free `Admissible4`): a `CommSource` refusal named on a guarded
/// continuation whose guard vetoes every tuple replays. A play that passes every guard stands for
/// the producer that names it. The run stops at its recording limit, and the bound check stays
/// exact. Control (DR-129 E3-a): with the guard tested, the send is stored, and the Stored row
/// replays, because the Stored check still skips the continuation.
#[tokio::test]
async fn a_comm_source_on_a_guard_that_vetoes_every_tuple_replays() {
    let scenario = comm_source_scenario();
    let ops = [guarded(receive(&["a"]), false), send("a", 1)];
    let (Op::Receive { continuation, .. }, Op::Send { data, .. }) = (&ops[0], &ops[1]) else {
        panic!("a receive and a send");
    };
    assert!(Matcher.commit_may_veto(continuation));
    assert!(!Matcher.check_commit(continuation, std::slice::from_ref(data)));
    let played = play_on(
        &ops,
        &[0, 1],
        limited(scenario.limits),
        Arc::new(Box::new(GuardBlindMatcher)),
        None,
    )
    .await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::CommSource { row: 1 })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    let (session, budget) = bind_played(&played, limited(scenario.limits));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("replay does not evaluate the guard of the candidate (residual R1)");

    let stored = play(&ops, &[0, 1], limited(scenario.limits)).await;
    assert_eq!(stored.recording.limit, None);
    assert_eq!(values(&stored.outcomes), [Ok(false), Ok(false)]);
    let (session, budget) = bind_played(&stored, limited(scenario.limits));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(replayed, stored.outcomes);
    session
        .check_complete()
        .await
        .expect("the Stored check skips the guarded continuation");
}

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC, test 3):
/// lane K 6.1 `ForgedLimitRejected` (`NamedCheck4`, kind `CommSource`, with `Admissible4(r) = {}`):
/// a `CommSource` refusal on a row whose only guarded continuation does not match the datum
/// spatially is a mismatch, although its bound check alone would accept the refusal. The record
/// is forged from the stored send.
#[tokio::test]
async fn a_guarded_comm_source_without_a_spatial_candidate_is_a_mismatch() {
    let scenario = comm_source_scenario();
    let ops = [expecting(guarded(receive(&["a"]), true), 2), send("a", 1)];
    let played = play(&ops, &[0, 1], limited(scenario.limits)).await;
    assert_eq!(played.recording.limit, None);
    assert_eq!(values(&played.outcomes), [Ok(false), Ok(false)]);
    assert_eq!(played.rows[1].completion, RSpaceOperationCompletion::Stored);
    let produce = ops[1].produce().expect("a send");
    let mut rows = played.rows.to_vec();
    rows[1].completion = RSpaceOperationCompletion::Rejected;
    let mut recording = played.recording.clone();
    recording.limit = Some(RefusedEvent::CommSource { row: 1 });
    let mut log = played.log.clone();
    log.retain(|event| {
        !matches!(event, Event::IoEvent(IOEvent::Produce(stored)) if stored.hash == produce.hash)
    });
    let (used, _) = recorded_use(&recording, &rows, None).expect("the record sums");
    assert!(!used.admits(&comm_source_bound(1), &scenario.limits));
    let (session, budget) = bind(
        &played.history,
        &recording,
        rows.into(),
        log,
        limited(scenario.limits),
    )
    .expect("check 2 accepts the record");
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(replayed[0].1, Ok(false));
    assert!(replayed[1].1.is_err());
    assert_ne!(replayed[1].1, refused());
    assert!(session.check_complete().await.is_err());
}

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC, test 4):
/// lane K 6.1 `ForgedLimitRejected` (`NamedCheck4`, kind `CommSource`: `U + ReplayBound4(r) >
/// Lim4`) and the control `UncheckedLimit`: the bound check still rejects a `CommSource` refusal on
/// a guarded continuation whose bound B(k) fits.
#[tokio::test]
async fn the_bound_check_still_rejects_a_guarded_comm_source_whose_bound_fits() {
    let scenario = comm_source_scenario();
    let ops = [guarded(receive(&["a"]), true), send("a", 1)];
    let played = play(&ops, &[0, 1], limited(scenario.limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::CommSource { row: 1 })
    );
    let (used, _) = recorded_use(&played.recording, &played.rows, None).expect("the record sums");
    assert!(used.admits(&comm_source_bound(1), &scenario.fitting));
    let (session, budget) = bind_played(&played, limited(scenario.fitting));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(values(&replayed), [Ok(false), differs()]);
    assert!(session.check_complete().await.is_err());
}

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC, test 5;
/// the review's trace of an unnamed row): lane K 6.1 `HonestLimitAccepted` and
/// `TruncatedRowsEncodable` (`LiveRow4`: a `Rejected` row with a granted introduction and no COMM
/// has `Admissible4(r) # {}`): the send on `b` holds after its granted introduction, the send on
/// `a` reaches the named `CommSource` refusal, and the refusal then refuses the source of the send
/// on `b`, whose pick passed its guard. The unnamed truncated row replays in either order, without
/// the bound check of the named row.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_honest_unnamed_truncated_row_on_a_guarded_continuation_replays() {
    let ops = [
        guarded(receive(&["b"]), true),
        receive(&["a"]),
        send("b", 2),
        send("a", 1),
    ];
    let limits = EvidenceUse {
        sources: 12,
        ..EvidenceUse::UNBOUNDED
    };
    let played = play_on(
        &ops,
        &[0, 1, 2, 3],
        limited(limits),
        Arc::new(Box::new(Matcher)),
        Some(2),
    )
    .await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::CommSource { row: 3 })
    );
    assert_eq!(values(&played.outcomes), [
        Ok(false),
        Ok(false),
        refused(),
        refused()
    ]);
    assert!(played.rows[2].introduction.is_some());
    assert_eq!(played.rows[2].comm, None);
    assert_eq!(
        played.rows[2].completion,
        RSpaceOperationCompletion::Rejected
    );
    let (used, _) = recorded_use(&played.recording, &played.rows, None).expect("the record sums");
    assert_eq!(used.sources, 8);
    assert!(!used.admits(&comm_source_bound(1), &limits));
    for order in [[0, 1, 2, 3], [0, 1, 3, 2]] {
        let (session, budget) = bind_played(&played, limited(limits));
        let replayed = replay_in_order(&session, &budget, &ops, &order).await;
        assert_eq!(replayed, played.outcomes);
        session
            .check_complete()
            .await
            .expect("the unnamed truncated row finds its guarded candidate");
    }
}

/// Added by the ca-canary merge of 2026-11-28 (CommSource guard ruling, amended 12:12 UTC, test 6):
/// lane K 6.1 `HonestLimitAccepted` (`NamedCheck4`, kind `CommSource`): an honest `CommSource`
/// refusal named on a receive whose own continuation has a guard replays.
#[tokio::test]
async fn a_named_comm_source_on_a_consume_with_its_own_guard_replays() {
    let scenario = comm_source_scenario();
    let ops = [send("a", 1), guarded(receive(&["a"]), true)];
    let played = play(&ops, &[0, 1], limited(scenario.limits)).await;
    assert_eq!(
        played.recording.limit,
        Some(RefusedEvent::CommSource { row: 1 })
    );
    assert_eq!(values(&played.outcomes), [Ok(false), refused()]);
    let (session, budget) = bind_played(&played, limited(scenario.limits));
    let replayed = replay_in_order(&session, &budget, &ops, &[0, 1]).await;
    assert_eq!(replayed, played.outcomes);
    session
        .check_complete()
        .await
        .expect("the CommSource search does not evaluate the receive's own guard");
}
