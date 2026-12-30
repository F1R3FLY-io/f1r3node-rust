// Reified RSpaces storage substrate (`SpaceStoreHandle` / `SpaceTxn`):
//   A — host parity of every operation shape (21 tests)
//   B — checkpoints, history read-through, and an LMDB round trip (5 tests)
//   C — rigged replay: the replay of a play log through transactions,
//       typed divergence, cut and dormant jobs, admission, and the host
//       replay of a transaction log
//   D — volatile sweep
//   E — reporting: the reporting space replays like replay and reports
//       like the host
//   F — review regressions and rule coverage: canonical channel order,
//       store identity, trigger-key pairing, lock coverage, one commit per
//       parent order, nested begin, sweep bookkeeping, peeks in replay
//   G — round-2 rules: repeated channels in sorted groups (FR-1'), parent
//       tracking per root evaluation (FR-5'), checks that cost O(changed
//       entries) (FR-7'), and the sweep's nested-transaction guard (FR-9')
//   H — round-3 rule FR-10 with decision 45 (Rule E): a peek fire removes
//       its stored non-persistent records as the host does and never stores
//       the incoming datum, the agent stores each removed record again (the
//       re-store) and offers a non-persistent incoming datum again (the
//       re-offer) as next produces of the transaction, and every result of
//       a fire keeps the host's flag
// The parity oracle runs each operation on a host `RSpace` and stages the
// same outcome on a twin through a transaction, then compares events, store
// contents and state roots. After a peek fire the oracle follows HEAD's peek
// path (`head_peek_path` in support.rs): HEAD's re-produce of each
// non-persistent result (`produce_peeks`) is the agent's next produce, the
// re-store of a removed record (decision 45, Rule E) or the re-offer of the
// incoming datum (FR-10). Every channel group is canonical: sorted
// (non-decreasing) by channel hash, which in the test universe is
// `b < d < c < a < v1 < v2`. A sorted group may repeat a channel.

#[path = "reified_space_store_handle/support.rs"]
mod support;

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::panic::AssertUnwindSafe;
use std::sync::Arc;

use futures::FutureExt;
use rspace_plus_plus::rspace::checkpoint::Checkpoint;
use rspace_plus_plus::rspace::errors::RSpaceError;
use rspace_plus_plus::rspace::hashing::blake2b256_hash::Blake2b256Hash;
use rspace_plus_plus::rspace::hashing::stable_hash_provider::{hash, hash_from_vec};
use rspace_plus_plus::rspace::internal::{Datum, WaitingContinuation};
use rspace_plus_plus::rspace::r#match::Match;
use rspace_plus_plus::rspace::operation_context::{self, CausalPath, OperationOrder};
use rspace_plus_plus::rspace::reporting_rspace::ReportingEvent;
use rspace_plus_plus::rspace::rspace::RSpace;
use rspace_plus_plus::rspace::rspace_interface::ISpace;
use rspace_plus_plus::rspace::shared::in_mem_store_manager::InMemoryStoreManager;
use rspace_plus_plus::rspace::shared::key_value_store_manager::KeyValueStoreManager;
use rspace_plus_plus::rspace::shared::lmdb_dir_store_manager::MB;
use rspace_plus_plus::rspace::shared::rspace_store_manager::mk_rspace_store_manager;
use rspace_plus_plus::rspace::space_store_handle::{
    ConsumeOutcome, OpSource, ParkOutcome, ProduceOutcome, RSpaceOperationSource, SpaceConsume,
    SpaceMode, SpaceOpReceipt, SpaceProduce, SpaceStoreHandle, SpaceTxnError, SweepReport,
    bind_candidate, incoming_candidate, sub_order,
};
use rspace_plus_plus::rspace::trace::event::{Consume, Event, IOEvent, Produce};
use serde::{Deserialize, Serialize};
use support::*;

struct Twin {
    host: Space,
    txn: Space,
}

async fn twin() -> Twin {
    Twin {
        host: play_space().await,
        txn: play_space().await,
    }
}

/// Host parity: equal contents through the `ISpace` getters, and equal event
/// logs and roots at a checkpoint.
async fn assert_parity(twin: &Twin) -> (Checkpoint, Checkpoint) {
    let groups = groups_of(&[&twin.host, &twin.txn]).await;
    assert_eq!(
        channel_view(&twin.txn, &universe(), &groups).await,
        channel_view(&twin.host, &universe(), &groups).await,
        "space contents"
    );
    let host = checkpoint(&twin.host).await;
    let txn = checkpoint(&twin.txn).await;
    assert_eq!(event_bytes(&txn.log), event_bytes(&host.log), "event log");
    assert_eq!(txn.root, host.root, "state root");
    (host, txn)
}

fn kinds(log: &[Event]) -> Vec<&'static str> {
    log.iter()
        .map(|event| match event {
            Event::IoEvent(IOEvent::Produce(_)) => "produce",
            Event::IoEvent(IOEvent::Consume(_)) => "consume",
            Event::Comm(_) => "comm",
        })
        .collect()
}

fn produce_source(channel: &str, data: &str, persist: bool) -> Produce {
    Produce::create(&s(channel), &s(data), persist)
}

fn consume_source(
    channels: &[&str],
    patterns: &[Pat],
    continuation: &str,
    persist: bool,
) -> Consume {
    Consume::create(&names(channels), &patterns.to_vec(), &s(continuation), persist)
}

fn datum(channel: &str, data: &str, persist: bool) -> Datum<String> {
    Datum::create(&s(channel), s(data), persist, data.len())
}

fn store_op(channel: &str, data: &str, persist: bool) -> SpaceProduce<String, Pat, String, String> {
    SpaceProduce {
        channel: s(channel),
        data: s(data),
        persist,
        outcome: ProduceOutcome::Store,
        own: false,
    }
}

fn park_op(
    channels: &[&str],
    patterns: Vec<Pat>,
    continuation: &str,
    persist: bool,
    peeks: BTreeSet<i32>,
) -> SpaceConsume<String, Pat, String, String> {
    SpaceConsume {
        channels: names(channels),
        patterns,
        continuation: s(continuation),
        persist,
        peeks,
        outcome: ConsumeOutcome::Park,
        own: false,
    }
}

fn fire_consume_op(
    channels: &[&str],
    patterns: Vec<Pat>,
    continuation: &str,
    candidates: Vec<Candidate>,
) -> SpaceConsume<String, Pat, String, String> {
    SpaceConsume {
        channels: names(channels),
        patterns,
        continuation: s(continuation),
        persist: false,
        peeks: BTreeSet::new(),
        outcome: ConsumeOutcome::Fire { data: candidates },
        own: false,
    }
}

// A consume that peeks every bind and fires with `candidates`, which bind
// stored records only.
fn peek_consume_op(
    channels: &[&str],
    patterns: Vec<Pat>,
    continuation: &str,
    candidates: Vec<Candidate>,
) -> SpaceConsume<String, Pat, String, String> {
    SpaceConsume {
        channels: names(channels),
        patterns,
        continuation: s(continuation),
        persist: false,
        peeks: (0..channels.len() as i32).collect(),
        outcome: ConsumeOutcome::Fire { data: candidates },
        own: false,
    }
}

// The produce counters of `sources` in the space behind `handle`, read in a
// transaction that stages nothing.
async fn counters_at(handle: &Handle, sources: &[Produce]) -> BTreeMap<Produce, i32> {
    let mut probe = handle.begin(&universe()).await.expect("begin a probe");
    probe
        .produce_counters(sources)
        .expect("read the produce counters")
}

fn single(groups: Vec<Op>) -> Vec<Vec<Op>> { vec![groups] }

fn each(ops: Vec<Op>) -> Vec<Vec<Op>> { ops.into_iter().map(|op| vec![op]).collect() }

// ---------------------------------------------------------------- Group A

#[tokio::test]
async fn space_store_handle_parity_produce_store() {
    let twin = twin().await;
    let groups = single(vec![
        Op::produce("a", "x", false),
        Op::produce("a", "x", false),
        Op::produce("b", "y", true),
    ]);
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    assert_eq!(receipts[0].ops, vec![
        SpaceOpReceipt::Stored {
            produce: produce_source("a", "x", false)
        },
        SpaceOpReceipt::Stored {
            produce: produce_source("a", "x", false)
        },
        SpaceOpReceipt::Stored {
            produce: produce_source("b", "y", true)
        },
    ]);
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["produce", "produce", "produce"]);
}

#[tokio::test]
async fn space_store_handle_parity_consume_park() {
    let twin = twin().await;
    // One channel order per channel set: the hot store keys continuations
    // by caller order but history keys sort them, so `[a, b]` and `[b, a]`
    // in one hot store fail the host's own checkpoint. The canonical order
    // of {a, b} is [b, a].
    let groups = single(vec![
        Op::consume(&["b", "a"], vec![Pat::Any, Pat::Any], "k", false),
        Op::consume(&["a"], vec![Pat::Exact(s("x"))], "k2", true),
        Op::consume(&["c", "a"], vec![Pat::Any, Pat::Any], "k3", false),
    ]);
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    assert!(
        receipts[0]
            .ops
            .iter()
            .all(|op| matches!(op, SpaceOpReceipt::Parked { .. }))
    );
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    assert_eq!(twin.txn.get_joins(s("a")).await, vec![
        names(&["c", "a"]),
        names(&["a"]),
        names(&["b", "a"])
    ]);
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["consume", "consume", "consume"]);
}

#[tokio::test]
async fn space_store_handle_parity_consume_fire() {
    let twin = twin().await;
    let groups =
        vec![vec![Op::produce("a", "x", false), Op::produce("b", "y", false)], vec![Op::consume(
            &["b", "a"],
            vec![Pat::Any, Pat::Any],
            "k",
            false,
        )]];
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    match &receipts[1].ops[0] {
        SpaceOpReceipt::Fired {
            comm,
            results,
            produce,
            continuation,
        } => {
            assert_eq!(produce, &None);
            assert_eq!(results.len(), 2);
            assert_eq!(continuation.channels, names(&["b", "a"]));
            assert_eq!(comm.produces.len(), 2);
        }
        other => panic!("expected a consume-side fire, got {:?}", other),
    }
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["produce", "produce", "consume", "comm"]);
}

#[tokio::test]
async fn space_store_handle_parity_produce_fire() {
    let twin = twin().await;
    let groups = vec![vec![Op::consume(&["a"], vec![Pat::Any], "k", false)], vec![Op::produce(
        "a", "x", false,
    )]];
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    match &receipts[1].ops[0] {
        SpaceOpReceipt::Fired {
            produce, results, ..
        } => {
            assert_eq!(produce, &Some(produce_source("a", "x", false)));
            assert_eq!(results[0].matched_datum, s("x"));
        }
        other => panic!("expected a produce-side fire, got {:?}", other),
    }
    assert!(twin.txn.get_joins(s("a")).await.is_empty());
    assert!(
        twin.txn
            .get_waiting_continuations(names(&["a"]))
            .await
            .is_empty()
    );
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["consume", "produce", "comm"]);
}

#[tokio::test]
async fn space_store_handle_parity_join_produce_fire() {
    let twin = twin().await;
    let groups = single(vec![
        Op::consume(&["b", "a"], vec![Pat::Any, Pat::Exact(s("x"))], "k", false),
        Op::produce("b", "z", false),
        Op::produce("a", "x", false),
    ]);
    let (plans, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    match &plans[0][2] {
        Planned::Produce {
            outcome: ProduceOutcome::Fire { data, .. },
            ..
        } => {
            let indices: Vec<i32> = data.iter().map(|candidate| candidate.datum_index).collect();
            assert_eq!(indices, vec![0, -1]);
        }
        other => panic!("expected a planned join fire, got {:?}", other),
    }
    assert!(matches!(receipts[0].ops[2], SpaceOpReceipt::Fired { .. }));
    for channel in ["a", "b"] {
        assert!(twin.txn.get_joins(s(channel)).await.is_empty());
        assert!(twin.txn.get_data(&s(channel)).await.is_empty());
    }
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    assert_parity(&twin).await;
}

#[tokio::test]
async fn space_store_handle_parity_persistent_continuation_keeps_join() {
    let twin = twin().await;
    let groups = vec![vec![Op::consume(&["a"], vec![Pat::Any], "k", true)], vec![
        Op::produce("a", "x", false),
        Op::produce("a", "y", false),
    ]];
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    assert!(
        receipts[1]
            .ops
            .iter()
            .all(|op| matches!(op, SpaceOpReceipt::Fired { .. }))
    );
    assert_eq!(twin.txn.get_joins(s("a")).await, vec![names(&["a"])]);
    assert_eq!(
        twin.txn
            .get_waiting_continuations(names(&["a"]))
            .await
            .len(),
        1
    );
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    assert_parity(&twin).await;
}

#[tokio::test]
async fn space_store_handle_parity_persistent_datum_retained() {
    let twin = twin().await;
    let groups = vec![vec![Op::produce("a", "x", true)], vec![
        Op::consume(&["a"], vec![Pat::Any], "k", false),
        Op::consume(&["a"], vec![Pat::Any], "k2", false),
    ]];
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    for op in &receipts[1].ops {
        match op {
            SpaceOpReceipt::Fired { comm, results, .. } => {
                assert!(results[0].persistent);
                assert_eq!(comm.times_repeated.get(&produce_source("a", "x", true)), Some(&0));
            }
            other => panic!("expected a fire, got {:?}", other),
        }
    }
    assert_eq!(twin.txn.get_data(&s("a")).await, vec![datum("a", "x", true)]);
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    assert_parity(&twin).await;
}

#[tokio::test]
async fn space_store_handle_parity_identical_produces_times_repeated() {
    let twin = twin().await;
    let consume = || Op::consume(&["a"], vec![Pat::Any], "k", false);
    let groups = vec![
        vec![Op::produce("a", "x", false), consume()],
        vec![Op::produce("a", "x", false), consume()],
        vec![Op::produce("a", "x", false), Op::produce("a", "x", false), consume(), consume()],
    ];
    run_guided(&twin.host, &twin.txn, &groups).await;
    let (_, txn) = assert_parity(&twin).await;
    let source = produce_source("a", "x", false);
    let times: Vec<i32> = comms_of(&txn.log)
        .iter()
        .map(|comm| {
            *comm
                .times_repeated
                .get(&source)
                .expect("the COMM counts its produce")
        })
        .collect();
    assert_eq!(times, vec![1, 2, 4, 4]);
}

#[tokio::test]
async fn space_store_handle_parity_counter_bump_shape() {
    let twin = twin().await;
    let groups = vec![vec![Op::produce("c", "0", false)], vec![
        Op::consume(&["c"], vec![Pat::Exact(s("0"))], "bump", false),
        Op::produce("c", "1", false),
    ]];
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    assert!(matches!(receipts[1].ops[0], SpaceOpReceipt::Fired { .. }));
    assert!(matches!(receipts[1].ops[1], SpaceOpReceipt::Stored { .. }));
    assert_eq!(twin.txn.get_data(&s("c")).await, vec![datum("c", "1", false)]);
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["produce", "consume", "comm", "produce"]);
}

#[tokio::test]
async fn space_store_handle_parity_identical_continuations() {
    let twin = twin().await;
    let groups = single(vec![
        Op::consume(&["a"], vec![Pat::Any], "k", false),
        Op::consume(&["a"], vec![Pat::Any], "k", false),
    ]);
    run_guided(&twin.host, &twin.txn, &groups).await;
    assert_eq!(
        twin.txn
            .get_waiting_continuations(names(&["a"]))
            .await
            .len(),
        2
    );
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["consume", "consume"]);
}

// A refused charge stops the commit at its operation, as a refused host
// operation stops a deploy. A refused issue leaves the operations before it
// applied. A refused result also leaves its own operation applied. The
// contents, the events and the root then equal those of the host program up
// to that point.
#[tokio::test]
async fn space_store_handle_parity_refused_charge_leaves_prefix() {
    let ops = vec![
        Op::consume(&["a"], vec![Pat::Any], "k1", false),
        Op::produce("a", "x", false),
        Op::consume(&["b"], vec![Pat::Any], "k2", false),
        Op::produce("b", "y", false),
        Op::produce("c", "z", false),
    ];
    let plans = plan_groups(&single(ops.clone())).await;
    for (refused, prefix, kind) in [(6usize, 3usize, ChargeKind::Issue), (7, 4, ChargeKind::Result)]
    {
        let twin = twin().await;
        run_host_ops(&twin.host, &ops[..prefix]).await;
        let charges = Charges::refusing(refused);
        let handle = SpaceStoreHandle::new(twin.txn.clone());
        let mut space_txn = handle.begin(&universe()).await.expect("begin");
        space_txn.set_charges(charges.boxed(false));
        for plan in &plans[0] {
            plan.stage(&mut space_txn).expect("stage");
        }
        assert_eq!(
            space_txn.commit().await,
            Err(SpaceTxnError::Host(RSpaceError::OutOfPhlogistons))
        );
        let records = charges.records();
        assert_eq!(records.len(), refused + 1);
        assert_eq!(records.last().map(|charge| (charge.kind, charge.index)), Some((kind, 3)));
        assert!(twin.txn.get_data(&s("c")).await.is_empty());
        assert_parity(&twin).await;
    }
}

#[tokio::test]
async fn space_store_handle_parity_sub_orders_distinct_and_flatten_in_sequence() {
    let order = |segments: Vec<(u64, u64)>| OperationOrder {
        session: [9; 32],
        path: CausalPath::from(segments),
    };
    let parent = order(vec![(4, 1), (0, 0), (2, 0)]);
    let next = order(vec![(4, 1), (0, 0), (3, 0)]);
    let before_op = Op::produce("b", "first", false);
    let group = vec![Op::consume(&["a"], vec![Pat::Any], "k", false), Op::produce("a", "x", false)];
    let after_op = Op::produce("b", "last", false);
    let plans = plan_groups(&[vec![before_op.clone()], group.clone()]).await;
    let twin = twin().await;

    operation_context::scope(parent.clone(), async {
        run_host(&twin.host, &before_op)
            .await
            .expect("host op before");
        run_host_ops(&twin.host, &group).await;
    })
    .await;
    operation_context::scope(next.clone(), async {
        run_host(&twin.host, &after_op)
            .await
            .expect("host op after");
    })
    .await;

    let charges = Charges::recording();
    let handle = SpaceStoreHandle::new(twin.txn.clone());
    operation_context::scope(parent.clone(), async {
        run_host(&twin.txn, &before_op)
            .await
            .expect("host op before");
        let mut space_txn = handle.begin(&universe()).await.expect("begin");
        space_txn.set_charges(charges.boxed(false));
        for plan in &plans[1] {
            plan.stage(&mut space_txn).expect("stage");
        }
        space_txn.commit().await.expect("commit");
    })
    .await;
    operation_context::scope(next.clone(), async {
        run_host(&twin.txn, &after_op).await.expect("host op after");
    })
    .await;

    let orders: Vec<(ChargeKind, Option<OperationOrder>)> = charges
        .records()
        .into_iter()
        .map(|charge| (charge.kind, charge.order))
        .collect();
    assert_eq!(orders, vec![
        (ChargeKind::Issue, Some(sub_order(&parent, 0))),
        (ChargeKind::Result, Some(sub_order(&parent, 0))),
        (ChargeKind::Issue, Some(sub_order(&parent, 1))),
        (ChargeKind::Result, Some(sub_order(&parent, 1))),
    ]);
    let sequence = [parent.clone(), sub_order(&parent, 0), sub_order(&parent, 1), next.clone()];
    assert!(sequence.windows(2).all(|pair| pair[0] < pair[1]));
    assert_parity(&twin).await;
}

// HEAD's peek path (reduce.rs:1021-1047, 1092-1099 and `produce_peeks`,
// 1149-1170): a peek fire removes its bound non-persistent records in the
// host, and the reducer produces each one again. The consume-side peek on `a`
// removes the stored x in the space as well, and the agent stores x again
// right after the fire (the re-store, decision 45, Rule E). The produce-side
// peek on `b` does not store `y`, and the agent offers `y` again as the next
// produce, which stores it (the re-offer, FR-10). Both re-produces have
// HEAD's events and produce counters, and every result keeps
// the host's flag.
#[tokio::test]
async fn space_store_handle_peek_events_equal_host_and_restores() {
    let twin = twin().await;
    let groups = vec![
        vec![Op::produce("a", "x", false)],
        vec![Op::peek(&["a"], vec![Pat::Any], "k")],
        vec![Op::peek(&["b"], vec![Pat::Any], "k2")],
        vec![Op::produce("b", "y", false)],
    ];
    let (plans, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    assert_eq!(plans.iter().map(Vec::len).collect::<Vec<_>>(), vec![1, 2, 1, 2]);
    let x = produce_source("a", "x", false);
    let y = produce_source("b", "y", false);
    match (&receipts[1].ops[..], &receipts[3].ops[..]) {
        (
            [
                SpaceOpReceipt::Fired {
                    results: peeked,
                    comm: consume_comm,
                    produce: None,
                    ..
                },
                SpaceOpReceipt::Stored { produce: restored },
            ],
            [
                SpaceOpReceipt::Fired {
                    results: sent,
                    comm: produce_comm,
                    produce,
                    ..
                },
                SpaceOpReceipt::Stored { produce: reoffered },
            ],
        ) => {
            assert_eq!(peeked.len(), 1);
            assert!(!peeked[0].persistent);
            assert_eq!(consume_comm.peeks, BTreeSet::from([0]));
            assert_eq!(consume_comm.times_repeated, BTreeMap::from([(x.clone(), 1)]));
            assert_eq!(restored, &x);
            assert_eq!(produce_comm.peeks, BTreeSet::from([0]));
            assert_eq!(sent.len(), 1);
            assert!(!sent[0].persistent);
            assert_eq!(produce, &Some(y.clone()));
            assert_eq!(reoffered, &y);
        }
        other => {
            panic!("expected the peek fires with the re-store and the re-offer, got {:?}", other)
        }
    }
    let state = logical_state(&twin.txn);
    assert_eq!(state, logical_state(&twin.host));
    assert_eq!(
        state.data,
        BTreeMap::from([
            (s("a"), vec![bincode::serialize(&datum("a", "x", false)).expect("bytes")]),
            (s("b"), vec![bincode::serialize(&datum("b", "y", false)).expect("bytes")]),
        ])
    );
    assert!(state.continuations.is_empty());
    assert!(state.joins.is_empty());
    let sources = [x.clone(), y.clone()];
    let counters = counters_at(&SpaceStoreHandle::new(twin.txn.clone()), &sources).await;
    assert_eq!(counters, counters_at(&SpaceStoreHandle::new(twin.host.clone()), &sources).await);
    assert_eq!(counters, BTreeMap::from([(x, 2), (y, 2)]));
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec![
        "produce", "consume", "comm", "produce", "consume", "produce", "comm", "produce"
    ]);
}

#[tokio::test]
async fn space_store_handle_rejects_mixed_arrow_join() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    let partial = BTreeSet::from([0]);
    assert_eq!(
        txn.consume(park_op(&["b", "a"], vec![Pat::Any, Pat::Any], "k", false, partial.clone()))
            .err(),
        Some(SpaceTxnError::MixedArrowJoin {
            binds: 2,
            peeks: partial,
        })
    );
    assert_eq!(txn.commit().await.expect("commit").ops, vec![]);

    space
        .consume(names(&["b", "a"]), vec![Pat::Any, Pat::Any], s("k2"), false, BTreeSet::from([1]))
        .await
        .expect("park a host continuation with one peek");
    let waiting = space.get_waiting_continuations(names(&["b", "a"])).await;
    let mut txn = handle.begin(&universe()).await.expect("begin");
    let fire = SpaceProduce {
        channel: s("a"),
        data: s("x"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b", "a"]),
            continuation: waiting[0].clone(),
            data: vec![incoming_candidate(
                s("a"),
                produce_source("a", "x", false),
                s("x"),
                false,
                s("x"),
            )],
        },
        own: false,
    };
    assert_eq!(
        txn.produce(fire).err(),
        Some(SpaceTxnError::MixedArrowJoin {
            binds: 2,
            peeks: BTreeSet::from([1]),
        })
    );
    assert_eq!(txn.commit().await.expect("commit").ops, vec![]);
    assert_eq!(kinds(&space.take_event_log().await), vec!["consume"]);
}

#[tokio::test]
async fn space_store_handle_rejects_candidate_not_in_view() {
    let space = play_space().await;
    run_host_ops(&space, &[
        Op::produce("a", "x", false),
        Op::consume(&["b"], vec![Pat::Any], "k", false),
    ])
    .await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    let stored = txn.data(&s("a")).expect("read a")[0].clone();

    let absent = datum("a", "zzz", false);
    let wrong_record = fire_consume_op(&["a"], vec![Pat::Any], "k1", vec![bind_candidate(
        s("a"),
        &absent,
        s("zzz"),
        0,
    )]);
    assert_eq!(
        txn.consume(wrong_record).err(),
        Some(SpaceTxnError::NotInView("a stored candidate record"))
    );
    let wrong_index = fire_consume_op(&["a"], vec![Pat::Any], "k1", vec![bind_candidate(
        s("a"),
        &stored,
        s("x"),
        5,
    )]);
    assert_eq!(
        txn.consume(wrong_index).err(),
        Some(SpaceTxnError::NotInView("a stored candidate index"))
    );
    // A sorted group may repeat its channel (FR-1'), but each occurrence
    // binds its own record: a non-persistent record binds once per COMM.
    let twice = fire_consume_op(&["a", "a"], vec![Pat::Any, Pat::Any], "k1", vec![
        bind_candidate(s("a"), &stored, s("x"), 0),
        bind_candidate(s("a"), &stored, s("x"), 0),
    ]);
    assert_eq!(
        txn.consume(twice).err(),
        Some(SpaceTxnError::NotInView("a non-persistent record bound twice"))
    );
    let foreign =
        waiting_continuation(&names(&["b"]), &vec![Pat::Any], &s("other"), false, BTreeSet::new());
    let wrong_continuation = SpaceProduce {
        channel: s("b"),
        data: s("y"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b"]),
            continuation: foreign,
            data: vec![incoming_candidate(
                s("b"),
                produce_source("b", "y", false),
                s("y"),
                false,
                s("y"),
            )],
        },
        own: false,
    };
    assert_eq!(
        txn.produce(wrong_continuation).err(),
        Some(SpaceTxnError::NotInView("the waiting continuation"))
    );

    let valid = fire_consume_op(&["a"], vec![Pat::Any], "k1", vec![bind_candidate(
        s("a"),
        &stored,
        s("x"),
        0,
    )]);
    txn.consume(valid)
        .expect("a valid fire after the rejections");
    let receipt = txn.commit().await.expect("commit");
    assert_eq!(receipt.ops.len(), 1);
    assert!(space.get_data(&s("a")).await.is_empty());
}

#[tokio::test]
async fn space_store_handle_rejects_installed_channel() {
    let space = play_space().await;
    space
        .install(names(&["sys"]), vec![Pat::Any], s("system"))
        .await
        .expect("install a system continuation");
    let handle = SpaceStoreHandle::new(space.clone());
    let mut lock_keys = universe();
    lock_keys.push(s("sys"));
    let mut txn = handle.begin(&lock_keys).await.expect("begin");
    assert_eq!(txn.data(&s("sys")).err(), Some(SpaceTxnError::InstalledChannel));
    assert_eq!(txn.continuations(&names(&["sys"])).err(), Some(SpaceTxnError::InstalledChannel));
    assert_eq!(txn.joins(&s("sys")).err(), Some(SpaceTxnError::InstalledChannel));
    assert_eq!(
        txn.produce(store_op("sys", "x", false)).err(),
        Some(SpaceTxnError::InstalledChannel)
    );
    assert_eq!(
        txn.consume(park_op(&["sys", "a"], vec![Pat::Any, Pat::Any], "k", false, BTreeSet::new()))
            .err(),
        Some(SpaceTxnError::InstalledChannel)
    );
    assert_eq!(txn.commit().await.expect("commit").ops, vec![]);
    assert_eq!(handle.sweep_volatile(&names(&["sys"])).await, Err(SpaceTxnError::InstalledChannel));
    assert_eq!(space.get_waiting_continuations(names(&["sys"])).await.len(), 1);
}

#[tokio::test]
async fn space_store_handle_abort_is_inert() {
    let setup = vec![Op::produce("a", "x", false), Op::consume(&["b"], vec![Pat::Any], "k", false)];
    let reference = play_space().await;
    run_host_ops(&reference, &setup).await;
    let space = play_space().await;
    run_host_ops(&space, &setup).await;
    let handle = SpaceStoreHandle::new(space.clone());
    let source = produce_source("a", "x", false);
    let counter = |txn: &mut Txn| {
        txn.produce_counters(std::slice::from_ref(&source))
            .expect("read the counters")
    };
    let mut probe = handle.begin(&universe()).await.expect("begin");
    let counters_before = counter(&mut probe);
    drop(probe);
    let state_before = logical_state(&space);

    {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        txn.produce(store_op("a", "y", false))
            .expect("stage a store");
        let stored = txn.data(&s("a")).expect("read a")[1].clone();
        txn.consume(fire_consume_op(&["a"], vec![Pat::Any], "k2", vec![bind_candidate(
            s("a"),
            &stored,
            s("x"),
            1,
        )]))
        .expect("stage a fire");
        txn.consume(park_op(&["c"], vec![Pat::Any], "k3", false, BTreeSet::new()))
            .expect("stage a park");
        assert_eq!(counter(&mut txn).get(&source), Some(&1));
    }

    let mut probe = handle
        .begin(&universe())
        .now_or_never()
        .expect("the dropped transaction released its locks")
        .expect("begin");
    assert_eq!(counter(&mut probe), counters_before);
    drop(probe);
    assert_eq!(logical_state(&space), state_before);
    assert_eq!(kinds(&space.take_event_log().await), vec!["produce", "consume"]);
    assert_eq!(checkpoint(&space).await.root, checkpoint(&reference).await.root);
}

#[tokio::test]
async fn space_store_handle_view_reads_staged_effects() {
    let space = play_space().await;
    run_host_ops(&space, &[Op::produce("a", "x", false)]).await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    assert_eq!(txn.mode(), SpaceMode::Play);
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![datum("a", "x", false)]);

    txn.produce(store_op("a", "y", false))
        .expect("stage a store");
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![
        datum("a", "y", false),
        datum("a", "x", false)
    ]);
    let y = produce_source("a", "y", false);
    let x = produce_source("a", "x", false);
    assert_eq!(
        txn.produce_counters(&[x.clone(), y.clone()]),
        Ok(BTreeMap::from([(x.clone(), 1), (y.clone(), 1)]))
    );

    txn.consume(park_op(&["b"], vec![Pat::Any], "k", false, BTreeSet::new()))
        .expect("stage a park");
    let waiting =
        waiting_continuation(&names(&["b"]), &vec![Pat::Any], &s("k"), false, BTreeSet::new());
    assert_eq!(owned(txn.continuations(&names(&["b"])).expect("read b")), vec![waiting.clone()]);
    assert_eq!(txn.joins(&s("b")).expect("read b joins"), &[names(&["b"])]);

    txn.consume(fire_consume_op(&["a"], vec![Pat::Any], "k2", vec![bind_candidate(
        s("a"),
        &datum("a", "x", false),
        s("x"),
        1,
    )]))
    .expect("stage a consume fire");
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![datum("a", "y", false)]);

    let fire = SpaceProduce {
        channel: s("b"),
        data: s("z"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b"]),
            continuation: waiting,
            data: vec![incoming_candidate(
                s("b"),
                produce_source("b", "z", false),
                s("z"),
                false,
                s("z"),
            )],
        },
        own: false,
    };
    let staged = txn.produce(fire).expect("stage a produce fire");
    assert!(staged.comm.is_some());
    assert!(
        txn.continuations(&names(&["b"]))
            .expect("read b")
            .is_empty()
    );
    assert!(txn.joins(&s("b")).expect("read b joins").is_empty());
    assert!(txn.data(&s("b")).expect("read b").is_empty());

    txn.commit().await.expect("commit");
    assert_eq!(space.get_data(&s("a")).await, vec![datum("a", "y", false)]);
    assert!(space.get_data(&s("b")).await.is_empty());
    assert!(space.get_joins(s("b")).await.is_empty());
    assert!(
        space
            .get_waiting_continuations(names(&["b"]))
            .await
            .is_empty()
    );
}

#[tokio::test]
async fn space_store_handle_commit_twice_is_finished() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.produce(store_op("a", "x", false)).expect("stage");
    assert_eq!(txn.commit().await.expect("commit").ops.len(), 1);
    assert_eq!(txn.commit().await, Err(SpaceTxnError::Finished));
    assert_eq!(txn.data(&s("a")).err(), Some(SpaceTxnError::Finished));
    assert_eq!(txn.joins(&s("a")).err(), Some(SpaceTxnError::Finished));
    assert_eq!(txn.produce(store_op("a", "y", false)).err(), Some(SpaceTxnError::Finished));
    assert_eq!(
        txn.consume(park_op(&["a"], vec![Pat::Any], "k", false, BTreeSet::new()))
            .err(),
        Some(SpaceTxnError::Finished)
    );
    assert_eq!(space.get_data(&s("a")).await, vec![datum("a", "x", false)]);
    assert_eq!(
        txn.produce_counters(&[produce_source("a", "x", false)]),
        Ok(BTreeMap::from([(produce_source("a", "x", false), 1)]))
    );
}

#[tokio::test]
async fn space_store_handle_store_swap_fails_closed() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.produce(store_op("a", "x", false)).expect("stage");
    let soft = space.create_soft_checkpoint().await;
    space
        .revert_to_soft_checkpoint(soft)
        .await
        .expect("swap the hot store");
    assert_eq!(txn.commit().await, Err(SpaceTxnError::StoreSwapped));
    assert!(space.get_data(&s("a")).await.is_empty());
    assert!(space.take_event_log().await.is_empty());
}

// Transactions of different tasks on the same lock keys serialize; a second
// `begin` in the same task fails closed instead (see the nested-begin test).
#[tokio::test]
async fn space_store_handle_begin_serializes_same_lock_keys() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let keys = names(&["a"]);

    let first = handle.begin(&keys).await.expect("begin the first");
    let waiting_handle = handle.clone();
    let waiting_keys = keys.clone();
    let second = tokio::spawn(async move {
        let mut txn = waiting_handle
            .begin(&waiting_keys)
            .await
            .expect("begin the second");
        txn.produce(store_op("a", "x", false)).expect("stage");
        txn.commit().await.map(|receipt| receipt.ops.len())
    });
    tokio::task::yield_now().await;
    assert!(!second.is_finished());
    drop(first);
    assert_eq!(second.await.expect("join the second"), Ok(1));

    let third_handle = handle.clone();
    let third_keys = keys.clone();
    let mut held = handle.begin(&keys).await.expect("begin again");
    let third =
        tokio::spawn(async move { third_handle.begin(&third_keys).await.map(|txn| txn.mode()) });
    tokio::task::yield_now().await;
    assert!(!third.is_finished());
    held.produce(store_op("a", "y", false)).expect("stage");
    held.commit().await.expect("commit releases the locks");
    assert_eq!(third.await.expect("join the third"), Ok(SpaceMode::Play));
    assert_eq!(
        handle.begin(&[]).await.err(),
        Some(SpaceTxnError::InvalidOperation("lock keys must not be empty"))
    );
    assert_eq!(space.get_data(&s("a")).await.len(), 2);
}

// ---------------------------------------------------------------- Group B

#[tokio::test]
async fn space_store_handle_checkpoint_root_and_log_equal_host() {
    let twin = twin().await;
    let first = vec![
        vec![
            Op::produce("a", "x", false),
            Op::consume(&["b", "a"], vec![Pat::Any, Pat::Any], "k", false),
        ],
        vec![Op::produce("b", "y", false)],
        vec![
            Op::consume(&["c"], vec![Pat::Any], "k2", true),
            Op::produce("c", "z", false),
            Op::produce("c", "w", true),
        ],
    ];
    run_guided(&twin.host, &twin.txn, &first).await;
    let (host, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log).len(), kinds(&host.log).len());
    assert_ne!(txn.root, checkpoint(&play_space().await).await.root);

    let second = vec![vec![Op::consume(&["a"], vec![Pat::Any], "k3", false)], vec![
        Op::produce("a", "q", false),
        Op::produce("c", "u", false),
    ]];
    run_guided(&twin.host, &twin.txn, &second).await;
    assert_parity(&twin).await;
}

#[tokio::test]
async fn space_store_handle_history_read_through_after_reset() {
    let twin = twin().await;
    let setup = vec![
        Op::produce("a", "x", false),
        Op::produce("a", "y", false),
        Op::consume(&["b"], vec![Pat::Any], "k", false),
        Op::consume(&["d", "c"], vec![Pat::Any, Pat::Any], "k2", false),
    ];
    let mut roots = Vec::with_capacity(2);
    for space in [&twin.host, &twin.txn] {
        run_host_ops(space, &setup).await;
        let persisted = checkpoint(space).await;
        space
            .reset(&persisted.root)
            .await
            .expect("reset to the root");
        roots.push(persisted.root);
    }
    assert_eq!(roots[0], roots[1]);

    let handle = SpaceStoreHandle::new(twin.txn.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    assert_eq!(txn.data(&s("a")).expect("read a").len(), 2);
    assert_eq!(txn.continuations(&names(&["b"])).expect("read b").len(), 1);
    assert_eq!(txn.joins(&s("c")).expect("read c joins"), &[names(&["d", "c"])]);
    drop(txn);

    let groups = vec![
        vec![Op::produce("b", "z", false), Op::consume(&["a"], vec![Pat::Any], "k3", false)],
        vec![Op::produce("c", "u", false), Op::produce("d", "w", false)],
    ];
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    assert!(matches!(receipts[0].ops[0], SpaceOpReceipt::Fired { .. }));
    assert!(matches!(receipts[0].ops[1], SpaceOpReceipt::Fired { .. }));
    assert!(matches!(receipts[1].ops[1], SpaceOpReceipt::Fired { .. }));
    assert_parity(&twin).await;
}

#[tokio::test]
async fn space_store_handle_soft_checkpoint_revert_discards_commit() {
    let twin = twin().await;
    let setup = vec![Op::produce("a", "x", false)];
    run_host_ops(&twin.host, &setup).await;
    run_host_ops(&twin.txn, &setup).await;
    let host_soft = twin.host.create_soft_checkpoint().await;
    let txn_soft = twin.txn.create_soft_checkpoint().await;
    let groups = single(vec![
        Op::produce("a", "y", false),
        Op::consume(&["a"], vec![Pat::Exact(s("x"))], "k", false),
    ]);
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    receipts_ok(receipts);
    assert_eq!(twin.txn.get_data(&s("a")).await, vec![datum("a", "y", false)]);

    twin.host
        .revert_to_soft_checkpoint(host_soft)
        .await
        .expect("revert the host");
    twin.txn
        .revert_to_soft_checkpoint(txn_soft)
        .await
        .expect("revert the transaction space");
    assert_eq!(twin.txn.get_data(&s("a")).await, vec![datum("a", "x", false)]);
    let handle = SpaceStoreHandle::new(twin.txn.clone());
    let mut probe = handle.begin(&universe()).await.expect("begin");
    let x = produce_source("a", "x", false);
    let y = produce_source("a", "y", false);
    assert_eq!(
        probe.produce_counters(&[x.clone(), y.clone()]),
        Ok(BTreeMap::from([(x, 1), (y, 0)]))
    );
    drop(probe);
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["produce"]);
}

#[tokio::test]
async fn space_store_handle_root_leaf_record_count_reads_root() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    assert_eq!(handle.root_leaf_record_count(&s("a")), Ok(0));
    run_host_ops(&space, &[
        Op::produce("a", "x", false),
        Op::produce("a", "y", false),
        Op::produce("a", "z", true),
    ])
    .await;
    assert_eq!(handle.root_leaf_record_count(&s("a")), Ok(0));
    let first = checkpoint(&space).await;
    assert_eq!(handle.root_leaf_record_count(&s("a")), Ok(3));
    let history = space.get_history_repository();
    let reader = history
        .get_history_reader(&first.root)
        .expect("read the root");
    assert_eq!(
        reader
            .get_data_proj_binary(&hash(&s("a")))
            .expect("read the leaf")
            .len(),
        3
    );

    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.produce(store_op("a", "w", false)).expect("stage");
    txn.commit().await.expect("commit");
    assert_eq!(handle.root_leaf_record_count(&s("a")), Ok(3));
    checkpoint(&space).await;
    assert_eq!(handle.root_leaf_record_count(&s("a")), Ok(4));
    assert_eq!(handle.root_leaf_record_count(&s("b")), Ok(0));
}

/// Map size of each LMDB environment of the round-trip test.
const LMDB_MAP_SIZE: usize = 64 * MB;

/// What a checkpoint persists, read through the substrate: the history root,
/// the universe through the `ISpace` getters and through a transaction view,
/// and the record count of each channel's leaf at the root.
#[derive(Debug, PartialEq, Eq)]
struct PersistedState {
    root: Blake2b256Hash,
    getters: ChannelView,
    txn_view: ChannelView,
    root_leaf_counts: Vec<u64>,
}

async fn persisted_state(space: &Space, handle: &Handle) -> PersistedState {
    let channels = universe();
    let groups = groups_of(&[space]).await;
    let getters = channel_view(space, &channels, &groups).await;
    let mut txn = handle
        .begin(&channels)
        .await
        .expect("begin a read transaction");
    let mut data = Vec::with_capacity(channels.len());
    let mut joins = Vec::with_capacity(channels.len());
    for channel in &channels {
        data.push(
            txn.data(channel)
                .expect("read data in the transaction view")
                .iter()
                .map(|record| bincode::serialize(&**record).expect("serialize a datum"))
                .collect(),
        );
        joins.push(
            txn.joins(channel)
                .expect("read joins in the transaction view")
                .to_vec(),
        );
    }
    let mut continuations = Vec::with_capacity(groups.len());
    for group in &groups {
        continuations.push(
            txn.continuations(group)
                .expect("read continuations in the transaction view")
                .iter()
                .map(|wk| bincode::serialize(&**wk).expect("serialize a continuation"))
                .collect(),
        );
    }
    drop(txn);
    let root_leaf_counts = channels
        .iter()
        .map(|channel| {
            handle
                .root_leaf_record_count(channel)
                .expect("count the root leaf")
        })
        .collect();
    PersistedState {
        root: space.get_history_repository().root(),
        getters,
        txn_view: (data, continuations, joins),
        root_leaf_counts,
    }
}

// A checkpoint of an LMDB-backed space survives the close of its directory:
// after every space, store and environment handle is dropped, a new store
// manager and a new space over the same directory, reset to the checkpoint
// root, read the same data, continuations, joins, root and root leaf record
// counts. A `ca-canary` history repository starts at the empty root, and the
// reset accepts only a root that the roots store keeps. The directory honors
// TMPDIR.
#[tokio::test]
async fn space_store_handle_lmdb_checkpoint_round_trip() {
    let directory = tempfile::Builder::new()
        .prefix("rrs-lmdb-checkpoint-")
        .tempdir()
        .expect("create the LMDB directory");
    let join = names(&["d", "c"]);

    let mut stores = mk_rspace_store_manager(directory.path().to_path_buf(), LMDB_MAP_SIZE);
    let space: Space = RSpace::create(
        stores
            .r_space_stores()
            .await
            .expect("open the LMDB RSpace stores"),
        Arc::new(Box::new(PatMatch)),
    )
    .expect("create the LMDB RSpace");
    let empty_root = space.get_history_repository().root();
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.produce(store_op("a", "x", false))
        .expect("stage the datum");
    txn.consume(park_op(&["d", "c"], vec![Pat::Any, Pat::Any], "k", false, BTreeSet::new()))
        .expect("stage the join");
    txn.commit().await.expect("commit");
    let persisted = checkpoint(&space).await;
    assert_ne!(persisted.root, empty_root, "the checkpoint persists the commit");
    assert_eq!(space.get_data(&s("a")).await, vec![datum("a", "x", false)]);
    assert_eq!(space.get_waiting_continuations(join.clone()).await.len(), 1);
    for channel in ["c", "d"] {
        assert_eq!(space.get_joins(s(channel)).await, vec![join.clone()]);
    }
    assert_eq!(handle.root_leaf_record_count(&s("a")), Ok(1));
    let before = persisted_state(&space, &handle).await;
    let released = Arc::downgrade(&space.get_history_repository());
    drop(txn);
    drop(handle);
    drop(space);
    drop(stores);
    assert!(
        released.upgrade().is_none(),
        "dropping the space and its handle releases the history repository"
    );

    let mut stores = mk_rspace_store_manager(directory.path().to_path_buf(), LMDB_MAP_SIZE);
    let reopened: Space = RSpace::create(
        stores
            .r_space_stores()
            .await
            .expect("reopen the LMDB RSpace stores"),
        Arc::new(Box::new(PatMatch)),
    )
    .expect("create the reopened RSpace");
    assert_eq!(
        reopened.get_history_repository().root(),
        empty_root,
        "a reopened space starts at the empty root"
    );
    reopened
        .reset(&persisted.root)
        .await
        .expect("the roots store keeps the checkpoint root");
    let handle = SpaceStoreHandle::new(reopened.clone());
    assert_eq!(persisted_state(&reopened, &handle).await, before);
    drop(handle);
    drop(reopened);
    drop(stores);
    directory.close().expect("remove the LMDB directory");
}

// ---------------------------------------------------------------- Group C

fn replay_groups() -> Vec<Vec<Op>> {
    vec![
        vec![Op::consume(&["a"], vec![Pat::Any], "k", false), Op::produce("b", "y", false)],
        vec![Op::produce("a", "x", false), Op::consume(&["b"], vec![Pat::Any], "k2", false)],
        vec![
            Op::consume(&["d", "c"], vec![Pat::Exact(s("w")), Pat::Any], "k3", true),
            Op::produce("d", "w", false),
            Op::produce("c", "u", false),
            Op::produce("d", "w", false),
        ],
        vec![Op::produce("a", "x", false), Op::produce("a", "x", false)],
        vec![Op::consume(&["a"], vec![Pat::Any], "k", false)],
    ]
}

#[tokio::test]
async fn space_store_handle_host_replay_accepts_txn_play_log() {
    let groups = replay_groups();
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    rig(&replay, &start.root, &played.log).await;
    run_host_ops(&replay, &flatten(&groups)).await;
    replay
        .check_replay_data()
        .await
        .expect("the host replay pairs every COMM");
    assert_eq!(checkpoint(&replay).await.root, played.root);
}

// Added by decision 102 (plan v4 C3b) and by plan v4 errata (V4-12): play
// follows no recorded row. `recorded_comms` gives None, and the declaration,
// CHECK-READY and the mark of a leading anchor change nothing.
#[tokio::test]
async fn space_store_handle_play_follows_no_recorded_row() {
    let plans = plan_groups(&[vec![Op::produce("a", "x", false)]]).await;
    let (play, _) = play_and_replay().await;
    let mut txn = SpaceStoreHandle::new(play.clone())
        .begin(&universe())
        .await
        .expect("begin");
    let x = produce_source("a", "x", false);
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Produce(&x)), None);
    txn.declare_own(OpSource::Produce(x.clone()), &s(CONFIG))
        .expect("play accepts the declaration");
    assert_eq!(txn.check_ready(None), Ok(()), "play needs no CHECK-READY");
    plans[0][0].stage(&mut txn).expect("stage x");
    txn.mark_leading_anchor();
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Produce(&x)), None);
    let receipt = txn.commit().await.expect("commit");
    assert!(matches!(receipt.ops.as_slice(), [SpaceOpReceipt::Stored { .. }]));
}

#[tokio::test]
async fn space_store_handle_replay_pairs_play_log() {
    let groups = replay_groups();
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    let played_receipts =
        receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    assert!(!comms_of(&played.log).is_empty());

    rig(&replay, &start.root, &played.log).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    assert_eq!(handle.mode(), SpaceMode::Replay);
    let replayed_receipts = receipts_ok(run_plans(&handle, &plans).await);
    assert_eq!(replayed_receipts, played_receipts);
    assert!(replay_bindings(&replay).is_empty());
    let replayed = checkpoint(&replay).await;
    assert_eq!(replayed.root, played.root);
}

#[tokio::test]
async fn space_store_handle_txn_replay_accepts_host_play_log() {
    let groups = replay_groups();
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    run_host_ops(&play, &flatten(&groups)).await;
    let played = checkpoint(&play).await;
    rig(&replay, &start.root, &played.log).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(replay.clone()), &plans).await);
    replay
        .check_replay_data()
        .await
        .expect("the transaction replay pairs every COMM");
    assert_eq!(checkpoint(&replay).await.root, played.root);
}

// The transaction replay and the host replay of one host play log reach the
// same hot store, the same bindings and the same root. Each one pairs every
// COMM.
#[tokio::test]
async fn space_store_handle_replay_state_equals_host_replay() {
    let groups = replay_groups();
    let plans = plan_groups(&groups).await;
    let (play, host_replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    run_host_ops(&play, &flatten(&groups)).await;
    let played = checkpoint(&play).await;
    let txn_replay = replay_over(&play);
    rig(&host_replay, &start.root, &played.log).await;
    run_host_ops(&host_replay, &flatten(&groups)).await;
    rig(&txn_replay, &start.root, &played.log).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(txn_replay.clone()), &plans).await);
    assert_eq!(replay_state(&txn_replay).sorted(), replay_state(&host_replay).sorted());
    assert_eq!(replay_bindings(&txn_replay), replay_bindings(&host_replay));
    host_replay
        .check_replay_data()
        .await
        .expect("the host replay pairs every COMM");
    txn_replay
        .check_replay_data()
        .await
        .expect("the transaction replay pairs every COMM");
    let host_replayed = checkpoint(&host_replay).await;
    let txn_replayed = checkpoint(&txn_replay).await;
    assert_eq!(txn_replayed.root, host_replayed.root);
    assert_eq!(txn_replayed.root, played.root);
}

// H4 (decision 36): a replay fire on its recorded row whose COMM differs from
// the recorded COMM stages. The commit fails with the typed
// `ReplayDivergence` of the staged COMM. Here the fire takes the other of two
// waiters. The store before the fire stays applied. The fire logs, applies and
// unbinds nothing, and no counter changes. A new job with the recorded fire
// then reaches the play root.
#[tokio::test]
async fn space_store_handle_replay_divergence_is_typed_at_commit() {
    let groups = vec![
        vec![Op::consume(&["a"], vec![Pat::Any], "k1", false)],
        vec![Op::consume(&["a"], vec![Pat::Any], "k2", false)],
        vec![Op::produce("b", "w", false), Op::produce("a", "x", false)],
    ];
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    rig(&replay, &start.root, &played.log).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    receipts_ok(run_plans(&handle, &plans[..2]).await);
    let divergent = match &plans[2][1] {
        Planned::Produce {
            channel,
            data,
            persist,
            outcome:
                ProduceOutcome::Fire {
                    channels,
                    continuation,
                    data: candidates,
                },
        } => {
            let other = match continuation.continuation.as_str() {
                "k1" => "k2",
                _ => "k1",
            };
            Planned::Produce {
                channel: channel.clone(),
                data: data.clone(),
                persist: *persist,
                outcome: ProduceOutcome::Fire {
                    channels: channels.clone(),
                    continuation: waiting_continuation(
                        channels,
                        &vec![Pat::Any],
                        &s(other),
                        false,
                        BTreeSet::new(),
                    ),
                    data: candidates.clone(),
                },
            }
        }
        other => panic!("expected a planned fire, got {:?}", other),
    };
    let x = produce_source("a", "x", false);
    let bindings = replay_bindings(&replay);
    let counters = counters_at(&handle, std::slice::from_ref(&x)).await;
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_group(&mut txn, &plans[2]).expect("the job is ready");
    plans[2][0]
        .stage_expected(&mut txn)
        .expect("stage the store");
    let recorded = txn
        .recorded_comms(RSpaceOperationSource::Produce(&x))
        .expect("the fire has a matched row");
    let comm = divergent
        .stage(&mut txn)
        .expect("the other waiter stages on the recorded row")
        .comm
        .expect("the fire has a COMM");
    assert_ne!(vec![comm.clone()], recorded);
    assert_eq!(comm.produces, vec![x.clone()]);
    assert_eq!(txn.commit().await, Err(SpaceTxnError::ReplayDivergence(Box::new(comm))));
    assert_eq!(replay.get_data(&s("b")).await, vec![datum("b", "w", false)]);
    assert!(replay.get_data(&s("a")).await.is_empty());
    assert_eq!(replay.get_waiting_continuations(names(&["a"])).await.len(), 2);
    assert_eq!(replay_bindings(&replay), bindings);
    assert_eq!(counters_at(&handle, std::slice::from_ref(&x)).await, counters);
    receipts_ok(run_plans(&handle, &[vec![plans[2][1].clone()]]).await);
    assert!(replay_bindings(&replay).is_empty());
    assert_eq!(checkpoint(&replay).await.root, played.root);
}

// A job that stages a store where its record holds a fire finds no matching
// row. The staging ends the record. The commit applies the park before it and
// cuts the job. `check_replay_data` then reports the unpaired COMM and the cut
// ticket, so the checkpoint fails.
#[tokio::test]
async fn space_store_handle_replay_unpaired_comm_fails_check_replay_data() {
    let groups =
        each(vec![Op::consume(&["a"], vec![Pat::Any], "k", false), Op::produce("a", "x", false)]);
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    rig(&replay, &start.root, &played.log).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_group(&mut txn, &plans[0]).expect("the park is ready");
    plans[0][0]
        .stage_expected(&mut txn)
        .expect("stage the park");
    assert!(matches!(txn.produce(store_op("a", "x", false)), Err(SpaceTxnError::RecordEnded)));
    assert_eq!(txn.commit().await, Err(SpaceTxnError::RecordCut));
    assert_eq!(replay.get_waiting_continuations(names(&["a"])).await.len(), 1);
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent { leftover, .. }) => assert!(
            leftover
                .iter()
                .any(|entry| entry.contains("position: Some(0)") && entry.contains("missing: []")),
            "{leftover:?}"
        ),
        other => panic!("expected the unpaired COMM and the cut ticket, got {other:?}"),
    }
    assert!(replay.create_checkpoint().await.is_err());
}

// Rule R5 in replay: `admits` accepts a record for a recorded COMM only when
// the COMM names the source of the record. The repetition that the COMM
// records must also equal the staged counter of that source, plus one for the
// incoming produce. `recorded_comms` gives the COMM of the row of a source at
// the cursor. Play gives none.
#[tokio::test]
async fn space_store_handle_replay_consult_admits_matches_host_rule() {
    let groups = vec![
        vec![
            Op::produce("a", "x", false),
            Op::produce("a", "x", false),
            Op::consume(&["a"], vec![Pat::Any], "k", false),
        ],
        vec![Op::produce("a", "x", false), Op::consume(&["a"], vec![Pat::Any], "k", false)],
        vec![Op::consume(&["b"], vec![Pat::Any], "k2", false), Op::produce("b", "y", false)],
    ];
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    let host_replay = replay_over(&play);
    rig(&host_replay, &start.root, &played.log).await;
    run_host_ops(&host_replay, &flatten(&groups)).await;
    host_replay
        .check_replay_data()
        .await
        .expect("the host rule accepts the log");
    let mut play_probe = SpaceStoreHandle::new(play.clone())
        .begin(&universe())
        .await
        .expect("begin");
    let k = consume_source(&["a"], &[Pat::Any], "k", false);
    assert_eq!(play_probe.recorded_comms(RSpaceOperationSource::Consume(&k)), None);
    drop(play_probe);
    let x = produce_source("a", "x", false);
    let comm_with = |count: i32| {
        comms_of(&played.log)
            .into_iter()
            .find(|comm| comm.consume == k && comm.times_repeated.get(&x) == Some(&count))
            .expect("a recorded COMM of k with that count")
    };
    let (two, three) = (comm_with(2), comm_with(3));
    let record = datum("a", "x", false);
    rig(&replay, &start.root, &played.log).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let all: Vec<Planned> = plans.iter().flatten().cloned().collect();
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_group(&mut txn, &all).expect("the job is ready");
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Consume(&k)), None);
    plans[0][0].stage_expected(&mut txn).expect("stage");
    plans[0][1].stage_expected(&mut txn).expect("stage");
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Consume(&k)), Some(vec![two.clone()]));
    assert_eq!(txn.admits(&two, &record, false), Ok(true));
    assert_eq!(txn.admits(&three, &record, false), Ok(false));
    plans[0][2]
        .stage_expected(&mut txn)
        .expect("stage the fire that pairs times 2");
    plans[1][0].stage_expected(&mut txn).expect("stage");
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Consume(&k)), Some(vec![three.clone()]));
    assert_eq!(txn.admits(&three, &record, false), Ok(true));
    assert_eq!(txn.admits(&two, &record, false), Ok(false));
    plans[1][1]
        .stage_expected(&mut txn)
        .expect("stage the fire that pairs times 3");
    plans[2][0]
        .stage_expected(&mut txn)
        .expect("stage the park");
    let y = produce_source("b", "y", false);
    let produced = txn
        .recorded_comms(RSpaceOperationSource::Produce(&y))
        .expect("the produce has a matched row");
    assert_eq!(produced.len(), 1);
    let incoming = datum("b", "y", false);
    assert_eq!(txn.admits(&produced[0], &incoming, true), Ok(true));
    assert_eq!(txn.admits(&produced[0], &incoming, false), Ok(false));
    plans[2][1]
        .stage_expected(&mut txn)
        .expect("stage the produce fire");
    txn.commit().await.expect("commit");
    assert_eq!(checkpoint(&replay).await.root, played.root);
}

#[tokio::test]
async fn space_store_handle_replay_cross_channel_comm_pairs_once() {
    let (play, replay) = play_and_replay().await;
    let persistent_foreign = datum("d", "m", true);
    let linear_foreign = datum("b", "n", false);
    play.get_store()
        .put_datum(&s("c"), persistent_foreign.clone());
    play.get_store().put_datum(&s("a"), linear_foreign.clone());
    run_host_ops(&play, &[Op::consume(&["d", "a"], vec![Pat::Any, Pat::Any], "k2", false)]).await;
    let pre = checkpoint(&play).await;

    let consume_fire = || {
        fire_consume_op(&["c"], vec![Pat::Any], "k", vec![bind_candidate(
            s("c"),
            &persistent_foreign,
            s("m"),
            0,
        )])
    };
    let joined = waiting_continuation(
        &names(&["d", "a"]),
        &vec![Pat::Any, Pat::Any],
        &s("k2"),
        false,
        BTreeSet::new(),
    );
    let produce_fire = || SpaceProduce {
        channel: s("d"),
        data: s("q"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&["d", "a"]),
            continuation: joined.clone(),
            data: vec![
                incoming_candidate(s("d"), produce_source("d", "q", false), s("q"), false, s("q")),
                bind_candidate(s("a"), &linear_foreign, s("n"), 0),
            ],
        },
        own: false,
    };

    let play_handle = SpaceStoreHandle::new(play.clone());
    let mut txn = play_handle.begin(&universe()).await.expect("begin");
    let consumed = txn.consume(consume_fire()).expect("stage the consume fire");
    let produced = txn.produce(produce_fire()).expect("stage the produce fire");
    txn.commit().await.expect("commit");
    let block = checkpoint(&play).await;
    let consumed = consumed.comm.expect("a COMM");
    let produced = produced.comm.expect("a COMM");
    assert_eq!(consumed.consume.channel_hashes, vec![hash(&s("c"))]);
    assert_eq!(consumed.produces[0].channel_hash, hash(&s("d")));
    assert!(
        produced
            .produces
            .iter()
            .any(|produce| produce.channel_hash == hash(&s("b")))
    );

    // Each COMM pairs once (decision 36). The job of the consume fire follows
    // its row. A second copy of the fire finds no row, so the staging ends the
    // record and the commit cuts the job. The first fire stays applied and
    // unbound. The produce fire then pairs in its own job, and only the cut
    // ticket is left. A clean replay of both fires reaches the block root.
    rig(&replay, &pre.root, &block.log).await;
    assert_eq!(
        replay_bindings(&replay).len(),
        2,
        "one key per COMM: the logged consume and the logged produce"
    );
    let handle = SpaceStoreHandle::new(replay.clone());
    let k = consume_source(&["c"], &[Pat::Any], "k", false);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(&mut txn, OpSource::Consume(k.clone()))
        .expect("the job of the consume fire is ready");
    assert_eq!(
        txn.recorded_comms(RSpaceOperationSource::Consume(&k)),
        Some(vec![consumed.clone()])
    );
    txn.consume(consume_fire())
        .expect("the fire pairs at its row");
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Consume(&k)), None);
    assert!(matches!(txn.consume(consume_fire()), Err(SpaceTxnError::RecordEnded)));
    assert_eq!(txn.commit().await, Err(SpaceTxnError::RecordCut));
    let produce_key = bincode::serialize(&IOEvent::Produce(produce_source("d", "q", false)))
        .expect("serialize the produce key");
    assert_eq!(
        replay_bindings(&replay)
            .into_iter()
            .map(|(key, _)| key)
            .collect::<Vec<_>>(),
        vec![produce_key],
        "the first fire unbinds its COMM, and the produce fire keeps its own"
    );
    assert_eq!(replay.get_data(&s("a")).await, vec![linear_foreign.clone()]);
    assert_eq!(replay.get_waiting_continuations(names(&["d", "a"])).await, vec![joined.clone()]);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(&mut txn, OpSource::Produce(produce_source("d", "q", false)))
        .expect("the job of the produce fire is ready");
    txn.produce(produce_fire())
        .expect("the fire pairs at its row");
    txn.commit().await.expect("commit");
    assert!(replay_bindings(&replay).is_empty());
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover,
        }) => assert!(
            leftover[0].contains("position: Some(0)") && leftover[0].contains("missing: []"),
            "{leftover:?}"
        ),
        other => panic!("expected only the cut ticket, got {other:?}"),
    }
    let clean = replay_over(&play);
    rig(&clean, &pre.root, &block.log).await;
    let mut txn = SpaceStoreHandle::new(clean.clone())
        .begin(&universe())
        .await
        .expect("begin");
    ready_own(&mut txn, OpSource::Consume(k.clone())).expect("the clean job is ready");
    txn.consume(consume_fire()).expect("stage the consume fire");
    txn.produce(produce_fire()).expect("stage the produce fire");
    txn.commit().await.expect("commit");
    assert_eq!(checkpoint(&clean).await.root, block.root);

    // A COMM whose produce list repeats a produce comes from a consume on a
    // group that repeats a channel and binds one persistent record twice.
    // `rig` binds it once per occurrence under that produce key, and
    // `recorded_comms` reports it once. A space stages the same sorted group
    // (FR-1') and pairs the COMM once under its consume key.
    let repeated = datum("b", "z", true);
    let twice = || {
        fire_consume_op(&["b", "b"], vec![Pat::Any, Pat::Any], "k4", vec![
            bind_candidate(s("b"), &repeated, s("z"), 0),
            bind_candidate(s("b"), &repeated, s("z"), 0),
        ])
    };
    let mut txn = play_handle.begin(&universe()).await.expect("begin");
    txn.produce(store_op("b", "z", true))
        .expect("stage a store");
    txn.commit().await.expect("commit");
    let consumed_twice = play
        .consume(names(&["b", "b"]), vec![Pat::Any, Pat::Any], s("k4"), false, BTreeSet::new())
        .await
        .expect("the host consumes on a repeated group");
    assert!(consumed_twice.is_some());
    let second = checkpoint(&play).await;
    let doubled = comms_of(&second.log)
        .pop()
        .expect("the repeated COMM is logged");
    assert_eq!(doubled.produces, vec![repeated.source.clone(), repeated.source.clone()]);
    let k4 = consume_source(&["b", "b"], &[Pat::Any, Pat::Any], "k4", false);

    rig(&replay, &block.root, &second.log).await;
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(&mut txn, OpSource::Produce(repeated.source.clone())).expect("the job is ready");
    txn.produce(store_op("b", "z", true))
        .expect("stage a store");
    assert_eq!(
        txn.recorded_comms(RSpaceOperationSource::Consume(&k4)),
        Some(vec![doubled.clone()])
    );
    let paired = txn
        .consume(twice())
        .expect("the space pairs the repeated COMM");
    assert_eq!(paired.comm, Some(doubled.clone()));
    let receipt = txn.commit().await.expect("commit");
    match &receipt.ops[1] {
        SpaceOpReceipt::Fired { results, .. } => {
            assert_eq!(results.len(), 2);
            assert!(results.iter().all(|result| result.persistent));
        }
        other => panic!("expected the repeated fire, got {:?}", other),
    }
    assert!(replay_bindings(&replay).is_empty());
    assert_eq!(replay.get_data(&s("b")).await, vec![repeated.clone()]);
    assert_eq!(checkpoint(&replay).await.root, second.root);

    // The repeated COMM pairs once: a second copy of the repeated fire finds no
    // row. The staging ends the record. The commit cuts the job after the store
    // and the first fire, which stay applied. A new rig drops the earlier cut
    // ticket (base edit E3).
    rig(&replay, &block.root, &second.log).await;
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(&mut txn, OpSource::Produce(repeated.source.clone())).expect("the job is ready");
    txn.produce(store_op("b", "z", true))
        .expect("stage a store");
    txn.consume(twice())
        .expect("the space pairs the repeated COMM");
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Consume(&k4)), None);
    assert!(matches!(txn.consume(twice()), Err(SpaceTxnError::RecordEnded)));
    assert_eq!(txn.commit().await, Err(SpaceTxnError::RecordCut));
    assert!(replay_bindings(&replay).is_empty());
    assert_eq!(replay.get_data(&s("b")).await, vec![repeated.clone()]);
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent {
            leftover_count: 1,
            leftover,
        }) => {
            assert!(leftover[0].contains("position: Some(0)"), "{leftover:?}")
        }
        other => panic!("expected only the cut ticket, got {other:?}"),
    }

    // Control: host replay pairs the same COMM through its own consume.
    let host_replay = replay_over(&play);
    rig(&host_replay, &block.root, &second.log).await;
    run_host_ops(&host_replay, &[Op::produce("b", "z", true)]).await;
    host_replay
        .consume(names(&["b", "b"]), vec![Pat::Any, Pat::Any], s("k4"), false, BTreeSet::new())
        .await
        .expect("the host replay pairs the repeated COMM");
    assert!(replay_bindings(&host_replay).is_empty());
    assert_eq!(checkpoint(&host_replay).await.root, second.root);
}

// Decision 36 (H23, T6) and plan R.10: a deploy that runs out of phlo at any
// charge replays to the outcome of play. For each position n of a charge, the
// charges of play refuse their n-th call. Play keeps its log, as Casper keeps
// the log of a failed deploy. Replay, rigged with that log, refuses its own
// n-th call. Each job charges the issue of its first operation before its
// transaction (step 1 of R.4).
// An operation whose issue play refused logged no event, so its staging in
// replay ends the record. The commit then charges that issue, which refuses,
// so no job is cut. Replay fails with the error of play at the same charge,
// makes the charges of play, reaches the state of play and uses every event.
// Without the refusal, the same replay cuts a job or finds a job dormant, and
// `check_replay_data` fails. The last position is past every charge.
#[tokio::test]
async fn space_store_handle_replay_reproduces_play_rejection() {
    let mut groups = replay_groups();
    groups.push(vec![
        Op::peek(&["v1"], vec![Pat::Any], "kp"),
        Op::produce("v1", "z", false),
        Op::consume(&["v1"], vec![Pat::Any], "kv", false),
    ]);
    let plans = plan_groups(&groups).await;
    let counted = play_space().await;
    let counter = Charges::recording();
    receipts_ok(run_until_failure(&SpaceStoreHandle::new(counted.clone()), &plans, &counter).await);
    let calls = counter.records().len();
    let (mut cuts, mut dormant) = (0usize, 0usize);
    for n in 0..=calls {
        let (play, replay) = play_and_replay().await;
        let start = checkpoint(&play).await;
        let play_charges = Charges::refusing(n);
        let played =
            run_until_failure(&SpaceStoreHandle::new(play.clone()), &plans, &play_charges).await;
        let log = play.take_event_log().await;
        match n == calls {
            true => assert!(played.iter().all(Result::is_ok), "n = {n}: play commits everything"),
            false => assert_eq!(
                played.last(),
                Some(&Err(SpaceTxnError::Host(RSpaceError::OutOfPhlogistons))),
                "n = {n}: play fails at its n-th charge"
            ),
        }
        let replay_charges = Charges::refusing(n);
        rig(&replay, &start.root, &log).await;
        let replayed =
            run_until_failure(&SpaceStoreHandle::new(replay.clone()), &plans, &replay_charges)
                .await;
        assert_eq!(replayed, played, "n = {n}: the outcome");
        assert_eq!(replay_charges.records(), play_charges.records(), "n = {n}: the charges");
        assert_eq!(replay_state(&replay), logical_state(&play), "n = {n}: the state");
        if let Err(error) = replay.check_replay_data().await {
            panic!("n = {n}: replay uses every recorded event: {error:?}");
        }
        if n + 1 < calls {
            let unrefused = replay_over(&play);
            rig(&unrefused, &start.root, &log).await;
            let free = run_until_failure(
                &SpaceStoreHandle::new(unrefused.clone()),
                &plans,
                &Charges::recording(),
            )
            .await;
            match free.last() {
                Some(Err(SpaceTxnError::RecordCut)) => cuts += 1,
                Some(Err(SpaceTxnError::NotReady(_))) => dormant += 1,
                other => {
                    panic!("n = {n}: an unrefused replay of a failed deploy ends with {other:?}")
                }
            }
            assert!(
                matches!(
                    unrefused.check_replay_data().await,
                    Err(RSpaceError::UnusedCommEvent { .. })
                ),
                "n = {n}: the unrefused replay leaves a ticket"
            );
        }
    }
    assert!(cuts > 0, "the sweep cuts a job");
    assert!(dormant > 0, "the sweep leaves a dormant job");
}

// ---------------------------------------------------------------- Group D

fn volatile_groups() -> Vec<Vec<Op>> {
    vec![
        vec![
            Op::produce("v1", "x", false),
            Op::consume(&["v1", "v2"], vec![Pat::Exact(s("never")), Pat::Any], "k", false),
            Op::produce("a", "durable", false),
        ],
        vec![
            Op::consume(&["v2"], vec![Pat::Exact(s("never"))], "k2", true),
            Op::produce("v2", "y", false),
            Op::consume(&["d"], vec![Pat::Any], "k3", false),
        ],
    ]
}

fn durable_ops() -> Vec<Op> {
    vec![Op::produce("a", "durable", false), Op::consume(&["d"], vec![Pat::Any], "k3", false)]
}

// The groups of `volatile_groups` without the records of the volatile
// channels. No record of a volatile channel matches a waiting consume there,
// so the same continuations and join entries wait.
fn volatile_groups_without_volatile_data() -> Vec<Vec<Op>> {
    vec![
        vec![
            Op::consume(&["v1", "v2"], vec![Pat::Exact(s("never")), Pat::Any], "k", false),
            Op::produce("a", "durable", false),
        ],
        vec![
            Op::consume(&["v2"], vec![Pat::Exact(s("never"))], "k2", true),
            Op::consume(&["d"], vec![Pat::Any], "k3", false),
        ],
    ]
}

// Changed by the base change to ca-canary (owner ruling B10): the sweep is
// the data-only sweep of ca-canary. It removes the volatile records and keeps
// the waiting continuations and the join entries.
#[tokio::test]
async fn space_store_handle_sweep_removes_data_and_keeps_continuations_and_joins() {
    let space = play_space().await;
    let plans = plan_groups(&volatile_groups()).await;
    let handle = SpaceStoreHandle::new(space.clone());
    receipts_ok(run_plans(&handle, &plans).await);
    assert_eq!(space.get_joins(s("v2")).await.len(), 2);
    let groups = [names(&["v1", "v2"]), names(&["v2"]), names(&["v1"])];
    let mut waiting = Vec::with_capacity(groups.len());
    for group in &groups {
        waiting.push(space.get_waiting_continuations(group.clone()).await);
    }
    assert_eq!(waiting.iter().map(Vec::len).collect::<Vec<_>>(), vec![1, 1, 0]);
    let joins = (space.get_joins(s("v1")).await, space.get_joins(s("v2")).await);
    let report = handle
        .sweep_volatile(&names(&["v1", "v2"]))
        .await
        .expect("sweep");
    assert_eq!(report, SweepReport {
        channels: 2,
        data: 2,
    });
    for channel in ["v1", "v2"] {
        assert!(space.get_data(&s(channel)).await.is_empty());
    }
    assert_eq!((space.get_joins(s("v1")).await, space.get_joins(s("v2")).await), joins);
    for (group, before) in groups.iter().zip(&waiting) {
        assert_eq!(&space.get_waiting_continuations(group.clone()).await, before);
    }
    assert_eq!(space.get_data(&s("a")).await.len(), 1);
}

// Changed by the base change to ca-canary (owner ruling B10): the root after
// the data-only sweep is the root of the same operations without the records
// of the volatile channels. The waiting continuations and the join entries of
// the volatile channels stay in the trie, so the root differs from the root
// of the durable operations alone.
#[tokio::test]
async fn space_store_handle_sweep_removes_only_the_volatile_data_from_the_root() {
    let durable = play_space().await;
    run_host_ops(&durable, &durable_ops()).await;
    let reference = play_space().await;
    let kept = plan_groups(&volatile_groups_without_volatile_data()).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(reference.clone()), &kept).await);
    let space = play_space().await;
    let plans = plan_groups(&volatile_groups()).await;
    let handle = SpaceStoreHandle::new(space.clone());
    receipts_ok(run_plans(&handle, &plans).await);
    handle
        .sweep_volatile(&names(&["v1", "v2"]))
        .await
        .expect("sweep");
    let swept = checkpoint(&space).await;
    let expected = checkpoint(&reference).await;
    assert_eq!(swept.root, expected.root);
    assert_ne!(swept.root, checkpoint(&durable).await.root);
    assert!(kinds(&swept.log).len() > kinds(&expected.log).len());
}

#[tokio::test]
async fn space_store_handle_sweep_leaves_durable_channels_untouched() {
    let space = play_space().await;
    let plans = plan_groups(&volatile_groups()).await;
    let handle = SpaceStoreHandle::new(space.clone());
    receipts_ok(run_plans(&handle, &plans).await);
    let durable = names(&["a", "b", "c", "d"]);
    let durable_groups = vec![names(&["d"]), names(&["a"])];
    let before = channel_view(&space, &durable, &durable_groups).await;
    handle
        .sweep_volatile(&names(&["v1", "v2"]))
        .await
        .expect("sweep");
    assert_eq!(channel_view(&space, &durable, &durable_groups).await, before);
    assert_eq!(space.get_joins(s("d")).await, vec![names(&["d"])]);
}

#[tokio::test]
async fn space_store_handle_sweep_rejects_mixed_join_group() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.consume(park_op(&["d", "v1"], vec![Pat::Any, Pat::Any], "k", false, BTreeSet::new()))
        .expect("stage a join across the boundary");
    txn.commit().await.expect("commit");
    let state = logical_state(&space);
    assert_eq!(
        handle.sweep_volatile(&names(&["v1"])).await,
        Err(SpaceTxnError::SweepCrossesDurable)
    );
    assert_eq!(logical_state(&space), state);

    run_host_ops(&space, &[Op::produce("v2", "persisted", false)]).await;
    checkpoint(&space).await;
    assert_eq!(
        handle.sweep_volatile(&names(&["v2"])).await,
        Err(SpaceTxnError::SweepTouchesPersisted)
    );
    assert_eq!(space.get_data(&s("v2")).await.len(), 1);
}

#[tokio::test]
async fn space_store_handle_sweep_play_and_replay_agree() {
    let plans = plan_groups(&volatile_groups()).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    let play_handle = SpaceStoreHandle::new(play.clone());
    receipts_ok(run_plans(&play_handle, &plans).await);
    let played_report = play_handle
        .sweep_volatile(&names(&["v1", "v2"]))
        .await
        .expect("sweep in play");
    let played = checkpoint(&play).await;

    rig(&replay, &start.root, &played.log).await;
    let replay_handle = SpaceStoreHandle::new(replay.clone());
    receipts_ok(run_plans(&replay_handle, &plans).await);
    let replayed_report = replay_handle
        .sweep_volatile(&names(&["v1", "v2"]))
        .await
        .expect("sweep in replay");
    let replayed = checkpoint(&replay).await;
    assert_eq!(replayed_report, played_report);
    assert_eq!(replayed.root, played.root);
}

#[tokio::test]
async fn space_store_handle_sweep_emits_no_events() {
    let space = play_space().await;
    let plans = plan_groups(&volatile_groups()).await;
    let handle = SpaceStoreHandle::new(space.clone());
    receipts_ok(run_plans(&handle, &plans).await);
    let played = space.take_event_log().await;
    assert!(!played.is_empty());
    let report = handle
        .sweep_volatile(&names(&["v1", "v2"]))
        .await
        .expect("sweep");
    assert!(report.data > 0);
    assert!(space.take_event_log().await.is_empty());
}

// Changed by the base change to ca-canary (owner ruling B10): the data-only
// sweep keeps every join entry, also a join entry with no continuation. The
// `ca-canary` host has no operation that leaves such an entry
// (`ISpace::remove_all_continuations` is not ported there), so the test puts
// the join entries into the hot store itself.
#[tokio::test]
async fn space_store_handle_sweep_keeps_join_entries() {
    let space = play_space().await;
    for channel in ["v1", "v2"] {
        space
            .get_store()
            .put_join(&s(channel), &names(&["v1", "v2"]));
    }
    assert!(
        space
            .get_waiting_continuations(names(&["v1", "v2"]))
            .await
            .is_empty()
    );
    assert_eq!(space.get_joins(s("v1")).await, vec![names(&["v1", "v2"])]);
    assert_eq!(space.get_joins(s("v2")).await, vec![names(&["v1", "v2"])]);

    let report = SpaceStoreHandle::new(space.clone())
        .sweep_volatile(&names(&["v1", "v2"]))
        .await
        .expect("sweep the volatile channels");
    assert_eq!(report, SweepReport {
        channels: 2,
        data: 0,
    });
    assert_eq!(space.get_joins(s("v1")).await, vec![names(&["v1", "v2"])]);
    assert_eq!(space.get_joins(s("v2")).await, vec![names(&["v1", "v2"])]);
}

// ---------------------------------------------------------------- Group E

#[tokio::test]
async fn space_store_handle_reporting_pairs_like_replay() {
    let groups = replay_groups();
    let plans = plan_groups(&groups).await;
    let play = play_space().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    let replay = replay_over(&play);
    let reporting = reporting_over(&play);
    rig(&replay, &start.root, &played.log).await;
    reporting
        .rig_and_reset(start.root.clone(), played.log.clone())
        .await
        .expect("rig the reporting space");

    let replay_receipts =
        receipts_ok(run_plans(&SpaceStoreHandle::new(replay.clone()), &plans).await);
    let reporting_handle = SpaceStoreHandle::new(reporting.clone());
    assert_eq!(reporting_handle.mode(), SpaceMode::Reporting);
    let reporting_receipts = receipts_ok(run_plans(&reporting_handle, &plans).await);
    assert_eq!(reporting_receipts, replay_receipts);
    let replayed = checkpoint(&replay).await;
    let reported = ISpace::create_checkpoint(&reporting)
        .await
        .expect("checkpoint the reporting space");
    assert_eq!(reported.root, replayed.root);
    assert_eq!(reported.root, played.root);
}

#[tokio::test]
async fn space_store_handle_reporting_records_txn_events_like_host() {
    let groups = replay_groups();
    let plans = plan_groups(&groups).await;
    let play = play_space().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    let by_host = reporting_over(&play);
    let by_txn = reporting_over(&play);
    for reporting in [&by_host, &by_txn] {
        reporting
            .rig_and_reset(start.root.clone(), played.log.clone())
            .await
            .expect("rig the reporting space");
    }
    run_host_ops(&by_host, &flatten(&groups)).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(by_txn.clone()), &plans).await);
    let host_report = by_host.get_report().expect("host report");
    let txn_report = by_txn.get_report().expect("transaction report");
    assert!(!txn_report.is_empty());
    assert!(
        txn_report
            .iter()
            .flat_map(|batch| batch.events.iter())
            .any(|event| matches!(event, ReportingEvent::ReportingComm(_)))
    );
    assert_eq!(txn_report, host_report);
}

#[tokio::test]
async fn space_store_handle_reporting_shares_inner_replay_state() {
    let groups = replay_groups();
    let plans = plan_groups(&groups).await;
    let play = play_space().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let groups_view = groups_of(&[&play]).await;
    let expected = channel_view(&play, &universe(), &groups_view).await;
    let played = checkpoint(&play).await;
    let reporting = reporting_over(&play);
    reporting
        .rig_and_reset(start.root.clone(), played.log.clone())
        .await
        .expect("rig the reporting space");

    let handle = SpaceStoreHandle::new(reporting.clone());
    receipts_ok(run_plans(&handle, &plans).await);
    assert_eq!(channel_view(&reporting, &universe(), &groups_view).await, expected);
    reporting
        .check_replay_data()
        .await
        .expect("the transactions consumed the inner replay bindings");
    let mut txn = handle.begin(&universe()).await.expect("begin");
    assert_eq!(txn.mode(), SpaceMode::Reporting);
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), reporting.get_data(&s("a")).await);
}

// ---------------------------------------------------------------- Group F

fn permuted(group: &[String]) -> Vec<String> {
    let mut permuted = group.to_vec();
    permuted.reverse();
    permuted
}

fn produced(channel: &str, data: &str) -> Event {
    Event::IoEvent(IOEvent::Produce(produce_source(channel, data, false)))
}

// Review F-ORDER-2: a transaction that only reads the permuted key of a
// stored group leaves the checkpoint intact. The read fails closed before
// any hot-store access, so no entry appears under the permuted key.
#[tokio::test]
async fn space_store_handle_permuted_read_keeps_checkpoint() {
    let group = canonical(&["a", "b"]);
    let reference = play_space().await;
    let space = play_space().await;
    for target in [&reference, &space] {
        target
            .consume(group.clone(), vec![Pat::Any, Pat::Any], s("k"), false, BTreeSet::new())
            .await
            .expect("park on the canonical group");
    }
    let handle = SpaceStoreHandle::new(space.clone());
    let keys = continuation_keys(&**space.get_store());
    {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        assert_eq!(
            txn.continuations(&permuted(&group)).err(),
            Some(SpaceTxnError::NonCanonicalChannelOrder)
        );
        let unsorted_repeat = vec![group[0].clone(), group[1].clone(), group[0].clone()];
        assert_eq!(
            txn.continuations(&unsorted_repeat).err(),
            Some(SpaceTxnError::NonCanonicalChannelOrder)
        );
        assert_eq!(
            txn.continuations(&group)
                .expect("read the canonical group")
                .len(),
            1
        );
    }
    assert_eq!(continuation_keys(&**space.get_store()), keys);
    assert_eq!(logical_state(&space), logical_state(&reference));
    assert_eq!(checkpoint(&space).await.root, checkpoint(&reference).await.root);
}

// Review F-ORDER-3: an aborted transaction that stages operations on the
// permuted key of a stored group leaves the checkpoint intact.
#[tokio::test]
async fn space_store_handle_permuted_stage_keeps_checkpoint() {
    let group = canonical(&["a", "b"]);
    let reversed = permuted(&group);
    let reference = play_space().await;
    let space = play_space().await;
    for target in [&reference, &space] {
        run_host_ops(target, &[
            Op::produce("a", "x", false),
            Op::consume(&["b", "a"], vec![Pat::Any, Pat::Exact(s("never"))], "k", false),
        ])
        .await;
    }
    let handle = SpaceStoreHandle::new(space.clone());
    let keys = continuation_keys(&**space.get_store());
    {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        let stored = (*txn.data(&s("a")).expect("read a")[0]).clone();
        let non_canonical = Some(SpaceTxnError::NonCanonicalChannelOrder);
        assert_eq!(
            txn.consume(park_op(
                &["a", "b"],
                vec![Pat::Any, Pat::Any],
                "k2",
                false,
                BTreeSet::new()
            ))
            .err(),
            non_canonical
        );
        assert_eq!(
            txn.consume(fire_consume_op(&["a", "b"], vec![Pat::Any, Pat::Any], "k3", vec![
                bind_candidate(s("a"), &stored, s("x"), 0),
                bind_candidate(s("b"), &stored, s("x"), 0),
            ]))
            .err(),
            non_canonical
        );
        let waiting = (*txn.continuations(&group).expect("read the canonical group")[0]).clone();
        let fire = SpaceProduce {
            channel: s("b"),
            data: s("y"),
            persist: false,
            outcome: ProduceOutcome::Fire {
                channels: reversed.clone(),
                continuation: waiting,
                data: vec![
                    bind_candidate(s("a"), &stored, s("x"), 0),
                    incoming_candidate(
                        s("b"),
                        produce_source("b", "y", false),
                        s("y"),
                        false,
                        s("y"),
                    ),
                ],
            },
            own: false,
        };
        assert_eq!(txn.produce(fire).err(), non_canonical);
        txn.consume(park_op(&["b", "a"], vec![Pat::Any, Pat::Any], "k4", false, BTreeSet::new()))
            .expect("the transaction stays usable");
    }
    assert_eq!(continuation_keys(&**space.get_store()), keys);
    assert_eq!(logical_state(&space), logical_state(&reference));
    assert_eq!(checkpoint(&space).await.root, checkpoint(&reference).await.root);
}

// Review F-ORDER-4: a park on the permuted order of a staged group is
// rejected, so the store holds one group. Changed by the base change to
// ca-canary (owner ruling B10): the data-only sweep keeps that group. So the
// checkpoint equals the checkpoint of the accepted park alone.
#[tokio::test]
async fn space_store_handle_permuted_park_rejected_then_sweep_keeps_checkpoint() {
    let reference = play_space().await;
    let reference_handle = SpaceStoreHandle::new(reference.clone());
    let mut accepted = reference_handle
        .begin(&universe())
        .await
        .expect("begin the reference");
    accepted
        .consume(park_op(&["v1", "v2"], vec![Pat::Any, Pat::Any], "k1", false, BTreeSet::new()))
        .expect("stage [v1, v2] in the reference");
    accepted.commit().await.expect("commit the reference");
    let accepted_root = checkpoint(&reference).await.root;
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.consume(park_op(&["v1", "v2"], vec![Pat::Any, Pat::Any], "k1", false, BTreeSet::new()))
        .expect("stage [v1, v2]");
    assert_eq!(
        txn.consume(park_op(&["v2", "v1"], vec![Pat::Any, Pat::Any], "k2", false, BTreeSet::new()))
            .err(),
        Some(SpaceTxnError::NonCanonicalChannelOrder)
    );
    assert_eq!(txn.commit().await.expect("commit").ops.len(), 1);
    assert_eq!(
        handle.sweep_volatile(&names(&["v1", "v2"])).await,
        Ok(SweepReport {
            channels: 2,
            data: 0,
        })
    );
    let keys = continuation_keys(&**space.get_store());
    assert!(keys.contains(&names(&["v1", "v2"])));
    assert!(keys.iter().all(|key| group_rejection(key).is_none()));
    assert_eq!(checkpoint(&space).await.root, accepted_root);
}

// A group that ordinary code stored in a non-canonical order fails closed in
// every substrate read, stage and sweep that meets it, with no mutation; the
// store keeps one key per channel set, so the checkpoint is intact.
#[tokio::test]
async fn space_store_handle_non_canonical_stored_join_fails_closed() {
    let host_order = permuted(&canonical(&["a", "b"]));
    let reference = play_space().await;
    let space = play_space().await;
    for target in [&reference, &space] {
        target
            .consume(host_order.clone(), vec![Pat::Any, Pat::Any], s("k"), false, BTreeSet::new())
            .await
            .expect("the host parks on a non-canonical group");
    }
    let handle = SpaceStoreHandle::new(space.clone());
    let non_canonical = Some(SpaceTxnError::NonCanonicalChannelOrder);
    {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        assert_eq!(txn.joins(&s("a")).err(), non_canonical);
        assert_eq!(txn.joins(&s("b")).err(), non_canonical);
        assert!(txn.data(&s("a")).expect("read a").is_empty());
        assert_eq!(txn.produce(store_op("a", "x", false)).err(), non_canonical);
        assert_eq!(
            txn.consume(park_op(&["a"], vec![Pat::Any], "k2", false, BTreeSet::new()))
                .err(),
            non_canonical
        );
        assert_eq!(txn.commit().await.expect("commit nothing").ops.len(), 0);
    }
    assert_eq!(
        handle.sweep_volatile(&names(&["a", "b"])).await,
        Err(SpaceTxnError::NonCanonicalChannelOrder)
    );
    assert_eq!(logical_state(&space), logical_state(&reference));
    assert_eq!(checkpoint(&space).await.root, checkpoint(&reference).await.root);
}

// Control (HEAD behavior, review F-ORDER-1): the host refuses a checkpoint
// whose hot store holds one channel set under two orders, the duplicate-key
// check of radix_history.rs. Canonical order keeps the substrate from
// creating such a store.
#[tokio::test]
async fn space_store_handle_host_permuted_keys_break_checkpoint_control() {
    let space = play_space().await;
    let group = canonical(&["a", "b"]);
    space
        .consume(group.clone(), vec![Pat::Any, Pat::Any], s("k"), false, BTreeSet::new())
        .await
        .expect("park on the canonical group");
    assert!(
        space
            .get_waiting_continuations(permuted(&group))
            .await
            .is_empty()
    );
    let refused = match AssertUnwindSafe(space.create_checkpoint())
        .catch_unwind()
        .await
    {
        Err(payload) => panic_text(payload),
        Ok(Err(error)) => format!("{:?}", error),
        Ok(Ok(checkpoint)) => panic!("expected a refused checkpoint, got {:?}", checkpoint.root),
    };
    assert!(refused.contains("duplicate actions on one key"), "{}", refused);
}

// Review F-PAIR-1 and decision 36: replay pairs a COMM only at its trigger
// row. A log without the Produce event of a produce-side fire moves the
// trigger of the COMM to the Consume event. So the row of the park holds the
// COMM, and the park finds no matching row. The staging ends the record, and
// the commit cuts the job with no effect. The produce has no row, so its job
// is dormant. Host replay rejects the same log.
#[tokio::test]
async fn space_store_handle_replay_requires_produce_trigger_event() {
    let groups =
        each(vec![Op::consume(&["a"], vec![Pat::Any], "k", false), Op::produce("a", "x", false)]);
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    let x = produce_source("a", "x", false);
    let forged = without_event(&played.log, &IOEvent::Produce(x.clone()));
    assert_eq!(forged.len() + 1, played.log.len());
    let host_replay = replay_over(&play);
    rig(&host_replay, &start.root, &forged).await;
    run_host_ops(&host_replay, &flatten(&groups)).await;
    assert!(matches!(
        host_replay.check_replay_data().await,
        Err(RSpaceError::UnusedCommEvent { .. })
    ));
    rig(&replay, &start.root, &forged).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let bindings = replay_bindings(&replay);
    let state = replay_state(&replay);
    let k = consume_source(&["a"], &[Pat::Any], "k", false);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_group(&mut txn, &plans[0]).expect("the park is ready");
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Consume(&k)), Some(comms_of(&forged)));
    assert!(matches!(plans[0][0].stage(&mut txn), Err(SpaceTxnError::RecordEnded)));
    assert_eq!(txn.commit().await, Err(SpaceTxnError::RecordCut));
    assert_eq!(replay_bindings(&replay), bindings);
    assert_eq!(replay_state(&replay), state);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    let dormant = match ready_group(&mut txn, &plans[1]) {
        Err(SpaceTxnError::NotReady(ticket)) => ticket,
        other => panic!("expected the produce to have no row, got {other:?}"),
    };
    drop(txn);
    assert_eq!(dormant.job().declared, Some(x.hash.clone()));
    assert!(matches!(handle.park(dormant, Box::new(|| ())), Ok(ParkOutcome::Parked)));
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent { leftover, .. }) => {
            assert!(
                leftover
                    .iter()
                    .any(|entry| entry.contains("position: Some(0)")),
                "{leftover:?}"
            );
            assert!(
                leftover
                    .iter()
                    .any(|entry| entry.contains("position: None")),
                "{leftover:?}"
            );
        }
        other => panic!("expected the unpaired COMM and both tickets, got {other:?}"),
    }
}

// The consume-side form of F-PAIR-1 and decision 36. A log without the
// Consume event of a consume-side fire moves the trigger of the COMM to the
// Produce event. So the row of the store holds the COMM, and the store finds
// no matching row. The staging ends the record, and the commit cuts the job
// with no effect. The consume has no row, so its job is dormant. Control
// (HEAD behavior): host replay still pairs this COMM, because `rig` puts
// every COMM into `consume_replay_index` whether or not the log holds its
// Consume event.
#[tokio::test]
async fn space_store_handle_replay_requires_consume_trigger_event() {
    let groups =
        each(vec![Op::produce("a", "x", false), Op::consume(&["a"], vec![Pat::Any], "k", false)]);
    let plans = plan_groups(&groups).await;
    let (play, replay) = play_and_replay().await;
    let start = checkpoint(&play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    let played = checkpoint(&play).await;
    let x = produce_source("a", "x", false);
    let k = consume_source(&["a"], &[Pat::Any], "k", false);
    let forged = without_event(&played.log, &IOEvent::Consume(k.clone()));
    assert_eq!(forged.len() + 1, played.log.len());
    let host_replay = replay_over(&play);
    rig(&host_replay, &start.root, &forged).await;
    run_host_ops(&host_replay, &flatten(&groups)).await;
    host_replay
        .check_replay_data()
        .await
        .expect("control: host replay pairs through consume_replay_index");
    rig(&replay, &start.root, &forged).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let bindings = replay_bindings(&replay);
    let state = replay_state(&replay);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_group(&mut txn, &plans[0]).expect("the store is ready");
    assert_eq!(txn.recorded_comms(RSpaceOperationSource::Produce(&x)), Some(comms_of(&forged)));
    assert!(matches!(plans[0][0].stage(&mut txn), Err(SpaceTxnError::RecordEnded)));
    assert_eq!(txn.commit().await, Err(SpaceTxnError::RecordCut));
    assert_eq!(replay_bindings(&replay), bindings);
    assert_eq!(replay_state(&replay), state);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    let dormant = match ready_group(&mut txn, &plans[1]) {
        Err(SpaceTxnError::NotReady(ticket)) => ticket,
        other => panic!("expected the consume to have no row, got {other:?}"),
    };
    drop(txn);
    assert_eq!(dormant.job().declared, Some(k.hash.clone()));
    assert!(matches!(handle.park(dormant, Box::new(|| ())), Ok(ParkOutcome::Parked)));
    match replay.check_replay_data().await {
        Err(RSpaceError::UnusedCommEvent { leftover, .. }) => {
            assert!(
                leftover
                    .iter()
                    .any(|entry| entry.contains("position: Some(0)")),
                "{leftover:?}"
            );
            assert!(
                leftover
                    .iter()
                    .any(|entry| entry.contains("position: None")),
                "{leftover:?}"
            );
        }
        other => panic!("expected the unpaired COMM and both tickets, got {other:?}"),
    }
}

// Review F-SUB-1: under one parent order at most one transaction commits. A
// second commit fails with `ParentOrderReused` before any effect, so the
// sub-orders stay unique and the log keeps commit order. A new
// session resets the tracking; commits without an operation context are
// not tracked and emit no sub-orders.
#[tokio::test]
async fn space_store_handle_parent_order_admits_one_commit() {
    let space = play_space().await;
    let charges = Charges::recording();
    let handle = SpaceStoreHandle::new(space.clone());
    let parent = OperationOrder {
        session: [3; 32],
        path: CausalPath::from(vec![(0, 0)]),
    };
    let second = operation_context::scope(parent.clone(), async {
        let mut first = handle.begin(&universe()).await.expect("begin the first");
        first.set_charges(charges.boxed(false));
        first.produce(store_op("a", "x", false)).expect("stage a!x");
        first.produce(store_op("a", "y", false)).expect("stage a!y");
        first.commit().await.expect("commit the first");
        let mut second = handle.begin(&universe()).await.expect("begin the second");
        second.set_charges(charges.boxed(false));
        second
            .produce(store_op("b", "z", false))
            .expect("stage b!z");
        second.commit().await
    })
    .await;
    assert_eq!(second.err(), Some(SpaceTxnError::ParentOrderReused));
    assert!(space.get_data(&s("b")).await.is_empty());
    assert_eq!(charges.issue_orders(), vec![
        Some(sub_order(&parent, 0)),
        Some(sub_order(&parent, 1))
    ]);
    assert_eq!(charges.records().len(), 4);
    assert_eq!(
        event_bytes(&space.take_event_log().await),
        event_bytes(&[produced("a", "x"), produced("a", "y")])
    );

    let next = OperationOrder {
        session: [4; 32],
        path: parent.path.clone(),
    };
    operation_context::scope(next.clone(), async {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        txn.set_charges(charges.boxed(false));
        txn.produce(store_op("b", "z", false)).expect("stage b!z");
        txn.commit()
            .await
            .expect("a new session resets the tracking");
    })
    .await;
    for value in ["u", "w"] {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        txn.set_charges(charges.boxed(false));
        txn.produce(store_op("c", value, false)).expect("stage");
        txn.commit()
            .await
            .expect("a commit without a parent is not tracked");
    }
    assert_eq!(charges.issue_orders()[2..].to_vec(), vec![Some(sub_order(&next, 0)), None, None]);
    assert_eq!(space.get_data(&s("c")).await.len(), 2);
}

// Review F-LOCK-1: a staged operation whose channel stripe the transaction
// does not hold fails with `UnlockedChannel` before any hot-store access,
// so a concurrent host produce cannot slip between staging and commit.
#[tokio::test]
async fn space_store_handle_uncovered_channel_fails_closed() {
    let reference = play_space().await;
    run_host_ops(&reference, &[Op::produce("a", "x", false)]).await;
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut rejected = false;
    for anchor in ["anchor-0", "anchor-1", "anchor-2", "anchor-3"] {
        let mut txn = handle.begin(&[s(anchor)]).await.expect("begin");
        match txn.consume(park_op(&["a"], vec![Pat::Any], "k", false, BTreeSet::new())) {
            Err(SpaceTxnError::UnlockedChannel) => {
                let produced = space
                    .produce(s("a"), s("x"), false)
                    .now_or_never()
                    .expect("the host produce does not wait for the transaction")
                    .expect("the host produce");
                assert!(produced.is_none());
                assert_eq!(txn.commit().await.expect("commit nothing").ops.len(), 0);
                rejected = true;
                break;
            }
            Ok(_) => continue,
            Err(error) => panic!("unexpected staging error {:?}", error),
        }
    }
    assert!(rejected, "an uncovered channel must fail closed");
    assert!(continuation_keys(&**space.get_store()).is_empty());
    assert_eq!(logical_state(&space), logical_state(&reference));
    assert_eq!(checkpoint(&space).await.root, checkpoint(&reference).await.root);
}

// Lock coverage: every channel a staged operation touches must have its
// stripe held, in the phase the host uses for it: the produce channel, the
// channels of its join groups, the fired group, and the consume channels.
// Reads are not staged and need no coverage.
#[tokio::test]
async fn space_store_handle_lock_coverage_covers_touched_channels() {
    let space = play_space().await;
    let join = canonical(&["a", "b"]);
    run_host_ops(&space, &[
        Op::consume(&["b", "a"], vec![Pat::Exact(s("never")), Pat::Any], "k", false),
        Op::produce("c", "z", false),
    ])
    .await;
    let handle = SpaceStoreHandle::new(space.clone());
    let unlocked = Some(SpaceTxnError::UnlockedChannel);
    let state = logical_state(&space);

    let mut txn = handle.begin(&names(&["b"])).await.expect("begin with b");
    assert_eq!(txn.produce(store_op("a", "x", false)).err(), unlocked);
    assert_eq!(txn.produce(store_op("b", "y", false)).err(), unlocked);
    assert_eq!(
        txn.consume(park_op(&["c"], vec![Pat::Any], "k2", false, BTreeSet::new()))
            .err(),
        unlocked
    );
    assert_eq!(
        txn.consume(park_op(&["b", "a"], vec![Pat::Any, Pat::Any], "k3", false, BTreeSet::new()))
            .err(),
        unlocked
    );
    let z = (*txn.data(&s("c")).expect("reads need no coverage")[0]).clone();
    assert_eq!(
        txn.consume(fire_consume_op(&["c"], vec![Pat::Any], "k4", vec![bind_candidate(
            s("c"),
            &z,
            s("z"),
            0
        )]))
        .err(),
        unlocked
    );
    let waiting = (*txn.continuations(&join).expect("reads need no coverage")[0]).clone();
    let fire = SpaceProduce {
        channel: s("b"),
        data: s("y"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: join.clone(),
            continuation: waiting,
            data: vec![incoming_candidate(
                s("b"),
                produce_source("b", "y", false),
                s("y"),
                false,
                s("y"),
            )],
        },
        own: false,
    };
    assert_eq!(txn.produce(fire).err(), unlocked);
    assert!(
        txn.joins(&s("a"))
            .expect("reads need no coverage")
            .contains(&join)
    );
    assert_eq!(txn.commit().await.expect("commit nothing").ops.len(), 0);

    let mut txn = handle.begin(&names(&["a"])).await.expect("begin with a");
    assert_eq!(txn.produce(store_op("a", "x", false)).err(), unlocked);
    drop(txn);
    assert_eq!(logical_state(&space), state);

    let mut txn = handle
        .begin(&names(&["a", "b"]))
        .await
        .expect("begin with a and b");
    txn.produce(store_op("a", "x", false))
        .expect("the channel and its join partner are covered");
    txn.consume(park_op(
        &["b", "a"],
        vec![Pat::Exact(s("never")), Pat::Any],
        "k5",
        false,
        BTreeSet::new(),
    ))
    .expect("both consume channels are covered");
    assert_eq!(txn.commit().await.expect("commit").ops.len(), 2);
}

// With the channel covered, a host produce on it waits for the commit, and
// the final state equals the serial order: the transaction's park, then the
// host produce, which fires it.
#[tokio::test]
async fn space_store_handle_host_produce_waits_for_commit() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&names(&["a"])).await.expect("begin");
    txn.consume(park_op(&["a"], vec![Pat::Any], "k", false, BTreeSet::new()))
        .expect("stage the park");
    let mut host_produce = Box::pin(space.produce(s("a"), s("x"), false));
    assert!(futures::poll!(&mut host_produce).is_pending());
    tokio::task::yield_now().await;
    assert!(futures::poll!(&mut host_produce).is_pending());
    txn.commit().await.expect("commit");
    let fired = host_produce.await.expect("the host produce");
    assert!(fired.is_some());

    let serial = play_space().await;
    run_host_ops(&serial, &[
        Op::consume(&["a"], vec![Pat::Any], "k", false),
        Op::produce("a", "x", false),
    ])
    .await;
    assert_eq!(logical_state(&space), logical_state(&serial));
    let (concurrent, serial) = (checkpoint(&space).await, checkpoint(&serial).await);
    assert_eq!(event_bytes(&concurrent.log), event_bytes(&serial.log));
    assert_eq!(concurrent.root, serial.root);
}

// A second `begin` in a task that holds an open transaction of the handle
// fails closed at once, before it takes any lock, so it cannot deadlock.
// Another task waits for the locks instead. Commit, a commit error, a failed
// begin and drop all end the registration.
#[tokio::test]
async fn space_store_handle_nested_begin_fails_closed() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let keys = names(&["a"]);

    let mut first = handle.begin(&keys).await.expect("begin");
    for nested_keys in [names(&["a"]), names(&["b"])] {
        assert!(matches!(
            handle.begin(&nested_keys).now_or_never(),
            Some(Err(SpaceTxnError::NestedTransaction))
        ));
        assert!(matches!(
            handle.clone().begin(&nested_keys).now_or_never(),
            Some(Err(SpaceTxnError::NestedTransaction))
        ));
    }
    let waiting_handle = handle.clone();
    let waiting = tokio::spawn(async move {
        waiting_handle
            .begin(&names(&["a"]))
            .await
            .map(|txn| txn.mode())
    });
    tokio::task::yield_now().await;
    assert!(!waiting.is_finished());
    first.produce(store_op("a", "x", false)).expect("stage");
    first.commit().await.expect("commit ends the registration");
    assert_eq!(waiting.await.expect("join the other task"), Ok(SpaceMode::Play));

    let txn = handle.begin(&keys).await.expect("begin after the commit");
    drop(txn);
    let mut txn = handle.begin(&keys).await.expect("begin after the drop");
    txn.produce(store_op("a", "y", false)).expect("stage");
    let soft = space.create_soft_checkpoint().await;
    space
        .revert_to_soft_checkpoint(soft)
        .await
        .expect("swap the hot store");
    assert_eq!(txn.commit().await.err(), Some(SpaceTxnError::StoreSwapped));
    assert!(handle.begin(&[]).await.is_err());
    let txn = handle.begin(&keys).await.expect("begin after the errors");
    assert_eq!(txn.mode(), SpaceMode::Play);
}

// Peek fires in replay and reporting: both pair the play log, remove the
// stored record of the consume-side peek as play does and store it again
// with the agent's re-store (decision 45, Rule E), leave the incoming datum
// of the produce-side peek unstored until its re-offer stores it (FR-10),
// and reach the play root.
async fn run_peek_fires(handle: &Handle) -> Commits {
    let peek = BTreeSet::from([0]);
    let k2 = waiting_continuation(&names(&["b"]), &vec![Pat::Any], &s("k2"), false, peek.clone());
    let mut commits = Vec::with_capacity(2);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(&mut txn, OpSource::Produce(produce_source("a", "x", false)))
        .expect("the job is ready");
    txn.produce(store_op("a", "x", false)).expect("stage a!x");
    let stored = txn.data(&s("a")).expect("read a")[0].clone();
    txn.consume(SpaceConsume {
        channels: names(&["a"]),
        patterns: vec![Pat::Any],
        continuation: s("k"),
        persist: false,
        peeks: peek.clone(),
        outcome: ConsumeOutcome::Fire {
            data: vec![bind_candidate(s("a"), &stored, s("x"), 0)],
        },
        own: false,
    })
    .expect("stage a peek consume fire");
    assert!(txn.data(&s("a")).expect("read a").is_empty());
    txn.produce(store_op("a", "x", false))
        .expect("stage the re-store of x");
    txn.consume(park_op(&["b"], vec![Pat::Any], "k2", false, peek.clone()))
        .expect("stage a peek park");
    txn.produce(SpaceProduce {
        channel: s("b"),
        data: s("y"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b"]),
            continuation: k2,
            data: vec![incoming_candidate(
                s("b"),
                produce_source("b", "y", false),
                s("y"),
                false,
                s("y"),
            )],
        },
        own: false,
    })
    .expect("stage a peek produce fire");
    assert!(txn.data(&s("b")).expect("read b").is_empty());
    txn.produce(store_op("b", "y", false))
        .expect("stage the re-offer of y, which no waiter takes");
    commits.push(txn.commit().await);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(&mut txn, OpSource::Consume(consume_source(&["b"], &[Pat::Any], "k3", false)))
        .expect("the job is ready");
    let reoffered = txn.data(&s("b")).expect("read b")[0].clone();
    txn.consume(fire_consume_op(&["b"], vec![Pat::Any], "k3", vec![bind_candidate(
        s("b"),
        &reoffered,
        s("y"),
        0,
    )]))
    .expect("consume the re-offered record");
    commits.push(txn.commit().await);
    commits
}

// The play log of the transactions equals the log of HEAD's program, whose
// reducer produces the peeked x and the incoming y again (`produce_peeks`).
#[tokio::test]
async fn space_store_handle_peek_fires_replay_and_report() {
    let play = play_space().await;
    let start = checkpoint(&play).await;
    let played_receipts = receipts_ok(run_peek_fires(&SpaceStoreHandle::new(play.clone())).await);
    assert_eq!(play.get_data(&s("a")).await, vec![datum("a", "x", false)]);
    assert!(play.get_data(&s("b")).await.is_empty());
    match &played_receipts[0].ops[1..] {
        [
            SpaceOpReceipt::Fired {
                results: peeked,
                produce: None,
                ..
            },
            SpaceOpReceipt::Stored { produce: restored },
            SpaceOpReceipt::Parked { .. },
            SpaceOpReceipt::Fired { results, .. },
            SpaceOpReceipt::Stored { produce },
        ] => {
            assert_eq!(peeked.len(), 1);
            assert!(!peeked[0].persistent);
            assert_eq!(restored, &produce_source("a", "x", false));
            assert_eq!(results.len(), 1);
            assert!(!results[0].persistent);
            assert_eq!(produce, &produce_source("b", "y", false));
        }
        other => {
            panic!("expected the peek fires with the re-store and the re-offer, got {:?}", other)
        }
    }
    let played = checkpoint(&play).await;
    assert_eq!(comms_of(&played.log).len(), 3);
    assert_eq!(kinds(&played.log), vec![
        "produce", "consume", "comm", "produce", "consume", "produce", "comm", "produce",
        "consume", "comm"
    ]);
    let head = play_space().await;
    run_host_ops(&head, &[
        Op::produce("a", "x", false),
        Op::peek(&["a"], vec![Pat::Any], "k"),
        Op::produce("a", "x", false),
        Op::peek(&["b"], vec![Pat::Any], "k2"),
        Op::produce("b", "y", false),
        Op::produce("b", "y", false),
        Op::consume(&["b"], vec![Pat::Any], "k3", false),
    ])
    .await;
    let head_played = checkpoint(&head).await;
    assert_eq!(event_bytes(&played.log), event_bytes(&head_played.log));
    assert_eq!(played.root, head_played.root);

    let replay = replay_over(&play);
    rig(&replay, &start.root, &played.log).await;
    let replayed = receipts_ok(run_peek_fires(&SpaceStoreHandle::new(replay.clone())).await);
    assert_eq!(replayed, played_receipts);
    replay
        .check_replay_data()
        .await
        .expect("replay pairs every peek COMM");
    assert_eq!(checkpoint(&replay).await.root, played.root);

    let reporting = reporting_over(&play);
    reporting
        .rig_and_reset(start.root.clone(), played.log.clone())
        .await
        .expect("rig the reporting space");
    let reported = receipts_ok(run_peek_fires(&SpaceStoreHandle::new(reporting.clone())).await);
    assert_eq!(reported, played_receipts);
    reporting
        .check_replay_data()
        .await
        .expect("reporting pairs every peek COMM");
    let reported_comms = reporting
        .get_report()
        .expect("the report")
        .iter()
        .flat_map(|batch| batch.events.iter())
        .filter(|event| matches!(event, ReportingEvent::ReportingComm(_)))
        .count();
    assert_eq!(reported_comms, 3);
    let reported_root = ISpace::create_checkpoint(&reporting)
        .await
        .expect("checkpoint the reporting space")
        .root;
    assert_eq!(reported_root, played.root);
}

// The sweep refuses a channel whose join leaf, or whose continuation leaf,
// is at the history root, each one on its own, with no change to the store.
#[tokio::test]
async fn space_store_handle_sweep_rejects_persisted_join_and_continuation_leaves() {
    let space = play_space().await;
    let waiting =
        waiting_continuation(&names(&["v1"]), &vec![Pat::Any], &s("k"), false, BTreeSet::new());
    space.get_store().put_continuation(&names(&["v1"]), waiting);
    space.get_store().put_join(&s("v2"), &names(&["v2"]));
    let root = checkpoint(&space).await.root;
    let reader = space
        .get_history_repository()
        .get_history_reader(&root)
        .expect("read the root");
    let leaf_present = |bytes: Vec<Vec<u8>>| !bytes.is_empty();
    let continuation_leaf = |channel: &str| {
        reader
            .get_continuations_proj_binary(&hash_from_vec(&names(&[channel])))
            .expect("read a continuation leaf")
    };
    let join_leaf = |channel: &str| {
        reader
            .get_joins_proj_binary(&hash(&s(channel)))
            .expect("read a join leaf")
    };
    let data_leaf = |channel: &str| {
        reader
            .get_data_proj_binary(&hash(&s(channel)))
            .expect("read a data leaf")
    };
    assert!(leaf_present(continuation_leaf("v1")));
    assert!(!leaf_present(join_leaf("v1")) && !leaf_present(data_leaf("v1")));
    assert!(leaf_present(join_leaf("v2")));
    assert!(!leaf_present(continuation_leaf("v2")) && !leaf_present(data_leaf("v2")));

    let handle = SpaceStoreHandle::new(space.clone());
    let groups = vec![names(&["v1"]), names(&["v2"])];
    let before = channel_view(&space, &names(&["v1", "v2"]), &groups).await;
    for channel in ["v1", "v2"] {
        assert_eq!(
            handle.sweep_volatile(&names(&[channel])).await,
            Err(SpaceTxnError::SweepTouchesPersisted)
        );
    }
    assert_eq!(channel_view(&space, &names(&["v1", "v2"]), &groups).await, before);
    assert_eq!(checkpoint(&space).await.root, root);
}

// The sweep report counts what the sweep removed: distinct channels and data
// records. Changed by the base change to ca-canary (owner ruling B10): the
// data-only sweep removes no continuation and no join entry.
#[tokio::test]
async fn space_store_handle_sweep_report_counts_removed_entries() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let never = || Pat::Exact(s("never"));
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.consume(park_op(&["v1", "v2"], vec![never(), never()], "k1", false, BTreeSet::new()))
        .expect("park k1");
    txn.consume(park_op(&["v1"], vec![never()], "k2", false, BTreeSet::new()))
        .expect("park k2");
    txn.consume(park_op(&["v1"], vec![never()], "k3", true, BTreeSet::new()))
        .expect("park k3");
    for (channel, value) in [("v1", "x"), ("v2", "y"), ("v2", "y")] {
        txn.produce(store_op(channel, value, false))
            .expect("store a record");
    }
    txn.commit().await.expect("commit");

    let volatile = names(&["v1", "v2"]);
    let mut expected = SweepReport {
        channels: volatile.len(),
        ..SweepReport::default()
    };
    let mut groups: BTreeSet<Vec<String>> = BTreeSet::new();
    let mut joins = Vec::with_capacity(volatile.len());
    for channel in &volatile {
        expected.data += space.get_data(channel).await.len();
        let joined = space.get_joins(channel.clone()).await;
        groups.extend(joined.iter().cloned());
        groups.insert(vec![channel.clone()]);
        joins.push(joined);
    }
    let mut waiting = Vec::with_capacity(groups.len());
    for group in &groups {
        waiting.push(space.get_waiting_continuations(group.clone()).await);
    }
    assert_eq!(expected, SweepReport {
        channels: 2,
        data: 3,
    });
    assert_eq!(joins.iter().map(Vec::len).sum::<usize>(), 3);
    assert_eq!(waiting.iter().map(Vec::len).sum::<usize>(), 3);
    assert_eq!(handle.sweep_volatile(&names(&["v1", "v2", "v1"])).await, Ok(expected));
    for (channel, joined) in volatile.iter().zip(&joins) {
        assert!(space.get_data(channel).await.is_empty());
        assert_eq!(&space.get_joins(channel.clone()).await, joined);
    }
    for (group, before) in groups.iter().zip(&waiting) {
        assert_eq!(&space.get_waiting_continuations(group.clone()).await, before);
    }
    assert_eq!(
        handle.sweep_volatile(&volatile).await,
        Ok(SweepReport {
            channels: 2,
            ..SweepReport::default()
        })
    );
}

// ---------------------------------------------------------------- Group G

// FR-1': a consume on a sorted group that repeats a channel binds one record
// per occurrence. Two non-persistent occurrences bind two distinct records,
// and a persistent record binds twice. The commit keeps the record that the
// COMM does not bind. Staged from the host outcomes, such consumes give the
// host's events, contents and root. The oracle host removes the records of a
// fire as `remove_bound_records` describes (decision D30).
#[tokio::test]
async fn space_store_handle_repeated_group_consume_fire_binds_distinct_records() {
    let twin = twin().await;
    let exact = |value: &str| Pat::Exact(s(value));
    let groups = vec![
        vec![
            Op::produce("b", "x", false),
            Op::produce("b", "y", false),
            Op::produce("b", "x", false),
        ],
        vec![Op::consume(&["b", "b"], vec![Pat::Any, Pat::Any], "k", false)],
        vec![
            Op::produce("b", "p", true),
            Op::consume(&["b", "b", "a"], vec![exact("p"), exact("p"), Pat::Any], "k2", false),
            Op::produce("a", "w", false),
        ],
    ];
    let (plans, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    let unbound = match (&plans[1][0], &receipts[1].ops[0]) {
        (
            Planned::Consume {
                outcome: ConsumeOutcome::Fire { data },
                ..
            },
            SpaceOpReceipt::Fired { results, comm, .. },
        ) => {
            assert_eq!(data.len(), 2);
            assert_ne!(data[0].datum_index, data[1].datum_index);
            assert!(data.iter().all(|candidate| !candidate.datum.persist));
            assert_eq!(results.len(), 2);
            assert_eq!(comm.produces.len(), 2);
            let mut unbound = vec![s("x"), s("y"), s("x")];
            for candidate in data {
                let at = unbound
                    .iter()
                    .position(|value| *value == *candidate.removed_datum)
                    .expect("the fire binds a stored record");
                unbound.remove(at);
            }
            unbound
        }
        other => panic!("expected a consume fire on [b, b], got {:?}", other),
    };
    let kept = twin.txn.get_data(&s("b")).await;
    assert_eq!(kept.len(), 2);
    assert!(kept.contains(&datum("b", "p", true)));
    let linear: Vec<String> = kept
        .iter()
        .filter(|record| !record.persist)
        .map(|record| record.a.clone())
        .collect();
    assert_eq!(linear, unbound, "the commit keeps the record that the COMM does not bind");
    match (&plans[2][2], &receipts[2].ops[2]) {
        (
            Planned::Produce {
                outcome: ProduceOutcome::Fire { data, .. },
                ..
            },
            SpaceOpReceipt::Fired { comm, .. },
        ) => {
            let p = produce_source("b", "p", true);
            assert_eq!(data.len(), 3);
            assert_eq!(data[0].datum_index, data[1].datum_index);
            assert!(data[0].datum.persist && data[1].datum.persist);
            assert_eq!(
                data.iter()
                    .filter(|candidate| candidate.datum_index == -1)
                    .count(),
                1
            );
            assert_eq!(
                comm.produces
                    .iter()
                    .filter(|produce| **produce == p)
                    .count(),
                2
            );
        }
        other => panic!("expected a produce fire on [b, b, a], got {:?}", other),
    }
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    assert_parity(&twin).await;
}

// FR-1': a produce-side fire on a sorted group that repeats the produced
// channel binds the incoming datum exactly once; the other occurrence binds
// a stored record. A fire that binds the incoming datum twice fails closed.
// Control (HEAD behavior): the host binds a persistent incoming datum once
// per pattern it matches, a fire that the substrate refuses.
// Changed by decision 103 (decision 118, U3 (i) of decision 122): the fire
// that binds a non-persistent incoming datum twice fails closed. The
// substrate now accepts the fire of the control (CR-11), and the next test
// checks it.
#[tokio::test]
async fn space_store_handle_repeated_group_produce_fire_binds_incoming_once() {
    let twin = twin().await;
    let groups = vec![
        vec![Op::consume(&["b", "b"], vec![Pat::Any, Pat::Any], "k", false)],
        vec![Op::produce("b", "y", false)],
        vec![Op::produce("b", "x", false)],
    ];
    let (plans, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    assert!(matches!(receipts[1].ops[0], SpaceOpReceipt::Stored { .. }));
    match (&plans[2][0], &receipts[2].ops[0]) {
        (
            Planned::Produce {
                outcome: ProduceOutcome::Fire { data, .. },
                ..
            },
            SpaceOpReceipt::Fired {
                results, produce, ..
            },
        ) => {
            assert_eq!(data.len(), 2);
            assert_eq!(
                data.iter()
                    .filter(|candidate| candidate.datum_index == -1)
                    .count(),
                1
            );
            assert_eq!(
                data.iter()
                    .filter(|candidate| candidate.datum_index == 0)
                    .count(),
                1
            );
            assert_eq!(results.len(), 2);
            assert_eq!(produce, &Some(produce_source("b", "x", false)));
        }
        other => panic!("expected a produce fire on [b, b], got {:?}", other),
    }
    assert!(twin.txn.get_data(&s("b")).await.is_empty());
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    assert_parity(&twin).await;

    let space = play_space().await;
    run_host_ops(&space, &[Op::consume(&["b", "b"], vec![Pat::Any, Pat::Any], "k", false)]).await;
    let state = logical_state(&space);
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    let waiting = (*txn.continuations(&names(&["b", "b"])).expect("read [b, b]")[0]).clone();
    let incoming =
        || incoming_candidate(s("b"), produce_source("b", "x", false), s("x"), false, s("x"));
    let fire = SpaceProduce {
        channel: s("b"),
        data: s("x"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b", "b"]),
            continuation: waiting,
            data: vec![incoming(), incoming()],
        },
        own: false,
    };
    assert_eq!(
        txn.produce(fire).err(),
        Some(SpaceTxnError::InvalidOperation(
            "a produce fire needs one incoming candidate, or more of a persistent datum in its \
             collection"
        ))
    );
    assert_eq!(txn.commit().await.expect("commit nothing").ops.len(), 0);
    assert_eq!(logical_state(&space), state);

    let (_, results, _) = space
        .produce(s("b"), s("x"), true)
        .await
        .expect("the host produce")
        .expect("the host fires");
    assert_eq!(results.len(), 2);
    assert!(
        results
            .iter()
            .all(|result| result.removed_datum == s("x") && result.persistent)
    );
}

// Added by decision 103 (decision 118, U3 (i) of decision 122): a persistent
// incoming datum binds each position of its collection that its pattern
// matches, as the host binds it (CR-11). The substrate fire on [b, b] holds
// the incoming candidate twice, and both roles end in the same state, with
// the same event log and root.
#[tokio::test]
async fn space_store_handle_persistent_incoming_binds_each_position_of_its_collection() {
    let twin = twin().await;
    let waiting = [Op::consume(&["b", "b"], vec![Pat::Any, Pat::Any], "k", false)];
    run_host_ops(&twin.host, &waiting).await;
    run_host_ops(&twin.txn, &waiting).await;
    let handle = SpaceStoreHandle::new(twin.txn.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    let continuation = (*txn.continuations(&names(&["b", "b"])).expect("read [b, b]")[0]).clone();
    let incoming =
        || incoming_candidate(s("b"), produce_source("b", "x", true), s("x"), true, s("x"));
    let fire = SpaceProduce {
        channel: s("b"),
        data: s("x"),
        persist: true,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b", "b"]),
            continuation,
            data: vec![incoming(), incoming()],
        },
        own: false,
    };
    txn.produce(fire)
        .expect("a persistent incoming datum binds both positions");
    let receipt = txn.commit().await.expect("commit the fire");
    match receipt.ops.as_slice() {
        [
            SpaceOpReceipt::Fired {
                results, produce, ..
            },
        ] => {
            assert_eq!(results.len(), 2);
            assert!(
                results
                    .iter()
                    .all(|result| result.removed_datum == s("x") && result.persistent)
            );
            assert_eq!(produce, &Some(produce_source("b", "x", true)));
        }
        other => panic!("expected one produce fire on [b, b], got {:?}", other),
    }
    let (_, results, _) = twin
        .host
        .produce(s("b"), s("x"), true)
        .await
        .expect("the host produce")
        .expect("the host fires");
    assert_eq!(results.len(), 2);
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    assert_parity(&twin).await;
}

// Added by decision D29: a transaction that pays for its searches computes the
// search works of play with the walk of legacy replay (C1.5). That walk takes
// a persistent incoming datum once for each position that binds it. So it
// refuses the fire above, and the commit changes nothing. Legacy replay prices
// the host log of the same fire with the same walk, and it fails there too.
#[tokio::test]
async fn space_store_handle_priced_walk_refuses_a_persistent_incoming_bound_twice() {
    let waiting = [Op::consume(&["b", "b"], vec![Pat::Any, Pat::Any], "k", false)];
    let walk_refuses = |detail: &str| detail.contains("which is not waiting at that point");
    let space = play_space().await;
    run_host_ops(&space, &waiting).await;
    let state = logical_state(&space);
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.set_charges(Charges::pricing().boxed(false));
    let continuation = (*txn.continuations(&names(&["b", "b"])).expect("read [b, b]")[0]).clone();
    let incoming =
        || incoming_candidate(s("b"), produce_source("b", "x", true), s("x"), true, s("x"));
    txn.produce(SpaceProduce {
        channel: s("b"),
        data: s("x"),
        persist: true,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b", "b"]),
            continuation,
            data: vec![incoming(), incoming()],
        },
        own: false,
    })
    .expect("a persistent incoming datum binds both positions");
    match txn.commit().await {
        Err(SpaceTxnError::Host(RSpaceError::SearchMismatch(detail))) => {
            assert!(walk_refuses(&detail), "{detail}")
        }
        other => panic!("expected the walk to refuse the commit, got {other:?}"),
    }
    assert_eq!(logical_state(&space), state);

    let play = play_space().await;
    let start = checkpoint(&play).await;
    run_host_ops(&play, &waiting).await;
    play.produce(s("b"), s("x"), true)
        .await
        .expect("the host produce")
        .expect("the host fires");
    let played = checkpoint(&play).await;
    assert_eq!(kinds(&played.log), vec!["consume", "produce", "comm"]);
    let replay = replay_over(&play);
    rig(&replay, &start.root, &played.log).await;
    run_host_ops(&replay, &waiting).await;
    let before = replay.create_soft_checkpoint().await;
    replay
        .produce(s("b"), s("x"), true)
        .await
        .expect("the replayed produce")
        .expect("the replayed produce fires");
    match replay.search_work(&before, 1..3).await {
        Err(RSpaceError::SearchMismatch(detail)) => assert!(walk_refuses(&detail), "{detail}"),
        other => panic!("expected legacy replay to refuse the host log, got {other:?}"),
    }
}

// FR-1': a repeat out of sorted order is not canonical. Reads and stages of
// such a group fail closed before any hot-store access, so no key appears
// and the checkpoint keeps the reference root.
#[tokio::test]
async fn space_store_handle_unsorted_repeat_fails_closed() {
    let setup = vec![Op::produce("b", "x", false), Op::produce("a", "y", false)];
    let reference = play_space().await;
    let space = play_space().await;
    for target in [&reference, &space] {
        run_host_ops(target, &setup).await;
    }
    let unsorted = names(&["b", "a", "b"]);
    let non_canonical = Some(SpaceTxnError::NonCanonicalChannelOrder);
    assert_eq!(group_rejection(&unsorted), non_canonical);
    let handle = SpaceStoreHandle::new(space.clone());
    let keys = continuation_keys(&**space.get_store());
    {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        assert_eq!(txn.continuations(&unsorted).err(), non_canonical);
        let any = vec![Pat::Any; 3];
        assert_eq!(
            txn.consume(park_op(&["b", "a", "b"], any.clone(), "k", false, BTreeSet::new()))
                .err(),
            non_canonical
        );
        let x = txn.data(&s("b")).expect("read b")[0].clone();
        let y = txn.data(&s("a")).expect("read a")[0].clone();
        assert_eq!(
            txn.consume(fire_consume_op(&["b", "a", "b"], any.clone(), "k", vec![
                bind_candidate(s("b"), &x, s("x"), 0),
                bind_candidate(s("a"), &y, s("y"), 0),
                bind_candidate(s("b"), &x, s("x"), 0),
            ]))
            .err(),
            non_canonical
        );
        let waiting = waiting_continuation(&unsorted, &any, &s("k"), false, BTreeSet::new());
        let fire = SpaceProduce {
            channel: s("a"),
            data: s("z"),
            persist: false,
            outcome: ProduceOutcome::Fire {
                channels: unsorted.clone(),
                continuation: waiting,
                data: vec![
                    bind_candidate(s("b"), &x, s("x"), 0),
                    incoming_candidate(
                        s("a"),
                        produce_source("a", "z", false),
                        s("z"),
                        false,
                        s("z"),
                    ),
                    bind_candidate(s("b"), &x, s("x"), 0),
                ],
            },
            own: false,
        };
        assert_eq!(txn.produce(fire).err(), non_canonical);
        assert_eq!(txn.commit().await.expect("commit nothing").ops.len(), 0);
    }
    assert_eq!(continuation_keys(&**space.get_store()), keys);
    assert_eq!(logical_state(&space), logical_state(&reference));
    assert_eq!(checkpoint(&space).await.root, checkpoint(&reference).await.root);
}

// Host replay of a repeated channel: a join that names one channel twice
// binds the records of that channel in the random order of a host pick. The
// host never marks a persistent record used (`extract_data_candidates`), so
// it can bind the persistent record at both positions. So the logged COMM
// binds two records of the channel, and the non-persistent record at most
// once. A host replay of the play log that pairs the COMM
// (`paired_host_replay`) binds the recorded data, leaves no binding and
// reaches the play root. The persistent record is sent first, so the store
// holds the non-persistent record first. In the other order, `ca-canary` host
// replay binds the persistent record twice for a COMM that binds both
// records, and its COMM assertion panics: `run_matcher_consume` narrows the
// data of each channel to the records that the COMM names, and that leaves
// two candidates when the channel repeats. Transaction play and replay of
// the same operations reach their play root too (FR-1').
#[tokio::test]
async fn space_store_handle_host_replay_follows_a_repeated_channel() {
    let ops = vec![
        Op::produce("a", "x", true),
        Op::produce("a", "y", false),
        Op::consume(&["a", "a"], vec![Pat::Any, Pat::Any], "k1", false),
    ];
    let play = play_space().await;
    let start = checkpoint(&play).await;
    run_host_ops(&play, &ops).await;
    let played = checkpoint(&play).await;
    let recorded = comms_of(&played.log);
    assert_eq!(recorded.len(), 1);
    let (y, x) = (produce_source("a", "y", false), produce_source("a", "x", true));
    let produces = &recorded[0].produces;
    assert_eq!(produces.len(), 2);
    assert!(
        produces
            .iter()
            .all(|produce| *produce == y || *produce == x)
    );
    assert!(produces.iter().filter(|produce| **produce == y).count() <= 1);

    let host_replay = paired_host_replay(|| replay_over(&play), &start.root, &played.log, &ops)
        .await
        .expect("host replay binds the recorded data of the repeated channel");
    assert!(replay_bindings(&host_replay).is_empty());
    assert_eq!(checkpoint(&host_replay).await.root, played.root);

    let plans = plan_groups(&each(ops.clone())).await;
    let txn_play = play_space().await;
    let txn_start = checkpoint(&txn_play).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(txn_play.clone()), &plans).await);
    let txn_played = checkpoint(&txn_play).await;
    let txn_replay = replay_over(&txn_play);
    rig(&txn_replay, &txn_start.root, &txn_played.log).await;
    receipts_ok(run_plans(&SpaceStoreHandle::new(txn_replay.clone()), &plans).await);
    assert!(replay_bindings(&txn_replay).is_empty());
    assert_eq!(checkpoint(&txn_replay).await.root, txn_played.root);
}

// One evaluation of a deploy: a transaction under `parent` that stores
// `a!value`, with the charges of `charges`.
async fn evaluate(
    handle: &Handle,
    parent: &OperationOrder,
    value: &str,
    charges: &Charges,
) -> Result<usize, SpaceTxnError> {
    operation_context::scope(parent.clone(), async {
        let mut txn = handle.begin(&universe()).await.expect("begin");
        txn.set_charges(charges.boxed(false));
        txn.produce(store_op("a", value, false))
            .expect("stage a store");
        txn.commit().await.map(|receipt| receipt.ops.len())
    })
    .await
}

// FR-5': parent tracking is scoped to one root evaluation. After
// `begin_evaluation_scope`, a second evaluation of one deploy on one handle
// commits under the same parent order, in play. Without the
// scope reset, the second evaluation fails with `ParentOrderReused` and has
// no effect.
#[tokio::test]
async fn space_store_handle_evaluation_scope_resets_parent_orders() {
    let parent = OperationOrder {
        session: [6; 32],
        path: CausalPath::from(vec![(0, 0)]),
    };
    let play = play_space().await;
    let charges = Charges::recording();
    let handle = SpaceStoreHandle::new(play.clone());
    assert_eq!(evaluate(&handle, &parent, "x", &charges).await, Ok(1));
    assert_eq!(
        evaluate(&handle, &parent, "x", &charges).await,
        Err(SpaceTxnError::ParentOrderReused)
    );
    handle.begin_evaluation_scope();
    assert_eq!(evaluate(&handle, &parent, "x", &charges).await, Ok(1));
    assert_eq!(charges.issue_orders(), vec![
        Some(sub_order(&parent, 0)),
        Some(sub_order(&parent, 0))
    ]);
    assert_eq!(play.get_data(&s("a")).await.len(), 2);
}

// FR-5': a reset or a revert replaces the host's hot store, and the first
// commit against the new store starts a new tracking scope. A second
// evaluation of one deploy after a soft-checkpoint revert commits under the
// same parent order. Without a store change, the next evaluation under that
// order fails with no effect.
#[tokio::test]
async fn space_store_handle_store_reset_resets_parent_orders() {
    let parent = OperationOrder {
        session: [7; 32],
        path: CausalPath::from(vec![(1, 0)]),
    };
    let play = play_space().await;

    let handle = SpaceStoreHandle::new(play.clone());
    let charges = Charges::recording();
    let soft = play.create_soft_checkpoint().await;
    assert_eq!(evaluate(&handle, &parent, "x", &charges).await, Ok(1));
    play.revert_to_soft_checkpoint(soft)
        .await
        .expect("revert to the soft checkpoint");
    assert_eq!(evaluate(&handle, &parent, "x", &charges).await, Ok(1));
    assert_eq!(
        evaluate(&handle, &parent, "y", &charges).await,
        Err(SpaceTxnError::ParentOrderReused)
    );
    assert_eq!(play.get_data(&s("a")).await, vec![datum("a", "x", false)]);
}

// FR-9': a sweep inside an open transaction of the same task fails closed
// at once with `NestedTransaction`, before it takes any lock, instead of
// waiting for the transaction's own stripes. A sweep in another task waits
// for the commit, and after the commit the same task sweeps.
#[tokio::test]
async fn space_store_handle_sweep_in_open_transaction_fails_closed() {
    let space = play_space().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let volatile = names(&["v1", "v2"]);
    let never = || Pat::Exact(s("never"));
    let mut txn = handle.begin(&volatile).await.expect("begin");
    txn.consume(park_op(&["v1", "v2"], vec![never(), never()], "k", false, BTreeSet::new()))
        .expect("park on [v1, v2]");
    txn.commit().await.expect("commit");
    let state = logical_state(&space);

    let mut open = handle.begin(&volatile).await.expect("begin");
    for channels in [volatile.clone(), names(&["a"])] {
        assert_eq!(
            handle.sweep_volatile(&channels).now_or_never(),
            Some(Err(SpaceTxnError::NestedTransaction))
        );
        assert_eq!(
            handle.clone().sweep_volatile(&channels).now_or_never(),
            Some(Err(SpaceTxnError::NestedTransaction))
        );
    }
    assert_eq!(logical_state(&space), state);
    let other_handle = handle.clone();
    let other_channels = volatile.clone();
    let other = tokio::spawn(async move { other_handle.sweep_volatile(&other_channels).await });
    tokio::task::yield_now().await;
    assert!(!other.is_finished());
    open.produce(store_op("v1", "x", false))
        .expect("stage a store");
    open.commit().await.expect("commit releases the locks");
    assert_eq!(
        other.await.expect("join the other task"),
        Ok(SweepReport {
            channels: 2,
            data: 1,
        })
    );
    assert_eq!(
        handle.sweep_volatile(&volatile).await,
        Ok(SweepReport {
            channels: 2,
            ..SweepReport::default()
        })
    );
}

// FR-7': the commit-time state check runs in every build profile and checks
// the entries that an operation changes. A store write that bypasses the
// transaction's locks and moves a record or a continuation that an
// operation removes fails the commit with `Inconsistent` before any effect
// of that operation, in debug and in release builds alike.
#[tokio::test]
async fn space_store_handle_commit_checks_run_in_every_profile() {
    let space = play_space().await;
    run_host_ops(&space, &[
        Op::produce("a", "x", false),
        Op::consume(&["b"], vec![Pat::Any], "k", false),
    ])
    .await;
    space.take_event_log().await;
    let handle = SpaceStoreHandle::new(space.clone());
    let inconsistent =
        Some(SpaceTxnError::Inconsistent("the committed state differs from the staged view"));

    let mut txn = handle.begin(&universe()).await.expect("begin");
    let stored = txn.data(&s("a")).expect("read a")[0].clone();
    txn.consume(fire_consume_op(&["a"], vec![Pat::Any], "k2", vec![bind_candidate(
        s("a"),
        &stored,
        s("x"),
        0,
    )]))
    .expect("stage a consume fire");
    space.get_store().put_datum(&s("a"), datum("a", "y", false));
    assert_eq!(txn.commit().await.err(), inconsistent);
    assert_eq!(space.get_data(&s("a")).await, vec![datum("a", "y", false), datum("a", "x", false)]);
    assert!(space.take_event_log().await.is_empty());

    let waiting = space.get_waiting_continuations(names(&["b"])).await;
    let mut txn = handle.begin(&universe()).await.expect("begin");
    txn.produce(SpaceProduce {
        channel: s("b"),
        data: s("z"),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&["b"]),
            continuation: waiting[0].clone(),
            data: vec![incoming_candidate(
                s("b"),
                produce_source("b", "z", false),
                s("z"),
                false,
                s("z"),
            )],
        },
        own: false,
    })
    .expect("stage a produce fire");
    let other = waiting_continuation(
        &names(&["b"]),
        &vec![Pat::Exact(s("never"))],
        &s("k3"),
        false,
        BTreeSet::new(),
    );
    assert_eq!(
        space
            .get_store()
            .put_continuation(&names(&["b"]), other.clone()),
        Some(())
    );
    assert_eq!(txn.commit().await.err(), inconsistent);
    assert_eq!(space.get_waiting_continuations(names(&["b"])).await, vec![
        other,
        waiting[0].clone()
    ]);
    assert!(space.get_data(&s("b")).await.is_empty());
    assert!(space.take_event_log().await.is_empty());
}

thread_local! {
    static RECORD_COPIES: Cell<usize> = const { Cell::new(0) };
    static RECORD_SERIALIZATIONS: Cell<usize> = const { Cell::new(0) };
}

fn record_copies() -> usize { RECORD_COPIES.with(Cell::get) }

fn record_serializations() -> usize { RECORD_SERIALIZATIONS.with(Cell::get) }

/// A datum whose clones and serializations are counted, so a test can
/// measure what the commit checks copy. `record_copies` counts both, and
/// `record_serializations` counts the serializations only.
#[derive(Debug, Default, PartialEq, Eq, Deserialize)]
#[serde(transparent)]
struct Counted(String);

impl Clone for Counted {
    fn clone(&self) -> Self {
        RECORD_COPIES.with(|copies| copies.set(copies.get() + 1));
        Counted(self.0.clone())
    }
}

impl Serialize for Counted {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        RECORD_COPIES.with(|copies| copies.set(copies.get() + 1));
        RECORD_SERIALIZATIONS.with(|serializations| serializations.set(serializations.get() + 1));
        self.0.serialize(serializer)
    }
}

struct CountedMatch;

impl Match<Pat, Counted, String> for CountedMatch {
    fn get(&self, pattern: &Pat, datum: &Counted) -> Option<Counted> {
        match pattern {
            Pat::Any => Some(datum.clone()),
            Pat::Exact(expected) => (*expected == datum.0).then(|| datum.clone()),
        }
    }

    fn pattern_size(&self, _pattern: &Pat) -> usize { 1 }

    fn data_size(&self, datum: &Counted) -> usize { datum.0.len() }
}

async fn counted_space() -> RSpace<String, Pat, Counted, String> {
    let mut stores = InMemoryStoreManager::new();
    let store = stores
        .r_space_stores()
        .await
        .expect("create the in-memory RSpace stores");
    RSpace::create(store, Arc::new(Box::new(CountedMatch))).expect("create the RSpace")
}

// FR-7': the always-on checks cost O(changed entries). After the view has
// read a channel once, staging and committing one more store on it clone
// and serialize as many records when the channel holds 1 record as when it
// holds 32: no check copies or serializes a whole list.
#[tokio::test]
async fn space_store_handle_commit_checks_cost_changed_entries() {
    let store = |index: usize| SpaceProduce {
        channel: s("a"),
        data: Counted(format!("value-{}", index)),
        persist: false,
        outcome: ProduceOutcome::Store,
        own: false,
    };
    let mut copies = Vec::with_capacity(2);
    for existing in [1usize, 32] {
        let space = counted_space().await;
        let handle = SpaceStoreHandle::new(space.clone());
        let mut txn = handle.begin(&universe()).await.expect("begin");
        for index in 0..existing {
            txn.produce(store(index)).expect("stage a store");
        }
        txn.commit().await.expect("commit the stored list");
        let mut txn = handle.begin(&universe()).await.expect("begin");
        assert_eq!(txn.data(&s("a")).expect("read a").len(), existing);
        let before_staging = record_copies();
        txn.produce(store(existing)).expect("stage one more store");
        let staging = record_copies() - before_staging;
        let before_commit = record_copies();
        assert_eq!(txn.commit().await.expect("commit").ops.len(), 1);
        let commit = record_copies() - before_commit;
        assert_eq!(space.get_data(&s("a")).await.len(), existing + 1);
        copies.push((staging, commit));
    }
    assert_eq!(copies[0], copies[1]);
}

// One measurement of `space_store_handle_fire_checks_cost_changed_entries`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FireCost {
    staging: usize,
    commit_clones: usize,
    commit_serializations: usize,
}

// FR-7': the checks of a fire also cost O(changed entries). A consume fire
// binds the newest of n stored records on its channel. Staging copies as
// many records for n = 1 as for n = 32, and the commit serializes as many
// records: no check serializes or compares a whole list. To apply the
// fire, the commit reads the bound channel's list once, because the host
// removes a record by its list index, as the host consume reads the list
// for its match. Changed by decision 163: that read shares the records of
// the store, so the commit copies as many records for n = 1 as for n = 32.
#[tokio::test]
async fn space_store_handle_fire_checks_cost_changed_entries() {
    let store = |index: usize| SpaceProduce {
        channel: s("a"),
        data: Counted(format!("value-{}", index)),
        persist: false,
        outcome: ProduceOutcome::Store,
        own: false,
    };
    let mut costs = Vec::with_capacity(2);
    for existing in [1usize, 32] {
        let space = counted_space().await;
        let handle = SpaceStoreHandle::new(space.clone());
        let mut txn = handle.begin(&universe()).await.expect("begin");
        for index in 0..existing {
            txn.produce(store(index)).expect("stage a store");
        }
        txn.commit().await.expect("commit the stored list");
        assert_eq!(space.get_data(&s("a")).await.len(), existing);
        let mut txn = handle.begin(&universe()).await.expect("begin");
        let view = txn.data(&s("a")).expect("read a");
        assert_eq!(view.len(), existing);
        let newest = (*view[0]).clone();
        let fire = SpaceConsume {
            channels: names(&["a"]),
            patterns: vec![Pat::Any],
            continuation: s("k"),
            persist: false,
            peeks: BTreeSet::new(),
            outcome: ConsumeOutcome::Fire {
                data: vec![bind_candidate(s("a"), &newest, newest.a.clone(), 0)],
            },
            own: false,
        };
        let before_staging = record_copies();
        txn.consume(fire).expect("stage the consume fire");
        let staging = record_copies() - before_staging;
        let (before_clones, before_serializations) = (record_copies(), record_serializations());
        assert_eq!(txn.commit().await.expect("commit").ops.len(), 1);
        let commit_serializations = record_serializations() - before_serializations;
        let commit_clones = record_copies() - before_clones - commit_serializations;
        assert_eq!(space.get_data(&s("a")).await.len(), existing - 1);
        costs.push(FireCost {
            staging,
            commit_clones,
            commit_serializations,
        });
    }
    let (one, many) = (costs[0], costs[1]);
    assert_eq!(one.staging, many.staging, "staging copies: {costs:?}");
    assert_eq!(
        one.commit_serializations, many.commit_serializations,
        "commit serializations: {costs:?}"
    );
    assert_eq!(one.commit_clones, many.commit_clones, "commit clones: {costs:?}");
}

// Decision 163: the staged view shares the records of the store. A store on
// a channel that the transaction has not read copies as many records when
// the channel holds 1 record as when it holds 32, because it reads no
// record of the channel. The first read of the channel then copies no
// record.
#[tokio::test]
async fn space_store_handle_view_shares_the_records_of_the_store() {
    let store = |index: usize| SpaceProduce {
        channel: s("a"),
        data: Counted(format!("value-{}", index)),
        persist: false,
        outcome: ProduceOutcome::Store,
        own: false,
    };
    let mut staging = Vec::with_capacity(2);
    for existing in [1usize, 32] {
        let space = counted_space().await;
        let handle = SpaceStoreHandle::new(space.clone());
        let mut txn = handle.begin(&universe()).await.expect("begin");
        for index in 0..existing {
            txn.produce(store(index)).expect("stage a store");
        }
        txn.commit().await.expect("commit the stored list");
        let mut txn = handle.begin(&universe()).await.expect("begin");
        let fresh = store(existing);
        let before_staging = record_copies();
        txn.produce(fresh).expect("stage one more store");
        staging.push(record_copies() - before_staging);
        let before_read = record_copies();
        assert_eq!(txn.data(&s("a")).expect("read a").len(), existing + 1);
        assert_eq!(record_copies(), before_read, "the read shares the stored records");
        txn.commit().await.expect("commit the store");
        assert_eq!(space.get_data(&s("a")).await.len(), existing + 1);
    }
    assert_eq!(staging[0], staging[1], "staging copies: {staging:?}");
}

// ---------------------------------------------------------------- Group H

// A waiter on `channels` with one `Pat::Any` per channel. A peek waiter
// peeks every bind.
fn waiter(channels: &[&str], continuation: &str, peek: bool) -> WaitingContinuation<Pat, String> {
    let peeks = match peek {
        true => (0..channels.len() as i32).collect(),
        false => BTreeSet::new(),
    };
    waiting_continuation(
        &names(channels),
        &vec![Pat::Any; channels.len()],
        &s(continuation),
        false,
        peeks,
    )
}

// A non-persistent produce of `data` on `channel` that fires the
// single-channel `continuation` with the incoming datum.
fn fire_produce_op(
    channel: &str,
    data: &str,
    continuation: &WaitingContinuation<Pat, String>,
) -> SpaceProduce<String, Pat, String, String> {
    SpaceProduce {
        channel: s(channel),
        data: s(data),
        persist: false,
        outcome: ProduceOutcome::Fire {
            channels: names(&[channel]),
            continuation: continuation.clone(),
            data: vec![incoming_candidate(
                s(channel),
                produce_source(channel, data, false),
                s(data),
                false,
                s(data),
            )],
        },
        own: false,
    }
}

// The persistent flags of the results of a fire receipt; empty for a store
// or a park.
fn result_flags(receipt: &SpaceOpReceipt<String, Pat, String, String>) -> Vec<bool> {
    match receipt {
        SpaceOpReceipt::Fired { results, .. } => {
            results.iter().map(|result| result.persistent).collect()
        }
        SpaceOpReceipt::Stored { .. } | SpaceOpReceipt::Parked { .. } => Vec::new(),
    }
}

// A name for a peek waiter on `channel` that comes before the taking waiter
// `taking` in the canonical candidate order (candidate_order.rs, DR-75): by the
// hash of their source consume, then by the digest of their bincode bytes only
// when two source hashes are equal. The two waiters have different
// continuations, so their source hashes differ. Since DR-129 host play picks a
// waiter at random, so the tests of the peek re-offer draw host plays until the
// host fires this waiter first (`HOST_DRAWS`); replay keeps the canonical
// order.
fn peek_tried_first(channel: &str, taking: &str) -> String {
    let order = |waiting: &WaitingContinuation<Pat, String>| waiting.source.hash.clone();
    let taking = order(&waiter(&[channel], taking, false));
    (0..64)
        .map(|index| format!("peek-{}", index))
        .find(|name| order(&waiter(&[channel], name, true)) < taking)
        .expect("a peek waiter that the host tries first")
}

// The most host plays that a test of the peek re-offer draws before the host
// fires the peek waiter first (decision 89, DR-129). Each play picks one of two
// waiters, so all 64 draws miss with probability 2^-64.
const HOST_DRAWS: usize = 64;

// True when the host outcome `outcome` of a produce fires the continuation
// `continuation`.
fn fires_continuation(outcome: &HostOutcome, continuation: &str) -> bool {
    matches!(outcome, HostOutcome::Produced(Some((fired, _, _))) if *fired.continuation == continuation)
}

// Decision 45 (Rule E, applied everywhere) with FR-10 (P4 amendment A1): the
// produce-side fire of a peek join removes its stored non-persistent
// candidate e, as the host's `remove_matched_datum_and_join` does, and never
// stores its incoming datum r, not in the staged view and not in the
// committed store, in play. The receipt keeps the host's flags.
// The state, the events and the root equal those of the host produce before
// the reducer's re-produces, which the agent stages as the next produces
// (see `space_store_handle_peek_fire_receipt_flags`). Without the re-store
// and the re-offer, neither record is in any store.
#[tokio::test]
async fn space_store_handle_produce_peek_join_removes_stored_and_leaves_incoming_unstored() {
    async fn run(handle: &Handle) -> Commits {
        let joined = waiter(&["b", "v1"], "kbv", true);
        let mut txn = handle.begin(&universe()).await.expect("begin");
        txn.produce(store_op("b", "e", false)).expect("stage b!e");
        txn.consume(park_op(
            &["b", "v1"],
            vec![Pat::Any, Pat::Any],
            "kbv",
            false,
            BTreeSet::from([0, 1]),
        ))
        .expect("park the peek join");
        let stored = txn.data(&s("b")).expect("read b")[0].clone();
        txn.produce(SpaceProduce {
            channel: s("v1"),
            data: s("r"),
            persist: false,
            outcome: ProduceOutcome::Fire {
                channels: names(&["b", "v1"]),
                continuation: joined,
                data: vec![
                    bind_candidate(s("b"), &stored, s("e"), 0),
                    incoming_candidate(
                        s("v1"),
                        produce_source("v1", "r", false),
                        s("r"),
                        false,
                        s("r"),
                    ),
                ],
            },
            own: false,
        })
        .expect("stage the peek fire");
        assert!(txn.data(&s("b")).expect("read b").is_empty());
        assert!(txn.data(&s("v1")).expect("read v1").is_empty());
        assert!(
            txn.continuations(&names(&["b", "v1"]))
                .expect("read [b, v1]")
                .is_empty()
        );
        for channel in ["b", "v1"] {
            assert!(txn.joins(&s(channel)).expect("read the joins").is_empty());
        }
        vec![txn.commit().await]
    }

    let host = play_space().await;
    run_host_ops(&host, &[
        Op::produce("b", "e", false),
        Op::peek(&["b", "v1"], vec![Pat::Any, Pat::Any], "kbv"),
        Op::produce("v1", "r", false),
    ])
    .await;
    let play = play_space().await;
    checkpoint(&play).await;
    let played = receipts_ok(run(&SpaceStoreHandle::new(play.clone())).await);
    assert_eq!(played[0].ops.iter().map(result_flags).collect::<Vec<_>>(), vec![
        vec![],
        vec![],
        vec![false, false]
    ]);
    for channel in ["b", "v1"] {
        assert!(play.get_data(&s(channel)).await.is_empty());
        assert!(play.get_joins(s(channel)).await.is_empty());
    }
    assert_eq!(logical_state(&play), logical_state(&host));
    let log = checkpoint(&play).await;
    let head = checkpoint(&host).await;
    assert_eq!(kinds(&log.log), vec!["produce", "consume", "produce", "comm"]);
    assert_eq!(event_bytes(&log.log), event_bytes(&head.log));
    assert_eq!(log.root, head.root);
}

// FR-10, the queue shape: a peek waiter W1, then a taking waiter W2, then a
// send of d. W1 fires, and the fire does not store d, not even in the
// staged view. The agent offers d again as the next produce of the
// transaction, with the same identity, and the re-offer fires W2. Nothing
// is stored, and the counter of d steps once per produce.
#[tokio::test]
async fn space_store_handle_peek_reoffer_fires_next_waiter() {
    let space = play_space().await;
    run_host_ops(&space, &[
        Op::peek(&["a"], vec![Pat::Any], "w1"),
        Op::consume(&["a"], vec![Pat::Any], "w2", false),
    ])
    .await;
    let w1 = waiter(&["a"], "w1", true);
    let w2 = waiter(&["a"], "w2", false);
    let d = produce_source("a", "d", false);
    let handle = SpaceStoreHandle::new(space.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    assert_eq!(owned(txn.continuations(&names(&["a"])).expect("read [a]")), vec![
        w2.clone(),
        w1.clone()
    ]);

    let fire = txn
        .produce(fire_produce_op("a", "d", &w1))
        .expect("stage the peek fire");
    assert!(txn.data(&s("a")).expect("read a").is_empty());
    assert_eq!(owned(txn.continuations(&names(&["a"])).expect("read [a]")), vec![w2.clone()]);
    assert_eq!(txn.joins(&s("a")).expect("read the joins of a"), &[names(&["a"])]);
    let reoffer = txn
        .produce(fire_produce_op("a", "d", &w2))
        .expect("stage the re-offer");
    assert_eq!(fire.source, OpSource::Produce(d.clone()));
    assert_eq!(reoffer.source, fire.source);
    assert_eq!(reoffer.index, fire.index + 1);
    assert!(txn.data(&s("a")).expect("read a").is_empty());
    assert!(
        txn.continuations(&names(&["a"]))
            .expect("read [a]")
            .is_empty()
    );
    assert!(txn.joins(&s("a")).expect("read the joins of a").is_empty());
    assert_eq!(
        txn.produce_counters(std::slice::from_ref(&d)),
        Ok(BTreeMap::from([(d.clone(), 2)]))
    );
    let (Some(peek_comm), Some(take_comm)) = (fire.comm, reoffer.comm) else {
        panic!("both produces fire");
    };
    assert_eq!(peek_comm.consume, w1.source);
    assert_eq!(peek_comm.peeks, BTreeSet::from([0]));
    assert_eq!(peek_comm.times_repeated, BTreeMap::from([(d.clone(), 1)]));
    assert_eq!(take_comm.consume, w2.source);
    assert!(take_comm.peeks.is_empty());
    assert_eq!(take_comm.times_repeated, BTreeMap::from([(d.clone(), 2)]));

    let receipt = txn.commit().await.expect("commit");
    match &receipt.ops[..] {
        [
            SpaceOpReceipt::Fired {
                comm: first,
                produce: first_produce,
                ..
            },
            SpaceOpReceipt::Fired {
                comm: second,
                produce: second_produce,
                ..
            },
        ] => {
            assert_eq!((first, second), (&peek_comm, &take_comm));
            assert_eq!(first_produce, &Some(d.clone()));
            assert_eq!(second_produce, &Some(d.clone()));
        }
        other => panic!("expected two fires, got {:?}", other),
    }
    assert_eq!(receipt.ops.iter().map(result_flags).collect::<Vec<_>>(), vec![vec![false], vec![
        false
    ]]);
    assert!(space.get_data(&s("a")).await.is_empty());
    assert!(
        space
            .get_waiting_continuations(names(&["a"]))
            .await
            .is_empty()
    );
    assert!(space.get_joins(s("a")).await.is_empty());
    let mut probe = handle.begin(&universe()).await.expect("begin");
    assert_eq!(
        probe.produce_counters(std::slice::from_ref(&d)),
        Ok(BTreeMap::from([(d.clone(), 2)]))
    );
    drop(probe);
    assert_eq!(space.take_event_log().await, vec![
        Event::IoEvent(IOEvent::Consume(w1.source.clone())),
        Event::IoEvent(IOEvent::Consume(w2.source.clone())),
        produced("a", "d"),
        Event::Comm(peek_comm),
        produced("a", "d"),
        Event::Comm(take_comm),
    ]);
}

// FR-10: with no second waiter, the re-offer stores d. The space then holds
// one copy of d, as HEAD does after its re-produce, with HEAD's
// events and root. The counter of d stepped once per produce: a
// later consume records 2.
#[tokio::test]
async fn space_store_handle_peek_reoffer_stores_without_waiter() {
    let twin = twin().await;
    let d = produce_source("a", "d", false);
    let groups =
        vec![vec![Op::peek(&["a"], vec![Pat::Any], "w1")], vec![Op::produce("a", "d", false)]];
    let (plans, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    match &plans[1][..] {
        [
            Planned::Produce {
                outcome: ProduceOutcome::Fire { continuation, .. },
                ..
            },
            Planned::Produce {
                channel,
                data,
                persist: false,
                outcome: ProduceOutcome::Store,
            },
        ] => {
            assert_eq!(continuation, &waiter(&["a"], "w1", true));
            assert_eq!((channel.as_str(), data.as_str()), ("a", "d"));
        }
        other => panic!("expected the peek fire and the re-offer, got {:?}", other),
    }
    let receipts = receipts_ok(receipts);
    match &receipts[1].ops[..] {
        [fire @ SpaceOpReceipt::Fired { comm, .. }, SpaceOpReceipt::Stored { produce }] => {
            assert_eq!(result_flags(fire), vec![false]);
            assert_eq!(comm.times_repeated, BTreeMap::from([(d.clone(), 1)]));
            assert_eq!(produce, &d);
        }
        other => panic!("expected the peek fire and the stored re-offer, got {:?}", other),
    }
    assert_eq!(twin.txn.get_data(&s("a")).await, vec![datum("a", "d", false)]);
    assert!(
        twin.txn
            .get_waiting_continuations(names(&["a"]))
            .await
            .is_empty()
    );
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));

    let (_, consumed) = run_guided(&twin.host, &twin.txn, &[vec![Op::consume(
        &["a"],
        vec![Pat::Any],
        "w3",
        false,
    )]])
    .await;
    match &receipts_ok(consumed)[0].ops[..] {
        [SpaceOpReceipt::Fired { comm, .. }] => {
            assert_eq!(comm.times_repeated, BTreeMap::from([(d.clone(), 2)]));
        }
        other => panic!("expected the consume of the re-offered d, got {:?}", other),
    }
    let (_, txn) = assert_parity(&twin).await;
    assert_eq!(kinds(&txn.log), vec!["consume", "produce", "comm", "produce", "consume", "comm"]);
}

// FR-10, host parity of the re-offer: HEAD's produce fires the peek waiter,
// and the reducer produces d again (`produce_peeks`), which fires the taking
// waiter. The space stages both host outcomes in one transaction. Events,
// contents and root equal HEAD's.
#[tokio::test]
async fn space_store_handle_peek_reoffer_equals_head_reproduce() {
    let peeking = peek_tried_first("a", "take");
    let parks = vec![
        Op::peek(&["a"], vec![Pat::Any], &peeking),
        Op::consume(&["a"], vec![Pat::Any], "take", false),
    ];
    let send = Op::produce("a", "d", false);
    let mut drawn = None;
    for _ in 0..HOST_DRAWS {
        let twin = twin().await;
        run_host_ops(&twin.host, &parks).await;
        let fired = run_host(&twin.host, &send).await.expect("the host produce");
        if fires_continuation(&fired, &peeking) {
            drawn = Some((twin, fired));
            break;
        }
    }
    let (twin, fired) = drawn.expect("a host play that fires the peek waiter first");
    let reproduced = run_host(&twin.host, &send)
        .await
        .expect("HEAD's re-produce");
    match (&fired, &reproduced) {
        (
            HostOutcome::Produced(Some((first, _, _))),
            HostOutcome::Produced(Some((second, _, _))),
        ) => {
            assert!(first.peek);
            assert_eq!(first.continuation, peeking);
            assert!(!second.peek);
            assert_eq!(*second.continuation, "take");
        }
        other => {
            panic!("expected HEAD to fire the peek waiter, then the taking waiter, got {:?}", other)
        }
    }

    run_host_ops(&twin.txn, &parks).await;
    let handle = SpaceStoreHandle::new(twin.txn.clone());
    let mut txn = handle.begin(&universe()).await.expect("begin");
    for outcome in [&fired, &reproduced] {
        let plan = plan_from_host(&mut txn, &send, outcome);
        plan.stage(&mut txn)
            .expect("stage the fire and the re-offer");
    }
    let receipt = txn.commit().await.expect("commit");
    assert_eq!(receipt.ops.iter().map(result_flags).collect::<Vec<_>>(), vec![vec![false], vec![
        false
    ]]);

    let state = logical_state(&twin.txn);
    assert_eq!(state, logical_state(&twin.host));
    assert!(state.data.is_empty() && state.continuations.is_empty() && state.joins.is_empty());
    let groups = groups_of(&[&twin.host, &twin.txn]).await;
    assert_eq!(
        channel_view(&twin.txn, &universe(), &groups).await,
        channel_view(&twin.host, &universe(), &groups).await
    );
    let host = checkpoint(&twin.host).await;
    let txn = checkpoint(&twin.txn).await;
    assert_eq!(event_bytes(&txn.log), event_bytes(&host.log));
    assert_eq!(kinds(&txn.log), vec!["consume", "consume", "produce", "comm", "produce", "comm"]);
    assert_eq!(txn.root, host.root);
}

// FR-10: transactions of a peek fire and its re-offer play the log and the root
// of HEAD's operations (the re-produces included). The same transactions
// replay and report that log. Host replay of that log with HEAD's operations,
// and transaction replay of HEAD's log, reach the same root.
#[tokio::test]
async fn space_store_handle_peek_reoffer_replay_and_report() {
    let peeking = peek_tried_first("a", "take");
    let peek = Op::peek(&["a"], vec![Pat::Any], &peeking);
    let take = Op::consume(&["a"], vec![Pat::Any], "take", false);
    let groups = vec![
        vec![peek.clone(), take.clone()],
        vec![Op::produce("a", "d", false)],
        vec![peek.clone()],
        vec![Op::produce("a", "e", false)],
    ];
    let head_ops = vec![
        peek.clone(),
        take,
        Op::produce("a", "d", false),
        Op::produce("a", "d", false),
        peek,
        Op::produce("a", "e", false),
        Op::produce("a", "e", false),
    ];
    let mut drawn = None;
    for _ in 0..HOST_DRAWS {
        let plans = plan_groups(&groups).await;
        if plans.iter().map(Vec::len).collect::<Vec<_>>() == vec![2, 2, 1, 2] {
            drawn = Some(plans);
            break;
        }
    }
    let plans = drawn.expect("a planner play that fires the peek waiter first");
    let play = play_space().await;
    let start = checkpoint(&play).await;
    let played_receipts =
        receipts_ok(run_plans(&SpaceStoreHandle::new(play.clone()), &plans).await);
    assert_eq!(play.get_data(&s("a")).await, vec![datum("a", "e", false)]);
    let played = checkpoint(&play).await;
    let comms = comms_of(&played.log);
    assert_eq!(comms.len(), 3);
    assert_eq!(kinds(&played.log), vec![
        "consume", "consume", "produce", "comm", "produce", "comm", "consume", "produce", "comm",
        "produce"
    ]);

    let host_replay = replay_over(&play);
    rig(&host_replay, &start.root, &played.log).await;
    run_host_ops(&host_replay, &head_ops).await;
    host_replay
        .check_replay_data()
        .await
        .expect("host replay pairs every COMM of the transaction log");
    assert_eq!(checkpoint(&host_replay).await.root, played.root);

    let replay = replay_over(&play);
    rig(&replay, &start.root, &played.log).await;
    let handle = SpaceStoreHandle::new(replay.clone());
    let mut replayed = run_plans(&handle, &plans[..1]).await;
    let d = produce_source("a", "d", false);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_group(&mut txn, &plans[1]).expect("the job of the peek fire is ready");
    let recorded = |txn: &mut Txn| txn.recorded_comms(RSpaceOperationSource::Produce(&d));
    assert_eq!(recorded(&mut txn), Some(vec![comms[0].clone()]));
    plans[1][0]
        .stage_expected(&mut txn)
        .expect("stage the peek fire");
    assert_eq!(recorded(&mut txn), Some(vec![comms[1].clone()]));
    plans[1][1]
        .stage_expected(&mut txn)
        .expect("stage the re-offer");
    assert_eq!(recorded(&mut txn), None);
    replayed.push(txn.commit().await);
    replayed.extend(run_plans(&handle, &plans[2..]).await);
    assert_eq!(receipts_ok(replayed), played_receipts);
    replay
        .check_replay_data()
        .await
        .expect("replay pairs every COMM");
    assert_eq!(checkpoint(&replay).await.root, played.root);

    let reporting = reporting_over(&play);
    reporting
        .rig_and_reset(start.root.clone(), played.log.clone())
        .await
        .expect("rig the reporting space");
    let reported = receipts_ok(run_plans(&SpaceStoreHandle::new(reporting.clone()), &plans).await);
    assert_eq!(reported, played_receipts);
    reporting
        .check_replay_data()
        .await
        .expect("reporting pairs every COMM");
    let reported_comms = reporting
        .get_report()
        .expect("the report")
        .iter()
        .flat_map(|batch| batch.events.iter())
        .filter(|event| matches!(event, ReportingEvent::ReportingComm(_)))
        .count();
    assert_eq!(reported_comms, 3);
    let reported_root = ISpace::create_checkpoint(&reporting)
        .await
        .expect("checkpoint the reporting space")
        .root;
    assert_eq!(reported_root, played.root);

    let mut drawn = None;
    for _ in 0..HOST_DRAWS {
        let head_play = play_space().await;
        checkpoint(&head_play).await;
        run_host_ops(&head_play, &head_ops[..2]).await;
        let fired = run_host(&head_play, &head_ops[2])
            .await
            .expect("HEAD's produce of d");
        if fires_continuation(&fired, &peeking) {
            run_host_ops(&head_play, &head_ops[3..]).await;
            drawn = Some(head_play);
            break;
        }
    }
    let head_play = drawn.expect("a HEAD play that fires the peek waiter first");
    let head_played = checkpoint(&head_play).await;
    assert_eq!(event_bytes(&head_played.log), event_bytes(&played.log));
    assert_eq!(head_played.root, played.root);

    let txn_replay = replay_over(&play);
    rig(&txn_replay, &start.root, &head_played.log).await;
    let txn_replayed =
        receipts_ok(run_plans(&SpaceStoreHandle::new(txn_replay.clone()), &plans).await);
    assert_eq!(txn_replayed, played_receipts);
    txn_replay
        .check_replay_data()
        .await
        .expect("transaction replay pairs every COMM of HEAD's log");
    assert_eq!(checkpoint(&txn_replay).await.root, played.root);
}

// Receipt flags under decision 45 (Rule E): every result of a fire keeps the
// flag of the host's `wrap_result`, also for a peek fire. A stored
// non-persistent record of a peek fire is reported non-persistent, because
// the fire removes it, and the agent stores it again (the re-store). The
// incoming datum of a produce-side peek fire keeps its own flag: false for a
// non-persistent send, which the agent offers again, and true for a
// persistent send. A fire that does not peek also reports the own flag of
// every record. Each re-store and re-offer is a store with the identity of
// its record. Staged from HEAD's outcomes and HEAD's re-produces, the space
// keeps host parity throughout.
#[tokio::test]
async fn space_store_handle_peek_fire_receipt_flags() {
    let twin = twin().await;
    let groups = vec![
        vec![
            Op::produce("a", "x", false),
            Op::produce("b", "e", false),
            Op::produce("c", "p", true),
        ],
        vec![Op::peek(&["a"], vec![Pat::Any], "ka")],
        vec![Op::peek(&["d"], vec![Pat::Any], "kd")],
        vec![Op::produce("d", "q", false)],
        vec![Op::peek(&["b", "v1"], vec![Pat::Any, Pat::Any], "kbv")],
        vec![Op::produce("v1", "r", false)],
        vec![Op::peek(&["v2"], vec![Pat::Any], "kv")],
        vec![Op::produce("v2", "s", true)],
        vec![Op::consume(&["c"], vec![Pat::Any], "kc", false)],
        vec![Op::consume(&["d"], vec![Pat::Any], "kd2", false)],
    ];
    let (_, receipts) = run_guided(&twin.host, &twin.txn, &groups).await;
    let receipts = receipts_ok(receipts);
    let flags: Vec<Vec<Vec<bool>>> = receipts
        .iter()
        .map(|receipt| receipt.ops.iter().map(result_flags).collect())
        .collect();
    assert_eq!(flags, vec![
        vec![vec![], vec![], vec![]],
        // A consume-side peek reports the removed x as non-persistent, and
        // its re-store stores x.
        vec![vec![false], vec![]],
        vec![vec![]],
        // A produce-side peek: the incoming q keeps false; its re-offer
        // stores q.
        vec![vec![false], vec![]],
        vec![vec![]],
        // A peek join reports the removed e and the incoming r as
        // non-persistent. In result order, the re-store stores e and the
        // re-offer stores r.
        vec![vec![false, false], vec![], vec![]],
        vec![vec![]],
        // A persistent send keeps its own flag, true, and is not stored.
        vec![vec![true]],
        // Fires that do not peek keep the own flags.
        vec![vec![true]],
        vec![vec![false]],
    ]);
    let stored_receipt = |channel: &str, data: &str| SpaceOpReceipt::Stored {
        produce: produce_source(channel, data, false),
    };
    assert_eq!(receipts[1].ops[1], stored_receipt("a", "x"));
    assert_eq!(receipts[3].ops[1], stored_receipt("d", "q"));
    assert_eq!(receipts[5].ops[1..], [stored_receipt("b", "e"), stored_receipt("v1", "r")]);
    let state = logical_state(&twin.txn);
    assert_eq!(state, logical_state(&twin.host));
    let stored = |channel: &str, data: &str, persist: bool| {
        (s(channel), vec![bincode::serialize(&datum(channel, data, persist)).expect("bytes")])
    };
    assert_eq!(
        state.data,
        BTreeMap::from([
            stored("a", "x", false),
            stored("b", "e", false),
            stored("c", "p", true),
            stored("v1", "r", false),
        ])
    );
    assert!(state.continuations.is_empty());
    assert!(state.joins.is_empty());
    assert_parity(&twin).await;
}

// HEAD's program for `space_store_handle_peek_restore_equals_head_reproduce`:
// a peek on x and a peek join on p and y, each one followed by the reducer's
// re-produce of the non-persistent record that it removed (`produce_peeks`),
// then a consume of x. The fire does not remove the persistent p, so the
// reducer does not produce p again.
fn head_restore_ops() -> Vec<Op> {
    vec![
        Op::produce("a", "x", false),
        Op::produce("a", "y", false),
        Op::produce("b", "p", true),
        Op::peek(&["a"], vec![Pat::Exact(s("x"))], "k1"),
        Op::produce("a", "x", false),
        Op::peek(&["b", "a"], vec![Pat::Any, Pat::Exact(s("y"))], "k2"),
        Op::produce("a", "y", false),
        Op::consume(&["a"], vec![Pat::Exact(s("x"))], "k3", false),
    ]
}

// The space program of the same deploy, in three transactions: the stores,
// then the two peek fires, each one followed by the agent's re-store of the
// record that it removed (decision 45, Rule E), then the consume of x. The
// staged view shows each removal and each re-store.
async fn run_peek_restores(handle: &Handle) -> Commits {
    let (x, y, p) = (datum("a", "x", false), datum("a", "y", false), datum("b", "p", true));
    let mut commits = Vec::with_capacity(3);
    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(&mut txn, OpSource::Produce(produce_source("a", "x", false)))
        .expect("the job is ready");
    txn.produce(store_op("a", "x", false)).expect("stage a!x");
    txn.produce(store_op("a", "y", false)).expect("stage a!y");
    txn.produce(store_op("b", "p", true)).expect("stage b!!p");
    commits.push(txn.commit().await);

    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(
        &mut txn,
        OpSource::Consume(consume_source(&["a"], &[Pat::Exact(s("x"))], "k1", false)),
    )
    .expect("the job is ready");
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![y.clone(), x.clone()]);
    txn.consume(peek_consume_op(&["a"], vec![Pat::Exact(s("x"))], "k1", vec![bind_candidate(
        s("a"),
        &x,
        s("x"),
        1,
    )]))
    .expect("stage the peek on x");
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![y.clone()]);
    txn.produce(store_op("a", "x", false))
        .expect("stage the re-store of x");
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![x.clone(), y.clone()]);
    txn.consume(peek_consume_op(&["b", "a"], vec![Pat::Any, Pat::Exact(s("y"))], "k2", vec![
        bind_candidate(s("b"), &p, s("p"), 0),
        bind_candidate(s("a"), &y, s("y"), 1),
    ]))
    .expect("stage the peek join on p and y");
    assert_eq!(owned(txn.data(&s("b")).expect("read b")), vec![p.clone()]);
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![x.clone()]);
    txn.produce(store_op("a", "y", false))
        .expect("stage the re-store of y");
    commits.push(txn.commit().await);

    let mut txn = handle.begin(&universe()).await.expect("begin");
    ready_own(
        &mut txn,
        OpSource::Consume(consume_source(&["a"], &[Pat::Exact(s("x"))], "k3", false)),
    )
    .expect("the job is ready");
    assert_eq!(owned(txn.data(&s("a")).expect("read a")), vec![y.clone(), x.clone()]);
    txn.consume(fire_consume_op(&["a"], vec![Pat::Exact(s("x"))], "k3", vec![bind_candidate(
        s("a"),
        &x,
        s("x"),
        1,
    )]))
    .expect("stage the consume of x");
    commits.push(txn.commit().await);
    commits
}

// Decision 45 (Rule E), host parity of the re-store: HEAD's consume with a
// peek removes each bound non-persistent record, and the reducer produces it
// again (`produce_peeks`, reduce.rs:1149-1170). The space stages the peek
// fire, which removes the record as the host COMM does, and right after it,
// in the same transaction, the agent's re-store: a store of the record's own
// data, with the record's identity. The peek join also binds the persistent
// p, which its fire does not remove, so only y is stored again. In play,
// replay and reporting, the space and HEAD have the same events in the same
// order, the same produce counters and the same roots. The later consume of
// x counts both produces of x.
#[tokio::test]
async fn space_store_handle_peek_restore_equals_head_reproduce() {
    let head_ops = head_restore_ops();
    let x = produce_source("a", "x", false);
    let y = produce_source("a", "y", false);
    let p = produce_source("b", "p", true);
    let sources = [x.clone(), y.clone(), p.clone()];
    let counters = BTreeMap::from([(x.clone(), 2), (y.clone(), 2), (p.clone(), 0)]);

    // Play: the transactions against HEAD's program.
    let twin = twin().await;
    let start = checkpoint(&twin.txn).await;
    checkpoint(&twin.host).await;
    run_host_ops(&twin.host, &head_ops).await;
    let txn_handle = SpaceStoreHandle::new(twin.txn.clone());
    let played_receipts = receipts_ok(run_peek_restores(&txn_handle).await);
    let flags: Vec<Vec<Vec<bool>>> = played_receipts
        .iter()
        .map(|receipt| receipt.ops.iter().map(result_flags).collect())
        .collect();
    assert_eq!(flags, vec![
        vec![vec![], vec![], vec![]],
        vec![vec![false], vec![], vec![true, false], vec![]],
        vec![vec![false]],
    ]);
    match &played_receipts[1].ops[..] {
        [
            SpaceOpReceipt::Fired {
                comm: peek,
                produce: None,
                ..
            },
            SpaceOpReceipt::Stored {
                produce: restored_x,
            },
            SpaceOpReceipt::Fired {
                comm: join,
                produce: None,
                ..
            },
            SpaceOpReceipt::Stored {
                produce: restored_y,
            },
        ] => {
            assert_eq!(peek.peeks, BTreeSet::from([0]));
            assert_eq!(peek.times_repeated, BTreeMap::from([(x.clone(), 1)]));
            assert_eq!(restored_x, &x);
            assert_eq!(join.peeks, BTreeSet::from([0, 1]));
            assert_eq!(join.times_repeated, BTreeMap::from([(p.clone(), 0), (y.clone(), 1)]));
            assert_eq!(restored_y, &y);
        }
        other => panic!("expected each peek fire with its re-store, got {:?}", other),
    }
    match &played_receipts[2].ops[..] {
        [SpaceOpReceipt::Fired { comm, .. }] => {
            assert_eq!(comm.times_repeated, BTreeMap::from([(x.clone(), 2)]));
        }
        other => panic!("expected the consume of x, got {:?}", other),
    }
    assert_eq!(counters_at(&txn_handle, &sources).await, counters);
    assert_eq!(counters_at(&SpaceStoreHandle::new(twin.host.clone()), &sources).await, counters);
    assert_eq!(logical_state(&twin.txn), logical_state(&twin.host));
    let (head_played, played) = assert_parity(&twin).await;
    assert_eq!(kinds(&played.log), vec![
        "produce", "produce", "produce", "consume", "comm", "produce", "consume", "comm",
        "produce", "consume", "comm"
    ]);
    let txn_replay = replay_over(&twin.txn);
    rig(&txn_replay, &start.root, &played.log).await;
    let txn_replay_handle = SpaceStoreHandle::new(txn_replay.clone());
    assert_eq!(receipts_ok(run_peek_restores(&txn_replay_handle).await), played_receipts);
    let host_replay = replay_over(&twin.host);
    rig(&host_replay, &start.root, &head_played.log).await;
    run_host_ops(&host_replay, &head_ops).await;
    assert_eq!(counters_at(&txn_replay_handle, &sources).await, counters);
    assert_eq!(counters_at(&SpaceStoreHandle::new(host_replay.clone()), &sources).await, counters);
    assert_eq!(replay_state(&txn_replay), replay_state(&host_replay));
    for replay in [&txn_replay, &host_replay] {
        replay
            .check_replay_data()
            .await
            .expect("replay pairs every COMM");
        assert_eq!(checkpoint(replay).await.root, played.root);
    }
    let reporting = reporting_over(&twin.txn);
    let by_host = reporting_over(&twin.host);
    reporting
        .rig_and_reset(start.root.clone(), played.log.clone())
        .await
        .expect("rig the reporting space");
    by_host
        .rig_and_reset(start.root.clone(), head_played.log.clone())
        .await
        .expect("rig the host reporting space");
    let reporting_handle = SpaceStoreHandle::new(reporting.clone());
    assert_eq!(receipts_ok(run_peek_restores(&reporting_handle).await), played_receipts);
    run_host_ops(&by_host, &head_ops).await;
    let report = reporting.get_report().expect("the report");
    assert!(!report.is_empty());
    assert_eq!(report, by_host.get_report().expect("the host report"));
    assert_eq!(counters_at(&reporting_handle, &sources).await, counters);
    assert_eq!(counters_at(&SpaceStoreHandle::new(by_host.clone()), &sources).await, counters);
    for space in [&reporting, &by_host] {
        space
            .check_replay_data()
            .await
            .expect("reporting pairs every COMM");
        let root = ISpace::create_checkpoint(space)
            .await
            .expect("checkpoint the reporting space")
            .root;
        assert_eq!(root, played.root);
    }
}

// Negative control for decision 45 (Rule E): the substrate change and the
// agent's re-store must land together. If a peek fire kept its record (the
// retention that Rule E deletes) and the agent stored the record again
// anyway, the store would hold two byte-identical copies, because the hot
// store does not deduplicate data (`HotStore::put_datum` inserts at index 0,
// hot_store.rs:611-630). The test builds that wrong state through the host
// store API: x stays where a retaining fire left it, and the `put_datum` of
// the re-store adds a second copy. Two consumes then both take x, so x would
// be delivered twice, and the root differs from HEAD's. The other half fails
// too: a fire that removes x with no re-store after it loses x. The Rule E
// path, whose fire removes x before the re-store, ends with exactly one copy,
// with HEAD's state and root, so only the first of the two consumes takes x.
#[tokio::test]
async fn space_store_handle_restore_without_removal_duplicates_record() {
    let x = datum("a", "x", false);
    let x_bytes = bincode::serialize(&x).expect("serialize x");
    let copies = |records: &[Datum<String>]| {
        records
            .iter()
            .filter(|record| bincode::serialize(record).expect("serialize a datum") == x_bytes)
            .count()
    };

    let head = play_space().await;
    run_host_ops(&head, &[
        Op::produce("a", "x", false),
        Op::peek(&["a"], vec![Pat::Any], "k"),
        Op::produce("a", "x", false),
    ])
    .await;
    assert_eq!(copies(&head.get_data(&s("a")).await), 1);

    let peek_fire = || {
        peek_consume_op(&["a"], vec![Pat::Any], "k", vec![bind_candidate(s("a"), &x, s("x"), 0)])
    };
    let restored = play_space().await;
    let mut txn = SpaceStoreHandle::new(restored.clone())
        .begin(&universe())
        .await
        .expect("begin");
    txn.produce(store_op("a", "x", false)).expect("stage a!x");
    txn.consume(peek_fire()).expect("stage the peek fire");
    assert_eq!(copies(&owned(txn.data(&s("a")).expect("read a"))), 0, "the peek fire removes x");
    txn.produce(store_op("a", "x", false))
        .expect("stage the re-store of x");
    assert_eq!(copies(&owned(txn.data(&s("a")).expect("read a"))), 1);
    txn.commit()
        .await
        .expect("commit the fire and the re-store");
    assert_eq!(copies(&restored.get_data(&s("a")).await), 1, "Rule E leaves one copy");
    assert_eq!(logical_state(&restored), logical_state(&head));

    let removed_only = play_space().await;
    let mut txn = SpaceStoreHandle::new(removed_only.clone())
        .begin(&universe())
        .await
        .expect("begin");
    txn.produce(store_op("a", "x", false)).expect("stage a!x");
    txn.consume(peek_fire()).expect("stage the peek fire");
    txn.commit()
        .await
        .expect("commit the fire without a re-store");
    assert_eq!(copies(&removed_only.get_data(&s("a")).await), 0, "a removal alone loses x");

    let duplicated = play_space().await;
    run_host_ops(&duplicated, &[Op::produce("a", "x", false)]).await;
    duplicated.get_store().put_datum(&s("a"), x.clone());
    let records = duplicated.get_data(&s("a")).await;
    assert_eq!(records.len(), 2);
    assert_eq!(copies(&records), 2, "a re-store without the removal leaves two copies");

    let head_root = checkpoint(&head).await.root;
    assert_eq!(checkpoint(&restored).await.root, head_root);
    assert_ne!(checkpoint(&removed_only).await.root, head_root);
    assert_ne!(checkpoint(&duplicated).await.root, head_root);
    for (space, deliveries) in [(&head, 1), (&restored, 1), (&removed_only, 0), (&duplicated, 2)] {
        let mut taken = 0usize;
        for continuation in ["k1", "k2"] {
            let consume = Op::consume(&["a"], vec![Pat::Any], continuation, false);
            match run_host(space, &consume).await.expect("run a consume") {
                HostOutcome::Consumed(Some(_)) => taken += 1,
                HostOutcome::Consumed(None) | HostOutcome::Produced(_) => {}
            }
        }
        assert_eq!(taken, deliveries, "the consumes that take x");
    }
}
